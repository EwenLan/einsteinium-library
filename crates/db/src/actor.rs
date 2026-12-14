use std::any::Any;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;

use sqlx::SqlitePool;
use sqlx::sqlite::SqliteConnection;
use tokio::sync::{mpsc, oneshot};

use crate::{DbError, DbFuture};

type OpResult = Result<Box<dyn Any + Send>, Box<dyn Any + Send>>;
type OpFuture<'a> = Pin<Box<dyn Future<Output = OpResult> + Send + 'a>>;

pub(crate) const WRITE_QUEUE_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritePriority {
    Immediate,
    Durable,
}

trait WriteOperation: Send + 'static {
    fn run<'a>(self: Box<Self>, connection: &'a mut SqliteConnection) -> OpFuture<'a>;
}

struct ClosureOperation<F, T, E> {
    operation: Option<F>,
    marker: PhantomData<fn() -> (T, E)>,
}

impl<F, T, E> WriteOperation for ClosureOperation<F, T, E>
where
    F: for<'a> FnOnce(&'a mut SqliteConnection) -> DbFuture<'a, T, E> + Send + 'static,
    T: Send + 'static,
    E: Send + 'static,
{
    fn run<'a>(mut self: Box<Self>, connection: &'a mut SqliteConnection) -> OpFuture<'a> {
        Box::pin(async move {
            let Some(operation) = self.operation.take() else {
                return Err(Box::new(DbError::Transaction("写操作已被消费".to_string()))
                    as Box<dyn Any + Send>);
            };
            match operation(connection).await {
                Ok(value) => Ok(Box::new(value) as Box<dyn Any + Send>),
                Err(error) => Err(Box::new(error) as Box<dyn Any + Send>),
            }
        })
    }
}

struct WriteRequest {
    operation: Box<dyn WriteOperation>,
    reply: oneshot::Sender<OpResult>,
}

#[derive(Clone)]
pub(crate) struct DbActor {
    immediate: mpsc::Sender<WriteRequest>,
    durable: mpsc::Sender<WriteRequest>,
}

impl DbActor {
    pub(crate) fn spawn(pool: SqlitePool) -> Self {
        let (immediate, immediate_rx) = mpsc::channel(WRITE_QUEUE_CAPACITY);
        let (durable, durable_rx) = mpsc::channel(WRITE_QUEUE_CAPACITY);
        tokio::spawn(run_actor(pool, immediate_rx, durable_rx));
        Self { immediate, durable }
    }

    pub(crate) async fn execute<T, E, F>(
        &self,
        priority: WritePriority,
        operation: F,
    ) -> Result<T, E>
    where
        F: for<'a> FnOnce(&'a mut SqliteConnection) -> DbFuture<'a, T, E> + Send + 'static,
        T: Send + 'static,
        E: Send + 'static + From<DbError>,
    {
        let (reply, receiver) = oneshot::channel();
        let request = WriteRequest {
            operation: Box::new(ClosureOperation {
                operation: Some(operation),
                marker: PhantomData,
            }),
            reply,
        };
        let sender = match priority {
            WritePriority::Immediate => &self.immediate,
            WritePriority::Durable => &self.durable,
        };
        sender
            .send(request)
            .await
            .map_err(|_| E::from(DbError::Transaction("DbService actor 已停止".to_string())))?;
        let result = receiver
            .await
            .map_err(|_| E::from(DbError::Transaction("DbService 响应丢失".to_string())))?;
        match result {
            Ok(value) => value
                .downcast::<T>()
                .map(|value| *value)
                .map_err(|_| E::from(DbError::Transaction("DbService 返回类型不匹配".to_string()))),
            Err(error) => downcast_error(error),
        }
    }
}

fn downcast_error<T, E>(error: Box<dyn Any + Send>) -> Result<T, E>
where
    E: Send + 'static + From<DbError>,
{
    let error = match error.downcast::<DbError>() {
        Ok(database_error) => return Err(E::from(*database_error)),
        Err(error) => error,
    };
    if let Ok(operation_error) = error.downcast::<E>() {
        return Err(*operation_error);
    }
    Err(E::from(DbError::Transaction(
        "DbService 错误类型不匹配".to_string(),
    )))
}

async fn run_actor(
    pool: SqlitePool,
    mut immediate: mpsc::Receiver<WriteRequest>,
    mut durable: mpsc::Receiver<WriteRequest>,
) {
    loop {
        let request = tokio::select! {
            biased;
            Some(request) = immediate.recv() => request,
            Some(request) = durable.recv() => request,
            else => break,
        };
        let result = execute_request(&pool, request.operation).await;
        let _ = request.reply.send(result);
    }
}

async fn execute_request(pool: &SqlitePool, operation: Box<dyn WriteOperation>) -> OpResult {
    let mut transaction = match pool.begin().await {
        Ok(transaction) => transaction,
        Err(error) => return Err(Box::new(DbError::Transaction(error.to_string()))),
    };
    match operation.run(&mut transaction).await {
        Ok(value) => match transaction.commit().await {
            Ok(()) => Ok(value),
            Err(error) => Err(Box::new(DbError::Transaction(error.to_string()))),
        },
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    }
}

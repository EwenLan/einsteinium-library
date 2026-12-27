import { useCallback, useEffect, useRef, useState } from "react";
import {
  Alert,
  Button,
  Card,
  Form,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Typography,
  type TableColumnsType,
} from "antd";
import {
  ApiError,
  addBookCopy,
  borrowUncodedBook,
  canEditBooks as tagsCanEditBooks,
  canExport as tagsCanExport,
  canManageLoans as tagsCanManageLoans,
  createBookFromIsbn,
  downloadJobArtifact,
  listBooks,
  listTags,
  submitExportJob,
  subscribeJob,
  releaseReservation,
  removeBookCopy,
  reserveBook,
  returnLoan,
  updateBook,
  withdrawBook,
  type BookListItem,
  type BookRecord,
  type BookUpdate,
  type JobUpdate,
  type UserRole,
} from "@elib/api-client";
import UncodedCirculationCard from "./UncodedCirculationCard";

const { Title, Paragraph, Text } = Typography;

const LIVE_POLL_MS = 3000;
const SEARCH_DEBOUNCE_MS = 250;
const BOOK_FETCH_LIMIT = 100;
const LIVE_EVENT_LIMIT = 6;

interface CatalogPanelProps {
  tags: UserRole[];
}

interface BorrowValues {
  borrower_name: string;
}

interface ReserveValues {
  holder_name: string;
}

interface EditBookValues {
  title: string;
  subtitle: string;
  authors: string;
  publisher: string;
  published_year: number | null;
  pages: number | null;
  price: string;
  summary: string;
  tags: string[];
}

interface LiveEvent {
  id: string;
  text: string;
  at: string;
}

interface Snapshot {
  title: string;
  isbn13: string;
  total: number;
  borrowed: number;
  available: number;
  reserved: number;
}

function formatDate(value: string | null): string {
  if (!value) {
    return "—";
  }
  return new Date(value).toLocaleDateString("zh-CN");
}

function formatTime(value: string): string {
  return new Date(value).toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function snapshot(books: BookListItem[]): Map<string, Snapshot> {
  return new Map(
    books.map((book) => [
      book.id,
      {
        title: book.title,
        isbn13: book.isbn13,
        total: book.total_copies,
        borrowed: book.borrowed_copies,
        available: book.available_copies,
        reserved: book.reserved_copies,
      },
    ]),
  );
}

export default function CatalogPanel({ tags }: CatalogPanelProps) {
  const canEditCatalog = tagsCanEditBooks(tags);
  const canCirculate = tagsCanManageLoans(tags);
  const canExportBooks = tagsCanExport(tags);
  const live = canEditCatalog || canCirculate;

  const [query, setQuery] = useState("");
  const [tagFilter, setTagFilter] = useState("");
  const [tagOptions, setTagOptions] = useState<string[]>([]);
  const [isbnInput, setIsbnInput] = useState("");
  const [books, setBooks] = useState<BookListItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [adding, setAdding] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [events, setEvents] = useState<LiveEvent[]>([]);
  const [lastUpdated, setLastUpdated] = useState<string | null>(null);

  const [duplicate, setDuplicate] = useState<BookRecord | null>(null);
  const [copyAdjust, setCopyAdjust] = useState<{
    book: BookListItem;
    delta: 1 | -1;
  } | null>(null);
  const [borrowTarget, setBorrowTarget] = useState<BookListItem | null>(null);
  const [borrowing, setBorrowing] = useState(false);
  const [reserveTarget, setReserveTarget] = useState<BookListItem | null>(null);
  const [reserving, setReserving] = useState(false);
  const [loanTarget, setLoanTarget] = useState<BookListItem | null>(null);
  const [reservationTarget, setReservationTarget] =
    useState<BookListItem | null>(null);
  const [actionId, setActionId] = useState<string | null>(null);
  const [editingBook, setEditingBook] = useState<BookListItem | null>(null);
  const [editSaving, setEditSaving] = useState(false);

  const [borrowForm] = Form.useForm<BorrowValues>();
  const [reserveForm] = Form.useForm<ReserveValues>();
  const [editForm] = Form.useForm<EditBookValues>();
  const previousRef = useRef<Map<string, Snapshot> | null>(null);

  const detectChanges = useCallback((nextBooks: BookListItem[]) => {
    const next = snapshot(nextBooks);
    const previous = previousRef.current;
    previousRef.current = next;
    if (!previous) {
      return;
    }

    const changes: string[] = [];
    for (const [id, item] of next) {
      const before = previous.get(id);
      if (!before) {
        changes.push(
          `新增书目《${item.title}》（ISBN ${item.isbn13}），馆藏 ${item.total} 册`,
        );
        continue;
      }
      if (item.total > before.total) {
        changes.push(
          `《${item.title}》（ISBN ${item.isbn13}）馆藏 +${item.total - before.total}（当前 ${item.total} 册）`,
        );
      } else if (item.total < before.total) {
        changes.push(
          `《${item.title}》（ISBN ${item.isbn13}）馆藏 -${before.total - item.total}（当前 ${item.total} 册）`,
        );
      }
      if (item.borrowed > before.borrowed) {
        changes.push(`《${item.title}》借出 +${item.borrowed - before.borrowed}`);
      }
      if (item.reserved > before.reserved) {
        changes.push(`《${item.title}》保留 +${item.reserved - before.reserved}`);
      }
    }

    if (changes.length === 0) {
      return;
    }
    const at = new Date().toISOString();
    setEvents((current) =>
      [
        ...changes.map((text, index) => ({
          id: `${at}-${index}-${Math.random()}`,
          text,
          at,
        })),
        ...current,
      ].slice(0, LIVE_EVENT_LIMIT),
    );
  }, []);

  const load = useCallback(
    async (keyword: string, silent = false) => {
      if (!silent) {
        setLoading(true);
      }
      try {
        const response = await listBooks(keyword, BOOK_FETCH_LIMIT, tagFilter);
        setBooks(response.items);
        setLastUpdated(new Date().toISOString());
        if (silent) {
          detectChanges(response.items);
        } else {
          previousRef.current = snapshot(response.items);
        }
        if (!silent) {
          setError(null);
        }
      } catch (reason) {
        if (!silent) {
          setError(reason instanceof ApiError ? reason.message : "读取书目失败");
        }
      } finally {
        if (!silent) {
          setLoading(false);
        }
      }
    },
    [detectChanges, tagFilter],
  );

  useEffect(() => {
    previousRef.current = null;
    const timer = window.setTimeout(() => {
      void load(query, false);
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [query, tagFilter, load]);

  useEffect(() => {
    listTags()
      .then((response) => setTagOptions(response.items))
      .catch(() => {
        // 标签加载失败不阻塞书目列表。
      });
  }, []);

  useEffect(() => {
    if (!live) {
      return;
    }
    const timer = window.setInterval(() => {
      void load(query, true);
    }, LIVE_POLL_MS);
    return () => window.clearInterval(timer);
  }, [live, query, tagFilter, load]);

  async function handleExport() {
    setExporting(true);
    setError(null);
    try {
      const job = await submitExportJob();
      await waitForExport(job.events_url, job.download_url);
      setNotice("已导出全部馆藏书目 Excel");
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "导出失败");
    } finally {
      setExporting(false);
    }
  }

  async function waitForExport(eventsUrl: string, downloadUrl: string) {
    await new Promise<void>((resolve, reject) => {
      const source = subscribeJob(eventsUrl, (update: JobUpdate) => {
        if (update.state === "running") {
          const progress = update.progress;
          setNotice(
            progress
              ? `正在生成 Excel（${progress.current}/${progress.total}）…`
              : "正在生成 Excel…",
          );
          return;
        }
        if (update.state === "succeeded") {
          source.close();
          void saveExport(downloadUrl).then(resolve).catch(reject);
          return;
        }
        if (update.state === "failed" || update.state === "cancelled") {
          source.close();
          reject(new Error(update.error?.message ?? "导出任务已终止"));
        }
      });
      source.onerror = () => {
        source.close();
        reject(new Error("导出事件连接中断，请重试"));
      };
    });
  }

  async function saveExport(downloadUrl: string) {
    const blob = await downloadJobArtifact(downloadUrl);
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = "elib-books.xlsx";
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    URL.revokeObjectURL(url);
  }

  async function handleCreateByIsbn() {
    const isbn = isbnInput.trim();
    if (!isbn) {
      setError("请输入 ISBN");
      return;
    }
    setAdding(true);
    setError(null);
    try {
      const result = await createBookFromIsbn(isbn, false);
      if (result.created) {
        setNotice(`已采编《${result.book.title}》，馆藏 1 册`);
        setIsbnInput("");
        await load(query, false);
      } else {
        setDuplicate(result.book);
      }
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "采编失败");
    } finally {
      setAdding(false);
    }
  }

  async function handleAddCopy(book: BookRecord) {
    setActionId(book.id);
    setError(null);
    try {
      const updated = await addBookCopy(book.id);
      setNotice(`《${updated.title}》馆藏增加到 ${updated.total_copies} 册`);
      setDuplicate(null);
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "增加馆藏失败");
    } finally {
      setActionId(null);
    }
  }

  async function handleAdjustCopy() {
    if (!copyAdjust) {
      return;
    }
    setActionId(copyAdjust.book.id);
    setError(null);
    try {
      const updated =
        copyAdjust.delta === 1
          ? await addBookCopy(copyAdjust.book.id)
          : await removeBookCopy(copyAdjust.book.id);
      setNotice(
        `《${updated.title}》馆藏${
          copyAdjust.delta === 1 ? "增加" : "减少"
        }到 ${updated.total_copies} 册`,
      );
      setCopyAdjust(null);
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "调整馆藏失败");
    } finally {
      setActionId(null);
    }
  }

  async function handleWithdraw(book: BookListItem) {
    setActionId(book.id);
    setError(null);
    try {
      await withdrawBook(book.id);
      setNotice(`已下架《${book.title}》`);
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "下架失败");
    } finally {
      setActionId(null);
    }
  }

  async function handleEditBook(values: EditBookValues) {
    if (!editingBook) {
      return;
    }
    setEditSaving(true);
    setError(null);
    try {
      const payload: BookUpdate = {
        title: values.title.trim(),
        subtitle: values.subtitle.trim() || null,
        authors: values.authors
          .split(/[\/,，;；]/)
          .map((author) => author.trim())
          .filter(Boolean),
        publisher: values.publisher.trim() || null,
        published_year: values.published_year ?? null,
        pages: values.pages ?? null,
        price: values.price.trim() || null,
        summary: values.summary.trim() || null,
        tags: values.tags ?? [],
      };
      const updated = await updateBook(editingBook.id, payload);
      setNotice(`已更新《${updated.title}》的书目信息`);
      setEditingBook(null);
      const tagResponse = await listTags();
      setTagOptions(tagResponse.items);
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "保存书目信息失败");
    } finally {
      setEditSaving(false);
    }
  }

  async function handleBorrow(values: BorrowValues) {
    if (!borrowTarget) {
      return;
    }
    const target = borrowTarget;
    Modal.confirm({
      title: `确认借阅无编码图书《${target.title}》？`,
      content: `将借给 ${values.borrower_name} 一册无馆藏编码的馆藏，借期 30 天；同一读者不能同时持有同一题名的多本无编码书。`,
      okText: "确认借阅",
      cancelText: "取消",
      onOk: async () => {
        setBorrowing(true);
        setError(null);
        try {
          await borrowUncodedBook({
            isbn: target.isbn13,
            borrowerName: values.borrower_name,
          });
          setNotice(`《${target.title}》已借给 ${values.borrower_name}`);
          setBorrowTarget(null);
          borrowForm.resetFields();
          await load(query, false);
        } catch (reason) {
          setError(reason instanceof ApiError ? reason.message : "借出失败");
        } finally {
          setBorrowing(false);
        }
      },
    });
  }

  async function handleReserve(values: ReserveValues) {
    if (!reserveTarget) {
      return;
    }
    setReserving(true);
    setError(null);
    try {
      await reserveBook({
        bookId: reserveTarget.id,
        holderName: values.holder_name,
      });
      setNotice(`《${reserveTarget.title}》已保留给 ${values.holder_name}`);
      setReserveTarget(null);
      reserveForm.resetFields();
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "保留失败");
    } finally {
      setReserving(false);
    }
  }

  async function handleReturn(loanId: string, title: string) {
    setActionId(loanId);
    setError(null);
    try {
      await returnLoan(loanId);
      setNotice(`《${title}》已归还`);
      setLoanTarget(null);
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "归还失败");
    } finally {
      setActionId(null);
    }
  }

  async function handleRelease(reservationId: string, title: string) {
    setActionId(reservationId);
    setError(null);
    try {
      await releaseReservation(reservationId);
      setNotice(`《${title}》的保留已释放`);
      setReservationTarget(null);
      await load(query, false);
    } catch (reason) {
      setError(reason instanceof ApiError ? reason.message : "释放保留失败");
    } finally {
      setActionId(null);
    }
  }

  const availableCount = books.filter((book) => book.available).length;
  const heading = canEditCatalog
    ? "图书采编"
    : canCirculate
      ? "图书流通"
      : "书目查询";
  const description = canEditCatalog
    ? "按 ISBN 采编书目、增加馆藏或下架；重复 ISBN 会先显示馆藏数量再确认。"
    : canCirculate
      ? "管理图书的借出、归还与保留，可实时看到采编新增的书目。"
      : "查询书目与馆藏状态；读者只能查看，不能修改。";

  const columns: TableColumnsType<BookListItem> = [
    {
      // 图书列不设宽度：其余列收窄后，剩余空间全部给书名/作者，长标题更容易读。
      title: "图书",
      key: "title",
      render: (_, record) => (
        <div>
          <Text strong>{record.title}</Text>
          <div className="cell-sub">
            {record.authors.length > 0 ? record.authors.join(" / ") : "作者未知"}
          </div>
        </div>
      ),
    },
    {
      title: "ISBN",
      dataIndex: "isbn13",
      width: 132,
      render: (value: string) => (
        <Text code className="isbn-cell">
          {value}
        </Text>
      ),
    },
    {
      title: "出版",
      key: "publisher",
      width: 148,
      render: (_, record) => (
        <div>
          <div>{record.publisher ?? "—"}</div>
          <div className="cell-sub">{record.published_year ?? "—"}</div>
        </div>
      ),
    },
    {
      title: "类型标签",
      dataIndex: "tags",
      width: 128,
      render: (value: string[]) => (
        <Space size={4} wrap className="tag-cell">
          {value.length === 0 ? (
            <Text type="secondary">—</Text>
          ) : (
            value.map((tag) => <Tag key={tag}>{tag}</Tag>)
          )}
        </Space>
      ),
    },
    {
      // 列变窄后表头会在词中间断行，这里主动断成两行（标签本身已带"馆藏/可借/借出/保留"字样）。
      title: (
        <>
          馆藏 / 可借
          <br />
          借出 / 保留
        </>
      ),
      key: "holdings",
      width: 176,
      render: (_, record) => (
        <div className="holdings-cell">
          <Space size={4} wrap>
            <Tag>馆藏 {record.total_copies}</Tag>
            <Tag color={record.available_copies > 0 ? "green" : "default"}>
              可借 {record.available_copies}
            </Tag>
            <Tag color={record.borrowed_copies > 0 ? "orange" : "default"}>
              借出 {record.borrowed_copies}
            </Tag>
            <Tag color={record.reserved_copies > 0 ? "purple" : "default"}>
              保留 {record.reserved_copies}
            </Tag>
          </Space>
          {record.active_loans.length > 0 && (
            <div className="cell-sub">
              {record.active_loans.map((loan) => (
                <div key={loan.id}>
                  在借：{loan.borrower_name} ·{" "}
                  <span className="nowrap">{formatDate(loan.due_at)} 到期</span>
                </div>
              ))}
            </div>
          )}
          {record.active_reservations.length > 0 && (
            <div className="cell-sub">
              {record.active_reservations.map((reservation) => (
                <div key={reservation.id}>保留：{reservation.holder_name}</div>
              ))}
            </div>
          )}
        </div>
      ),
    },
    {
      title: "操作",
      key: "actions",
      width: canEditCatalog || canCirculate ? 220 : 80,
      render: (_, record) => {
        if (!canEditCatalog && !canCirculate) {
          return <Text type="secondary">仅查询</Text>;
        }
        return (
          <Space size={[6, 6]} wrap className="row-actions">
            {canEditCatalog && (
              <Button
                size="small"
                onClick={() => {
                  setEditingBook(record);
                  editForm.setFieldsValue({
                    title: record.title,
                    subtitle: record.subtitle ?? "",
                    authors: record.authors.join(" / "),
                    publisher: record.publisher ?? "",
                    published_year: record.published_year,
                    pages: record.pages,
                    price: record.price ?? "",
                    summary: record.summary ?? "",
                    tags: record.tags,
                  });
                }}
              >
                编辑
              </Button>
            )}
            {canCirculate && record.available_copies > 0 && (
              <Button
                type="primary"
                size="small"
                onClick={() => {
                  setBorrowTarget(record);
                  borrowForm.resetFields();
                }}
              >
                借出
              </Button>
            )}
            {canCirculate && record.available_copies > 0 && (
              <Button
                size="small"
                onClick={() => {
                  setReserveTarget(record);
                  reserveForm.resetFields();
                }}
              >
                保留
              </Button>
            )}
            {canCirculate && record.active_loans.length > 0 && (
              <Button size="small" onClick={() => setLoanTarget(record)}>
                归还
              </Button>
            )}
            {canCirculate && record.active_reservations.length > 0 && (
              <Button size="small" onClick={() => setReservationTarget(record)}>
                释放保留
              </Button>
            )}
            {canEditCatalog && (
              <>
                <Button
                  size="small"
                  onClick={() => setCopyAdjust({ book: record, delta: 1 })}
                >
                  馆藏 +1
                </Button>
                <Button
                  size="small"
                  onClick={() => setCopyAdjust({ book: record, delta: -1 })}
                >
                  馆藏 -1
                </Button>
              </>
            )}
            {canEditCatalog && (
              <Popconfirm
                title={`下架《${record.title}》？`}
                description="有在借或保留时不能下架。"
                okText="下架"
                cancelText="取消"
                okButtonProps={{ danger: true }}
                onConfirm={() => void handleWithdraw(record)}
              >
                <Button size="small" danger loading={actionId === record.id}>
                  下架
                </Button>
              </Popconfirm>
            )}
          </Space>
        );
      },
    },
  ];

  return (
    <div className="dashboard">
      <div className="section-heading">
        <div>
          <Title level={3}>{heading}</Title>
          <Paragraph type="secondary">{description}</Paragraph>
        </div>
        <div className="catalog-stats">
          {canExportBooks && (
            <Button loading={exporting} onClick={() => void handleExport()}>
              导出 Excel
            </Button>
          )}
          <Tag color="blue">共 {books.length} 本</Tag>
          <Tag color="green">可借 {availableCount}</Tag>
          {live && (
            <Tag color="processing">
              实时刷新 {lastUpdated ? formatTime(lastUpdated) : ""}
            </Tag>
          )}
        </div>
      </div>

      {notice && (
        <Alert
          type="success"
          showIcon
          closable
          message={notice}
          onClose={() => setNotice(null)}
          className="stack"
        />
      )}
      {error && (
        <Alert
          type="error"
          showIcon
          closable
          message={error}
          onClose={() => setError(null)}
          className="stack"
        />
      )}

      {canEditCatalog && (
        <Card className="acquisition-card">
          <div className="acquisition-row">
            <div>
              <Text strong>按 ISBN 采编</Text>
              <div className="cell-sub">
                桌面端手工输入；手机端扫码会自动录入。重复 ISBN 会先显示馆藏数量。
              </div>
            </div>
            <form
              className="acquisition-form"
              onSubmit={(event) => {
                event.preventDefault();
                void handleCreateByIsbn();
              }}
            >
              <Input
                value={isbnInput}
                onChange={(event) => setIsbnInput(event.target.value)}
                placeholder="978-7-115-42802-8"
                inputMode="numeric"
                maxLength={20}
                allowClear
              />
              <Button type="primary" htmlType="submit" loading={adding}>
                采编
              </Button>
            </form>
          </div>
        </Card>
      )}

      {canCirculate && (
        <UncodedCirculationCard onChanged={() => void load(query, false)} />
      )}

      {live && (
        <Card className="live-card" size="small">
          <div className="live-head">
            <Text strong>实时动态</Text>
            <Text type="secondary">手机端新增书目或调整馆藏后，这里会自动提示</Text>
          </div>
          {events.length === 0 ? (
            <Text type="secondary">暂无新增动态，等待手机端扫码…</Text>
          ) : (
            <ul className="live-list">
              {events.map((event) => (
                <li key={event.id}>
                  <span className="live-dot" />
                  <span>{event.text}</span>
                  <time>{formatTime(event.at)}</time>
                </li>
              ))}
            </ul>
          )}
        </Card>
      )}

      <Card className="table-card">
        <div className="catalog-filters">
          <Input.Search
            allowClear
            size="large"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索书名、作者、ISBN、出版社或标签"
            className="catalog-search"
          />
          <Select
            allowClear
            size="large"
            className="tag-filter"
            value={tagFilter || undefined}
            onChange={(value) => setTagFilter(value ?? "")}
            placeholder="按类型标签筛选"
            options={tagOptions.map((tag) => ({ value: tag, label: tag }))}
          />
        </div>
        <Table<BookListItem>
          rowKey="id"
          loading={loading}
          columns={columns}
          dataSource={books}
          pagination={{ pageSize: 10, hideOnSinglePage: true }}
          locale={{ emptyText: "没有找到书目" }}
          scroll={{ x: 1040 }}
        />
      </Card>

      <Modal
        title={`编辑书目《${editingBook?.title ?? ""}》`}
        open={Boolean(editingBook)}
        onCancel={() => setEditingBook(null)}
        onOk={() => editForm.submit()}
        confirmLoading={editSaving}
        okText="保存"
        cancelText="取消"
        width={720}
        destroyOnHidden
      >
        <Form<EditBookValues>
          form={editForm}
          layout="vertical"
          requiredMark={false}
          onFinish={(values) => void handleEditBook(values)}
        >
          <Form.Item
            label="题名"
            name="title"
            rules={[{ required: true, message: "请输入题名" }]}
          >
            <Input />
          </Form.Item>
          <Form.Item label="副题名" name="subtitle">
            <Input />
          </Form.Item>
          <Form.Item label="作者" name="authors">
            <Input placeholder="多位作者用 / 分隔" />
          </Form.Item>
          <Form.Item label="类型标签" name="tags">
            <Select
              mode="tags"
              placeholder="例如：科幻、冒险、数学"
              options={Array.from(
                new Set([...tagOptions, ...(editingBook?.tags ?? [])]),
              ).map((tag) => ({ value: tag, label: tag }))}
            />
          </Form.Item>
          <div className="form-grid-2">
            <Form.Item label="出版社" name="publisher">
              <Input />
            </Form.Item>
            <Form.Item label="出版年" name="published_year">
              <InputNumber min={1000} max={3000} style={{ width: "100%" }} />
            </Form.Item>
            <Form.Item label="页数" name="pages">
              <InputNumber min={0} style={{ width: "100%" }} />
            </Form.Item>
            <Form.Item label="价格" name="price">
              <Input />
            </Form.Item>
          </div>
          <Form.Item label="简介" name="summary">
            <Input.TextArea rows={5} showCount maxLength={20000} />
          </Form.Item>
        </Form>
      </Modal>

      <Modal
        title={`重复 ISBN：${duplicate?.isbn13 ?? ""}`}
        open={Boolean(duplicate)}
        onCancel={() => setDuplicate(null)}
        footer={[
          <Button key="cancel" onClick={() => setDuplicate(null)}>
            取消
          </Button>,
          <Button
            key="add"
            type="primary"
            loading={duplicate ? actionId === duplicate.id : false}
            onClick={() => {
              if (duplicate) {
                void handleAddCopy(duplicate);
              }
            }}
          >
            增加一本馆藏
          </Button>,
        ]}
      >
        {duplicate && (
          <div>
            <Paragraph>
              《{duplicate.title}》已在馆藏中，当前数量：
            </Paragraph>
            <div className="duplicate-counts">
              <div>
                <strong>{duplicate.total_copies}</strong>
                <span>馆藏</span>
              </div>
              <div>
                <strong>{duplicate.available_copies}</strong>
                <span>可借</span>
              </div>
              <div>
                <strong>{duplicate.borrowed_copies}</strong>
                <span>借出</span>
              </div>
              <div>
                <strong>{duplicate.reserved_copies}</strong>
                <span>保留</span>
              </div>
            </div>
            <Paragraph type="secondary" className="modal-note">
              确认后会增加 1 册馆藏，不覆盖已有书目信息。
            </Paragraph>
          </div>
        )}
      </Modal>

      <Modal
        title={
          copyAdjust?.delta === 1 ? "确认增加馆藏" : "确认减少馆藏"
        }
        open={Boolean(copyAdjust)}
        onCancel={() => setCopyAdjust(null)}
        onOk={() => void handleAdjustCopy()}
        okText={copyAdjust?.delta === 1 ? "确认增加" : "确认减少"}
        cancelText="取消"
        confirmLoading={copyAdjust ? actionId === copyAdjust.book.id : false}
        okButtonProps={{
          danger: copyAdjust?.delta === -1,
          disabled:
            copyAdjust?.delta === -1 &&
            Boolean(
              copyAdjust.book.available_copies <= 0 ||
                copyAdjust.book.total_copies <= 1,
            ),
        }}
        destroyOnHidden
      >
        {copyAdjust && (
          <div>
            <Paragraph>
              《{copyAdjust.book.title}》当前馆藏{" "}
              {copyAdjust.book.total_copies} 册，可借{" "}
              {copyAdjust.book.available_copies} 册。
            </Paragraph>
            {copyAdjust.delta === 1 ? (
              <Paragraph type="secondary" className="modal-note">
                确认后馆藏变为 {copyAdjust.book.total_copies + 1} 册，可借{" "}
                {copyAdjust.book.available_copies + 1} 册。
              </Paragraph>
            ) : copyAdjust.book.available_copies <= 0 ? (
              <Alert
                type="warning"
                showIcon
                message="没有可减少的馆藏"
                description="当前可借为 0，借出或保留中的册数不能减少；请先归还/释放。"
              />
            ) : copyAdjust.book.total_copies <= 1 ? (
              <Alert
                type="warning"
                showIcon
                message="至少保留一册馆藏"
                description="不能把馆藏减到 0；如需移除全部馆藏，请使用“下架书目”。"
              />
            ) : (
              <Paragraph type="secondary" className="modal-note">
                确认后馆藏变为 {copyAdjust.book.total_copies - 1} 册，可借{" "}
                {copyAdjust.book.available_copies - 1} 册。
              </Paragraph>
            )}
          </div>
        )}
      </Modal>

      <Modal
        title={`借出《${borrowTarget?.title ?? ""}》`}
        open={Boolean(borrowTarget)}
        onCancel={() => setBorrowTarget(null)}
        onOk={() => borrowForm.submit()}
        confirmLoading={borrowing}
        okText="确认借出"
        cancelText="取消"
        destroyOnHidden
      >
        <Form<BorrowValues>
          form={borrowForm}
          layout="vertical"
          requiredMark={false}
          onFinish={(values) => void handleBorrow(values)}
        >
          <Form.Item
            label="借阅人姓名"
            name="borrower_name"
            rules={[
              { required: true, message: "请输入借阅人姓名" },
              { max: 64, message: "不超过 64 个字符" },
            ]}
          >
            <Input autoFocus placeholder="例如 张三" />
          </Form.Item>
          <Paragraph type="secondary" className="modal-note">
            当前可借 {borrowTarget?.available_copies ?? 0} 册 · 借期 30 天
          </Paragraph>
        </Form>
      </Modal>

      <Modal
        title={`保留《${reserveTarget?.title ?? ""}》`}
        open={Boolean(reserveTarget)}
        onCancel={() => setReserveTarget(null)}
        onOk={() => reserveForm.submit()}
        confirmLoading={reserving}
        okText="确认保留"
        cancelText="取消"
        destroyOnHidden
      >
        <Form<ReserveValues>
          form={reserveForm}
          layout="vertical"
          requiredMark={false}
          onFinish={(values) => void handleReserve(values)}
        >
          <Form.Item
            label="保留人姓名"
            name="holder_name"
            rules={[
              { required: true, message: "请输入保留人姓名" },
              { max: 64, message: "不超过 64 个字符" },
            ]}
          >
            <Input autoFocus placeholder="例如 李四" />
          </Form.Item>
          <Paragraph type="secondary" className="modal-note">
            保留会占用 1 册可借馆藏，释放后恢复可借。
          </Paragraph>
        </Form>
      </Modal>

      <Modal
        title={`归还《${loanTarget?.title ?? ""}》`}
        open={Boolean(loanTarget)}
        onCancel={() => setLoanTarget(null)}
        footer={null}
      >
        {loanTarget?.active_loans.length ? (
          <div className="action-list">
            {loanTarget.active_loans.map((loan) => (
              <div key={loan.id} className="action-row">
                <div>
                  <Text strong>{loan.borrower_name}</Text>
                  <div className="cell-sub">
                    借出 {formatDate(loan.borrowed_at)} · 应还{" "}
                    {formatDate(loan.due_at)}
                  </div>
                </div>
                <Button
                  type="primary"
                  size="small"
                  loading={actionId === loan.id}
                  onClick={() => void handleReturn(loan.id, loanTarget.title)}
                >
                  归还
                </Button>
              </div>
            ))}
          </div>
        ) : (
          <Text type="secondary">没有在借记录</Text>
        )}
      </Modal>

      <Modal
        title={`释放保留《${reservationTarget?.title ?? ""}》`}
        open={Boolean(reservationTarget)}
        onCancel={() => setReservationTarget(null)}
        footer={null}
      >
        {reservationTarget?.active_reservations.length ? (
          <div className="action-list">
            {reservationTarget.active_reservations.map((reservation) => (
              <div key={reservation.id} className="action-row">
                <div>
                  <Text strong>{reservation.holder_name}</Text>
                  <div className="cell-sub">
                    保留于 {formatDate(reservation.reserved_at)}
                  </div>
                </div>
                <Button
                  size="small"
                  loading={actionId === reservation.id}
                  onClick={() =>
                    void handleRelease(reservation.id, reservationTarget.title)
                  }
                >
                  释放
                </Button>
              </div>
            ))}
          </div>
        ) : (
          <Text type="secondary">没有保留记录</Text>
        )}
      </Modal>
    </div>
  );
}

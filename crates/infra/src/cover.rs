use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use elib_app::{CoverError, CoverFetcher, CoverImage};
use elib_domain::BookMetadata;
use reqwest::{Client, StatusCode, header};

const MAX_COVER_BYTES: usize = 3 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 100;
const DOUBAN_REFERER: &str = "https://book.douban.com/";

/// 按 ISBN 抓取并代理封面，避免浏览器直连豆瓣图床时的 418。
/// 当前实现：内存缓存、最多 100 张；生产应改为磁盘/对象存储并做持久化。
pub struct CoverService {
    direct_client: Client,
    proxied_client: Client,
    cache: Mutex<HashMap<String, CoverImage>>,
}

impl CoverService {
    pub fn new(direct_client: Client, proxied_client: Client) -> Self {
        Self {
            direct_client,
            proxied_client,
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub async fn fetch_cover(&self, book: &BookMetadata) -> Result<Option<CoverImage>, CoverError> {
        if let Some(cached) = self.get_cached(&book.isbn13)? {
            return Ok(Some(cached));
        }
        let Some(url) = book.cover_url.as_deref() else {
            return Ok(None);
        };
        if !is_allowed_cover_url(url) {
            return Err(CoverError::InvalidUrl(url.to_string()));
        }
        let is_douban = url.contains("doubanio.com");
        let client = if is_douban {
            &self.direct_client
        } else {
            &self.proxied_client
        };
        let Some(cover) = fetch_remote(client, url, is_douban).await? else {
            return Ok(None);
        };
        self.put_cached(&book.isbn13, &cover)?;
        Ok(Some(cover))
    }

    fn get_cached(&self, isbn: &str) -> Result<Option<CoverImage>, CoverError> {
        Ok(self
            .cache
            .lock()
            .map_err(|_| CoverError::Http("封面缓存锁损坏".to_string()))?
            .get(isbn)
            .cloned())
    }

    fn put_cached(&self, isbn: &str, cover: &CoverImage) -> Result<(), CoverError> {
        let mut cache = self
            .cache
            .lock()
            .map_err(|_| CoverError::Http("封面缓存锁损坏".to_string()))?;
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(isbn.to_string(), cover.clone());
        Ok(())
    }
}

const COVER_TIMEOUT_SECONDS: u64 = 8;

async fn fetch_remote(
    client: &reqwest::Client,
    url: &str,
    is_douban: bool,
) -> Result<Option<CoverImage>, CoverError> {
    let mut request = client
        .get(url)
        .timeout(Duration::from_secs(COVER_TIMEOUT_SECONDS));
    if is_douban {
        request = request.header(header::REFERER, DOUBAN_REFERER);
    }
    let response = request
        .send()
        .await
        .map_err(|error| CoverError::Http(error.to_string()))?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(CoverError::Http(format!("HTTP {}", response.status())));
    }
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !content_type.starts_with("image/") {
        return Ok(None);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| CoverError::Http(error.to_string()))?;
    if bytes.len() > MAX_COVER_BYTES {
        return Err(CoverError::TooLarge);
    }
    Ok(Some(CoverImage {
        content_type,
        bytes: bytes.to_vec(),
    }))
}

#[async_trait]
impl CoverFetcher for CoverService {
    async fn fetch(&self, book: &BookMetadata) -> Result<Option<CoverImage>, CoverError> {
        self.fetch_cover(book).await
    }
}

fn is_allowed_cover_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "doubanio.com"
        || host.ends_with(".doubanio.com")
        || host == "covers.openlibrary.org"
        || host == "books.google.com"
        || host.ends_with(".googleusercontent.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_expected_cover_hosts() {
        assert!(is_allowed_cover_url(
            "https://img9.doubanio.com/view/subject/l/public/s29624974.jpg"
        ));
        assert!(is_allowed_cover_url(
            "https://covers.openlibrary.org/b/id/1-M.jpg"
        ));
    }

    #[test]
    fn rejects_other_hosts_and_plain_http() {
        assert!(!is_allowed_cover_url("https://example.com/cover.jpg"));
        assert!(!is_allowed_cover_url("http://img9.doubanio.com/a.jpg"));
        assert!(!is_allowed_cover_url("file:///tmp/a.jpg"));
    }
}

//! Rust port of the TeraBox web API used by the rclone TeraBox backend.
//!
//! The client authenticates with the browser session cookie (`ndus` value or a
//! full `Cookie:` header) and exposes the operations needed by the local
//! WebDAV bridge: quota, list, metadata, download, upload, mkdir, delete,
//! copy and move.

use base64::Engine;
use futures_util::stream::{self, StreamExt};
use md5::compute as md5_compute;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{Mutex, RwLock};

const APP_ID: &str = "250528";
const DEFAULT_DOMAIN: &str = "https://www.terabox.com";
const DEFAULT_UA: &str = "terabox;1.42.2.150;PC;PC-Windows;10.0.22631;WindowsTeraBox";
const RETRY_CODES: &[u16] = &[429, 500, 502, 503, 504, 509];
const INDEX_VERSION: u32 = 1;
const INDEX_STALE_SECS: i64 = 300;
const INDEX_MAX_DIRS: usize = 1500;
const INDEX_REQUEST_DELAY_MS: u64 = 35;

const QUERY_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

#[derive(Debug, Clone)]
pub struct TeraBoxError {
    pub code: i64,
    pub message: String,
}

impl TeraBoxError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn from_code(code: i64) -> Self {
        let message = match code {
            -9 => "The file doesn't exist or request parameter spd is incorrect.",
            -8 => "The file already exists",
            -7 => "Invalid file name",
            -6 => "Failed to login, please try again later",
            -10 | -32 | 31116 | 36009 => "Your space is insufficient",
            104 => "Invalid cookie",
            58 => "Size of upload file more than allowed free plan limit (4GB)",
            4000023 | 450016 => "need verify (jsToken expired)",
            _ => return Self::new(code, format!("TeraBox API error {code}")),
        };
        Self::new(code, message)
    }

    pub fn is_code(&self, code: i64) -> bool {
        self.code == code
    }
}

impl fmt::Display for TeraBoxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TeraBoxError {}

pub type TBResult<T> = Result<T, TeraBoxError>;

#[derive(Debug, Clone)]
pub struct TeraBoxConfig {
    pub cookie: String,
    pub domain: String,
    pub delete_permanently: bool,
    pub upload_threads: usize,
    pub user_agent: String,
    pub remote_name: Option<String>,
}

impl Default for TeraBoxConfig {
    fn default() -> Self {
        Self {
            cookie: String::new(),
            domain: DEFAULT_DOMAIN.to_string(),
            delete_permanently: false,
            upload_threads: 5,
            user_agent: DEFAULT_UA.to_string(),
            remote_name: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Item {
    #[serde(default)]
    pub fs_id: u64,
    #[serde(default, rename = "server_filename")]
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub md5: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub category: i64,
    #[serde(default)]
    pub isdir: i64,
    #[serde(default)]
    pub share: i64,
    #[serde(default)]
    pub server_ctime: i64,
    #[serde(default)]
    pub server_mtime: i64,
    #[serde(default, rename = "dlink")]
    pub download_link: String,
}

impl Item {
    pub fn is_dir(&self) -> bool {
        self.isdir > 0
    }
}

#[derive(Debug, Clone, Default)]
pub struct Quota {
    pub total: i64,
    pub used: i64,
    pub free: i64,
    pub expire: bool,
}

#[derive(Debug, Clone)]
pub struct DownloadInfo {
    pub url: String,
    pub name: String,
    pub size: i64,
}

enum BodySpec {
    None,
    Raw(String, String),
    Multipart {
        fields: Vec<(String, String)>,
        file: Option<Vec<u8>>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CachedDir {
    /// Unix timestamp of the last successful listing; 0 means discovered but
    /// not yet listed.
    #[serde(default)]
    fetched_at: i64,
    #[serde(default)]
    children: Vec<Item>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexCache {
    #[serde(default = "index_version")]
    version: u32,
    #[serde(default)]
    dirs: HashMap<String, CachedDir>,
}

fn index_version() -> u32 {
    INDEX_VERSION
}

impl Default for IndexCache {
    fn default() -> Self {
        let mut dirs = HashMap::new();
        dirs.insert("/".to_string(), CachedDir::default());
        Self {
            version: INDEX_VERSION,
            dirs,
        }
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn index_file_path(remote_name: &str) -> PathBuf {
    let safe: String = remote_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive")
        .join("terabox-index")
        .join(format!("{safe}.json"))
}

fn load_index(path: &Path) -> IndexCache {
    let mut cache = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<IndexCache>(&s).ok())
        .filter(|c| c.version == INDEX_VERSION)
        .unwrap_or_default();
    if cache.version != INDEX_VERSION {
        cache = IndexCache::default();
    }
    cache
        .dirs
        .entry("/".to_string())
        .or_insert_with(CachedDir::default);
    cache
}

fn persist_index_blocking(path: &Path, cache: &IndexCache) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
    }
    let bytes = serde_json::to_vec(cache)
        .map_err(|e| format!("Serializar índice TeraBox: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, &bytes)
        .map_err(|e| format!("Escrever {}: {e}", tmp.display()))?;
    if std::fs::rename(&tmp, path).is_err() {
        std::fs::copy(&tmp, path)
            .map_err(|e| format!("Substituir {}: {e}", path.display()))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

pub struct TeraBoxClient {
    http: reqwest::Client,
    short_cookie: String,
    referer: String,
    user_agent: String,
    base_url: RwLock<String>,
    js_token: RwLock<String>,
    upload_host: RwLock<Option<String>>,
    is_premium: Mutex<Option<bool>>,
    delete_permanently: bool,
    upload_threads: usize,
    index: RwLock<IndexCache>,
    index_path: Option<PathBuf>,
}

impl TeraBoxClient {
    pub fn new(config: TeraBoxConfig) -> TBResult<Self> {
        let normalized = rdrive_core::normalize_terabox_cookie(&config.cookie)
            .map_err(|e| TeraBoxError::new(0, e))?;
        let cookie = normalized.header;
        let index_path = config
            .remote_name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(index_file_path);
        let index = index_path
            .as_deref()
            .map(load_index)
            .unwrap_or_default();
        let domain = if config.domain.starts_with("http://") || config.domain.starts_with("https://") {
            config.domain.trim_end_matches('/').to_string()
        } else {
            format!("https://{}", config.domain.trim_end_matches('/'))
        };
        let domain = if domain.is_empty() {
            DEFAULT_DOMAIN.to_string()
        } else {
            domain
        };
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| TeraBoxError::new(0, format!("Falha ao criar cliente HTTP: {e}")))?;
        Ok(Self {
            http,
            short_cookie: cookie,
            referer: domain.clone(),
            user_agent: if config.user_agent.trim().is_empty() {
                DEFAULT_UA.to_string()
            } else {
                config.user_agent
            },
            base_url: RwLock::new(domain),
            js_token: RwLock::new(String::new()),
            upload_host: RwLock::new(None),
            is_premium: Mutex::new(None),
            delete_permanently: config.delete_permanently,
            upload_threads: config.upload_threads.max(1),
            index: RwLock::new(index),
            index_path,
        })
    }

    fn norm_dir(path: &str) -> String {
        let p = Self::tb_path(path);
        if p.len() > 1 {
            p.trim_end_matches('/').to_string()
        } else {
            p
        }
    }

    fn child_path(dir: &str, name: &str) -> String {
        if dir == "/" {
            format!("/{name}")
        } else {
            format!("{}/{}", dir.trim_end_matches('/'), name)
        }
    }

    fn parent_dir(path: &str) -> String {
        let path = Self::tb_path(path);
        match path.rfind('/') {
            Some(0) | None => "/".to_string(),
            Some(idx) => path[..idx].to_string(),
        }
    }

    fn file_name_of(path: &str) -> String {
        Self::tb_path(path)
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string()
    }

    async fn persist_index(&self) {
        let Some(path) = self.index_path.clone() else {
            return;
        };
        let cache = self.index.read().await.clone();
        let _ = tokio::task::spawn_blocking(move || persist_index_blocking(&path, &cache)).await;
    }

    fn invalidate_dir_subtree(cache: &mut IndexCache, path: &str) {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        cache
            .dirs
            .retain(|key, _| key != path && !key.starts_with(&prefix));
    }

    fn remove_path_from_cache(cache: &mut IndexCache, path: &str) {
        let parent = Self::parent_dir(path);
        let name = Self::file_name_of(path);
        if let Some(dir) = cache.dirs.get_mut(&parent) {
            if dir.fetched_at > 0 {
                dir.children
                    .retain(|child| !child.name.eq_ignore_ascii_case(&name));
            }
        }
        Self::invalidate_dir_subtree(cache, path);
    }

    async fn cache_remove_path(&self, path: &str) {
        let path = Self::norm_dir(path);
        let mut cache = self.index.write().await;
        Self::remove_path_from_cache(&mut cache, &path);
    }

    async fn cache_upsert_child(&self, parent: &str, item: Item) {
        let parent = Self::norm_dir(parent);
        let path = if !item.path.is_empty() {
            Self::norm_dir(&item.path)
        } else {
            Self::child_path(&parent, &item.name)
        };
        let mut cache = self.index.write().await;
        if let Some(dir) = cache.dirs.get_mut(&parent) {
            if dir.fetched_at > 0 {
                if let Some(existing) = dir
                    .children
                    .iter_mut()
                    .find(|c| c.name.eq_ignore_ascii_case(&item.name))
                {
                    *existing = item.clone();
                } else {
                    dir.children.push(item.clone());
                }
            }
        }
        if item.is_dir() && cache.dirs.len() < INDEX_MAX_DIRS {
            cache
                .dirs
                .entry(path)
                .or_insert_with(CachedDir::default);
        }
    }

    async fn cache_invalidate_dir(&self, dir: &str) {
        let dir = Self::norm_dir(dir);
        let mut cache = self.index.write().await;
        Self::invalidate_dir_subtree(&mut cache, &dir);
    }

    /// Returns a previously indexed item (from a parent directory listing)
    /// without any network request.
    pub async fn cached_item(&self, path: &str) -> Option<Item> {
        let path = Self::norm_dir(path);
        if path == "/" {
            return None;
        }
        let parent = Self::parent_dir(&path);
        let name = Self::file_name_of(&path);
        let cache = self.index.read().await;
        let dir = cache.dirs.get(&parent)?;
        if dir.fetched_at <= 0 {
            return None;
        }
        dir.children
            .iter()
            .find(|child| child.name.eq_ignore_ascii_case(&name))
            .cloned()
    }

    /// Lists a directory preferring the in-memory/disk metadata index. Only a
    /// cache miss hits the TeraBox API; stale entries are refreshed by the
    /// lightweight background crawler.
    pub async fn list_indexed(&self, path: &str) -> TBResult<Vec<Item>> {
        let dir = Self::norm_dir(path);
        {
            let cache = self.index.read().await;
            if let Some(cached) = cache.dirs.get(&dir) {
                if cached.fetched_at > 0 {
                    return Ok(cached.children.clone());
                }
            }
        }
        self.list(&dir).await
    }

    pub async fn index_stats(&self) -> (usize, usize) {
        let cache = self.index.read().await;
        let fetched = cache
            .dirs
            .values()
            .filter(|d| d.fetched_at > 0)
            .count();
        let items = cache.dirs.values().map(|d| d.children.len()).sum();
        (fetched, items)
    }

    /// One lightweight background indexing batch: walks at most `max_dirs`
    /// uncached/stale directories sequentially (metadata only, no file
    /// downloads) until `deadline`.
    pub async fn index_cycle(&self, max_dirs: usize, deadline: Duration) -> usize {
        let started = Instant::now();
        let mut processed: HashSet<String> = HashSet::new();
        let mut visited = 0usize;
        loop {
            if visited >= max_dirs || started.elapsed() >= deadline {
                break;
            }
            let now = now_secs();
            let next = {
                let cache = self.index.read().await;
                let mut candidates: Vec<(String, i64)> = cache
                    .dirs
                    .iter()
                    .filter(|(path, dir)| {
                        !processed.contains(*path)
                            && (dir.fetched_at == 0 || now.saturating_sub(dir.fetched_at) >= INDEX_STALE_SECS)
                    })
                    .map(|(path, dir)| (path.clone(), dir.fetched_at))
                    .collect();
                candidates.sort_by_key(|(path, fetched_at)| {
                    // Breadth-first: index shallow/top-level folders first so
                    // Explorer discovery is fast where users look first, then
                    // go deeper; stale directories are refreshed oldest-first.
                    (
                        if *fetched_at == 0 { 0 } else { 1 },
                        if *fetched_at == 0 {
                            path.matches('/').count()
                        } else {
                            0
                        },
                        *fetched_at,
                        path.clone(),
                    )
                });
                candidates.into_iter().next().map(|(path, _)| path)
            };
            let Some(dir) = next else {
                break;
            };
            processed.insert(dir.clone());
            match self.list(&dir).await {
                Ok(_) => {
                    visited += 1;
                }
                Err(e) => {
                    tracing::debug!("Índice TeraBox: falha ao listar '{dir}': {e}");
                }
            }
            if INDEX_REQUEST_DELAY_MS > 0 {
                tokio::time::sleep(Duration::from_millis(INDEX_REQUEST_DELAY_MS)).await;
            }
        }
        if visited > 0 {
            self.persist_index().await;
        }
        visited
    }

    fn tb_path(path: &str) -> String {
        let path = path.trim();
        if path.is_empty() {
            "/".to_string()
        } else if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        }
    }

    async fn base_url(&self) -> String {
        self.base_url.read().await.clone()
    }

    async fn request_json(
        &self,
        method: reqwest::Method,
        path_or_url: &str,
        query: Vec<(String, String)>,
        body: BodySpec,
        add_common: bool,
        skip_errno: bool,
    ) -> TBResult<Value> {
        let mut js_token_retried = false;
        let mut attempt = 0usize;
        loop {
            let base = self.base_url().await;
            let url_str = if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
                path_or_url.to_string()
            } else {
                format!("{base}{path_or_url}")
            };
            let mut url = reqwest::Url::parse(&url_str)
                .map_err(|e| TeraBoxError::new(0, format!("URL TeraBox inválida: {e}")))?;
            let mut request_query = Vec::new();
            if add_common {
                let js = self.js_token.read().await.clone();
                request_query.push(("app_id".to_string(), APP_ID.to_string()));
                request_query.push(("channel".to_string(), "dubox".to_string()));
                request_query.push(("clienttype".to_string(), "0".to_string()));
                if !js.is_empty() {
                    request_query.push(("jsToken".to_string(), js));
                }
            }
            request_query.extend(query.iter().cloned());
            {
                let mut pairs = url.query_pairs_mut();
                for (k, v) in &request_query {
                    pairs.append_pair(k, v);
                }
            }
            let mut builder = match method {
                reqwest::Method::GET => self.http.get(url),
                reqwest::Method::POST => self.http.post(url),
                _ => self.http.request(method.clone(), url),
            }
            .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
            .header(reqwest::header::REFERER, &self.referer)
            .header("X-Requested-With", "XMLHttpRequest")
            .header(reqwest::header::COOKIE, &self.short_cookie)
            .header(reqwest::header::USER_AGENT, &self.user_agent);
            match &body {
                BodySpec::None => {}
                BodySpec::Raw(raw, content_type) => {
                    builder = builder
                        .header(reqwest::header::CONTENT_TYPE, content_type)
                        .body(raw.clone());
                }
                BodySpec::Multipart { fields, file } => {
                    let mut form = reqwest::multipart::Form::new();
                    for (k, v) in fields {
                        form = form.text(k.clone(), v.clone());
                    }
                    if let Some(data) = file {
                        let part = reqwest::multipart::Part::bytes(data.clone())
                            .file_name("blob")
                            .mime_str("application/octet-stream")
                            .map_err(|e| TeraBoxError::new(0, format!("Multipart inválido: {e}")))?;
                        form = form.part("file", part);
                    }
                    builder = builder.multipart(form);
                }
            }
            let resp = match builder.timeout(Duration::from_secs(12)).send().await {
                Ok(resp) => resp,
                Err(e) => {
                    if attempt < 4 {
                        attempt += 1;
                        tokio::time::sleep(Duration::from_millis(400 * attempt as u64)).await;
                        continue;
                    }
                    return Err(TeraBoxError::new(0, format!("Erro de rede TeraBox: {e}")));
                }
            };
            let status = resp.status();
            if !status.is_success() {
                if RETRY_CODES.contains(&status.as_u16()) && attempt < 2 {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                    continue;
                }
                return Err(TeraBoxError::new(
                    status.as_u16() as i64,
                    format!("HTTP {} do TeraBox", status.as_u16()),
                ));
            }
            let value: Value = resp
                .json()
                .await
                .map_err(|e| TeraBoxError::new(0, format!("Resposta JSON inválida do TeraBox: {e}")))?;
            if !skip_errno {
                let errno = value
                    .get("errno")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if (errno == 4000023 || errno == 450016) && !js_token_retried {
                    js_token_retried = true;
                    if let Err(e) = self.fetch_js_token().await {
                        tracing::warn!("TeraBox jsToken: {e}");
                    }
                    attempt += 1;
                    continue;
                }
                if errno != 0 {
                    return Err(TeraBoxError::from_code(errno));
                }
            }
            return Ok(value);
        }
    }

    async fn fetch_js_token(&self) -> TBResult<String> {
        let base = self.base_url().await;
        let resp = self
            .http
            .get(format!("{base}/"))
            .header(reqwest::header::COOKIE, &self.short_cookie)
            .header(reqwest::header::REFERER, &self.referer)
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .send()
            .await
            .map_err(|e| TeraBoxError::new(0, format!("Erro ao obter jsToken: {e}")))?;
        let body = resp.text().await.unwrap_or_default();
        let needle_start = "`function%20fn%28a%29%7Bwindow.jsToken%20%3D%20a%7D%3Bfn%28%22";
        let needle_end = "%22%29`";
        let pattern = format!(
            "{}(.*?){}",
            regex::escape(needle_start),
            regex::escape(needle_end)
        );
        let token = Regex::new(&pattern)
            .ok()
            .and_then(|re| re.captures(&body))
            .and_then(|caps| caps.get(1).map(|m| m.as_str().to_string()))
            .unwrap_or_default();
        if token.is_empty() {
            return Err(TeraBoxError::new(0, "jsToken não encontrado na página do TeraBox."));
        }
        *self.js_token.write().await = token.clone();
        Ok(token)
    }

    pub async fn check_login(&self) -> TBResult<()> {
        self.request_json(
            reqwest::Method::GET,
            "/api/check/login",
            Vec::new(),
            BodySpec::None,
            true,
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn quota(&self) -> TBResult<Quota> {
        let value = self
            .request_json(
                reqwest::Method::GET,
                "/api/quota",
                vec![
                    ("checkexpire".to_string(), "1".to_string()),
                    ("checkfree".to_string(), "1".to_string()),
                ],
                BodySpec::None,
                true,
                false,
            )
            .await?;
        Ok(Quota {
            total: value.get("total").and_then(|v| v.as_i64()).unwrap_or(0),
            used: value.get("used").and_then(|v| v.as_i64()).unwrap_or(0),
            free: value.get("free").and_then(|v| v.as_i64()).unwrap_or(0),
            expire: value.get("expire").and_then(|v| v.as_bool()).unwrap_or(false),
        })
    }

    pub async fn list(&self, path: &str) -> TBResult<Vec<Item>> {
        let dir = Self::norm_dir(path);
        let mut items = Vec::new();
        let mut page = 1u32;
        loop {
            let value = self
                .request_json(
                    reqwest::Method::GET,
                    "/api/list",
                    vec![
                        ("dir".to_string(), dir.clone()),
                        ("page".to_string(), page.to_string()),
                        ("num".to_string(), "100".to_string()),
                    ],
                    BodySpec::None,
                    true,
                    false,
                )
                .await?;
            let list = value
                .get("list")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let count = list.len();
            for entry in list {
                if let Ok(mut item) = serde_json::from_value::<Item>(entry) {
                    if item.path.is_empty() {
                        item.path = Self::child_path(&dir, &item.name);
                    }
                    items.push(item);
                }
            }
            if count < 100 {
                break;
            }
            page += 1;
        }
        {
            let mut cache = self.index.write().await;
            cache.dirs.insert(
                dir.clone(),
                CachedDir {
                    fetched_at: now_secs(),
                    children: items.clone(),
                },
            );
            for item in &items {
                if item.is_dir() {
                    let child = Self::child_path(&dir, &item.name);
                    if cache.dirs.len() < INDEX_MAX_DIRS {
                        cache
                            .dirs
                            .entry(child)
                            .or_insert_with(CachedDir::default);
                    }
                }
            }
        }
        Ok(items)
    }

    pub async fn item_info(&self, path: &str, with_dlink: bool) -> TBResult<Item> {
        let target = json!([Self::tb_path(path)]).to_string();
        let value = self
            .request_json(
                reqwest::Method::GET,
                "/api/filemetas",
                vec![
                    ("target".to_string(), target),
                    ("dlink".to_string(), if with_dlink { "1" } else { "0" }.to_string()),
                ],
                BodySpec::None,
                true,
                true,
            )
            .await?;
        if let Some(info) = value.get("info").and_then(|v| v.as_array()) {
            if let Some(first) = info.first() {
                let errno = first.get("errno").and_then(|v| v.as_i64()).unwrap_or(0);
                if errno != 0 {
                    return Err(TeraBoxError::from_code(errno));
                }
                if let Ok(item) = serde_json::from_value::<Item>(first.clone()) {
                    return Ok(item);
                }
            }
        }
        let errno = value.get("errno").and_then(|v| v.as_i64()).unwrap_or(0);
        if errno != 0 {
            if errno == 4000023 || errno == 450016 {
                let _ = self.fetch_js_token().await;
            }
            return Err(TeraBoxError::from_code(errno));
        }
        Err(TeraBoxError::from_code(-9))
    }

    fn parent_path(path: &str) -> String {
        let path = Self::tb_path(path);
        match path.rfind('/') {
            Some(0) | None => "/".to_string(),
            Some(idx) => path[..=idx].to_string(),
        }
    }

    pub async fn mkdir(&self, path: &str) -> TBResult<()> {
        let path = Self::norm_dir(path);
        if path == "/" {
            return Ok(());
        }
        self.request_json(
            reqwest::Method::POST,
            "/api/create",
            Vec::new(),
            BodySpec::Multipart {
                fields: vec![
                    ("path".to_string(), path.clone()),
                    ("isdir".to_string(), "1".to_string()),
                    ("rtype".to_string(), "0".to_string()),
                ],
                file: None,
            },
            true,
            false,
        )
        .await?;
        let parent = Self::parent_dir(&path);
        let name = Self::file_name_of(&path);
        self.cache_upsert_child(
            &parent,
            Item {
                fs_id: 0,
                name,
                path: path.clone(),
                md5: String::new(),
                size: 0,
                category: 0,
                isdir: 1,
                share: 0,
                server_ctime: now_secs(),
                server_mtime: now_secs(),
                download_link: String::new(),
            },
        )
        .await;
        self.persist_index().await;
        Ok(())
    }

    pub async fn ensure_dir(&self, path: &str) -> TBResult<()> {
        let path = Self::tb_path(path);
        if path == "/" {
            return Ok(());
        }
        let mut parts = path.trim_matches('/').split('/').peekable();
        let mut current = String::new();
        while let Some(part) = parts.next() {
            if part.is_empty() {
                continue;
            }
            current.push('/');
            current.push_str(part);
            if let Err(e) = self.mkdir(&current).await {
                if !e.is_code(-8) {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    pub async fn operation(&self, opera: &str, items: Vec<Value>) -> TBResult<()> {
        if self.js_token.read().await.is_empty() {
            self.fetch_js_token().await?;
        }
        let list_value = if opera == "delete" {
            Value::Array(
                items
                    .into_iter()
                    .map(|item| {
                        item.get("path")
                            .cloned()
                            .unwrap_or(Value::String(String::new()))
                    })
                    .collect(),
            )
        } else {
            Value::Array(items)
        };
        let json_text = serde_json::to_string(&list_value)
            .map_err(|e| TeraBoxError::new(0, format!("JSON inválido: {e}")))?;
        let encoded = utf8_percent_encode(&json_text, QUERY_SET).to_string();
        let body = format!("filelist={encoded}");
        let value = self
            .request_json(
                reqwest::Method::POST,
                "/api/filemanager",
                vec![
                    ("opera".to_string(), opera.to_string()),
                    (
                        "async".to_string(),
                        if opera == "copy" { "2" } else { "1" }.to_string(),
                    ),
                    ("onnest".to_string(), "fail".to_string()),
                ],
                BodySpec::Raw(body, "application/x-www-form-urlencoded".to_string()),
                true,
                false,
            )
            .await?;
        let task_id = value.get("taskid").and_then(|v| v.as_i64()).unwrap_or(0);
        if task_id > 0 {
            self.wait_task(task_id).await?;
        } else {
            if let Some(info) = value.get("info").and_then(|v| v.as_array()) {
                for entry in info {
                    let errno = entry.get("errno").and_then(|v| v.as_i64()).unwrap_or(0);
                    if errno != 0 {
                        return Err(TeraBoxError::from_code(errno));
                    }
                }
            }
        }
        if opera == "delete" && self.delete_permanently {
            self.clear_recycle_bin().await?;
        }
        Ok(())
    }

    async fn wait_task(&self, task_id: i64) -> TBResult<()> {
        for attempt in 0..3u64 {
            let value = self
                .request_json(
                    reqwest::Method::GET,
                    "/share/taskquery",
                    vec![("taskid".to_string(), task_id.to_string())],
                    BodySpec::None,
                    true,
                    false,
                )
                .await?;
            let status = value.get("status").and_then(|v| v.as_str()).unwrap_or("");
            if status == "running" {
                tokio::time::sleep(Duration::from_secs(attempt)).await;
                continue;
            }
            if let Some(list) = value.get("list").and_then(|v| v.as_array()) {
                for entry in list {
                    let errno = entry
                        .get("error_code")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    if errno != 0 {
                        return Err(TeraBoxError::from_code(errno));
                    }
                }
            }
            return Ok(());
        }
        Err(TeraBoxError::new(0, "timeout na operação assíncrona do TeraBox"))
    }

    pub async fn delete_paths(&self, paths: &[String]) -> TBResult<()> {
        let items: Vec<Value> = paths
            .iter()
            .map(|p| json!({ "path": Self::tb_path(p) }))
            .collect();
        self.operation("delete", items).await?;
        for path in paths {
            let normalized = Self::norm_dir(path);
            self.cache_remove_path(&normalized).await;
        }
        self.persist_index().await;
        Ok(())
    }

    pub async fn move_path(
        &self,
        src: &str,
        dest_dir: &str,
        new_name: &str,
        overwrite: bool,
    ) -> TBResult<()> {
        let mut item = json!({
            "path": Self::tb_path(src),
            "dest": Self::tb_path(dest_dir),
            "newname": new_name,
        });
        if overwrite {
            item["ondup"] = json!("overwrite");
        }
        self.operation("move", vec![item]).await?;
        let src_parent = Self::parent_dir(src);
        let dst_parent = Self::norm_dir(dest_dir);
        {
            let mut cache = self.index.write().await;
            let src_name = Self::file_name_of(src);
            if let Some(dir) = cache.dirs.get_mut(&src_parent) {
                if dir.fetched_at > 0 {
                    dir.children
                        .retain(|child| !child.name.eq_ignore_ascii_case(&src_name));
                }
            }
            // Destination parent may have been overwritten; refresh lazily.
            Self::invalidate_dir_subtree(&mut cache, &dst_parent);
            Self::invalidate_dir_subtree(&mut cache, &Self::norm_dir(src));
        }
        self.persist_index().await;
        Ok(())
    }

    pub async fn copy_path(
        &self,
        src: &str,
        dest_dir: &str,
        new_name: &str,
        overwrite: bool,
    ) -> TBResult<()> {
        let mut item = json!({
            "path": Self::tb_path(src),
            "dest": Self::tb_path(dest_dir),
            "newname": new_name,
        });
        if overwrite {
            item["ondup"] = json!("overwrite");
        }
        self.operation("copy", vec![item]).await?;
        let dst_parent = Self::norm_dir(dest_dir);
        self.cache_invalidate_dir(&dst_parent).await;
        self.persist_index().await;
        Ok(())
    }

    pub async fn clear_recycle_bin(&self) -> TBResult<()> {
        self.request_json(
            reqwest::Method::POST,
            "/api/recycle/clear",
            vec![("async".to_string(), "0".to_string())],
            BodySpec::None,
            true,
            false,
        )
        .await
        .map(|_| ())
    }

    fn sign(s1: &str, s2: &str) -> String {
        let key = s1.as_bytes();
        if key.is_empty() {
            return String::new();
        }
        let mut a = [0i32; 256];
        let mut p = [0i32; 256];
        for q in 0..256usize {
            a[q] = key[q % key.len()] as i32;
            p[q] = q as i32;
        }
        let mut u = 0i32;
        for q in 0..256usize {
            u = (u + p[q] + a[q]) % 256;
            p.swap(q, u as usize);
        }
        let mut out = Vec::with_capacity(s2.len());
        let mut i = 0usize;
        let mut u = 0usize;
        for &byte in s2.as_bytes() {
            i = (i + 1) % 256;
            u = (u + p[i] as usize) % 256;
            p.swap(i, u);
            let k = p[((p[i] + p[u]) % 256) as usize] as u8;
            out.push(byte ^ k);
        }
        base64::engine::general_purpose::STANDARD.encode(out)
    }

    async fn download_link_by_id(&self, file_id: u64) -> TBResult<String> {
        let home = self
            .request_json(
                reqwest::Method::GET,
                "/api/home/info",
                Vec::new(),
                BodySpec::None,
                true,
                false,
            )
            .await?;
        let data = home.get("data").cloned().unwrap_or(Value::Null);
        let sign3 = data.get("sign3").and_then(|v| v.as_str()).unwrap_or("");
        let sign1 = data.get("sign1").and_then(|v| v.as_str()).unwrap_or("");
        let signature = Self::sign(sign3, sign1);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let value = self
            .request_json(
                reqwest::Method::GET,
                "/api/download",
                vec![
                    ("type".to_string(), "dlink".to_string()),
                    ("vip".to_string(), "2".to_string()),
                    ("sign".to_string(), signature),
                    ("timestamp".to_string(), timestamp.to_string()),
                    ("need_speed".to_string(), "1".to_string()),
                    ("fidlist".to_string(), format!("[{file_id}]")),
                ],
                BodySpec::None,
                true,
                false,
            )
            .await?;
        let first = value
            .get("dlink")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first());
        let url = first
            .and_then(|entry| entry.get("dlink"))
            .and_then(|v| v.as_str())
            .or_else(|| {
                value
                    .get("dlink")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|entry| entry.get("url"))
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("");
        if url.is_empty() {
            return Err(TeraBoxError::new(0, "TeraBox não devolveu link de download."));
        }
        Ok(url.to_string())
    }

    pub async fn download_response(
        &self,
        path: &str,
        item: &Item,
        range: Option<&str>,
    ) -> TBResult<reqwest::Response> {
        let mut dlink = item.download_link.clone();
        if dlink.is_empty() {
            if let Ok(info) = self.item_info(path, true).await {
                dlink = info.download_link;
            }
        }
        if dlink.is_empty() {
            dlink = self.download_link_by_id(item.fs_id).await?;
        }
        let mut builder = self
            .http
            .get(&dlink)
            .header(reqwest::header::COOKIE, &self.short_cookie)
            .header(reqwest::header::REFERER, &self.referer)
            .header(reqwest::header::USER_AGENT, &self.user_agent);
        if let Some(range) = range {
            builder = builder.header(reqwest::header::RANGE, range);
        }
        let resp = builder
            .send()
            .await
            .map_err(|e| TeraBoxError::new(0, format!("Erro ao descarregar do TeraBox: {e}")))?;
        Ok(resp)
    }

    async fn ensure_premium(&self) -> bool {
        let mut guard = self.is_premium.lock().await;
        if let Some(value) = *guard {
            return value;
        }
        let premium = match self
            .request_json(
                reqwest::Method::GET,
                "/rest/2.0/membership/proxy/user",
                vec![
                    ("method".to_string(), "query".to_string()),
                    ("membership_version".to_string(), "1.0".to_string()),
                ],
                BodySpec::None,
                true,
                false,
            )
            .await
        {
            Ok(value) => value
                .get("data")
                .and_then(|d| d.get("member_info"))
                .and_then(|m| m.get("is_vip"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                > 0,
            Err(_) => false,
        };
        *guard = Some(premium);
        premium
    }

    async fn ensure_upload_host(&self) -> TBResult<String> {
        if let Some(host) = self.upload_host.read().await.clone() {
            if !host.is_empty() {
                return Ok(host);
            }
        }
        let value = self
            .request_json(
                reqwest::Method::GET,
                "/rest/2.0/pcs/file?method=locateupload",
                Vec::new(),
                BodySpec::None,
                false,
                false,
            )
            .await?;
        let host = value
            .get("host")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if host.is_empty() {
            return Err(TeraBoxError::new(0, "TeraBox não devolveu host de upload."));
        }
        *self.upload_host.write().await = Some(host.clone());
        Ok(host)
    }

    fn chunk_size(file_size: i64, is_vip: bool) -> i64 {
        const MIB: i64 = 1024 * 1024;
        const GIB: i64 = 1024 * MIB;
        if !is_vip {
            return 4 * MIB;
        }
        for limit in [4, 8, 16, 32, 64, 128] {
            if file_size <= limit * GIB {
                return limit * MIB;
            }
        }
        128 * MIB
    }

    fn decode_md5(md5_hex: &str) -> String {
        if md5_hex.len() != 32 {
            return md5_hex.to_string();
        }
        let bytes = md5_hex.as_bytes();
        let restored = ((bytes[9] as i32 - b'g' as i32) as u32).wrapping_sub(0) as u8;
        let mut o = Vec::with_capacity(32);
        o.extend_from_slice(&bytes[..9]);
        o.push(format!("{:x}", restored & 0xf).as_bytes()[0]);
        o.extend_from_slice(&bytes[10..]);
        let mut n = Vec::with_capacity(32);
        for (i, &byte) in o.iter().enumerate() {
            let orig = (byte as char).to_digit(16).unwrap_or(0) as u8;
            let xor = orig ^ ((i as u8) & 15);
            let ch = format!("{:x}", xor);
            n.push(ch.as_bytes()[0]);
        }
        let s = String::from_utf8_lossy(&n).to_string();
        let s_bytes = s.as_bytes();
        let mut e = Vec::with_capacity(32);
        e.extend_from_slice(&s_bytes[8..16]);
        e.extend_from_slice(&s_bytes[0..8]);
        e.extend_from_slice(&s_bytes[24..32]);
        e.extend_from_slice(&s_bytes[16..24]);
        String::from_utf8_lossy(&e).to_string()
    }

    async fn upload_chunk(
        &self,
        upload_host: &str,
        path: &str,
        upload_id: &str,
        part_seq: usize,
        data: &[u8],
    ) -> TBResult<String> {
        let value = self
            .request_json(
                reqwest::Method::POST,
                &format!("https://{upload_host}/rest/2.0/pcs/superfile2"),
                vec![
                    ("method".to_string(), "upload".to_string()),
                    ("path".to_string(), Self::tb_path(path)),
                    ("uploadid".to_string(), upload_id.to_string()),
                    ("partseq".to_string(), part_seq.to_string()),
                    ("uploadsign".to_string(), "0".to_string()),
                ],
                BodySpec::Multipart {
                    fields: Vec::new(),
                    file: Some(data.to_vec()),
                },
                true,
                true,
            )
            .await?;
        Ok(value
            .get("md5")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase())
    }

    pub async fn upload_file(
        &self,
        path: &str,
        temp_path: &Path,
        size: i64,
        mod_time: i64,
        overwrite: bool,
    ) -> TBResult<()> {
        let path = Self::tb_path(path);
        // Rdrive's conservative TeraBox catalog limit: never upload a single
        // file above 2 GiB to avoid account restrictions on the unofficial
        // web API. Oversized files are split automatically by transfers.
        const SAFE_MAX_FILE_SIZE: i64 = 2 * 1024 * 1024 * 1024;
        if size > SAFE_MAX_FILE_SIZE {
            return Err(TeraBoxError::new(
                58,
                "Limite seguro do TeraBox de 2 GiB por ficheiro excedido; usa a Transferência para dividir automaticamente em partes.",
            ));
        }
        let is_premium = self.ensure_premium().await;
        if size <= 0 {
            return Err(TeraBoxError::new(0, "Não é possível enviar ficheiros vazios."));
        }
        let upload_host = self.ensure_upload_host().await?;
        if self.js_token.read().await.is_empty() {
            self.fetch_js_token().await?;
        }
        let chunk_size = Self::chunk_size(size, is_premium);
        let parent = Self::parent_path(&path);
        let block_list = if size > chunk_size {
            r#"["5910a591dd8fc18c32a8f3df4fdc1761", "a5fc157d78e6ad1c7e114b056c92821e"]"#.to_string()
        } else {
            r#"["5910a591dd8fc18c32a8f3df4fdc1761"]"#.to_string()
        };
        let precreate = self
            .request_json(
                reqwest::Method::POST,
                "/api/precreate",
                Vec::new(),
                BodySpec::Multipart {
                    fields: vec![
                        ("path".to_string(), path.clone()),
                        ("autoinit".to_string(), "1".to_string()),
                        ("local_mtime".to_string(), mod_time.to_string()),
                        ("file_limit_switch_v34".to_string(), "true".to_string()),
                        ("size".to_string(), size.to_string()),
                        ("target_path".to_string(), parent.clone()),
                        ("block_list".to_string(), block_list),
                    ],
                    file: None,
                },
                true,
                false,
            )
            .await?;
        let return_type = precreate.get("return_type").and_then(|v| v.as_i64()).unwrap_or(0);
        if return_type == 2 {
            return Err(TeraBoxError::from_code(-8));
        }
        let upload_id = precreate
            .get("uploadid")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if upload_id.is_empty() {
            return Err(TeraBoxError::new(0, "TeraBox não devolveu uploadid."));
        }
        let n_chunks = ((size + chunk_size - 1) / chunk_size) as usize;
        let temp_path = temp_path.to_path_buf();
        let futures = stream::iter(0..n_chunks).map(|idx| {
            let temp_path = temp_path.clone();
            let upload_host = upload_host.clone();
            let path = path.clone();
            let upload_id = upload_id.clone();
            async move {
                let offset = idx as i64 * chunk_size;
                let len = std::cmp::min(chunk_size, size - offset) as usize;
                let mut file = tokio::fs::File::open(&temp_path).await.map_err(|e| e.to_string())?;
                file.seek(std::io::SeekFrom::Start(offset as u64))
                    .await
                    .map_err(|e| e.to_string())?;
                let mut data = vec![0u8; len];
                file.read_exact(&mut data).await.map_err(|e| e.to_string())?;
                let local_md5 = format!("{:x}", md5_compute(&data));
                let mut last_err = String::new();
                for attempt in 0..4u64 {
                    match self
                        .upload_chunk(&upload_host, &path, &upload_id, idx, &data)
                        .await
                    {
                        Ok(server_md5) if server_md5.eq_ignore_ascii_case(&local_md5) => {
                            return Ok::<(usize, String), String>((idx, local_md5));
                        }
                        Ok(server_md5) => {
                            last_err = format!(
                                "MD5 do bloco {idx} diferente: servidor {server_md5}, local {local_md5}"
                            );
                        }
                        Err(e) => last_err = e.to_string(),
                    }
                    if attempt < 3 {
                        tokio::time::sleep(Duration::from_millis(250 * (attempt + 1))).await;
                    }
                }
                Err(last_err)
            }
        });
        let results: Vec<Result<(usize, String), String>> = futures
            .buffer_unordered(self.upload_threads)
            .collect()
            .await;
        let mut chunk_md5s = vec![String::new(); n_chunks];
        for result in results {
            match result {
                Ok((idx, md5)) => chunk_md5s[idx] = md5,
                Err(e) => return Err(TeraBoxError::new(0, format!("Falha no upload: {e}"))),
            }
        }
        let control_md5 = if chunk_md5s.len() == 1 {
            chunk_md5s[0].clone()
        } else {
            let json_bytes = serde_json::to_vec(&chunk_md5s)
                .map_err(|e| TeraBoxError::new(0, format!("JSON inválido: {e}")))?;
            format!("{:x}", md5_compute(&json_bytes))
        };
        let rtype = if overwrite { 3 } else { 0 };
        let mut last_error: Option<TeraBoxError> = None;
        for attempt in 0..4u32 {
            let create = self
                .request_json(
                    reqwest::Method::POST,
                    "/api/create",
                    vec![
                        ("isdir".to_string(), "0".to_string()),
                        ("rtype".to_string(), rtype.to_string()),
                    ],
                    BodySpec::Multipart {
                        fields: vec![
                            ("path".to_string(), path.clone()),
                            ("local_mtime".to_string(), mod_time.to_string()),
                            ("uploadid".to_string(), upload_id.clone()),
                            ("size".to_string(), size.to_string()),
                            ("target_path".to_string(), parent.clone()),
                            (
                                "block_list".to_string(),
                                serde_json::to_string(&chunk_md5s).unwrap_or_default(),
                            ),
                        ],
                        file: None,
                    },
                    true,
                    false,
                )
                .await;
            match create {
                Ok(value) => {
                    let server_md5 = value.get("md5").and_then(|v| v.as_str()).unwrap_or("");
                    let final_md5 = Self::decode_md5(server_md5);
                    if final_md5.eq_ignore_ascii_case(&control_md5) {
                        let parent = Self::parent_dir(&path);
                        let name = Self::file_name_of(&path);
                        self.cache_upsert_child(
                            &parent,
                            Item {
                                fs_id: 0,
                                name,
                                path: path.clone(),
                                md5: final_md5,
                                size,
                                category: 0,
                                isdir: 0,
                                share: 0,
                                server_ctime: now_secs(),
                                server_mtime: now_secs(),
                                download_link: String::new(),
                            },
                        )
                        .await;
                        self.persist_index().await;
                        return Ok(());
                    }
                    last_error = Some(TeraBoxError::new(
                        0,
                        "MD5 de controlo do ficheiro criado não coincide.",
                    ));
                }
                Err(e) => {
                    if e.code != 0 {
                        return Err(e);
                    }
                    last_error = Some(e);
                }
            }
            if attempt < 3 {
                tokio::time::sleep(Duration::from_millis(250 * (attempt as u64 + 1))).await;
            }
        }
        Err(last_error.unwrap_or_else(|| TeraBoxError::new(0, "Falha ao criar ficheiro no TeraBox.")))
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;

    fn test_item(name: &str, path: &str, is_dir: bool, size: i64) -> Item {
        Item {
            fs_id: 1,
            name: name.to_string(),
            path: path.to_string(),
            md5: if is_dir { String::new() } else { "abc".to_string() },
            size,
            category: 0,
            isdir: if is_dir { 1 } else { 0 },
            share: 0,
            server_ctime: 1,
            server_mtime: 1,
            download_link: String::new(),
        }
    }

    #[tokio::test]
    async fn metadata_index_serves_cached_listing_without_network() {
        let client = TeraBoxClient::new(TeraBoxConfig {
            cookie: "ndus=IndexUnitTestCookie12345678901234567890".to_string(),
            ..Default::default()
        })
        .unwrap();
        {
            let mut cache = client.index.write().await;
            cache.dirs.insert(
                "/".to_string(),
                CachedDir {
                    fetched_at: now_secs(),
                    children: vec![test_item("jogos", "/jogos", true, 0)],
                },
            );
            cache.dirs.insert(
                "/jogos".to_string(),
                CachedDir {
                    fetched_at: now_secs(),
                    children: vec![
                        test_item("game.bin", "/jogos/game.bin", false, 123),
                        test_item("sub", "/jogos/sub", true, 0),
                    ],
                },
            );
        }
        // Must be served from cache with no API call (fake cookie would fail
        // any live request).
        let root = client.list_indexed("/").await.unwrap();
        assert_eq!(root.len(), 1);
        let games = client.list_indexed("/jogos").await.unwrap();
        assert_eq!(games.len(), 2);
        let item = client.cached_item("/jogos/game.bin").await.unwrap();
        assert_eq!(item.size, 123);
        assert!(client.cached_item("/jogos/missing.bin").await.is_none());

        client.cache_remove_path("/jogos/game.bin").await;
        assert!(client.cached_item("/jogos/game.bin").await.is_none());
        assert_eq!(client.list_indexed("/jogos").await.unwrap().len(), 1);

        client
            .cache_upsert_child("/jogos", test_item("new.bin", "/jogos/new.bin", false, 9))
            .await;
        assert_eq!(client.cached_item("/jogos/new.bin").await.unwrap().size, 9);

        client.cache_remove_path("/jogos/sub").await;
        let (dirs, items) = client.index_stats().await;
        assert!(dirs >= 2);
        assert!(items >= 2);
    }
}

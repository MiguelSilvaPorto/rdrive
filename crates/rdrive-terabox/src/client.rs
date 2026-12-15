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
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{Mutex, RwLock};

const APP_ID: &str = "250528";
const DEFAULT_DOMAIN: &str = "https://www.terabox.com";
const DEFAULT_UA: &str = "terabox;1.42.2.150;PC;PC-Windows;10.0.22631;WindowsTeraBox";
const RETRY_CODES: &[u16] = &[429, 500, 502, 503, 504, 509];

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
}

impl Default for TeraBoxConfig {
    fn default() -> Self {
        Self {
            cookie: String::new(),
            domain: DEFAULT_DOMAIN.to_string(),
            delete_permanently: false,
            upload_threads: 5,
            user_agent: DEFAULT_UA.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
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
}

impl TeraBoxClient {
    pub fn new(config: TeraBoxConfig) -> TBResult<Self> {
        let mut cookie = config.cookie.trim().to_string();
        if cookie.len() >= 2 && cookie.starts_with('"') && cookie.ends_with('"') {
            cookie = cookie[1..cookie.len() - 1].to_string();
        }
        if cookie.is_empty() {
            return Err(TeraBoxError::new(0, "O cookie do TeraBox está vazio."));
        }
        if !cookie.contains('=') {
            cookie = format!("ndus={cookie}; lang=en");
        }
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
        })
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
        let dir = Self::tb_path(path);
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
                if let Ok(item) = serde_json::from_value::<Item>(entry) {
                    items.push(item);
                }
            }
            if count < 100 {
                break;
            }
            page += 1;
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
        let path = Self::tb_path(path);
        if path == "/" {
            return Ok(());
        }
        self.request_json(
            reqwest::Method::POST,
            "/api/create",
            Vec::new(),
            BodySpec::Multipart {
                fields: vec![
                    ("path".to_string(), path),
                    ("isdir".to_string(), "1".to_string()),
                    ("rtype".to_string(), "0".to_string()),
                ],
                file: None,
            },
            true,
            false,
        )
        .await
        .map(|_| ())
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
        self.operation("delete", items).await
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
        self.operation("move", vec![item]).await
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
        self.operation("copy", vec![item]).await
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
        let is_premium = self.ensure_premium().await;
        if (!is_premium && size > 4 * 1024 * 1024 * 1024)
            || (is_premium && size > 128 * 1024 * 1024 * 1024)
        {
            return Err(TeraBoxError::from_code(58));
        }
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

//! Local WebDAV bridge that exposes TeraBox remotes to the official rclone
//! WebDAV backend. Binds only to 127.0.0.1 on a random port and requires an
//! unguessable URL prefix (`/<token>/<remote>/...`) generated per app run.

use crate::client::{Item, TBResult, TeraBoxClient, TeraBoxConfig, TeraBoxError};
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::sync::RwLock;

const PATH_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub struct BridgeState {
    token: String,
    accounts: RwLock<HashMap<String, Arc<TeraBoxClient>>>,
}

pub struct BridgeHandle {
    pub port: u16,
    pub token: String,
    state: Arc<BridgeState>,
    task: tokio::task::JoinHandle<()>,
    index_task: tokio::task::JoinHandle<()>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct BridgeIdentity {
    port: u16,
    token: String,
}

fn bridge_identity_path() -> std::path::PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive")
        .join("terabox-bridge.json")
}

fn save_bridge_identity(path: &std::path::Path, identity: &BridgeIdentity) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(identity)
        .map_err(|e| format!("Serializar identidade da bridge: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json.as_bytes())
        .map_err(|e| format!("Escrever {}: {e}", tmp.display()))?;
    if std::fs::rename(&tmp, path).is_err() {
        std::fs::copy(&tmp, path)
            .map_err(|e| format!("Guardar {}: {e}", path.display()))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

impl BridgeHandle {
    pub async fn start(accounts: HashMap<String, TeraBoxConfig>) -> Result<Self, String> {
        let token = uuid::Uuid::new_v4().simple().to_string();
        Self::start_inner(accounts, 0, token).await
    }

    /// Starts the bridge using a stable port and token persisted in Rdrive's
    /// data directory. Existing rclone mounts adopted across an app restart or
    /// dev hot-swap keep pointing to the same WebDAV URL and remain usable.
    pub async fn start_persistent(
        accounts: HashMap<String, TeraBoxConfig>,
    ) -> Result<Self, String> {
        let path = bridge_identity_path();
        let saved = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<BridgeIdentity>(&s).ok())
            .filter(|id| !id.token.is_empty());
        let token = saved
            .as_ref()
            .map(|id| id.token.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        let saved_port = saved.as_ref().map(|id| id.port).filter(|p| *p != 0);
        let mut chosen_listener: Option<tokio::net::TcpListener> = None;
        let mut chosen_port = 0u16;
        if let Some(port) = saved_port {
            // During dev hot-swap the previous process may still be releasing
            // the port for a short moment; retry before falling back.
            for attempt in 0..30u32 {
                match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
                    Ok(listener) => {
                        chosen_listener = Some(listener);
                        chosen_port = port;
                        break;
                    }
                    Err(_) if attempt < 29 => {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                    Err(_) => break,
                }
            }
        }
        let listener = match chosen_listener {
            Some(l) => l,
            None => tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|e| format!("Falha ao abrir a bridge WebDAV local: {e}"))?,
        };
        if chosen_port == 0 {
            chosen_port = listener
                .local_addr()
                .map_err(|e| format!("Endereço da bridge WebDAV: {e}"))?
                .port();
            if saved_port.is_some() {
                tracing::warn!(
                    "Porta da bridge TeraBox anterior indisponível; a usar porta {} (montagens antigas serão reconectadas se possível).",
                    chosen_port
                );
            }
        }
        let identity = BridgeIdentity {
            port: chosen_port,
            token: token.clone(),
        };
        if save_bridge_identity(&path, &identity).is_err() {
            tracing::warn!("Não foi possível persistir a identidade da bridge TeraBox.");
        }
        Self::start_with_listener(accounts, listener, chosen_port, token).await
    }

    async fn start_inner(
        accounts: HashMap<String, TeraBoxConfig>,
        port: u16,
        token: String,
    ) -> Result<Self, String> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|e| format!("Falha ao abrir a bridge WebDAV local: {e}"))?;
        let actual_port = listener
            .local_addr()
            .map_err(|e| format!("Endereço da bridge WebDAV: {e}"))?
            .port();
        Self::start_with_listener(accounts, listener, actual_port, token).await
    }

    async fn start_with_listener(
        accounts: HashMap<String, TeraBoxConfig>,
        listener: tokio::net::TcpListener,
        port: u16,
        token: String,
    ) -> Result<Self, String> {
        let state = Arc::new(BridgeState {
            token: token.clone(),
            accounts: RwLock::new(build_accounts(accounts)?),
        });
        let app = Router::new()
            .fallback(handle_request)
            .with_state(state.clone());
        let task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::warn!("Bridge WebDAV TeraBox terminou: {e}");
            }
        });
        // Lightweight background metadata indexer: sequential `/api/list`
        // requests only (no file transfers), persisted to disk so Explorer
        // recursive discovery/deletion is instant instead of waiting on many
        // network round-trips.
        let crawler_state = Arc::clone(&state);
        let index_task = tokio::spawn(async move {
            loop {
                let clients: Vec<Arc<TeraBoxClient>> = {
                    let guard = crawler_state.accounts.read().await;
                    guard.values().cloned().collect()
                };
                for client in clients {
                    let updated = client
                        .index_cycle(40, std::time::Duration::from_secs(15))
                        .await;
                    if updated > 0 {
                        let (dirs, items) = client.index_stats().await;
                        tracing::debug!(
                            "Índice TeraBox atualizado: {} pasta(s) neste ciclo ({} em cache, {} itens)",
                            updated,
                            dirs,
                            items
                        );
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            }
        });
        Ok(Self {
            port,
            token,
            state,
            task,
            index_task,
        })
    }

    pub async fn update_accounts(
        &self,
        accounts: HashMap<String, TeraBoxConfig>,
    ) -> Result<(), String> {
        let built = build_accounts(accounts)?;
        *self.state.accounts.write().await = built;
        Ok(())
    }

    pub fn endpoint_for(&self, remote: &str) -> String {
        format!("http://127.0.0.1:{}/{}/{}", self.port, self.token, remote)
    }

    pub fn abort(&self) {
        self.task.abort();
        self.index_task.abort();
    }
}

fn build_accounts(
    accounts: HashMap<String, TeraBoxConfig>,
) -> Result<HashMap<String, Arc<TeraBoxClient>>, String> {
    let mut result = HashMap::new();
    for (name, mut config) in accounts {
        if config.remote_name.is_none() {
            config.remote_name = Some(name.clone());
        }
        match TeraBoxClient::new(config) {
            Ok(client) => {
                result.insert(name, Arc::new(client));
            }
            Err(e) => {
                return Err(format!("Configuração TeraBox inválida para '{name}': {e}"));
            }
        }
    }
    Ok(result)
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn encode_href(path: &str) -> String {
    utf8_percent_encode(path, PATH_SET).to_string()
}

fn normalize_tb_path(raw: &str) -> String {
    let decoded = percent_decode_str(raw).decode_utf8_lossy().to_string();
    let trimmed = decoded.trim_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}")
    }
}

fn split_parent_name(path: &str) -> (String, String) {
    let path = path.trim_matches('/');
    match path.rfind('/') {
        Some(idx) => {
            let parent = &path[..idx];
            let name = &path[idx + 1..];
            (
                if parent.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{parent}")
                },
                name.to_string(),
            )
        }
        None => ("/".to_string(), path.to_string()),
    }
}

fn error_response(err: TeraBoxError) -> Response {
    let status = match err.code {
        -9 => StatusCode::NOT_FOUND,
        -8 => StatusCode::CONFLICT,
        104 => StatusCode::UNAUTHORIZED,
        _ => StatusCode::BAD_GATEWAY,
    };
    (status, err.message).into_response()
}

fn http_date(mtime: i64) -> String {
    DateTime::<Utc>::from_timestamp(mtime, 0)
        .map(|dt| dt.format("%a, %d %b %Y %H:%M:%S GMT").to_string())
        .unwrap_or_else(|| "Thu, 01 Jan 1970 00:00:00 GMT".to_string())
}

fn prop_xml(
    href: &str,
    name: &str,
    is_dir: bool,
    size: i64,
    mtime: i64,
    md5: &str,
) -> String {
    let resourcetype = if is_dir {
        "<D:resourcetype><D:collection/></D:resourcetype>"
    } else {
        "<D:resourcetype/>"
    };
    let mut props = format!(
        "<D:displayname>{}</D:displayname>{}",
        xml_escape(name),
        resourcetype
    );
    if is_dir {
        props.push_str(&format!("<D:getlastmodified>{}</D:getlastmodified>", http_date(mtime)));
    } else {
        props.push_str(&format!(
            "<D:getcontentlength>{size}</D:getcontentlength>\
             <D:getlastmodified>{}</D:getlastmodified>\
             <D:getcontenttype>application/octet-stream</D:getcontenttype>\
             <D:getetag>\"{}\"</D:getetag>",
            http_date(mtime),
            xml_escape(md5)
        ));
    }
    format!(
        "<D:response><D:href>{}</D:href><D:propstat><D:prop>{}</D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
        xml_escape(href),
        props
    )
}

fn multistatus(responses: &[String]) -> Response {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <D:multistatus xmlns:D=\"DAV:\">{}</D:multistatus>",
        responses.join("")
    );
    Response::builder()
        .status(StatusCode::MULTI_STATUS)
        .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn quota_response(href: &str, total: i64, used: i64) -> Response {
    let available = (total - used).max(0);
    let href = xml_escape(href);
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <D:multistatus xmlns:D=\"DAV:\"><D:response><D:href>{href}</D:href>\
         <D:propstat><D:prop>\
         <D:quota-available-bytes>{available}</D:quota-available-bytes>\
         <D:quota-used-bytes>{used}</D:quota-used-bytes>\
         </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>\
         </D:response></D:multistatus>"
    );
    Response::builder()
        .status(StatusCode::MULTI_STATUS)
        .header(header::CONTENT_TYPE, "application/xml; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn parse_route(uri_path: &str, token: &str) -> Option<(String, String)> {
    let trimmed = uri_path.trim_start_matches('/');
    let mut parts = trimmed.splitn(3, '/');
    let got_token = parts.next()?;
    let remote_raw = parts.next()?;
    let rest = parts.next().unwrap_or("");
    if got_token != token || remote_raw.is_empty() {
        return None;
    }
    let remote = percent_decode_str(remote_raw).decode_utf8_lossy().to_string();
    Some((remote, normalize_tb_path(rest)))
}

async fn resolve_item(client: &TeraBoxClient, path: &str) -> TBResult<Item> {
    if path == "/" {
        return Ok(Item {
            fs_id: 0,
            name: String::new(),
            path: "/".to_string(),
            md5: String::new(),
            size: 0,
            category: 0,
            isdir: 1,
            share: 0,
            server_ctime: 0,
            server_mtime: 0,
            download_link: String::new(),
        });
    }
    if let Some(item) = client.cached_item(path).await {
        return Ok(item);
    }
    client.item_info(path, false).await
}

async fn handle_request(
    State(state): State<Arc<BridgeState>>,
    req: Request,
) -> Response {
    let method = req.method().clone();
    let uri = req.uri().clone();
    let headers = req.headers().clone();
    tracing::debug!("TeraBox WebDAV {} {}", method, uri.path());
    let Some((remote, path)) = parse_route(uri.path(), &state.token) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let client = {
        let accounts = state.accounts.read().await;
        accounts.get(&remote).cloned()
    };
    let Some(client) = client else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let base_href = format!("/{}/{}", state.token, remote);

    match method.as_str() {
        "OPTIONS" => Response::builder()
            .status(StatusCode::OK)
            .header("DAV", "1, 2")
            .header("MS-Author-Via", "DAV")
            .header(
                header::ALLOW,
                "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, MKCOL, MOVE, COPY",
            )
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        "PROPFIND" => {
            let depth = headers
                .get("depth")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("1")
                .to_string();
            let body_bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                .await
                .unwrap_or_default();
            let body_text = String::from_utf8_lossy(&body_bytes);
            let href = if path == "/" {
                format!("{base_href}/")
            } else {
                format!("{base_href}{}", encode_href(&path))
            };
            if body_text.contains("quota-") {
                return match client.quota().await {
                    Ok(quota) => quota_response(&href, quota.total, quota.used),
                    Err(e) => error_response(e),
                };
            }
            let item = match resolve_item(&client, &path).await {
                Ok(item) => item,
                Err(e) => return error_response(e),
            };
            let mut responses = Vec::new();
            let name = if path == "/" {
                remote.clone()
            } else {
                split_parent_name(&path).1
            };
            let item_href = if item.is_dir() {
                let base = if path == "/" {
                    format!("{base_href}/")
                } else {
                    format!("{base_href}{}/", encode_href(&path))
                };
                base
            } else {
                format!("{base_href}{}", encode_href(&path))
            };
            responses.push(prop_xml(
                &item_href,
                &name,
                item.is_dir(),
                item.size,
                item.server_mtime,
                &item.md5,
            ));
            if item.is_dir() && (depth != "0") {
                match client.list_indexed(&path).await {
                    Ok(children) => {
                        for child in children {
                            let child_path = if path == "/" {
                                format!("/{}", child.name)
                            } else {
                                format!("{}/{}", path.trim_end_matches('/'), child.name)
                            };
                            let child_href = if child.is_dir() {
                                format!("{base_href}{}/", encode_href(&child_path))
                            } else {
                                format!("{base_href}{}", encode_href(&child_path))
                            };
                            responses.push(prop_xml(
                                &child_href,
                                &child.name,
                                child.is_dir(),
                                child.size,
                                child.server_mtime,
                                &child.md5,
                            ));
                        }
                    }
                    Err(e) if e.is_code(-9) => {
                        return StatusCode::NOT_FOUND.into_response();
                    }
                    Err(e) => return error_response(e),
                }
            }
            multistatus(&responses)
        }
        "GET" | "HEAD" => {
            let item = match resolve_item(&client, &path).await {
                Ok(item) => item,
                Err(e) => return error_response(e),
            };
            if item.is_dir() {
                return StatusCode::METHOD_NOT_ALLOWED.into_response();
            }
            let range = headers
                .get(header::RANGE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let upstream = match client
                .download_response(&path, &item, range.as_deref())
                .await
            {
                Ok(resp) => resp,
                Err(e) => return error_response(e),
            };
            let status = upstream.status();
            if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
                return StatusCode::BAD_GATEWAY.into_response();
            }
            let mut builder = Response::builder().status(status);
            for header_name in [
                header::CONTENT_TYPE,
                header::CONTENT_LENGTH,
                header::CONTENT_RANGE,
                header::ACCEPT_RANGES,
                header::LAST_MODIFIED,
                header::ETAG,
            ] {
                if let Some(value) = upstream.headers().get(&header_name) {
                    builder = builder.header(header_name, value);
                }
            }
            if method.as_str() == "HEAD" {
                return builder
                    .body(Body::empty())
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            }
            let stream = upstream.bytes_stream();
            builder
                .body(Body::from_stream(stream))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        "PUT" => {
            let temp = std::env::temp_dir().join(format!(
                "rdrive-tb-put-{}.bin",
                uuid::Uuid::new_v4().simple()
            ));
            let mut body_stream = req.into_body().into_data_stream();
            let mut file = match tokio::fs::File::create(&temp).await {
                Ok(file) => file,
                Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
            };
            let mut total: i64 = 0;
            while let Some(chunk) = body_stream.next().await {
                match chunk {
                    Ok(bytes) => {
                        if let Err(e) = file.write_all(&bytes).await {
                            let _ = tokio::fs::remove_file(&temp).await;
                            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
                        }
                        total += bytes.len() as i64;
                    }
                    Err(e) => {
                        let _ = tokio::fs::remove_file(&temp).await;
                        return (StatusCode::BAD_REQUEST, e.to_string()).into_response();
                    }
                }
            }
            let existed = match resolve_item(&client, &path).await {
                Ok(item) if item.is_dir() => {
                    let _ = tokio::fs::remove_file(&temp).await;
                    return StatusCode::CONFLICT.into_response();
                }
                Ok(_) => true,
                Err(e) if e.is_code(-9) => false,
                Err(e) => {
                    let _ = tokio::fs::remove_file(&temp).await;
                    return error_response(e);
                }
            };
            let parent = split_parent_name(&path).0;
            if let Err(e) = client.ensure_dir(&parent).await {
                let _ = tokio::fs::remove_file(&temp).await;
                return error_response(e);
            }
            let mtime = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let result = client.upload_file(&path, &temp, total, mtime, existed).await;
            let _ = tokio::fs::remove_file(&temp).await;
            match result {
                Ok(()) => {
                    if existed {
                        StatusCode::NO_CONTENT.into_response()
                    } else {
                        StatusCode::CREATED.into_response()
                    }
                }
                Err(e) => error_response(e),
            }
        }
        "MKCOL" => {
            if path == "/" {
                return StatusCode::METHOD_NOT_ALLOWED.into_response();
            }
            match client.mkdir(&path).await {
                Ok(()) => StatusCode::CREATED.into_response(),
                Err(e) if e.is_code(-8) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
                Err(e) => error_response(e),
            }
        }
        "DELETE" => {
            if path == "/" {
                return StatusCode::FORBIDDEN.into_response();
            }
            match client.item_info(&path, false).await {
                Ok(_) => {}
                Err(e) => return error_response(e),
            }
            match client.delete_paths(std::slice::from_ref(&path)).await {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(e) => error_response(e),
            }
        }
        "MOVE" | "COPY" => {
            let Some(destination) = headers
                .get("destination")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
            else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let dest_uri = match reqwest::Url::parse(&destination) {
                Ok(url) => url.path().to_string(),
                Err(_) => destination.clone(),
            };
            let Some((dest_remote, dest_path)) = parse_route(&dest_uri, &state.token) else {
                return StatusCode::BAD_GATEWAY.into_response();
            };
            if dest_remote != remote || dest_path == "/" || dest_path == path {
                return StatusCode::BAD_REQUEST.into_response();
            }
            if let Err(e) = client.item_info(&path, false).await {
                return error_response(e);
            }
            let overwrite = headers
                .get("overwrite")
                .and_then(|v| v.to_str().ok())
                .map(|v| !v.eq_ignore_ascii_case("F"))
                .unwrap_or(true);
            let dest_existed = match client.item_info(&dest_path, false).await {
                Ok(_) => true,
                Err(e) if e.is_code(-9) => false,
                Err(e) => return error_response(e),
            };
            if dest_existed && !overwrite {
                return StatusCode::PRECONDITION_FAILED.into_response();
            }
            let (dest_dir, dest_name) = split_parent_name(&dest_path);
            if let Err(e) = client.ensure_dir(&dest_dir).await {
                return error_response(e);
            }
            let result = if method.as_str() == "MOVE" {
                client
                    .move_path(&path, &dest_dir, &dest_name, overwrite)
                    .await
            } else {
                client
                    .copy_path(&path, &dest_dir, &dest_name, overwrite)
                    .await
            };
            match result {
                Ok(()) => {
                    if dest_existed {
                        StatusCode::NO_CONTENT.into_response()
                    } else {
                        StatusCode::CREATED.into_response()
                    }
                }
                Err(e) => error_response(e),
            }
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

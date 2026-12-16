//! Low-level wrapper around the external `rclone` CLI.
//!
//! rclone stays the engine; this crate is the only place that knows how to
//! invoke it and how to parse its output.

use rdrive_core::{
    CloudCategory, CloudEntry, CloudProvider, FilePreview, RemoteAbout, RemoteDrive,
    SharedDriveEntry,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use sysinfo::{Pid, ProcessesToUpdate, System};
use tokio::process::Child;

pub const AUTH_CANCELLED: &str = "Autenticação cancelada.";

struct ActiveAuth {
    pid: u32,
    cancelled: Arc<AtomicBool>,
}

fn active_auth_slot() -> &'static Mutex<Option<ActiveAuth>> {
    static SLOT: OnceLock<Mutex<Option<ActiveAuth>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn register_active_auth(pid: u32) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    *active_auth_slot().lock().unwrap() = Some(ActiveAuth {
        pid,
        cancelled: flag.clone(),
    });
    flag
}

fn clear_active_auth(flag: &Arc<AtomicBool>) {
    let mut slot = active_auth_slot().lock().unwrap();
    if slot
        .as_ref()
        .is_some_and(|a| Arc::ptr_eq(&a.cancelled, flag))
    {
        *slot = None;
    }
}

fn kill_process(pid: u32) {
    if pid == 0 {
        return;
    }
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    if let Some(process) = sys.process(Pid::from_u32(pid)) {
        process.kill();
    }
}

/// Cancels the authentication flow started by this app instance (kills the
/// rclone child and marks it cancelled so its task exits quietly).
pub fn cancel_active_auth() -> bool {
    let target = active_auth_slot()
        .lock()
        .unwrap()
        .as_ref()
        .map(|a| (a.pid, Arc::clone(&a.cancelled)));
    if let Some((pid, flag)) = target {
        flag.store(true, Ordering::SeqCst);
        kill_process(pid);
        true
    } else {
        false
    }
}
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;

/// Directory where Rdrive stores its own rclone build (used for the TeraBox
/// capable rclone).
pub fn managed_bin_dir() -> PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive")
        .join("bin")
}

/// Path of the managed rclone executable downloaded by Rdrive.
pub fn managed_rclone_path() -> PathBuf {
    managed_bin_dir().join(if cfg!(windows) { "rclone.exe" } else { "rclone" })
}

pub fn rclone_bin() -> String {
    if let Ok(path) = std::env::var("RDRIVE_RCLONE") {
        if !path.trim().is_empty() {
            return path;
        }
    }
    let managed = managed_rclone_path();
    if managed.is_file() {
        return managed.to_string_lossy().to_string();
    }
    "rclone".to_string()
}

fn active_config_slot() -> &'static RwLock<Option<PathBuf>> {
    static SLOT: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(None))
}

/// Sets the merged rclone config used for data operations (explorer, mount,
/// transfers), where TeraBox remotes are rewritten to the local Rust WebDAV
/// bridge. Config-management commands keep using the real rclone.conf.
pub fn set_active_config(path: Option<PathBuf>) {
    *active_config_slot().write().unwrap() = path;
}

pub fn active_config_path() -> Option<PathBuf> {
    active_config_slot().read().unwrap().clone()
}

/// Adds `--config <bridge config>` to a data rclone command when the TeraBox
/// bridge is active.
pub fn apply_config(cmd: &mut Command) {
    if let Some(path) = active_config_path() {
        cmd.arg("--config").arg(path);
    }
}

/// Raw command using the user's real rclone.conf (config management, OAuth).
fn command() -> Command {
    let mut cmd = Command::new(rclone_bin());
    cmd.kill_on_drop(true);
    cmd
}

/// Command for data operations; routes through the TeraBox bridge config when
/// active.
pub fn data_command() -> Command {
    let mut cmd = command();
    apply_config(&mut cmd);
    cmd
}

async fn run_rclone_raw(args: &[&str]) -> Result<String, String> {
    let output = command()
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone: {e}. Verifique se o rclone está instalado."))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let msg = err.trim();
        return Err(if msg.is_empty() {
            format!("rclone terminou com erro ({})", output.status)
        } else {
            msg.to_string()
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Runs a data rclone command and returns stdout, mapping failures to stderr.
pub async fn run_rclone(args: &[&str]) -> Result<String, String> {
    let output = data_command()
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone: {e}. Verifique se o rclone está instalado."))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let msg = err.trim();
        return Err(if msg.is_empty() {
            format!("rclone terminou com erro ({})", output.status)
        } else {
            msg.to_string()
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

// ---------------------------------------------------------------------------
// Environment / config
// ---------------------------------------------------------------------------

pub async fn rclone_version() -> Option<String> {
    let output = command()
        .arg("version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let out = String::from_utf8_lossy(&output.stdout);
    Some(
        out.lines()
            .next()
            .unwrap_or("rclone (versão desconhecida)")
            .trim()
            .to_string(),
    )
}

pub async fn rclone_config_path() -> Option<PathBuf> {
    if let Ok(output) = command().arg("config").arg("file").output().await {
        if output.status.success() {
            let out = String::from_utf8_lossy(&output.stdout);
            for line in out.lines() {
                let trimmed = line.trim();
                if trimmed.ends_with(".conf") && Path::new(trimmed).exists() {
                    return Some(PathBuf::from(trimmed));
                }
            }
        }
    }
    dirs::config_dir().map(|c| c.join("rclone").join("rclone.conf"))
}

/// Popular providers sorted first; everything else follows alphabetically.
const POPULAR_PROVIDERS: &[&str] = &[
    "drive",
    "onedrive",
    "dropbox",
    "box",
    "pcloud",
    "yandex",
    "google photos",
    "hidrive",
    "mega",
    "terabox",
];

fn sort_providers(providers: &mut [CloudProvider]) {
    providers.sort_by(|a, b| {
        let rank = |id: &str| {
            POPULAR_PROVIDERS
                .iter()
                .position(|p| *p == id)
                .unwrap_or(usize::MAX)
        };
        rank(&a.id)
            .cmp(&rank(&b.id))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
}

fn synthetic_terabox_provider() -> CloudProvider {
    CloudProvider {
        id: "terabox".to_string(),
        label: "TeraBox".to_string(),
        oauth: false,
        available: true,
        options: vec![rdrive_core::ProviderOption {
            name: "cookie".to_string(),
            help: "Cookie da sessão TeraBox: cola o valor ndus ou o cookie completo copiado pela extensão (extensions/terabox-cookie).".to_string(),
            is_password: true,
            default: String::new(),
            required: true,
        }],
    }
}

fn clean_provider_label(description: &str, id: &str) -> String {
    let first = description.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        return id.to_string();
    }
    let mut label = first
        .split(" including ")
        .next()
        .unwrap_or(first)
        .trim()
        .to_string();
    if label.chars().count() > 60 {
        label = label.chars().take(59).collect::<String>() + "…";
    }
    label
}

fn parse_providers(json: &str) -> Vec<CloudProvider> {
    #[derive(serde::Deserialize)]
    struct RawProvider {
        #[serde(rename = "Name")]
        name: String,
        #[serde(rename = "Description", default)]
        description: String,
        #[serde(rename = "Options", default)]
        options: Vec<RawOption>,
    }
    #[derive(serde::Deserialize)]
    struct RawOption {
        #[serde(rename = "Name")]
        name: String,
        #[serde(rename = "Help", default)]
        help: String,
        #[serde(rename = "Required", default)]
        required: bool,
        #[serde(rename = "IsPassword", default)]
        is_password: bool,
        #[serde(rename = "Advanced", default)]
        advanced: bool,
        #[serde(rename = "Default", default)]
        default: serde_json::Value,
    }

    let raw: Vec<RawProvider> = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return fallback_providers(),
    };

    let mut providers: Vec<CloudProvider> = raw
        .into_iter()
        .map(|p| {
            let oauth = p.options.iter().any(|o| o.name == "token");
            let options = p
                .options
                .iter()
                // Show required and common (non-advanced) options in the
                // wizard; hide the raw OAuth token field and very advanced
                // tuning knobs (still editable via `rclone config`).
                .filter(|o| (o.required || !o.advanced) && o.name != "token")
                .map(|o| {
                    let mut help = o.help.trim().to_string();
                    if help.chars().count() > 300 {
                        help = help.chars().take(299).collect::<String>() + "…";
                    }
                    rdrive_core::ProviderOption {
                        name: o.name.clone(),
                        help,
                        is_password: o.is_password,
                        default: match &o.default {
                            serde_json::Value::String(s) => s.clone(),
                            serde_json::Value::Null => String::new(),
                            other => other.to_string(),
                        },
                        required: o.required,
                    }
                })
                .collect();
            CloudProvider {
                id: p.name.clone(),
                label: clean_provider_label(&p.description, &p.name),
                oauth,
                options,
                available: true,
            }
        })
        .collect();

    sort_providers(&mut providers);
    providers
}

fn fallback_providers() -> Vec<CloudProvider> {
    [
        ("drive", "Google Drive", true),
        ("onedrive", "Microsoft OneDrive", true),
        ("dropbox", "Dropbox", true),
        ("box", "Box", true),
        ("pcloud", "pCloud", true),
        ("yandex", "Yandex Disk", true),
        ("google photos", "Google Photos", true),
        ("hidrive", "HiDrive", true),
        ("mega", "Mega", false),
    ]
    .into_iter()
    .map(|(id, label, oauth)| {
        let options = if id == "mega" {
            vec![
                rdrive_core::ProviderOption {
                    name: "user".into(),
                    help: "Usuário Mega".into(),
                    is_password: false,
                    default: String::new(),
                    required: true,
                },
                rdrive_core::ProviderOption {
                    name: "pass".into(),
                    help: "Password Mega".into(),
                    is_password: true,
                    default: String::new(),
                    required: true,
                },
            ]
        } else {
            Vec::new()
        };
        CloudProvider {
            id: id.to_string(),
            label: label.to_string(),
            oauth,
            options,
            available: true,
        }
    })
    .collect()
}

/// Lists every backend supported by the active rclone binary (`rclone config
/// providers`), including its required/common options and whether it uses
/// OAuth. The cache is keyed by the active binary path so installing the
/// TeraBox-capable rclone refreshes the provider list automatically.
pub async fn list_providers() -> Vec<CloudProvider> {
    static CACHE: std::sync::OnceLock<
        Mutex<Option<(String, Vec<CloudProvider>)>>,
    > = std::sync::OnceLock::new();
    let bin = rclone_bin();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache.lock().unwrap();
        if let Some((cached_bin, providers)) = guard.as_ref() {
            if cached_bin == &bin {
                return providers.clone();
            }
        }
    }
    let mut providers = match run_rclone_raw(&["config", "providers"]).await {
        Ok(out) => parse_providers(&out),
        Err(_) => fallback_providers(),
    };
    if providers.is_empty() {
        providers = fallback_providers();
    }
    if !providers.iter().any(|p| p.id == "terabox") {
        providers.push(synthetic_terabox_provider());
        sort_providers(&mut providers);
    }
    *cache.lock().unwrap() = Some((bin, providers.clone()));
    providers
}

async fn config_dump() -> serde_json::Map<String, serde_json::Value> {
    match run_rclone_raw(&["config", "dump"]).await {
        Ok(out) => serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&out)
            .unwrap_or_default(),
        Err(_) => serde_json::Map::new(),
    }
}

fn entry_value(entry: &serde_json::Value, key: &str) -> String {
    match entry.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn entry_needs_auth(
    kind: &str,
    entry: Option<&serde_json::Value>,
    provider: Option<&CloudProvider>,
) -> bool {
    // If we can't read the config entry, don't block the remote.
    let Some(entry) = entry else {
        return false;
    };
    // OneDrive also needs its drive_id/drive_type resolved after OAuth.
    if kind == "onedrive" {
        return entry_value(entry, "token").trim().is_empty()
            || entry_value(entry, "drive_id").trim().is_empty()
            || entry_value(entry, "drive_type").trim().is_empty();
    }
    if let Some(p) = provider {
        if p.oauth {
            return entry_value(entry, "token").trim().is_empty();
        }
        for opt in p.options.iter().filter(|o| o.required) {
            if entry_value(entry, &opt.name).trim().is_empty() {
                return true;
            }
        }
        return false;
    }
    // Fallback when provider metadata is unavailable.
    if !POPULAR_PROVIDERS.contains(&kind) {
        return false;
    }
    if kind == "mega" {
        return entry_value(entry, "user").trim().is_empty()
            || entry_value(entry, "pass").trim().is_empty();
    }
    entry_value(entry, "token").trim().is_empty()
}

/// Lists configured remotes (without mount state; the mount manager enriches).
/// Remotes whose OAuth login never completed are flagged with `needs_auth`.
pub async fn list_remotes() -> Result<Vec<RemoteDrive>, String> {
    let output = command()
        .arg("listremotes")
        .arg("--long")
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone: {e}. Verifique se o rclone está instalado."))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Erro ao listar remotes: {}", err.trim()));
    }

    let dump = config_dump().await;
    let providers = list_providers().await;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut remotes = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        let name = parts[0].trim_end_matches(':').to_string();
        let kind = parts
            .get(1)
            .map(|s| s.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let meta = providers.iter().find(|p| p.id == kind);
        let needs_auth = entry_needs_auth(&kind, dump.get(&name), meta);
        remotes.push(RemoteDrive {
            name,
            r#type: kind,
            is_mounted: false,
            mount_point: None,
            pid: None,
            needs_auth,
        });
    }
    Ok(remotes)
}

/// Some providers need a post-OAuth step that `rclone config create
/// --auto-confirm` skips: OneDrive requires `drive_id` and `drive_type`.
/// This fetches them from Microsoft Graph using the freshly stored token and
/// updates the rclone config. Returns Ok(true) if the remote was repaired.
pub async fn ensure_onedrive_drive_config(remote: &str) -> Result<bool, String> {
    let remote = remote.trim().trim_end_matches(':');
    let dump = config_dump().await;
    let Some(entry) = dump.get(remote) else {
        return Ok(false);
    };
    let kind = entry.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind != "onedrive" {
        return Ok(false);
    }
    let has_drive_id = !entry_value(entry, "drive_id").trim().is_empty();
    let has_drive_type = !entry_value(entry, "drive_type").trim().is_empty();
    if has_drive_id && has_drive_type {
        return Ok(false);
    }
    let token_raw = entry_value(entry, "token");
    let token: serde_json::Value = serde_json::from_str(&token_raw)
        .map_err(|e| format!("token do OneDrive inválido: {e}"))?;
    let access = token
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if access.is_empty() {
        return Err("token de acesso ausente; reautentique o remote.".to_string());
    }
    let auth_header = format!("Authorization: Bearer {access}");
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "20",
            "-H",
            &auth_header,
            "https://graph.microsoft.com/v1.0/me/drive",
        ])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("curl indisponível para consultar o OneDrive: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "falha ao consultar o OneDrive: {}",
            compact_rclone_error(&output.stderr, &err.as_bytes())
        ));
    }
    let info: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("resposta inválida do OneDrive: {e}"))?;
    let drive_id = info
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let drive_type = info
        .get("driveType")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if drive_id.is_empty() || drive_type.is_empty() {
        return Err("o OneDrive não devolveu drive_id/drive_type.".to_string());
    }
    // Write directly to rclone.conf: `rclone config update` on an OAuth
    // backend re-runs the interactive backend config state machine (and can
    // hang waiting for terminal input), which we must avoid here.
    set_config_values(
        remote,
        &[("drive_id", &drive_id), ("drive_type", &drive_type)],
    )
    .await?;
    Ok(true)
}

/// Updates/inserts keys in a remote section of rclone.conf without invoking
/// rclone's interactive configuration flow.
async fn set_config_values(remote: &str, values: &[(&str, &str)]) -> Result<(), String> {
    let path = rclone_config_path()
        .await
        .ok_or_else(|| "Ficheiro rclone.conf não encontrado.".to_string())?;
    let content = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| format!("Falha ao ler {}: {e}", path.display()))?;
    if content.starts_with("RCLONE_ENCRYPT") {
        return Err(
            "A configuração do rclone está encriptada; completa-a com `rclone config`."
                .to_string(),
        );
    }
    let newline = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
    let header = format!("[{remote}]");
    let Some(start) = lines.iter().position(|l| l.trim() == header) else {
        return Err(format!("Remote '{remote}' não encontrado em rclone.conf."));
    };
    let mut end = lines.len();
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        if line.trim_start().starts_with('[') {
            end = i;
            break;
        }
    }
    for (key, value) in values {
        let mut found = false;
        for line in lines.iter_mut().take(end).skip(start + 1) {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix(key) {
                let rest = rest.trim_start();
                if rest.starts_with('=') || rest.starts_with(':') {
                    *line = format!("{key} = {value}");
                    found = true;
                    break;
                }
            }
        }
        if !found {
            lines.insert(end, format!("{key} = {value}"));
            end += 1;
        }
    }
    let mut out = lines.join(newline);
    if content.ends_with('\n') {
        out.push_str(newline);
    }
    let tmp = path.with_extension("conf.tmp");
    tokio::fs::write(&tmp, out.as_bytes())
        .await
        .map_err(|e| format!("Falha ao escrever {}: {e}", tmp.display()))?;
    if tokio::fs::rename(&tmp, &path).await.is_err() {
        tokio::fs::copy(&tmp, &path)
            .await
            .map_err(|e| format!("Falha ao atualizar {}: {e}", path.display()))?;
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    Ok(())
}

/// Replaces the cookie of an existing TeraBox remote directly in rclone.conf
/// (rclone's `config update` is avoided because it can re-enter interactive
/// prompts). Accepts either the full `Cookie:` header pasted from the browser
/// extension or just the value of the `ndus` cookie.
pub async fn update_terabox_cookie(remote: &str, cookie: &str) -> Result<String, String> {
    let remote = remote.trim().trim_end_matches(':');
    if cookie.trim().is_empty() {
        return Err("O cookie do TeraBox não pode estar vazio.".to_string());
    }
    let normalized = rdrive_core::normalize_terabox_cookie(cookie)?;
    let dump = config_dump().await;
    let Some(entry) = dump.get(remote) else {
        return Err(format!("Remote '{remote}' não encontrado em rclone.conf."));
    };
    let kind = entry
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if kind != "terabox" {
        return Err(format!(
            "O remote '{remote}' não é do tipo TeraBox (tipo atual: {kind})."
        ));
    }
    set_config_values(remote, &[("cookie", &normalized.header)]).await?;
    Ok(format!(
        "Cookie do TeraBox atualizado para '{remote}' (ndus reconhecido; {} cookie(s)).",
        normalized.cookies.len()
    ))
}

/// Configuration of a configured TeraBox remote read from rclone.conf.
#[derive(Debug, Clone)]
pub struct TeraboxRemoteConfig {
    pub name: String,
    pub cookie: String,
    pub domain: String,
    pub delete_permanently: bool,
    pub upload_threads: usize,
    pub user_agent: String,
}

/// Returns the rclone backend type of a configured remote (e.g. "terabox",
/// "onedrive", "drive"), or None when the remote/config is unavailable.
pub async fn remote_provider(remote: &str) -> Option<String> {
    let remote = remote.trim().trim_end_matches(':');
    let dump = config_dump().await;
    dump.get(remote)
        .and_then(|entry| entry.get("type"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// Reads all TeraBox remote configurations from the real rclone.conf.
pub async fn terabox_remotes() -> Vec<TeraboxRemoteConfig> {
    let dump = config_dump().await;
    let mut result = Vec::new();
    for (name, entry) in dump.iter() {
        if entry.get("type").and_then(|v| v.as_str()) != Some("terabox") {
            continue;
        }
        let raw_cookie = entry_value(entry, "cookie");
        if raw_cookie.trim().is_empty() {
            continue;
        }
        let cookie = match rdrive_core::normalize_terabox_cookie(&raw_cookie) {
            Ok(normalized) => normalized.header,
            Err(e) => {
                tracing::warn!("Cookie TeraBox inválido no remote '{name}': {e}");
                raw_cookie
            }
        };
        let domain = {
            let value = entry_value(entry, "domain");
            if value.trim().is_empty() {
                "https://www.terabox.com".to_string()
            } else {
                value
            }
        };
        let delete_permanently = match entry.get("delete_permanently") {
            Some(serde_json::Value::Bool(b)) => *b,
            Some(serde_json::Value::String(s)) => s.eq_ignore_ascii_case("true"),
            _ => false,
        };
        let upload_threads = match entry.get("upload_threads") {
            Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(5) as usize,
            Some(serde_json::Value::String(s)) => s.parse().unwrap_or(5),
            _ => 5,
        };
        let user_agent = entry_value(entry, "user_agent");
        result.push(TeraboxRemoteConfig {
            name: name.clone(),
            cookie,
            domain,
            delete_permanently,
            upload_threads,
            user_agent,
        });
    }
    result
}

async fn reread_config_file() -> Result<(PathBuf, String, String), String> {
    let path = rclone_config_path()
        .await
        .ok_or_else(|| "Ficheiro rclone.conf não encontrado.".to_string())?;
    let content = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| format!("Falha ao ler {}: {e}", path.display()))?;
    if content.starts_with("RCLONE_ENCRYPT") {
        return Err(
            "A configuração do rclone está encriptada; não é possível editá-la diretamente."
                .to_string(),
        );
    }
    let newline = if content.contains("\r\n") { "\r\n" } else { "\n" };
    Ok((path, content, newline.to_string()))
}

async fn write_config_file(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("conf.tmp");
    tokio::fs::write(&tmp, content.as_bytes())
        .await
        .map_err(|e| format!("Falha ao escrever {}: {e}", tmp.display()))?;
    if tokio::fs::rename(&tmp, path).await.is_err() {
        tokio::fs::copy(&tmp, path)
            .await
            .map_err(|e| format!("Falha ao atualizar {}: {e}", path.display()))?;
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    Ok(())
}

/// Writes a merged rclone config where each TeraBox remote is exposed as a
/// WebDAV remote pointing at the local Rust bridge. Other remotes are copied
/// verbatim from the user's rclone.conf.
pub async fn write_bridge_config(
    endpoints: &HashMap<String, String>,
) -> Result<PathBuf, String> {
    let (_source_path, content, newline) = reread_config_file().await?;
    let lines: Vec<&str> = content.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let name = &trimmed[1..trimmed.len() - 1];
            let start = i;
            let mut end = i + 1;
            while end < lines.len() && !lines[end].trim_start().starts_with('[') {
                end += 1;
            }
            if let Some(url) = endpoints.get(name) {
                out.push(format!("[{name}]"));
                out.push("type = webdav".to_string());
                out.push(format!("url = {url}"));
                out.push("vendor = other".to_string());
            } else {
                for l in &lines[start..end] {
                    out.push((*l).to_string());
                }
            }
            i = end;
        } else {
            out.push(line.to_string());
            i += 1;
        }
    }
    let mut rendered = out.join(&newline);
    if content.ends_with('\n') {
        rendered.push_str(&newline);
    }
    let dir = dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Criar {}: {e}", dir.display()))?;
    let path = dir.join("rclone-bridge.conf");
    write_config_file(&path, &rendered).await?;
    Ok(path)
}

/// Creates a remote section directly in rclone.conf (needed for TeraBox
/// because the official rclone binary does not know the `terabox` backend;
/// Rdrive talks to TeraBox in Rust and exposes it to rclone via WebDAV).
pub async fn add_remote_section(name: &str, values: &[(&str, &str)]) -> Result<(), String> {
    for (key, value) in values {
        if key.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
            return Err("A configuração do remote não pode conter quebras de linha.".to_string());
        }
    }
    let (path, content, newline) = reread_config_file().await?;
    let header = format!("[{name}]");
    if content.lines().any(|l| l.trim() == header) {
        return Err(format!("Já existe um remote chamado '{name}'."));
    }
    let mut rendered = content.clone();
    if !rendered.is_empty() && !rendered.ends_with('\n') {
        rendered.push_str(&newline);
    }
    if !rendered.is_empty() && !rendered.ends_with(&format!("{newline}{newline}")) {
        if !rendered.ends_with(&newline) {
            rendered.push_str(&newline);
        }
        rendered.push_str(&newline);
    }
    rendered.push_str(&header);
    rendered.push_str(&newline);
    for (key, value) in values {
        rendered.push_str(&format!("{key} = {value}"));
        rendered.push_str(&newline);
    }
    write_config_file(&path, &rendered).await
}

/// Removes a remote section directly from rclone.conf.
pub async fn remove_remote_section(name: &str) -> Result<(), String> {
    let (path, content, newline) = reread_config_file().await?;
    let lines: Vec<&str> = content.lines().collect();
    let header = format!("[{name}]");
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut removed = false;
    while i < lines.len() {
        if lines[i].trim() == header {
            removed = true;
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with('[') {
                i += 1;
            }
            continue;
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    if !removed {
        return Err(format!("Remote '{name}' não encontrado em rclone.conf."));
    }
    // Trim extra blank lines left by the removed section.
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let mut rendered = out.join(&newline);
    if !rendered.is_empty() {
        rendered.push_str(&newline);
    }
    write_config_file(&path, &rendered).await
}

/// Returns true when the remote exists in the config but is not usable yet
/// (incomplete OAuth login or missing required configuration fields).
pub async fn needs_auth(remote: &str) -> bool {
    let dump = config_dump().await;
    let Some(entry) = dump.get(remote) else {
        return false;
    };
    let kind = entry
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let providers = list_providers().await;
    let meta = providers.iter().find(|p| p.id == kind);
    entry_needs_auth(kind, Some(entry), meta)
}

/// Local port used by rclone's OAuth callback webserver.
const OAUTH_CALLBACK_PORT: u16 = 53682;

fn oauth_port_in_use() -> bool {
    std::net::TcpListener::bind(("127.0.0.1", OAUTH_CALLBACK_PORT)).is_err()
}

/// Kills orphaned `rclone config create/reconnect/authorize` processes left
/// behind by a previous login attempt (e.g. app closed or hot-swapped while
/// the browser login was open). Such orphans keep listening on port 53682 and
/// make every new login fail with "address already in use".
/// Returns true if at least one process was killed.
pub async fn cleanup_stale_auth_attempts() -> bool {
    let mut sys = System::new_all();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let my_pid = std::process::id();
    let mut killed = false;
    for (pid, process) in sys.processes() {
        if pid.as_u32() == my_pid {
            continue;
        }
        let name = process.name().to_string_lossy().to_lowercase();
        if !name.contains("rclone") {
            continue;
        }
        let cmdline = process
            .cmd()
            .iter()
            .map(|a| a.to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join(" ");
        let is_auth = cmdline.contains("config")
            && (cmdline.contains("create")
                || cmdline.contains("reconnect")
                || cmdline.contains("authorize"));
        if is_auth {
            if process.kill() {
                killed = true;
            }
        }
    }
    if killed {
        // Give the OS a moment to release the listening socket.
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !oauth_port_in_use() {
                break;
            }
        }
    }
    killed
}

fn compact_rclone_error(stderr: &[u8], stdout: &[u8]) -> String {
    let err = String::from_utf8_lossy(stderr);
    let out = String::from_utf8_lossy(stdout);
    let text = if !err.trim().is_empty() {
        err.to_string()
    } else {
        out.to_string()
    };
    let lower = text.to_lowercase();
    if lower.contains(&OAUTH_CALLBACK_PORT.to_string())
        && (lower.contains("already in use")
            || lower.contains("apenas uma utiliza")
            || lower.contains("bind"))
    {
        return format!(
            "A porta local {OAUTH_CALLBACK_PORT} já está a ser usada por outra autenticação do rclone. Tente novamente."
        );
    }
    if lower.contains("rate_limit_exceeded")
        || (lower.contains("403") && lower.contains("rate limit"))
    {
        return "O Google bloqueou temporariamente o login com o Client ID partilhado do rclone (erro 403 rate_limit_exceeded). Crie o seu próprio OAuth Client ID/Secret no Google Cloud e preencha «Credenciais próprias da aplicação» (ver docs/OAUTH_BRANDING.md).".to_string();
    }
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .take(3)
        .collect();
    let joined = lines.join(" ");
    if joined.is_empty() {
        "rclone terminou com erro.".to_string()
    } else if joined.chars().count() > 400 {
        joined.chars().take(399).collect::<String>() + "…"
    } else {
        joined
    }
}

/// Ensures the local OAuth callback port is free before starting a new login.
async fn prepare_oauth_port() -> Result<(), String> {
    if oauth_port_in_use() {
        cleanup_stale_auth_attempts().await;
    }
    if oauth_port_in_use() {
        return Err(format!(
            "A porta local {OAUTH_CALLBACK_PORT} está ocupada por outro programa. Feche-o (ou outra autenticação rclone) e tente novamente."
        ));
    }
    Ok(())
}

enum AuthWaitResult {
    Exited {
        success: bool,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
    /// Token was written to the config but rclone's interactive config state
    /// machine stayed open waiting for terminal answers (e.g. OneDrive asks
    /// which drive to use after OAuth). The child was stopped by us.
    TokenDetected,
}

/// Waits for an OAuth helper process to finish. Some backends (OneDrive,
/// SharePoint) complete OAuth and save the token, then keep the process open
/// in a terminal question state machine which never finishes with
/// `--auto-confirm` + stdin=null; for those we detect the stored token and
/// stop the helper ourselves so the app can continue and finish the config.
async fn wait_for_auth_child(
    mut child: Child,
    remote: &str,
    kind: &str,
    cancelled: &Arc<AtomicBool>,
    previous_token: Option<String>,
) -> Result<AuthWaitResult, String> {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let err_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out_task = stdout.map(|mut s| {
        let buf = Arc::clone(&out_buf);
        tokio::spawn(async move {
            let mut v = Vec::new();
            let _ = s.read_to_end(&mut v).await;
            *buf.lock().unwrap() = v;
        })
    });
    let err_task = stderr.map(|mut s| {
        let buf = Arc::clone(&err_buf);
        tokio::spawn(async move {
            let mut v = Vec::new();
            let _ = s.read_to_end(&mut v).await;
            *buf.lock().unwrap() = v;
        })
    });

    let started = tokio::time::Instant::now();
    let supports_token_poll = matches!(kind, "onedrive" | "sharepoint");
    let mut token_seen_at: Option<tokio::time::Instant> = None;

    let finish_readers = |out_task: Option<tokio::task::JoinHandle<()>>,
                          err_task: Option<tokio::task::JoinHandle<()>>| async move {
        if let Some(t) = out_task {
            let _ = t.await;
        }
        if let Some(t) = err_task {
            let _ = t.await;
        }
    };

    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("Erro ao aguardar autorização: {e}"))?
        {
            finish_readers(out_task, err_task).await;
            let stdout = out_buf.lock().unwrap().clone();
            let stderr = err_buf.lock().unwrap().clone();
            return Ok(AuthWaitResult::Exited {
                success: status.success(),
                stdout,
                stderr,
            });
        }
        if cancelled.load(Ordering::SeqCst) {
            let _ = child.kill().await;
            let _ = child.wait().await;
            finish_readers(out_task, err_task).await;
            return Err(AUTH_CANCELLED.to_string());
        }
        if supports_token_poll && token_seen_at.is_none() {
            let dump = config_dump().await;
            if let Some(entry) = dump.get(remote) {
                let token_now = entry_value(entry, "token");
                let changed = !token_now.trim().is_empty()
                    && previous_token.as_deref() != Some(token_now.as_str());
                if changed {
                    token_seen_at = Some(tokio::time::Instant::now());
                }
            }
        }
        if let Some(seen) = token_seen_at {
            // Give rclone a moment to exit on its own if it is going to.
            if seen.elapsed() >= Duration::from_millis(600) {
                let _ = child.kill().await;
                let _ = child.wait().await;
                finish_readers(out_task, err_task).await;
                return Ok(AuthWaitResult::TokenDetected);
            }
        }
        if started.elapsed() >= Duration::from_secs(180) {
            let _ = child.kill().await;
            let _ = child.wait().await;
            finish_readers(out_task, err_task).await;
            return Err(
                "Tempo esgotado aguardando autorização no navegador. Tente novamente.".to_string(),
            );
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Re-runs rclone's OAuth flow for an existing remote whose login was never
/// completed (or whose token expired).
pub async fn reconnect_remote(remote: &str) -> Result<String, String> {
    let remote_trimmed = remote.trim().trim_end_matches(':').to_string();
    if remote_trimmed.is_empty() {
        return Err("Remote inválido.".to_string());
    }
    prepare_oauth_port().await?;
    let target = format!("{remote_trimmed}:");
    let dump_before = config_dump().await;
    let previous_token = dump_before
        .get(&remote_trimmed)
        .map(|e| entry_value(e, "token"));
    let kind_before = dump_before
        .get(&remote_trimmed)
        .and_then(|e| e.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let child = command()
        .arg("config")
        .arg("reconnect")
        .arg(&target)
        .arg("--auto-confirm")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Falha ao iniciar rclone config reconnect: {e}"))?;
    let cancelled = register_active_auth(child.id().unwrap_or(0));
    if cancelled.load(Ordering::SeqCst) {
        // Cancelled while spawning: kill immediately.
        cancel_active_auth();
    }

    let wait_result =
        wait_for_auth_child(child, &remote_trimmed, &kind_before, &cancelled, previous_token)
            .await;
    clear_active_auth(&cancelled);
    let wait_result = match wait_result {
        Ok(res) => res,
        Err(e) => return Err(e),
    };
    if cancelled.load(Ordering::SeqCst) {
        return Err(AUTH_CANCELLED.to_string());
    }
    if let AuthWaitResult::Exited {
        success: false,
        stdout,
        stderr,
    } = wait_result
    {
        let msg = compact_rclone_error(&stderr, &stdout);
        return Err(format!("Falha ao autenticar '{remote_trimmed}': {msg}"));
    }

    // Confirm the token was actually stored.
    let dump = config_dump().await;
    let providers = list_providers().await;
    let kind = dump
        .get(&remote_trimmed)
        .and_then(|e| e.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let meta = providers.iter().find(|p| p.id == kind);
    if entry_needs_auth(kind, dump.get(&remote_trimmed), meta) && kind != "onedrive" {
        return Err(format!(
            "A autorização de '{remote_trimmed}' não foi concluída. Tente novamente."
        ));
    }
    if kind == "onedrive" {
        ensure_onedrive_drive_config(&remote_trimmed).await?;
    } else if entry_needs_auth(kind, dump.get(&remote_trimmed), meta) {
        return Err(format!(
            "A autorização de '{remote_trimmed}' não foi concluída. Tente novamente."
        ));
    }

    Ok(format!("Nuvem '{remote_trimmed}' autenticada com sucesso."))
}

pub async fn create_remote(
    name: String,
    provider: String,
    options: Vec<(String, String)>,
) -> Result<String, String> {
    let provider = provider.trim().to_string();
    if provider == "terabox" {
        let mut name = name.trim().to_string();
        let mut raw_cookie = options
            .iter()
            .find(|(key, _)| key == "cookie")
            .map(|(_, value)| value.trim().to_string())
            .unwrap_or_default();
        // If the user pasted the full cookie in the Nome field by mistake,
        // move it to the cookie field and choose a safe default name.
        if raw_cookie.is_empty() && rdrive_core::looks_like_terabox_cookie(&name) {
            raw_cookie = name.clone();
            name = "terabox".to_string();
        }
        if name.is_empty()
            || !rdrive_core::is_valid_remote_name(&name)
            || rdrive_core::looks_like_terabox_cookie(&name)
        {
            name = rdrive_core::sanitize_remote_name(&name, "terabox");
            if rdrive_core::looks_like_terabox_cookie(&name) {
                name = "terabox".to_string();
            }
        }
        if raw_cookie.is_empty() {
            return Err(
                "O cookie do TeraBox é obrigatório: copia-o com a extensão Rdrive e cola no campo Cookie."
                    .to_string(),
            );
        }
        let normalized = rdrive_core::normalize_terabox_cookie(&raw_cookie)?;
        if config_dump().await.contains_key(&name) {
            return Err(format!("Já existe um remote chamado '{name}'."));
        }
        add_remote_section(
            &name,
            &[("type", "terabox"), ("cookie", &normalized.header)],
        )
        .await?;
        return Ok(format!(
            "Remote '{name}' criado com sucesso (cookie TeraBox reconhecido: ndus presente)."
        ));
    }

    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Informe um nome para o remote.".to_string());
    }
    if !rdrive_core::is_valid_remote_name(&name) {
        return Err("O nome do remote só pode conter letras, números, '-' e '_'.".to_string());
    }

    if config_dump().await.contains_key(&name) {
        return Err(format!("Já existe um remote chamado '{name}'."));
    }

    // rclone writes the remote entry before OAuth finishes; if the user closes
    // the browser or the flow fails we must remove that half-created entry so
    // it doesn't show up as a mountable cloud.
    let cleanup_partial = || async {
        let _ = run_rclone_raw(&["config", "delete", &name]).await;
    };

    let providers = list_providers().await;
    let meta = providers.iter().find(|p| p.id == provider);
    let is_oauth = meta.is_some_and(|p| p.oauth);
    if is_oauth {
        prepare_oauth_port().await?;
    }
    let mut cmd = command();
    cmd.arg("config")
        .arg("create")
        .arg(&name)
        .arg(&provider);
    for (key, value) in &options {
        if !value.trim().is_empty() {
            cmd.arg(key).arg(value);
        }
    }
    cmd.arg("--auto-confirm")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            cleanup_partial().await;
            return Err(format!("Falha ao iniciar rclone config create: {e}"));
        }
    };
    let cancelled = register_active_auth(child.id().unwrap_or(0));

    let wait_result =
        wait_for_auth_child(child, &name, &provider, &cancelled, None).await;
    clear_active_auth(&cancelled);
    if cancelled.load(Ordering::SeqCst) {
        cleanup_partial().await;
        return Err(AUTH_CANCELLED.to_string());
    }
    let wait_result = match wait_result {
        Ok(res) => res,
        Err(e) => {
            cleanup_partial().await;
            if e == AUTH_CANCELLED {
                return Err(e);
            }
            return Err(format!(
                "{e} O login não foi concluído e a nuvem não foi adicionada."
            ));
        }
    };
    if let AuthWaitResult::Exited {
        success: false,
        stdout,
        stderr,
    } = wait_result
    {
        cleanup_partial().await;
        let detail = compact_rclone_error(&stderr, &stdout);
        return Err(if is_oauth {
            format!("Login não concluído para '{name}': {detail}")
        } else {
            format!("Falha ao criar o remote '{name}': {detail}")
        });
    }

    // Double-check that the remote is actually usable before keeping it.
    let dump = config_dump().await;
    if entry_needs_auth(&provider, dump.get(&name), meta)
        && !(provider == "onedrive" && !entry_value(dump.get(&name).unwrap_or(&serde_json::Value::Null), "token").trim().is_empty())
    {
        cleanup_partial().await;
        return Err(if is_oauth {
            format!(
                "O login de '{name}' não foi concluído (sem autorização válida). A nuvem não foi adicionada."
            )
        } else {
            format!(
                "Faltam campos obrigatórios na configuração de '{name}'. O remote não foi adicionado."
            )
        });
    }
    if provider == "onedrive" {
        ensure_onedrive_drive_config(&name).await.map_err(|e| {
            format!(
                "Nuvem '{name}' autorizada, mas não foi possível concluir a configuração do OneDrive: {e}"
            )
        })?;
    }

    Ok(if is_oauth {
        format!("Nuvem '{name}' autorizada e adicionada com sucesso.")
    } else {
        format!("Remote '{name}' criado com sucesso.")
    })
}

pub async fn delete_remote(remote: String) -> Result<String, String> {
    let dump = config_dump().await;
    let is_terabox = dump
        .get(&remote)
        .and_then(|entry| entry.get("type"))
        .and_then(|v| v.as_str())
        == Some("terabox");
    if is_terabox {
        remove_remote_section(&remote).await?;
        return Ok(format!("Remote '{remote}' removido."));
    }
    let output = command()
        .arg("config")
        .arg("delete")
        .arg(&remote)
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Erro ao remover '{}': {}", remote, err.trim()));
    }
    Ok(format!("Remote '{remote}' removido."))
}

pub async fn get_remote_about(remote: &str) -> Result<RemoteAbout, String> {
    let target = format!("{remote}:");
    let output = data_command()
        .arg("about")
        .arg(&target)
        .arg("--json")
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone about: {e}"))?;

    if !output.status.success() {
        return Ok(RemoteAbout::default());
    }

    #[derive(serde::Deserialize)]
    struct RawAbout {
        total: Option<i64>,
        used: Option<i64>,
        free: Option<i64>,
    }
    let raw: RawAbout = serde_json::from_slice(&output.stdout).unwrap_or(RawAbout {
        total: None,
        used: None,
        free: None,
    });
    Ok(RemoteAbout {
        total: raw.total,
        used: raw.used,
        free: raw.free,
    })
}

// ---------------------------------------------------------------------------
// Explorer operations
// ---------------------------------------------------------------------------

fn target(remote: &str, path: &str) -> String {
    format!("{remote}:{}", path.trim_start_matches('/'))
}

fn category_flag(args: &mut Vec<String>, category: CloudCategory) {
    match category {
        CloudCategory::SharedWithMe => args.push("--drive-shared-with-me".to_string()),
        CloudCategory::Starred => args.push("--drive-starred-only".to_string()),
        _ => {}
    }
}

/// Lists a folder/category non-recursively.
pub async fn list_cloud_files(
    remote: &str,
    path: &str,
    category: CloudCategory,
) -> Result<Vec<CloudEntry>, String> {
    let mut args: Vec<String> = vec!["lsjson".into(), "--max-depth".into(), "1".into()];
    category_flag(&mut args, category);
    args.push(target(remote, path));
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = run_rclone(&refs).await?;
    let mut entries: Vec<CloudEntry> =
        serde_json::from_str(&out).map_err(|e| format!("Falha ao interpretar listagem: {e}"))?;
    sort_entries(&mut entries, category);
    Ok(entries)
}

/// Returns the recursive total size in bytes of a folder (`rclone size`).
pub async fn size_path(remote: &str, path: &str) -> Result<u64, String> {
    let target = target(remote, path);
    let out = run_rclone(&["size", &target, "--json"]).await?;
    let trimmed = out.trim();
    let json_start = trimmed.find('{').unwrap_or(0);
    #[derive(serde::Deserialize)]
    struct RawSize {
        bytes: u64,
    }
    let raw: RawSize = serde_json::from_str(&trimmed[json_start..])
        .map_err(|e| format!("Falha ao interpretar tamanho de '{path}': {e}"))?;
    Ok(raw.bytes)
}

/// Streams a folder listing line by line from `rclone lsjson`.
pub async fn lsjson_stream(
    remote: &str,
    path: &str,
    category: CloudCategory,
    on_entry: &(dyn Fn(CloudEntry) + Send + Sync),
) -> Result<usize, String> {
    let mut args: Vec<String> = vec!["lsjson".into(), "--max-depth".into(), "1".into()];
    category_flag(&mut args, category);
    args.push(target(remote, path));

    let mut child = data_command()
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Falha ao executar rclone: {e}"))?;

    let stdout = child.stdout.take().ok_or("stdout indisponível")?;
    let mut reader = BufReader::new(stdout).lines();
    let mut count = 0usize;
    while let Ok(Some(line)) = reader.next_line().await {
        let trimmed = line.trim().trim_end_matches(',');
        if trimmed.is_empty() || trimmed == "[" || trimmed == "]" {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<CloudEntry>(trimmed) {
            count += 1;
            on_entry(entry);
        }
    }

    let status = child
        .wait()
        .await
        .map_err(|e| format!("Falha ao aguardar rclone: {e}"))?;

    if !status.success() {
        let mut stderr_buf = String::new();
        if let Some(mut se) = child.stderr.take() {
            let _ = se.read_to_string(&mut stderr_buf).await;
        }
        let msg = if stderr_buf.trim().is_empty() {
            "Falha ao listar arquivos.".to_string()
        } else {
            stderr_buf.trim().to_string()
        };
        return Err(msg);
    }
    Ok(count)
}

/// Recent/Trash on Google Drive must go through `backend query` (lsjson's
/// trashed flag is unreliable together with --max-depth).
pub async fn query_recent_or_trash(
    remote: &str,
    category: CloudCategory,
) -> Result<Vec<CloudEntry>, String> {
    let target = format!("{remote}:");
    let query = if category == CloudCategory::Trash {
        "trashed = true"
    } else {
        "trashed = false and mimeType != 'application/vnd.google-apps.folder'"
    };

    let out = match tokio::time::timeout(
        Duration::from_secs(25),
        run_rclone(&["backend", "query", &target, query]),
    )
    .await
    {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(e),
        Err(_) => {
            return Err(
                "A consulta à nuvem demorou demasiado (a API do Google pode estar lenta). \
                 Tente novamente — se a nuvem estiver montada, desmontá-la temporariamente pode ajudar."
                    .to_string(),
            )
        }
    };

    #[derive(serde::Deserialize)]
    struct QueryItem {
        name: Option<String>,
        size: Option<serde_json::Value>,
        #[serde(rename = "mimeType")]
        mime_type: Option<String>,
        #[serde(rename = "modifiedTime")]
        modified_time: Option<String>,
    }

    let mut items: Vec<CloudEntry> = Vec::new();
    if let Some(start_idx) = out.find('[') {
        if let Ok(raw_items) = serde_json::from_str::<Vec<QueryItem>>(&out[start_idx..]) {
            for item in raw_items {
                let name = item.name.unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let size = match item.size {
                    Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0),
                    Some(serde_json::Value::String(s)) => s.parse::<i64>().unwrap_or(0),
                    _ => 0,
                };
                let is_dir =
                    item.mime_type.as_deref() == Some("application/vnd.google-apps.folder");
                items.push(CloudEntry {
                    name: name.clone(),
                    path: name,
                    size,
                    is_dir,
                    mod_time: item.modified_time.unwrap_or_default(),
                });
            }
        }
    }

    items.sort_by(|a, b| b.mod_time.cmp(&a.mod_time));
    items.truncate(300);
    Ok(items)
}

pub async fn list_shared_drives(remote: &str) -> Result<Vec<SharedDriveEntry>, String> {
    let target = format!("{remote}:");
    match run_rclone(&["backend", "drives", &target]).await {
        Ok(out) => Ok(serde_json::from_str(&out).unwrap_or_default()),
        Err(_) => Ok(vec![]),
    }
}

pub async fn untrash_paths(remote: &str, paths: &[String]) -> Result<String, String> {
    let mut count = 0;
    for path in paths {
        let p = path.trim_start_matches('/');
        let _ = run_rclone(&["backend", "untrash", &format!("{remote}:"), p]).await;
        count += 1;
    }
    Ok(format!("{count} item(ns) restaurado(s) com sucesso."))
}

pub async fn empty_trash(remote: &str) -> Result<String, String> {
    run_rclone(&["cleanup", &format!("{remote}:")]).await?;
    Ok("Lixeira esvaziada com sucesso.".to_string())
}

pub async fn delete_paths(
    remote: &str,
    paths: &[(String, bool)],
) -> Result<String, String> {
    let mut errors = Vec::new();
    for (path, is_dir) in paths {
        let t = target(remote, path);
        let result = if *is_dir {
            run_rclone(&["purge", &t]).await
        } else {
            run_rclone(&["deletefile", &t]).await
        };
        if let Err(e) = result {
            errors.push(format!("{path}: {e}"));
        }
    }
    if errors.is_empty() {
        Ok(format!("{} item(ns) removido(s).", paths.len()))
    } else {
        Err(errors.join("; "))
    }
}

pub async fn transfer_path(
    remote: &str,
    source: &str,
    destination: &str,
    is_dir: bool,
    move_instead: bool,
) -> Result<String, String> {
    let src = target(remote, source);
    let dst = target(remote, destination);
    let verb = match (is_dir, move_instead) {
        (true, true) => "move",
        (true, false) => "copy",
        (false, true) => "moveto",
        (false, false) => "copyto",
    };
    run_rclone(&[verb, &src, &dst]).await?;
    let action = if move_instead { "movido(s)" } else { "copiado(s)" };
    Ok(format!("Item {action} com sucesso."))
}

pub async fn create_folder(remote: &str, path: &str) -> Result<String, String> {
    run_rclone(&["mkdir", &target(remote, path)]).await?;
    Ok("Pasta criada com sucesso.".to_string())
}

pub async fn create_share_link(remote: &str, path: &str) -> Result<String, String> {
    let out = run_rclone(&["link", &target(remote, path)]).await?;
    Ok(out.trim().to_string())
}

pub async fn download_file(remote: &str, path: &str) -> Result<String, String> {
    let dest_dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    let file_name = path.split('/').last().unwrap_or("arquivo");
    let dest = dest_dir.join(file_name);
    let dest_str = dest.to_string_lossy().to_string();
    run_rclone(&["copyto", &target(remote, path), &dest_str]).await?;
    Ok(format!("Arquivo salvo em {}", dest_str))
}

pub async fn preview_file(remote: &str, path: &str) -> Result<FilePreview, String> {
    let name = path.split('/').last().unwrap_or("arquivo").to_string();
    let output = data_command()
        .arg("cat")
        .arg("--head")
        .arg("262144")
        .arg(target(remote, path))
        .output()
        .await
        .map_err(|e| format!("Falha ao ler arquivo: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Erro ao ler arquivo: {}", err.trim()));
    }

    let size = output.stdout.len() as i64;
    match String::from_utf8(output.stdout) {
        Ok(text) => Ok(FilePreview {
            name,
            is_text: true,
            content: Some(text),
            size,
        }),
        Err(_) => Ok(FilePreview {
            name,
            is_text: false,
            content: None,
            size,
        }),
    }
}

pub fn sort_entries(entries: &mut [CloudEntry], category: CloudCategory) {
    if category == CloudCategory::Recent {
        entries.sort_by(|a, b| b.mod_time.cmp(&a.mod_time));
    } else {
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
        {"Name":"webdav","Description":"WebDAV","Options":[
            {"Name":"url","Help":"URL do servidor","Required":true,"IsPassword":false,"Advanced":false,"Default":""},
            {"Name":"vendor","Help":"","Required":false,"IsPassword":false,"Advanced":false,"Default":"other"},
            {"Name":"bearer_token","Help":"","Required":false,"IsPassword":false,"Advanced":true,"Default":""}
        ]},
        {"Name":"drive","Description":"Google Drive","Options":[
            {"Name":"client_id","Help":"","Required":false,"IsPassword":false,"Advanced":false,"Default":""},
            {"Name":"client_secret","Help":"","Required":false,"IsPassword":false,"Advanced":false,"Default":""},
            {"Name":"token","Help":"","Required":false,"IsPassword":false,"Advanced":true,"Default":""}
        ]},
        {"Name":"s3","Description":"Amazon S3 Compliant Storage Providers including AWS, Alibaba and many others","Options":[]},
        {"Name":"mega","Description":"Mega","Options":[
            {"Name":"user","Help":"","Required":true,"IsPassword":false,"Advanced":false,"Default":""},
            {"Name":"pass","Help":"","Required":true,"IsPassword":true,"Advanced":false,"Default":""}
        ]}
    ]"#;

    #[test]
    fn parses_all_providers_with_oauth_and_required_options() {
        let providers = parse_providers(SAMPLE);
        assert_eq!(providers.len(), 4);

        let drive = providers.iter().find(|p| p.id == "drive").unwrap();
        assert!(drive.oauth);
        assert!(drive.options.iter().any(|o| o.name == "client_id" && !o.required));
        assert!(drive.options.iter().any(|o| o.name == "client_secret" && !o.required));
        assert!(!drive.options.iter().any(|o| o.name == "token"));

        let webdav = providers.iter().find(|p| p.id == "webdav").unwrap();
        assert!(!webdav.oauth);
        let url = webdav.options.iter().find(|o| o.name == "url").unwrap();
        assert!(url.required);
        assert!(webdav.options.iter().any(|o| o.name == "vendor" && !o.required));
        assert!(!webdav.options.iter().any(|o| o.name == "bearer_token"));

        let mega = providers.iter().find(|p| p.id == "mega").unwrap();
        assert!(!mega.oauth);
        assert_eq!(mega.options.len(), 2);
        assert!(mega.options[1].is_password);

        let s3 = providers.iter().find(|p| p.id == "s3").unwrap();
        assert!(s3.label.starts_with("Amazon S3"));
        assert!(!s3.label.contains("Alibaba"));

        // Popular providers come first.
        assert_eq!(providers[0].id, "drive");
        assert_eq!(providers[1].id, "mega");
    }

    #[test]
    fn detects_incomplete_oauth_and_missing_required_options() {
        let providers = parse_providers(SAMPLE);
        let drive = providers.iter().find(|p| p.id == "drive").unwrap();
        assert!(entry_needs_auth(
            "drive",
            Some(&serde_json::json!({"type": "drive"})),
            Some(drive)
        ));
        assert!(!entry_needs_auth(
            "drive",
            Some(&serde_json::json!({"type": "drive", "token": "abc"})),
            Some(drive)
        ));

        let webdav = providers.iter().find(|p| p.id == "webdav").unwrap();
        assert!(entry_needs_auth(
            "webdav",
            Some(&serde_json::json!({"type": "webdav", "url": ""})),
            Some(webdav)
        ));
        assert!(!entry_needs_auth(
            "webdav",
            Some(&serde_json::json!({"type": "webdav", "url": "https://example.com"})),
            Some(webdav)
        ));

        let s3 = providers.iter().find(|p| p.id == "s3").unwrap();
        assert!(!entry_needs_auth(
            "s3",
            Some(&serde_json::json!({"type": "s3"})),
            Some(s3)
        ));
    }
}

//! Low-level wrapper around the external `rclone` CLI.
//!
//! rclone stays the engine; this crate is the only place that knows how to
//! invoke it and how to parse its output.

use rdrive_core::{
    CloudCategory, CloudEntry, CloudProvider, FilePreview, RemoteAbout, RemoteDrive,
    SharedDriveEntry,
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;

pub fn rclone_bin() -> String {
    std::env::var("RDRIVE_RCLONE").unwrap_or_else(|_| "rclone".to_string())
}

fn command() -> Command {
    let mut cmd = Command::new(rclone_bin());
    cmd.kill_on_drop(true);
    cmd
}

/// Runs rclone and returns stdout, mapping failures to stderr text.
pub async fn run_rclone(args: &[&str]) -> Result<String, String> {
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

pub fn list_oauth_providers() -> Vec<CloudProvider> {
    [
        ("drive", "Google Drive"),
        ("dropbox", "Dropbox"),
        ("onedrive", "OneDrive"),
        ("box", "Box"),
        ("pcloud", "pCloud"),
        ("yandex", "Yandex Disk"),
        ("google photos", "Google Photos"),
        ("hidrive", "HiDrive"),
        ("mega", "Mega"),
    ]
    .into_iter()
    .map(|(id, label)| CloudProvider {
        id: id.to_string(),
        label: label.to_string(),
    })
    .collect()
}

/// Providers created through our OAuth wizard whose config must contain a
/// token (or credentials) before the remote is usable.
const OAUTH_TYPES: &[&str] = &[
    "drive",
    "onedrive",
    "dropbox",
    "box",
    "pcloud",
    "yandex",
    "google photos",
    "hidrive",
    "mega",
];

async fn config_dump() -> serde_json::Map<String, serde_json::Value> {
    match run_rclone(&["config", "dump"]).await {
        Ok(out) => serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&out)
            .unwrap_or_default(),
        Err(_) => serde_json::Map::new(),
    }
}

fn entry_needs_auth(kind: &str, entry: Option<&serde_json::Value>) -> bool {
    if !OAUTH_TYPES.contains(&kind) {
        return false;
    }
    // If we can't read the config entry, don't block the remote.
    let Some(entry) = entry else {
        return false;
    };
    if kind == "mega" {
        let has_user = entry
            .get("user")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        let has_pass = entry
            .get("pass")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        return !(has_user && has_pass);
    }
    let token = entry
        .get("token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    token.is_empty()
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
        let needs_auth = entry_needs_auth(&kind, dump.get(&name));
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

/// Returns true when the remote exists in the config but has no usable
/// credentials/token yet (incomplete OAuth login).
pub async fn needs_auth(remote: &str) -> bool {
    let dump = config_dump().await;
    let Some(entry) = dump.get(remote) else {
        return false;
    };
    let kind = entry
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    entry_needs_auth(kind, Some(entry))
}

/// Re-runs rclone's OAuth flow for an existing remote whose login was never
/// completed (or whose token expired).
pub async fn reconnect_remote(remote: &str) -> Result<String, String> {
    let remote_trimmed = remote.trim().trim_end_matches(':').to_string();
    if remote_trimmed.is_empty() {
        return Err("Remote inválido.".to_string());
    }
    let target = format!("{remote_trimmed}:");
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

    let output =
        match tokio::time::timeout(Duration::from_secs(180), child.wait_with_output()).await {
            Ok(res) => res.map_err(|e| format!("Erro ao aguardar autorização: {e}"))?,
            Err(_) => {
                return Err(
                    "Tempo esgotado aguardando autorização no navegador. Tente novamente."
                        .to_string(),
                )
            }
        };

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let out = String::from_utf8_lossy(&output.stdout);
        let msg = if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            out.trim().to_string()
        };
        return Err(format!(
            "Falha ao autenticar '{remote_trimmed}': {msg}"
        ));
    }

    // Confirm the token was actually stored.
    let dump = config_dump().await;
    let kind = dump
        .get(&remote_trimmed)
        .and_then(|e| e.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if entry_needs_auth(kind, dump.get(&remote_trimmed)) {
        return Err(format!(
            "A autorização de '{remote_trimmed}' não foi concluída. Tente novamente."
        ));
    }

    Ok(format!("Nuvem '{remote_trimmed}' autenticada com sucesso."))
}

pub async fn create_remote_oauth(name: String, provider: String) -> Result<String, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Informe um nome para o remote.".to_string());
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        return Err("O nome do remote só pode conter letras, números, '-' e '_'.".to_string());
    }

    let existing = run_rclone(&["listremotes"]).await?;
    if existing.lines().any(|l| l.trim().trim_end_matches(':') == name) {
        return Err(format!("Já existe um remote chamado '{name}'."));
    }

    // rclone writes the remote entry before OAuth finishes; if the user closes
    // the browser or the flow fails we must remove that half-created entry so
    // it doesn't show up as a mountable cloud.
    let cleanup_partial = || async {
        let _ = run_rclone(&["config", "delete", &name]).await;
    };

    let child = match command()
        .arg("config")
        .arg("create")
        .arg(&name)
        .arg(&provider)
        .arg("--auto-confirm")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            cleanup_partial().await;
            return Err(format!("Falha ao iniciar rclone config create: {e}"));
        }
    };

    let output = match tokio::time::timeout(Duration::from_secs(180), child.wait_with_output()).await
    {
        Ok(Ok(res)) => res,
        Ok(Err(e)) => {
            cleanup_partial().await;
            return Err(format!("Erro ao aguardar autorização: {e}"));
        }
        Err(_) => {
            cleanup_partial().await;
            return Err(
                "Tempo esgotado aguardando autorização no navegador. O login não foi concluído e a nuvem não foi adicionada."
                    .to_string(),
            );
        }
    };

    if !output.status.success() {
        cleanup_partial().await;
        let err = String::from_utf8_lossy(&output.stderr);
        let out = String::from_utf8_lossy(&output.stdout);
        let detail = if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            out.trim().to_string()
        };
        return Err(format!(
            "Login não concluído para '{name}': {detail}"
        ));
    }

    // Double-check that a usable token was actually stored before keeping it.
    let dump = config_dump().await;
    if entry_needs_auth(&provider, dump.get(&name)) {
        cleanup_partial().await;
        return Err(format!(
            "O login de '{name}' não foi concluído (sem autorização válida). A nuvem não foi adicionada."
        ));
    }

    Ok(format!("Nuvem '{name}' autorizada e adicionada com sucesso."))
}

pub async fn delete_remote(remote: String) -> Result<String, String> {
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
    let output = command()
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

    let mut child = command()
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
    let output = command()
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

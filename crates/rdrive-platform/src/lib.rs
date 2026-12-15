//! OS integration: environment detection, rclone installation, opening
//! folders/URLs, desktop notifications and autostart.

use rdrive_core::SystemStatus;
use std::process::Stdio;
use tokio::process::Command;

pub fn current_os() -> String {
    std::env::consts::OS.to_string()
}

pub async fn check_system_environment() -> SystemStatus {
    let rclone_version = rdrive_rclone::rclone_version().await;
    let rclone_installed = rclone_version.is_some();

    let fuse_installed = rdrive_mount::mount_backend_available();
    let winfsp_installed = {
        #[cfg(windows)]
        {
            rdrive_mount::mount_backend_available()
        }
        #[cfg(not(windows))]
        {
            false
        }
    };

    let config_path = rdrive_rclone::rclone_config_path()
        .await
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "Desconhecido".to_string());

    SystemStatus {
        rclone_installed,
        rclone_version,
        fuse_installed,
        winfsp_installed,
        mount_backend: rdrive_mount::mount_backend_name().to_string(),
        config_path,
        os: current_os(),
    }
}

/// Opens a folder or URL with the system default application.
pub fn open_path(path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        let is_url = path.starts_with("http://") || path.starts_with("https://");
        let mut cmd = if is_url {
            let mut c = std::process::Command::new("rundll32");
            c.args(["url.dll,FileProtocolHandler", path]);
            c
        } else {
            let mut c = std::process::Command::new("explorer.exe");
            c.arg(path);
            c
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir '{path}': {e}"))
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir '{path}': {e}"))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Falha ao abrir '{path}': {e}"))
    }
}

pub fn notify(title: &str, body: &str) {
    let title = title.to_string();
    let body = body.to_string();
    std::thread::spawn(move || {
        let _ = notify_rust::Notification::new()
            .summary(&title)
            .body(&body)
            .appname("Rdrive")
            .show();
    });
}

/// Enables or disables autostart at login for the current executable.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Executável atual: {e}"))?;
    let exe_str = exe.to_string_lossy().to_string();
    let auto = auto_launch::AutoLaunchBuilder::new()
        .set_app_name("Rdrive")
        .set_app_path(&exe_str)
        .set_args(&["--minimized"])
        .build()
        .map_err(|e| format!("Autostart indisponível: {e}"))?;
    let result = if enabled {
        auto.enable()
    } else {
        auto.disable()
    };
    result.map_err(|e| format!("Falha ao configurar autostart: {e}"))
}

/// Locates the vendored rclone source tree (official rclone + TeraBox
/// backend) shipped with the Rdrive repository.
fn terabox_rclone_source_dir() -> Option<std::path::PathBuf> {
    let is_source = |dir: &std::path::Path| {
        dir.join("go.mod").is_file() && dir.join("backend/terabox/terabox.go").is_file()
    };
    if let Ok(path) = std::env::var("RDRIVE_RCLONE_SRC") {
        let dir = std::path::PathBuf::from(path);
        if is_source(&dir) {
            return Some(dir);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("vendor/rclone-terabox"));
            candidates.push(dir.join("../../vendor/rclone-terabox"));
            candidates.push(dir.join("../vendor/rclone-terabox"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("vendor/rclone-terabox"));
    }
    candidates.push(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/rclone-terabox"),
    );
    candidates.into_iter().find(|dir| is_source(dir))
}

fn go_binary() -> String {
    std::env::var("RDRIVE_GO")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "go".to_string())
}

/// Compiles the vendored TeraBox-capable rclone (official rclone v1.76.1 +
/// the TeraBox backend from PR #8508) using the local Go toolchain and
/// installs the resulting binary into Rdrive's managed bin directory. No
/// third-party prebuilt binaries are downloaded. Once installed,
/// `rdrive_rclone::rclone_bin()` automatically prefers it for every rclone
/// command (mount, explorer, transfers, cache).
pub async fn install_terabox_rclone() -> Result<String, String> {
    let src = terabox_rclone_source_dir().ok_or_else(|| {
        "Código-fonte do rclone TeraBox (vendor/rclone-terabox) não encontrado. \
         Corre o Rdrive a partir do repositório ou define RDRIVE_RCLONE_SRC."
            .to_string()
    })?;
    let go = go_binary();
    let go_version = Command::new(&go)
        .arg("version")
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| {
            format!(
                "Go não encontrado ('{go}'): {e}. Instala o Go 1.26+ (https://go.dev/dl/) \
                 ou define RDRIVE_GO com o caminho do executável."
            )
        })?;
    if !go_version.status.success() {
        return Err("O comando 'go version' falhou; verifica a instalação do Go.".to_string());
    }

    let dest = rdrive_rclone::managed_rclone_path();
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
    }
    let file_name = if cfg!(windows) { "rclone.exe" } else { "rclone" };
    let build_dir = std::env::temp_dir().join(format!(
        "rdrive-rclone-build-{}",
        std::process::id()
    ));
    tokio::fs::create_dir_all(&build_dir)
        .await
        .map_err(|e| format!("Criar {}: {e}", build_dir.display()))?;
    let built = build_dir.join(file_name);

    let ldflags = "-s -X github.com/rclone/rclone/fs.Version=v1.76.1-rdrive-terabox";
    let mut cmd = Command::new(&go);
    cmd.current_dir(&src)
        .arg("build")
        .arg("-trimpath")
        .arg("-ldflags")
        .arg(ldflags)
        .arg("-o")
        .arg(&built);
    if cfg!(windows) {
        cmd.arg("-tags").arg("cmount");
        cmd.env("CGO_ENABLED", "0");
    } else if cfg!(target_os = "macos") {
        cmd.arg("-tags").arg("cmount");
    }
    cmd.arg(".")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Falha ao executar o Go para compilar o rclone TeraBox: {e}"))?;
    if !output.status.success() {
        let _ = tokio::fs::remove_dir_all(&build_dir).await;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        let detail: String = detail
            .chars()
            .rev()
            .take(1200)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(format!("Falha ao compilar o rclone TeraBox: {detail}"));
    }

    let version = Command::new(&built)
        .arg("version")
        .output()
        .await
        .map_err(|e| format!("Falha ao executar o rclone compilado: {e}"))?;
    if !version.status.success() {
        let _ = tokio::fs::remove_dir_all(&build_dir).await;
        return Err("O rclone compilado não arrancou corretamente.".to_string());
    }
    let version_line = String::from_utf8_lossy(&version.stdout)
        .lines()
        .next()
        .unwrap_or("rclone")
        .trim()
        .to_string();
    let providers = Command::new(&built)
        .args(["config", "providers"])
        .output()
        .await
        .map_err(|e| format!("Falha ao validar o backend TeraBox compilado: {e}"))?;
    let has_terabox = serde_json::from_slice::<serde_json::Value>(&providers.stdout)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .map(|arr| {
            arr.iter()
                .any(|p| p.get("Name").and_then(|n| n.as_str()) == Some("terabox"))
        })
        .unwrap_or(false);
    if !has_terabox {
        let _ = tokio::fs::remove_dir_all(&build_dir).await;
        return Err("O binário compilado não contém o backend TeraBox.".to_string());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(
            &built,
            std::fs::Permissions::from_mode(0o755),
        )
        .await;
    }
    if dest.exists() {
        tokio::fs::remove_file(&dest).await.map_err(|e| {
            format!(
                "Substituir {} (feche montagens ativas se estiver em uso): {e}",
                dest.display()
            )
        })?;
    }
    if tokio::fs::rename(&built, &dest).await.is_err() {
        tokio::fs::copy(&built, &dest)
            .await
            .map_err(|e| format!("Instalar {}: {e}", dest.display()))?;
    }
    let _ = tokio::fs::remove_dir_all(&build_dir).await;
    Ok(format!(
        "Suporte TeraBox compilado e instalado ({version_line})."
    ))
}

/// Installs rclone using the native mechanism for each OS.
pub async fn install_rclone() -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        install_rclone_linux().await
    }
    #[cfg(windows)]
    {
        install_rclone_windows().await
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err("Instalação automática do rclone não suportada neste sistema.".to_string())
    }
}

#[cfg(target_os = "linux")]
async fn install_rclone_linux() -> Result<String, String> {
    let script = Command::new("curl")
        .args(["-fsSL", "https://rclone.org/install.sh"])
        .output()
        .await
        .map_err(|e| format!("Falha ao baixar o instalador: {e}"))?;
    if !script.status.success() {
        let err = String::from_utf8_lossy(&script.stderr);
        return Err(format!("Falha ao baixar o instalador: {}", err.trim()));
    }
    let script_path = std::env::temp_dir().join("rclone-install.sh");
    std::fs::write(&script_path, &script.stdout)
        .map_err(|e| format!("Falha ao salvar o instalador: {e}"))?;

    let output = Command::new("pkexec")
        .arg("bash")
        .arg(&script_path)
        .output()
        .await
        .map_err(|e| format!("Falha ao executar o instalador com privilégios elevados: {e}. Instale o pkexec (polkit) ou instale manualmente."))?;
    let _ = std::fs::remove_file(&script_path);

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        if err.contains("Request dismissed") || err.contains("Not authorized") {
            return Err("Instalação cancelada: autorização de administrador negada.".to_string());
        }
        return Err(format!("Falha ao instalar o rclone: {}", err.trim()));
    }
    Ok("rclone instalado com sucesso.".to_string())
}

#[cfg(windows)]
async fn install_rclone_windows() -> Result<String, String> {
    let output = Command::new("winget")
        .args([
            "install",
            "--id",
            "Rclone.Rclone",
            "-e",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--silent",
        ])
        .output()
        .await
        .map_err(|e| {
            format!(
                "winget indisponível ({e}). Instale o rclone manualmente em https://rclone.org/downloads/ e adicione-o ao PATH."
            )
        })?;

    if output.status.success() {
        Ok("rclone instalado com sucesso via winget.".to_string())
    } else {
        let err = String::from_utf8_lossy(&output.stderr);
        let out = String::from_utf8_lossy(&output.stdout);
        Err(format!(
            "Falha ao instalar via winget: {}",
            if err.trim().is_empty() { out.trim() } else { err.trim() }
        ))
    }
}

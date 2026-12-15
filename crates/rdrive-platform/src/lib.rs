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

/// Downloads and installs the TeraBox-capable rclone build (bclone fork,
/// which bundles the unofficial `terabox` backend) into Rdrive's managed bin
/// directory. Once installed, `rdrive_rclone::rclone_bin()` automatically
/// prefers it for every rclone command (mount, explorer, transfers, cache).
pub async fn install_terabox_rclone() -> Result<String, String> {
    let asset = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows-amd64.zip",
        ("windows", "aarch64") => "windows-arm64.zip",
        ("linux", "x86_64") => "linux-amd64.zip",
        ("linux", "aarch64") => "linux-arm64.zip",
        ("macos", "x86_64") => "osx-amd64.zip",
        ("macos", "aarch64") => "osx-arm64.zip",
        (os, arch) => {
            return Err(format!(
                "Sem binário TeraBox para {os}/{arch}."
            ))
        }
    };
    let api = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "30",
            "-H",
            "User-Agent: rdrive",
            "https://api.github.com/repos/BenjiThatFoxGuy/bclone/releases/latest",
        ])
        .output()
        .await
        .map_err(|e| format!("Falha ao consultar releases do rclone TeraBox: {e}"))?;
    if !api.status.success() {
        return Err(
            "Não foi possível consultar a última versão do rclone com TeraBox (GitHub)."
                .to_string(),
        );
    }
    let info: serde_json::Value = serde_json::from_slice(&api.stdout)
        .map_err(|e| format!("Resposta inválida do GitHub: {e}"))?;
    let tag = info
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Não foi possível obter a versão do rclone TeraBox.".to_string())?;
    let url = format!(
        "https://github.com/BenjiThatFoxGuy/bclone/releases/download/{tag}/bclone-{tag}-{asset}"
    );
    let zip_path = std::env::temp_dir().join("rdrive-terabox-rclone.zip");
    let output = Command::new("curl")
        .args([
            "-fL",
            "--retry",
            "3",
            "--max-time",
            "600",
            "-H",
            "User-Agent: rdrive",
            "-o",
            &zip_path.to_string_lossy(),
            &url,
        ])
        .output()
        .await
        .map_err(|e| format!("Falha ao descarregar o rclone TeraBox: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "Falha ao descarregar o rclone TeraBox de {url}."
        ));
    }

    let dest = rdrive_rclone::managed_rclone_path();
    let dest_for_extract = dest.clone();
    let zip_for_extract = zip_path.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        if let Some(parent) = dest_for_extract.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
        }
        let file = std::fs::File::open(&zip_for_extract)
            .map_err(|e| format!("Abrir zip do rclone TeraBox: {e}"))?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| format!("Zip do rclone TeraBox inválido: {e}"))?;
        let mut extracted = false;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| format!("Ler zip do rclone TeraBox: {e}"))?;
            let name = entry.name().to_string();
            let lower = name.to_lowercase();
            if lower.ends_with('/') {
                continue;
            }
            let base = lower.rsplit('/').next().unwrap_or(&lower);
            if matches!(base, "bclone.exe" | "rclone.exe" | "bclone" | "rclone") {
                let mut out = std::fs::File::create(&dest_for_extract).map_err(|e| {
                    format!(
                        "Criar {} (feche montagens ativas se estiver em uso): {e}",
                        dest_for_extract.display()
                    )
                })?;
                std::io::copy(&mut entry, &mut out)
                    .map_err(|e| format!("Extrair rclone TeraBox: {e}"))?;
                extracted = true;
                break;
            }
        }
        if !extracted {
            return Err("Executável do rclone não encontrado no zip.".to_string());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                &dest_for_extract,
                std::fs::Permissions::from_mode(0o755),
            );
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Falha ao extrair rclone TeraBox: {e}"))??;
    let _ = std::fs::remove_file(&zip_path);

    // Validate what we downloaded.
    let version = Command::new(&dest)
        .arg("version")
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone TeraBox: {e}"))?;
    if !version.status.success() {
        return Err("O rclone TeraBox descarregado não arrancou corretamente.".to_string());
    }
    let version_line = String::from_utf8_lossy(&version.stdout)
        .lines()
        .next()
        .unwrap_or("rclone")
        .trim()
        .to_string();
    let providers = Command::new(&dest)
        .args(["config", "providers"])
        .output()
        .await
        .map_err(|e| format!("Falha ao validar backend TeraBox: {e}"))?;
    let has_terabox = serde_json::from_slice::<serde_json::Value>(&providers.stdout)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .map(|arr| {
            arr.iter()
                .any(|p| p.get("Name").and_then(|n| n.as_str()) == Some("terabox"))
        })
        .unwrap_or(false);
    if !has_terabox {
        return Err("O binário descarregado não contém o backend TeraBox.".to_string());
    }
    Ok(format!(
        "Suporte TeraBox instalado ({version_line})."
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

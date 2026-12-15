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

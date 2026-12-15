use std::path::{Path, PathBuf};

pub fn mount_backend_available() -> bool {
    winfsp_installed()
}

pub fn mount_backend_name() -> &'static str {
    "WinFsp"
}

pub fn requirements_hint() -> &'static str {
    "Instale o WinFsp (https://winfsp.dev) para montar nuvens como discos no Windows."
}

pub fn winfsp_installed() -> bool {
    let candidates = [
        r"C:\Program Files (x86)\WinFsp",
        r"C:\Program Files\WinFsp",
    ];
    if candidates.iter().any(|p| Path::new(p).join("bin").exists()) {
        return true;
    }
    if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
        if Path::new(&pf).join("WinFsp").exists() {
            return true;
        }
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        if Path::new(&pf).join("WinFsp").exists() {
            return true;
        }
    }
    false
}

/// Picks a free drive letter (Z down to M) for the mount.
pub fn default_mount_point(_remote: &str) -> Result<PathBuf, String> {
    for letter in (b'M'..=b'Z').rev() {
        let candidate = format!("{}:", letter as char);
        if !Path::new(&format!("{candidate}\\")).exists() {
            return Ok(PathBuf::from(candidate));
        }
    }
    let home = dirs::home_dir().ok_or("Não foi possível identificar a pasta Home do usuário")?;
    Ok(home.join("Rdrive").join(_remote))
}

fn is_drive_letter(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.len() == 2 && s.ends_with(':') && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

pub fn prepare_mount_point(mount_dir: &Path) -> Result<(), String> {
    if is_drive_letter(mount_dir) {
        return Ok(());
    }
    if !mount_dir.exists() {
        std::fs::create_dir_all(mount_dir)
            .map_err(|e| format!("Não foi possível criar diretório de montagem: {e}"))?;
    }
    Ok(())
}

pub fn unmount(_mount_point: &Path, pid: u32) {
    if crate::process_alive(pid) {
        crate::kill_pid(pid);
    }
    // Give WinFsp a moment to release the drive letter.
    std::thread::sleep(std::time::Duration::from_millis(250));
    if crate::process_alive(pid) {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F", "/T"])
            .output();
    }
}

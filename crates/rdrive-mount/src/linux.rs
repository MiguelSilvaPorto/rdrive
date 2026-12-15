use std::path::{Path, PathBuf};
use std::process::Command;

pub fn mount_backend_available() -> bool {
    find_in_path("fusermount3") || find_in_path("fusermount")
}

pub fn mount_backend_name() -> &'static str {
    "FUSE"
}

pub fn requirements_hint() -> &'static str {
    "Certifique-se de ter o fuse3/fusermount instalado (ex.: sudo apt install fuse3)."
}

fn find_in_path(bin: &str) -> bool {
    let Ok(paths) = std::env::var("PATH") else {
        return false;
    };
    std::env::split_paths(&paths).any(|dir| {
        let candidate = dir.join(bin);
        candidate.is_file()
    })
}

pub fn default_mount_point(remote: &str) -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or("Não foi possível identificar a pasta Home do usuário")?;
    Ok(home.join("Rdrive").join(remote))
}

pub fn prepare_mount_point(mount_dir: &Path) -> Result<(), String> {
    if !mount_dir.exists() {
        std::fs::create_dir_all(mount_dir)
            .map_err(|e| format!("Não foi possível criar diretório de montagem: {e}"))?;
    }
    Ok(())
}

pub fn unmount(mount_point: &Path, pid: u32, _network_mode: bool) {
    let mount_str = mount_point.to_string_lossy().to_string();
    let _ = Command::new("fusermount3")
        .arg("-u")
        .arg(&mount_str)
        .output()
        .or_else(|_| Command::new("fusermount").arg("-u").arg(&mount_str).output());
    if crate::process_alive(pid) {
        crate::kill_pid(pid);
    }
}

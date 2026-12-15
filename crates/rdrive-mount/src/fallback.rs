use std::path::{Path, PathBuf};

pub fn mount_backend_available() -> bool {
    false
}

pub fn mount_backend_name() -> &'static str {
    "unsupported"
}

pub fn requirements_hint() -> &'static str {
    "Este sistema operacional não é suportado para montagem."
}

pub fn default_mount_point(_remote: &str) -> Result<PathBuf, String> {
    Err("Sistema operacional não suportado para montagem.".to_string())
}

pub fn prepare_mount_point(_mount_dir: &Path) -> Result<(), String> {
    Err("Sistema operacional não suportado para montagem.".to_string())
}

pub fn unmount(_mount_point: &Path, pid: u32, _network_mode: bool) {
    if crate::process_alive(pid) {
        crate::kill_pid(pid);
    }
}

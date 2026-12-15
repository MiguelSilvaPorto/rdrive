use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "shell32")]
extern "system" {
    fn SHChangeNotify(
        event_id: i32,
        flags: u32,
        item1: *const std::ffi::c_void,
        item2: *const std::ffi::c_void,
    );
}

fn refresh_explorer() {
    // SHCNE_ASSOCCHANGED: ask Explorer to refresh drive/network listings.
    unsafe {
        SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
    }
}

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

fn drive_letter_of(path: &Path) -> Option<String> {
    if !is_drive_letter(path) {
        return None;
    }
    let s = path.to_string_lossy();
    Some(format!("{}:", s.chars().next()?.to_ascii_uppercase()))
}

fn delete_network_mapping(letter: &str) {
    let _ = Command::new("net")
        .args(["use", letter, "/delete", "/y"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

pub fn prepare_mount_point(mount_dir: &Path) -> Result<(), String> {
    if let Some(letter) = drive_letter_of(mount_dir) {
        // Clean any stale/disconnected network mapping on this letter from an
        // earlier crashed network-mode mount, so Explorer does not keep
        // showing a ghost "network location" with a red X.
        let probe = format!("{letter}\\");
        if !Path::new(&probe).exists() {
            delete_network_mapping(&letter);
        }
        return Ok(());
    }
    if !mount_dir.exists() {
        std::fs::create_dir_all(mount_dir)
            .map_err(|e| format!("Não foi possível criar diretório de montagem: {e}"))?;
    }
    Ok(())
}

pub fn unmount(mount_point: &Path, pid: u32, network_mode: bool) {
    if crate::process_alive(pid) {
        crate::kill_pid(pid);
    }
    // Give WinFsp a moment to release the drive letter.
    std::thread::sleep(std::time::Duration::from_millis(250));
    if crate::process_alive(pid) {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F", "/T"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    if network_mode {
        if let Some(letter) = drive_letter_of(mount_point) {
            // Remove the remembered network mapping so Explorer drops the
            // disconnected "network location" entry and the letter is clean
            // for a future local-disk or network mount.
            delete_network_mapping(&letter);
        }
    }
    // Wait (bounded) until the drive letter is released so an immediate
    // remount of the same letter does not fail.
    if let Some(letter) = drive_letter_of(mount_point) {
        let probe = format!("{letter}\\");
        for _ in 0..30 {
            if !Path::new(&probe).exists() && !crate::process_alive(pid) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    refresh_explorer();
}

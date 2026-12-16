//! Mount management (`rclone mount`) with per-OS behaviour isolated in
//! `linux.rs` / `windows.rs`.
//!
//! - Linux: FUSE mount at `~/Rdrive/<remote>`, unmount via fusermount.
//! - Windows: WinFsp mount on a free drive letter, unmount by terminating the
//!   rclone process.

use rdrive_cache::VfsCacheConfig;
use rdrive_core::{MountSettings, RemoteDrive};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use sysinfo::{Pid, ProcessesToUpdate, System};
use tokio::process::Command;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod imp;
#[cfg(windows)]
#[path = "windows.rs"]
mod imp;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "fallback.rs"]
mod imp;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActiveMount {
    pub remote: String,
    pub mount_point: PathBuf,
    pub pid: u32,
    pub settings: MountSettings,
}

/// Tracks active mounts and persists them to `<config_dir>/rdrive/mounts.json`
/// so a restarted process (including a dev hot-swap) adopts still-running
/// rclone mount processes instead of losing track of them.
pub struct MountManager {
    inner: Mutex<HashMap<String, ActiveMount>>,
    state_path: PathBuf,
    /// Remotes whose mount processes were adopted from a previous app process
    /// (restart or dev hot-swap) rather than started by this instance.
    adopted: Mutex<HashSet<String>>,
}

impl Default for MountManager {
    fn default() -> Self {
        Self::new()
    }
}

fn mount_state_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive")
        .join("mounts.json")
}

pub fn process_alive(pid: u32) -> bool {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    sys.process(Pid::from_u32(pid)).is_some()
}

pub fn kill_pid(pid: u32) {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    if let Some(proc) = sys.process(Pid::from_u32(pid)) {
        let _ = proc.kill();
    }
}

/// Whether the OS mount backend is installed (fusermount on Linux, WinFsp on
/// Windows).
pub fn mount_backend_available() -> bool {
    imp::mount_backend_available()
}

pub fn mount_backend_name() -> &'static str {
    imp::mount_backend_name()
}

pub fn mount_requirements_hint() -> &'static str {
    imp::requirements_hint()
}

impl MountManager {
    pub fn new() -> Self {
        let state_path = mount_state_path();
        let mut map = HashMap::new();
        let mut adopted = HashSet::new();
        if let Ok(content) = std::fs::read_to_string(&state_path) {
            if let Ok(list) = serde_json::from_str::<Vec<ActiveMount>>(&content) {
                for entry in list {
                    if process_alive(entry.pid) {
                        adopted.insert(entry.remote.clone());
                        map.insert(entry.remote.clone(), entry);
                    }
                }
            }
        }
        Self {
            inner: Mutex::new(map),
            state_path,
            adopted: Mutex::new(adopted),
        }
    }

    /// Returns and clears the list of mounts adopted from a previous process.
    pub fn take_adopted(&self) -> Vec<String> {
        let mut set = self.adopted.lock().unwrap();
        let list: Vec<String> = set.drain().collect();
        list
    }

    fn persist_locked(state_path: &Path, map: &HashMap<String, ActiveMount>) {
        if let Some(parent) = state_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let list: Vec<&ActiveMount> = map.values().collect();
        if let Ok(json) = serde_json::to_string_pretty(&list) {
            let _ = std::fs::write(state_path, json);
        }
    }

    fn prune_dead(&self, map: &mut HashMap<String, ActiveMount>) {
        let before = map.len();
        map.retain(|_, entry| process_alive(entry.pid));
        if map.len() != before {
            Self::persist_locked(&self.state_path, map);
        }
    }

    /// Returns the mount point if the remote is currently mounted and alive.
    pub fn mount_point(&self, remote: &str) -> Option<PathBuf> {
        let mut map = self.inner.lock().unwrap();
        if let Some(entry) = map.get(remote) {
            if process_alive(entry.pid) {
                return Some(entry.mount_point.clone());
            }
            map.remove(remote);
        }
        None
    }

    pub fn active_remotes(&self) -> Vec<String> {
        let mut map = self.inner.lock().unwrap();
        self.prune_dead(&mut map);
        map.keys().cloned().collect()
    }

    pub fn active_mounts(&self) -> Vec<ActiveMount> {
        let mut map = self.inner.lock().unwrap();
        self.prune_dead(&mut map);
        map.values().cloned().collect()
    }

    /// Fills `is_mounted`/`mount_point`/`pid` on remote entries and drops dead
    /// entries (so a crashed mount shows as unmounted).
    pub fn enrich(&self, remotes: &mut [RemoteDrive]) {
        let mut map = self.inner.lock().unwrap();
        self.prune_dead(&mut map);
        for remote in remotes.iter_mut() {
            if let Some(entry) = map.get(&remote.name) {
                remote.is_mounted = true;
                remote.mount_point = Some(entry.mount_point.to_string_lossy().to_string());
                remote.pid = Some(entry.pid);
            } else {
                remote.is_mounted = false;
                remote.mount_point = None;
                remote.pid = None;
            }
        }
    }

    pub async fn mount(
        &self,
        remote: &str,
        settings: &MountSettings,
        vfs: &VfsCacheConfig,
    ) -> Result<String, String> {
        let mount_dir = match settings
            .custom_mount_point
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            Some(custom) => PathBuf::from(custom),
            None => imp::default_mount_point(remote)?,
        };

        // Already mounted and alive?
        {
            let mut map = self.inner.lock().unwrap();
            if let Some(entry) = map.get(remote) {
                if process_alive(entry.pid) {
                    return Ok(format!(
                        "Remote '{remote}' já está montado em {}.",
                        entry.mount_point.to_string_lossy()
                    ));
                }
                map.remove(remote);
                Self::persist_locked(&self.state_path, &map);
            }
        }

        imp::prepare_mount_point(&mount_dir)?;

        if let Some(dir) = &vfs.cache_dir {
            if !dir.trim().is_empty() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("Não foi possível criar a pasta de cache '{dir}': {e}"))?;
            }
        }

        let mut cmd = Command::new(rdrive_rclone::rclone_bin());
        cmd.kill_on_drop(false);
        rdrive_rclone::apply_config(&mut cmd);
        cmd.args(build_mount_args(
            remote, &mount_dir, settings, vfs,
        ));
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        let child = cmd
            .spawn()
            .map_err(|e| format!("Falha ao iniciar processo rclone mount: {e}"))?;
        let pid = child.id().ok_or("Não foi possível obter o PID do processo")?;

        // Give rclone a moment to fail fast (missing backend, bad remote...).
        tokio::time::sleep(tokio::time::Duration::from_millis(900)).await;
        if !process_alive(pid) {
            let stderr = match child.wait_with_output().await {
                Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
                Err(_) => String::new(),
            };
            let hint = mount_requirements_hint();
            return Err(if stderr.is_empty() {
                format!("O rclone mount falhou ao iniciar para '{remote}'. {hint}")
            } else {
                format!("O rclone mount falhou ao iniciar para '{remote}': {stderr}")
            });
        }

        let mount_str = mount_dir.to_string_lossy().to_string();
        {
            let mut map = self.inner.lock().unwrap();
            map.insert(
                remote.to_string(),
                ActiveMount {
                    remote: remote.to_string(),
                    mount_point: mount_dir,
                    pid,
                    settings: settings.clone(),
                },
            );
            Self::persist_locked(&self.state_path, &map);
        }
        Ok(format!("Montado com sucesso em {mount_str}"))
    }

    pub async fn unmount(&self, remote: &str) -> Result<String, String> {
        let entry = {
            let mut map = self.inner.lock().unwrap();
            let removed = map.remove(remote);
            if removed.is_some() {
                Self::persist_locked(&self.state_path, &map);
            }
            removed
        };
        let Some(entry) = entry else {
            return Err(format!("Drive '{remote}' não consta como montado."));
        };
        let remote_owned = remote.to_string();
        let network_mode = entry.settings.network_mode;
        tokio::task::spawn_blocking(move || {
            imp::unmount(&entry.mount_point, entry.pid, network_mode)
        })
        .await
        .map_err(|e| format!("Falha ao desmontar: {e}"))?;
        Ok(format!("Drive '{remote_owned}' desmontado com sucesso."))
    }

    /// Unmounts everything (called on app exit).
    pub async fn unmount_all(&self) {
        let entries: Vec<ActiveMount> = {
            let mut map = self.inner.lock().unwrap();
            let drained: Vec<ActiveMount> = map.drain().map(|(_, v)| v).collect();
            Self::persist_locked(&self.state_path, &map);
            drained
        };
        if entries.is_empty() {
            return;
        }
        let _ = tokio::task::spawn_blocking(move || {
            for entry in entries {
                imp::unmount(
                    &entry.mount_point,
                    entry.pid,
                    entry.settings.network_mode,
                );
            }
        })
        .await;
    }

    /// Keeps remotes with `keep_mounted` mounted (self-healing). Returns the
    /// list of remount attempts that succeeded/failed.
    pub async fn heal(
        &self,
        desired: &[(String, MountSettings)],
        vfs: &VfsCacheConfig,
    ) -> Vec<(String, Result<String, String>)> {
        let mut results = Vec::new();
        for (remote, settings) in desired {
            if !settings.keep_mounted {
                continue;
            }
            if self.mount_point(remote).is_some() {
                continue;
            }
            let res = self.mount(remote, settings, vfs).await;
            if res.is_ok() {
                tracing::info!("Auto-remontagem de '{remote}' concluída.");
                results.push((remote.clone(), res));
            }
        }
        results
    }
}

/// Builds the rclone mount arguments shared by all platforms.
pub fn build_mount_args(
    remote: &str,
    mount_dir: &Path,
    settings: &MountSettings,
    vfs: &VfsCacheConfig,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "mount".into(),
        format!("{remote}:"),
        mount_dir.to_string_lossy().to_string(),
        "--vfs-cache-mode".into(),
        vfs.effective_mode().to_string(),
        "--vfs-cache-max-age".into(),
        vfs.effective_max_age().to_string(),
        "--buffer-size".into(),
        "64M".into(),
        "--vfs-read-chunk-size".into(),
        "32M".into(),
        "--vfs-read-chunk-size-limit".into(),
        "512M".into(),
        "--dir-cache-time".into(),
        "1h".into(),
        "--attr-timeout".into(),
        "1h".into(),
        "--vfs-cache-poll-interval".into(),
        "30s".into(),
        "--vfs-fast-fingerprint".into(),
        "--no-checksum".into(),
    ];

    if settings.read_only {
        args.push("--read-only".into());
    }
    if let Some(gb) = vfs.max_size_gb {
        if gb > 0.0 {
            args.push("--vfs-cache-max-size".into());
            args.push(format!("{gb}G"));
        }
    }
    if let Some(dir) = settings
        .cache_dir
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        args.push("--cache-dir".into());
        args.push(dir.to_string());
    }
    if let Some(mbps) = settings.bwlimit_mbps {
        if mbps > 0.0 {
            args.push("--bwlimit".into());
            args.push(format!("{mbps}M"));
        }
    }
    if cfg!(windows) {
        let drive_letter = is_windows_drive_letter(mount_dir);
        let network = settings.network_mode && drive_letter;
        if network {
            args.push("--network-mode".into());
        }
        let vol = settings
            .volname
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                // Friendlier default UNC share for network mounts, e.g.
                // \\Rdrive\gdrive instead of \\server\gdrive.
                if network {
                    Some(format!(r"\\Rdrive\{remote}"))
                } else {
                    None
                }
            });
        if let Some(vol) = vol {
            args.push("--volname".into());
            args.push(vol);
        }
    }
    args
}

fn is_windows_drive_letter(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    trimmed.len() == 2
        && trimmed.ends_with(':')
        && trimmed.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_args_include_vfs_cache_settings() {
        let settings = MountSettings {
            read_only: true,
            bwlimit_mbps: Some(5.0),
            ..Default::default()
        };
        let vfs = VfsCacheConfig {
            mode: "writes".into(),
            max_size_gb: Some(10.0),
            ..Default::default()
        };
        let args = build_mount_args("gdrive", Path::new("/tmp/m"), &settings, &vfs);
        assert!(args.contains(&"writes".to_string()));
        assert!(args.contains(&"10G".to_string()));
        assert!(args.contains(&"--read-only".to_string()));
        assert!(args.contains(&"5M".to_string()));
    }

    #[cfg(windows)]
    #[test]
    fn windows_network_mode_and_volume_name() {
        let settings = MountSettings {
            network_mode: true,
            volname: Some("Rdrive Cloud".into()),
            ..Default::default()
        };
        let vfs = VfsCacheConfig::default();
        let args = build_mount_args("gdrive", Path::new("Z:"), &settings, &vfs);
        assert!(args.contains(&"--network-mode".to_string()));
        assert!(args.contains(&"--volname".to_string()));
        assert!(args.contains(&"Rdrive Cloud".to_string()));

        let default_vol = MountSettings {
            network_mode: true,
            volname: None,
            ..Default::default()
        };
        let default_args = build_mount_args("gdrive", Path::new("Z:"), &default_vol, &vfs);
        assert!(default_args.contains(&r"\\Rdrive\gdrive".to_string()));

        // Network mode is only valid on drive letters, not directory mounts.
        let dir_args = build_mount_args("gdrive", Path::new(r"C:\mnt"), &settings, &vfs);
        assert!(!dir_args.contains(&"--network-mode".to_string()));
    }
}

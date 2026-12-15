//! rclone VFS cache management: configuration, on-disk inspection and safe
//! clearing.
//!
//! rclone stores its VFS cache under `<cache-dir>/vfs/<remote>/...` and
//! metadata under `<cache-dir>/vfsMeta/<remote>/...`. Only this module knows
//! that layout; the rest of the app talks to it through `rdrive-cache`.

use chrono::Utc;
use rdrive_core::{RemoteCacheUsage, RdriveError, RdriveResult, VfsCacheInfo};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VfsCacheConfig {
    /// Custom `--cache-dir`. `None` uses rclone's default cache root.
    pub cache_dir: Option<String>,
    /// off | minimal | writes | full
    pub mode: String,
    pub max_size_gb: Option<f64>,
    pub max_age: String,
}

impl Default for VfsCacheConfig {
    fn default() -> Self {
        Self {
            cache_dir: None,
            mode: "full".to_string(),
            max_size_gb: None,
            max_age: "24h".to_string(),
        }
    }
}

impl VfsCacheConfig {
    pub fn default_root() -> PathBuf {
        dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("rclone")
    }

    pub fn effective_dir(&self) -> PathBuf {
        match &self.cache_dir {
            Some(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
            _ => Self::default_root(),
        }
    }

    pub fn effective_mode(&self) -> &str {
        if self.mode.trim().is_empty() {
            "full"
        } else {
            self.mode.as_str()
        }
    }

    pub fn effective_max_age(&self) -> &str {
        if self.max_age.trim().is_empty() {
            "24h"
        } else {
            self.max_age.as_str()
        }
    }
}

/// Walks the rclone cache directory (read-only) and reports what is actually
/// cached on disk, per remote.
pub fn scan_vfs(config: &VfsCacheConfig) -> VfsCacheInfo {
    let root = config.effective_dir();
    let mut total_bytes = 0u64;
    let mut file_count = 0u64;
    let mut usage: std::collections::BTreeMap<String, (u64, u64)> = Default::default();

    for sub in ["vfs", "vfsMeta"] {
        let base = root.join(sub);
        let Ok(remotes) = std::fs::read_dir(&base) else {
            continue;
        };
        for remote_dir in remotes.flatten() {
            let path = remote_dir.path();
            if !path.is_dir() {
                continue;
            }
            let remote = remote_dir.file_name().to_string_lossy().to_string();
            let (bytes, files) = dir_stats(&path);
            total_bytes += bytes;
            file_count += files;
            let entry = usage.entry(remote).or_insert((0, 0));
            entry.0 += bytes;
            entry.1 += files;
        }
    }

    VfsCacheInfo {
        path: root.to_string_lossy().to_string(),
        total_bytes,
        file_count,
        remotes: usage
            .into_iter()
            .map(|(remote, (bytes, files))| RemoteCacheUsage {
                remote,
                bytes,
                files,
            })
            .collect(),
        scanned_at: Utc::now().to_rfc3339(),
        configured_max_gb: config.max_size_gb,
        configured_mode: config.effective_mode().to_string(),
    }
}

fn dir_stats(path: &Path) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            let (b, f) = dir_stats(&entry.path());
            bytes += b;
            files += f;
        } else {
            bytes += meta.len();
            files += 1;
        }
    }
    (bytes, files)
}

/// Removes rclone VFS cache files for one remote, or everything when `remote`
/// is `None`. Caller must ensure the affected remotes are not mounted.
pub fn clear_vfs_dir(root: &Path, remote: Option<&str>) -> RdriveResult<()> {
    let mut removed_any = false;
    for sub in ["vfs", "vfsMeta"] {
        let base = root.join(sub);
        if !base.exists() {
            continue;
        }
        match remote {
            Some(remote) => {
                let target = base.join(remote);
                if target.exists() {
                    std::fs::remove_dir_all(&target).map_err(|e| {
                        RdriveError::msg(format!(
                            "Falha ao limpar '{}': {e}",
                            target.to_string_lossy()
                        ))
                    })?;
                    removed_any = true;
                }
            }
            None => {
                let Ok(entries) = std::fs::read_dir(&base) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let result = if path.is_dir() {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_file(&path)
                    };
                    result.map_err(|e| {
                        RdriveError::msg(format!(
                            "Falha ao limpar '{}': {e}",
                            path.to_string_lossy()
                        ))
                    })?;
                    removed_any = true;
                }
            }
        }
    }
    let _ = removed_any;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_clear_single_remote() {
        let dir = std::env::temp_dir().join(format!("rdrive-vfs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vfs").join("gdrive").join("a")).unwrap();
        std::fs::create_dir_all(dir.join("vfsMeta").join("gdrive")).unwrap();
        std::fs::create_dir_all(dir.join("vfs").join("onedrive")).unwrap();
        std::fs::write(dir.join("vfs").join("gdrive").join("a").join("f.bin"), b"12345").unwrap();
        std::fs::write(dir.join("vfs").join("onedrive").join("g.bin"), b"123").unwrap();

        let config = VfsCacheConfig {
            cache_dir: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        };
        let info = scan_vfs(&config);
        assert_eq!(info.total_bytes, 8);
        assert_eq!(info.file_count, 2);
        assert_eq!(info.remotes.len(), 2);

        clear_vfs_dir(&config.effective_dir(), Some("gdrive")).unwrap();
        let info = scan_vfs(&config);
        assert_eq!(info.total_bytes, 3);
        assert_eq!(info.remotes.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

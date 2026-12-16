use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Environment
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SystemStatus {
    pub rclone_installed: bool,
    pub rclone_version: Option<String>,
    /// Linux: fusermount3/fusermount. Windows: WinFsp.
    pub fuse_installed: bool,
    pub winfsp_installed: bool,
    pub mount_backend: String,
    pub config_path: String,
    pub os: String,
}

// ---------------------------------------------------------------------------
// Remotes / providers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RemoteDrive {
    pub name: String,
    pub r#type: String,
    pub is_mounted: bool,
    pub mount_point: Option<String>,
    pub pid: Option<u32>,
    /// Remote whose config exists but is not usable yet: OAuth login never
    /// completed (no token) or required configuration fields are missing.
    #[serde(default)]
    pub needs_auth: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProviderOption {
    pub name: String,
    pub help: String,
    #[serde(default)]
    pub is_password: bool,
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub required: bool,
}

impl ProviderOption {
    pub fn label(&self) -> String {
        let mut words = Vec::new();
        for raw in self.name.split('_').filter(|w| !w.is_empty()) {
            let upper = match raw.to_ascii_lowercase().as_str() {
                "id" => "ID".to_string(),
                "url" => "URL".to_string(),
                "api" => "API".to_string(),
                "s3" => "S3".to_string(),
                "oauth" => "OAuth".to_string(),
                _ => {
                    let mut chars = raw.chars();
                    match chars.next() {
                        Some(first) => {
                            first.to_uppercase().collect::<String>() + chars.as_str()
                        }
                        None => String::new(),
                    }
                }
            };
            words.push(upper);
        }
        words.join(" ")
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CloudProvider {
    pub id: String,
    pub label: String,
    /// Provider uses an OAuth flow opened in the browser (`token` option).
    #[serde(default)]
    pub oauth: bool,
    /// Required/common configuration fields (non-OAuth backends such as
    /// WebDAV, SFTP, Crypt, Mega, TeraBox, ...).
    #[serde(default)]
    pub options: Vec<ProviderOption>,
    /// False for providers that need an extra rclone build/add-on not yet
    /// installed (e.g. TeraBox).
    #[serde(default = "default_true")]
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RemoteAbout {
    pub total: Option<i64>,
    pub used: Option<i64>,
    pub free: Option<i64>,
}

// ---------------------------------------------------------------------------
// Mount settings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MountSettings {
    pub custom_mount_point: Option<String>,
    pub vfs_cache_mode: String,
    pub read_only: bool,
    pub vfs_cache_max_size_gb: Option<f64>,
    pub cache_dir: Option<String>,
    pub bwlimit_mbps: Option<f64>,
    pub keep_mounted: bool,
    /// Windows: mount as a network drive (`--network-mode`) instead of a
    /// fixed local disk (which reports a fake 5 GB capacity).
    pub network_mode: bool,
    /// Custom volume label (Windows/macOS `--volname`).
    pub volname: Option<String>,
}

impl Default for MountSettings {
    fn default() -> Self {
        Self {
            custom_mount_point: None,
            vfs_cache_mode: "full".to_string(),
            read_only: false,
            vfs_cache_max_size_gb: None,
            cache_dir: None,
            bwlimit_mbps: None,
            keep_mounted: false,
            network_mode: true,
            volname: None,
        }
    }
}

// ---------------------------------------------------------------------------
// App settings / theme
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemePreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Claro",
            Self::Dark => "Escuro",
            Self::System => "Sistema",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: ThemePreference,
    pub onboarding_done: bool,
    pub tray_speed: bool,
    pub autostart: bool,
    pub mount_settings: HashMap<String, MountSettings>,
    pub build_redirect: crate::build_redirect::BuildRedirectSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            onboarding_done: false,
            tray_speed: false,
            autostart: false,
            mount_settings: HashMap::new(),
            build_redirect: Default::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// Explorer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CloudCategory {
    #[default]
    MyDrive,
    Shared,
    SharedWithMe,
    Recent,
    Starred,
    Trash,
}

impl CloudCategory {
    pub const ALL: [CloudCategory; 6] = [
        Self::MyDrive,
        Self::Shared,
        Self::SharedWithMe,
        Self::Recent,
        Self::Starred,
        Self::Trash,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MyDrive => "mydrive",
            Self::Shared => "shared",
            Self::SharedWithMe => "shared_with_me",
            Self::Recent => "recent",
            Self::Starred => "starred",
            Self::Trash => "trash",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MyDrive => "Meu Drive",
            Self::Shared => "Drives partilhados",
            Self::SharedWithMe => "Partilhados comigo",
            Self::Recent => "Recentes",
            Self::Starred => "Com estrela",
            Self::Trash => "Lixeira",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "shared" => Self::Shared,
            "shared_with_me" => Self::SharedWithMe,
            "recent" => Self::Recent,
            "starred" => Self::Starred,
            "trash" => Self::Trash,
            _ => Self::MyDrive,
        }
    }
}

/// Matches `rclone lsjson` output fields.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CloudEntry {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Path", default)]
    pub path: String,
    #[serde(rename = "Size", default)]
    pub size: i64,
    #[serde(rename = "IsDir", default)]
    pub is_dir: bool,
    #[serde(rename = "ModTime", default)]
    pub mod_time: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SharedDriveEntry {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FilePreview {
    pub name: String,
    pub is_text: bool,
    pub content: Option<String>,
    pub size: i64,
}

/// One entry in the storage usage breakdown (folder size or file size).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StorageUsageItem {
    pub name: String,
    /// Path relative to the remote root.
    pub path: String,
    pub is_dir: bool,
    pub bytes: Option<u64>,
    /// True while a folder's total size is still being calculated.
    pub pending: bool,
    /// True when the size came from the metadata cache.
    #[serde(default)]
    pub from_cache: bool,
}

// ---------------------------------------------------------------------------
// Transfers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TransferStatus {
    Running,
    Paused,
    Interrupted,
    Completed,
    Failed,
}

impl TransferStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Running => "Em curso",
            Self::Paused => "Pausada",
            Self::Interrupted => "Interrompida",
            Self::Completed => "Concluída",
            Self::Failed => "Falhou",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferJob {
    pub id: String,
    pub remote: String,
    /// "upload" | "download"
    pub direction: String,
    pub source: String,
    pub dest: String,
    pub status: TransferStatus,
    pub progress_pct: f32,
    pub bytes_done: String,
    pub bytes_total: String,
    pub speed: String,
    pub eta: String,
    pub error: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// Cloud speed test
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeedTestOptions {
    /// Size of the single-file test, in MiB.
    pub single_mb: u32,
    /// Number of parallel test files.
    pub parallel_files: u32,
    /// Size of each parallel test file, in MiB.
    pub parallel_file_mb: u32,
    /// Parallel transfers/checkers used in the multi-file test.
    pub transfers: u32,
}

impl Default for SpeedTestOptions {
    fn default() -> Self {
        Self {
            single_mb: 8,
            parallel_files: 4,
            parallel_file_mb: 2,
            transfers: 4,
        }
    }
}

impl SpeedTestOptions {
    pub fn clamped(mut self) -> Self {
        self.single_mb = self.single_mb.clamp(1, 512);
        self.parallel_files = self.parallel_files.clamp(1, 16);
        self.parallel_file_mb = self.parallel_file_mb.clamp(1, 128);
        self.transfers = self.transfers.clamp(1, 16);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpeedTestReport {
    pub remote: String,
    pub tested_at: String,
    pub single_upload_mb_s: f64,
    pub single_download_mb_s: f64,
    pub parallel_upload_mb_s: f64,
    pub parallel_download_mb_s: f64,
    pub single_upload_secs: f64,
    pub single_download_secs: f64,
    pub parallel_upload_secs: f64,
    pub parallel_download_secs: f64,
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub parallel_files: u32,
    pub parallel_file_mb: u32,
    pub transfers: u32,
    pub integrity_ok: bool,
    pub cleanup_ok: bool,
}

// ---------------------------------------------------------------------------
// Folder sync (crash-safe, versioned)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    #[default]
    Idle,
    Scanning,
    Syncing,
    Verifying,
    Paused,
    Error,
}

impl SyncStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Em dia",
            Self::Scanning => "A analisar",
            Self::Syncing => "A sincronizar",
            Self::Verifying => "A verificar",
            Self::Paused => "Pausada",
            Self::Error => "Erro",
        }
    }
}

/// Configuration of a local-folder -> cloud-folder automatic sync pair.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncPair {
    pub id: String,
    pub name: String,
    pub local_path: String,
    pub remote: String,
    pub remote_path: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_watch: bool,
    #[serde(default = "default_true")]
    pub delete_remote: bool,
    #[serde(default = "default_true")]
    pub verify_remote: bool,
    #[serde(default = "default_true")]
    pub keep_versions: bool,
    /// File/folder names skipped at any depth (e.g. `node_modules`).
    #[serde(default)]
    pub excludes: Vec<String>,
}

impl Default for SyncPair {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            local_path: String::new(),
            remote: String::new(),
            remote_path: String::new(),
            enabled: true,
            auto_watch: true,
            delete_remote: true,
            verify_remote: true,
            keep_versions: true,
            excludes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SyncSnapshotInfo {
    pub id: String,
    pub created_at: String,
    pub files: usize,
    pub bytes: u64,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SyncPairView {
    pub pair: SyncPair,
    pub status: SyncStatus,
    pub current_file: Option<String>,
    pub pending_files: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub last_snapshot: Option<SyncSnapshotInfo>,
    pub last_sync_at: Option<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub snapshots: Vec<SyncSnapshotInfo>,
    #[serde(default)]
    pub repaired_files: u64,
    /// Cloud versions preserved as conflict copies in the last sync.
    #[serde(default)]
    pub conflict_files: u64,
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

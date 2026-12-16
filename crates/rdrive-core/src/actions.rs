use crate::models::{AppSettings, CloudCategory, MountSettings, SpeedTestOptions, SyncPair};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathTarget {
    pub path: String,
    pub is_dir: bool,
}

/// Everything the UI can ask the backend to do.
#[derive(Debug, Clone)]
pub enum UiAction {
    RefreshEnvironment,
    RefreshRemotes,
    RefreshProviders,
    RefreshAll,
    CreateRemote {
        name: String,
        provider: String,
        /// Required config key/value pairs for non-OAuth providers.
        options: Vec<(String, String)>,
    },
    DeleteRemote {
        remote: String,
    },
    ReconnectRemote {
        remote: String,
    },
    /// Replaces the session cookie stored in a TeraBox remote's config.
    UpdateTeraBoxCookie {
        remote: String,
        cookie: String,
    },
    CancelAuth,
    MountRemote {
        remote: String,
        settings: MountSettings,
    },
    /// Unmounts (if mounted), saves the new settings and mounts again.
    RemountRemote {
        remote: String,
        settings: MountSettings,
    },
    UnmountRemote {
        remote: String,
    },
    RefreshAbout {
        remote: String,
    },
    AnalyzeStorage {
        request_id: String,
        remote: String,
        path: String,
        force: bool,
    },
    InstallRclone,
    LoadExplorer {
        request_id: String,
        remote: String,
        path: String,
        category: CloudCategory,
        force: bool,
    },
    RefreshTransfers,
    StartTransfer {
        remote: String,
        direction: String,
        source: String,
        dest: String,
        job_id: Option<String>,
    },
    PauseTransfer {
        job_id: String,
    },
    CancelTransfer {
        job_id: String,
    },
    CreateFolder {
        remote: String,
        path: String,
    },
    DeletePaths {
        remote: String,
        targets: Vec<PathTarget>,
    },
    TransferPath {
        remote: String,
        source: String,
        destination: String,
        is_dir: bool,
        move_instead: bool,
    },
    DownloadFile {
        remote: String,
        path: String,
    },
    PreviewFile {
        request_id: String,
        remote: String,
        path: String,
    },
    ShareLink {
        request_id: String,
        remote: String,
        path: String,
    },
    EmptyTrash {
        remote: String,
    },
    UntrashPaths {
        remote: String,
        paths: Vec<String>,
    },
    RefreshCache,
    ScanVfsCache,
    ClearMetadataCache,
    ClearVfsCache {
        remote: Option<String>,
    },
    CreateSyncPair {
        name: String,
        local_path: String,
        remote: String,
        remote_path: String,
        auto_watch: bool,
        delete_remote: bool,
        verify_remote: bool,
    },
    UpdateSyncPair {
        pair: SyncPair,
    },
    DeleteSyncPair {
        pair_id: String,
    },
    SyncNow {
        pair_id: String,
    },
    PauseSyncPair {
        pair_id: String,
    },
    ResumeSyncPair {
        pair_id: String,
    },
    VerifySyncPair {
        pair_id: String,
    },
    RestoreSyncSnapshot {
        pair_id: String,
        snapshot_id: String,
    },
    RefreshSync,
    RunSpeedTest {
        remote: String,
        options: SpeedTestOptions,
    },
    SaveSettings {
        settings: AppSettings,
    },
    SaveMountSettings {
        remote: String,
        settings: MountSettings,
    },
    SetAutostart {
        enabled: bool,
    },
    UpdateTrayStatus {
        text: String,
    },
    OpenUrl {
        url: String,
    },
    /// Redirect a project's build artifacts (target/node_modules) to a local disk.
    ApplyBuildRedirect {
        project_path: String,
        kind: crate::build_redirect::ArtifactKind,
        target_dir: String,
    },
    /// Copy a cloud project to a local folder and keep it synced back to the
    /// cloud (artifacts such as node_modules are excluded from the sync).
    CreateLocalWorkspace {
        project_path: String,
        kind: crate::build_redirect::ArtifactKind,
        local_dir: String,
    },
    /// Undo a redirection made by Rdrive.
    RemoveBuildRedirect {
        project_path: String,
        kind: crate::build_redirect::ArtifactKind,
    },
    Quit,
}

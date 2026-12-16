use crate::cache_dto::{CacheProvenance, CacheSnapshot};
use crate::models::{
    CloudEntry, CloudProvider, FilePreview, RemoteAbout, RemoteDrive, SpeedTestReport,
    StorageUsageItem, SyncPairView, SystemStatus, TransferJob,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

/// Messages sent from the backend services to the UI layer.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    Environment(SystemStatus),
    Remotes(Vec<RemoteDrive>),
    Providers(Vec<CloudProvider>),
    Toast {
        kind: ToastKind,
        message: String,
    },
    About {
        remote: String,
        about: RemoteAbout,
        provenance: CacheProvenance,
    },
    /// Chunk of entries for an explorer request (streamed progressively).
    ExplorerEntries {
        request_id: String,
        entries: Vec<CloudEntry>,
    },
    ExplorerDone {
        request_id: String,
        total: usize,
        provenance: CacheProvenance,
        error: Option<String>,
    },
    Transfers(Vec<TransferJob>),
    TransferUpdate(TransferJob),
    Preview {
        request_id: String,
        result: Result<FilePreview, String>,
    },
    ShareLink {
        request_id: String,
        result: Result<String, String>,
    },
    CacheSnapshot(CacheSnapshot),
    /// Incremental storage breakdown item (upserted by `item.path`).
    StorageItem {
        request_id: String,
        remote: String,
        path: String,
        item: StorageUsageItem,
    },
    StorageAnalysisDone {
        request_id: String,
        remote: String,
        path: String,
        error: Option<String>,
    },
    /// A cloud mutation succeeded: the explorer should reload this remote.
    ExplorerRefresh {
        remote: String,
    },
    TrayStatus(String),
    SyncPairs(Vec<SyncPairView>),
    /// A build was detected inside a cloud mount: ask the user what to do.
    BuildRedirectPrompt(crate::build_redirect::BuildRedirectPrompt),
    /// Result of apply/remove. `target_dir: Some` = applied, `None` = removed.
    BuildRedirectDone {
        project_path: String,
        kind: crate::build_redirect::ArtifactKind,
        target_dir: Option<String>,
        local_copy: bool,
        result: Result<String, String>,
    },
    SpeedTest {
        remote: String,
        result: Result<SpeedTestReport, String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}

use rdrive_core::{
    AppSettings, BackendEvent, CacheProvenance, CacheSnapshot, CloudCategory, CloudEntry,
    CloudProvider, FilePreview, MountSettings, RemoteAbout, RemoteDrive, StorageUsageItem,
    SyncPairView, SystemStatus, ToastKind, TransferJob, UiAction,
};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Clouds,
    Explorer,
    Transfers,
    Sync,
    Cache,
    Settings,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub kind: ToastKind,
    pub message: String,
    pub born: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Date,
    Type,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Nome",
            Self::Size => "Tamanho",
            Self::Date => "Data",
            Self::Type => "Tipo",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExplorerState {
    pub remote: Option<String>,
    pub category: CloudCategory,
    pub path: Vec<String>,
    pub entries: Vec<CloudEntry>,
    pub loading: bool,
    pub request_id: Option<String>,
    pub provenance: Option<CacheProvenance>,
    pub error: Option<String>,
    pub search: String,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub grid: bool,
    pub selected: HashSet<String>,
}

impl Default for SortKey {
    fn default() -> Self {
        Self::Name
    }
}

impl ExplorerState {
    pub fn path_string(&self) -> String {
        self.path.join("/")
    }
}

#[derive(Debug, Clone)]
pub struct MountDraft {
    pub remote: String,
    pub settings: MountSettings,
    pub size_gb_text: String,
    pub bwlimit_text: String,
    pub cache_dir_text: String,
    pub mount_point_text: String,
    pub volname_text: String,
}

impl MountDraft {
    pub fn new(remote: String, settings: MountSettings) -> Self {
        let size_gb_text = settings
            .vfs_cache_max_size_gb
            .map(|v| v.to_string())
            .unwrap_or_default();
        let bwlimit_text = settings
            .bwlimit_mbps
            .map(|v| v.to_string())
            .unwrap_or_default();
        let cache_dir_text = settings.cache_dir.clone().unwrap_or_default();
        let mount_point_text = settings.custom_mount_point.clone().unwrap_or_default();
        let volname_text = settings.volname.clone().unwrap_or_default();
        Self {
            remote,
            settings,
            size_gb_text,
            bwlimit_text,
            cache_dir_text,
            mount_point_text,
            volname_text,
        }
    }

    pub fn apply_text_fields(&mut self) {
        self.settings.vfs_cache_max_size_gb = self.size_gb_text.trim().parse::<f64>().ok();
        self.settings.bwlimit_mbps = self.bwlimit_text.trim().parse::<f64>().ok();
        self.settings.cache_dir = Some(self.cache_dir_text.trim().to_string())
            .filter(|s| !s.is_empty());
        self.settings.custom_mount_point = Some(self.mount_point_text.trim().to_string())
            .filter(|s| !s.is_empty());
        self.settings.volname = Some(self.volname_text.trim().to_string())
            .filter(|s| !s.is_empty());
    }
}

pub struct NewCloudDraft {
    pub name: String,
    pub provider: String,
    pub provider_filter: String,
    pub provider_open: bool,
    pub option_values: HashMap<String, String>,
    pub busy: bool,
}

pub struct CookieDraft {
    pub remote: String,
    pub cookie: String,
}

pub struct MoveDraft {
    pub source: String,
    pub destination: String,
    pub is_dir: bool,
    pub move_instead: bool,
}

pub struct PreviewDraft {
    pub name: String,
    pub loading: bool,
    pub result: Option<FilePreview>,
    pub error: Option<String>,
    pub request_id: String,
}

pub struct ShareDraft {
    pub remote: String,
    pub path: String,
    pub loading: bool,
    pub link: Option<String>,
    pub error: Option<String>,
    pub request_id: String,
}

pub struct AboutModal {
    pub remote: String,
    pub loading: bool,
    pub about: Option<RemoteAbout>,
    pub provenance: Option<CacheProvenance>,
}

#[derive(Default, Clone)]
pub struct StorageView {
    pub request_id: Option<String>,
    pub remote: Option<String>,
    pub path: Vec<String>,
    pub items: Vec<StorageUsageItem>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TransferForm {
    pub remote: String,
    pub direction: String,
    pub local_path: String,
    pub remote_path: String,
}

impl Default for TransferForm {
    fn default() -> Self {
        Self {
            remote: String::new(),
            direction: "upload".to_string(),
            local_path: String::new(),
            remote_path: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SyncForm {
    pub name: String,
    pub local_path: String,
    pub remote: String,
    pub remote_path: String,
    pub auto_watch: bool,
    pub delete_remote: bool,
    pub verify_remote: bool,
}

impl Default for SyncForm {
    fn default() -> Self {
        Self {
            name: String::new(),
            local_path: String::new(),
            remote: String::new(),
            remote_path: String::new(),
            auto_watch: true,
            delete_remote: true,
            verify_remote: true,
        }
    }
}

pub struct ViewModel {
    pub page: Page,
    pub settings: AppSettings,
    pub system: SystemStatus,
    pub remotes: Vec<RemoteDrive>,
    pub providers: Vec<CloudProvider>,
    pub explorer: ExplorerState,
    pub transfers: Vec<TransferJob>,
    pub cache: CacheSnapshot,
    pub toasts: Vec<Toast>,
    pub about_map: HashMap<String, RemoteAbout>,
    pub storage_view: StorageView,

    pub mount_modal: Option<MountDraft>,
    pub new_cloud: Option<NewCloudDraft>,
    pub terabox_cookie_modal: Option<CookieDraft>,
    pub new_folder_name: Option<String>,
    pub move_modal: Option<MoveDraft>,
    pub preview_modal: Option<PreviewDraft>,
    pub share_modal: Option<ShareDraft>,
    pub about_modal: Option<AboutModal>,
    pub confirm_delete_paths: Option<Vec<rdrive_core::PathTarget>>,
    pub confirm_delete_remote: Option<String>,
    pub confirm_empty_trash: Option<String>,
    pub confirm_delete_sync: Option<String>,
    pub confirm_restore_sync: Option<(String, String)>,
    pub transfer_form: TransferForm,
    pub sync_pairs: Vec<SyncPairView>,
    pub sync_form: SyncForm,

    pub installing_rclone: bool,
    pub vfs_scanning: bool,
    pub tray_speed_note: bool,
    /// Remote currently going through an interactive OAuth (re)login.
    pub auth_busy: Option<String>,

    /// Actions created as a reaction to backend events (e.g. reload explorer
    /// after a mutation). The app layer drains and forwards them.
    pub pending_actions: Vec<UiAction>,

    counter: u64,
}

impl ViewModel {
    pub fn new(settings: AppSettings) -> Self {
        Self {
            page: Page::default(),
            settings,
            system: SystemStatus::default(),
            remotes: Vec::new(),
            providers: Vec::new(),
            explorer: ExplorerState::default(),
            transfers: Vec::new(),
            cache: CacheSnapshot::default(),
            toasts: Vec::new(),
            about_map: HashMap::new(),
            storage_view: StorageView::default(),
            mount_modal: None,
            new_cloud: None,
            terabox_cookie_modal: None,
            new_folder_name: None,
            move_modal: None,
            preview_modal: None,
            share_modal: None,
            about_modal: None,
            confirm_delete_paths: None,
            confirm_delete_remote: None,
            confirm_empty_trash: None,
            confirm_delete_sync: None,
            confirm_restore_sync: None,
            transfer_form: TransferForm::default(),
            sync_pairs: Vec::new(),
            sync_form: SyncForm::default(),
            installing_rclone: false,
            vfs_scanning: false,
            tray_speed_note: true,
            auth_busy: None,
            pending_actions: Vec::new(),
            counter: 0,
        }
    }

    pub fn next_id(&mut self) -> String {
        self.counter += 1;
        format!("req-{}", self.counter)
    }

    pub fn toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        self.toasts.push(Toast {
            kind,
            message: message.into(),
            born: Instant::now(),
        });
        if self.toasts.len() > 6 {
            let excess = self.toasts.len() - 6;
            self.toasts.drain(0..excess);
        }
    }

    pub fn prune_toasts(&mut self) {
        self.toasts
            .retain(|t| t.born.elapsed() < Duration::from_secs(6));
    }

    /// Opens the storage breakdown at the remote root and returns the action
    /// to request the analysis.
    pub fn begin_storage_view(&mut self, remote: &str) -> UiAction {
        let request_id = self.next_id();
        self.storage_view = StorageView {
            request_id: Some(request_id.clone()),
            remote: Some(remote.to_string()),
            path: Vec::new(),
            items: Vec::new(),
            loading: true,
            error: None,
        };
        UiAction::AnalyzeStorage {
            request_id,
            remote: remote.to_string(),
            path: String::new(),
            force: false,
        }
    }

    pub fn navigate_storage(&mut self, path: Vec<String>, force: bool) -> Option<UiAction> {
        let remote = self.storage_view.remote.clone()?;
        let request_id = self.next_id();
        self.storage_view.request_id = Some(request_id.clone());
        self.storage_view.path = path.clone();
        self.storage_view.items.clear();
        self.storage_view.loading = true;
        self.storage_view.error = None;
        Some(UiAction::AnalyzeStorage {
            request_id,
            remote,
            path: path.join("/"),
            force,
        })
    }

    pub fn selected_remote(&self) -> Option<&RemoteDrive> {
        let name = self.explorer.remote.as_ref()?;
        self.remotes.iter().find(|r| &r.name == name)
    }

    pub fn remote_by_name(&self, name: &str) -> Option<&RemoteDrive> {
        self.remotes.iter().find(|r| r.name == name)
    }

    /// Prepares the current explorer state for a new load and returns the
    /// action to send to the backend.
    pub fn reload_explorer(&mut self, force: bool) -> Option<UiAction> {
        let remote = self.explorer.remote.clone()?;
        let request_id = self.next_id();
        self.explorer.request_id = Some(request_id.clone());
        self.explorer.loading = true;
        self.explorer.error = None;
        self.explorer.entries.clear();
        self.explorer.selected.clear();
        if force {
            self.explorer.provenance = None;
        }
        Some(UiAction::LoadExplorer {
            request_id,
            remote,
            path: self.explorer.path_string(),
            category: self.explorer.category,
            force,
        })
    }

    pub fn open_explorer(&mut self, remote: &str) -> UiAction {
        self.page = Page::Explorer;
        self.explorer.remote = Some(remote.to_string());
        self.explorer.category = CloudCategory::MyDrive;
        self.explorer.path.clear();
        self.explorer.search.clear();
        self.explorer.error = None;
        self.explorer.provenance = None;
        self.explorer.entries.clear();
        self.explorer.selected.clear();
        self.transfer_form.remote = remote.to_string();
        self.reload_explorer(false)
            .unwrap_or(UiAction::RefreshAll)
    }

    /// Mutates the explorer location then prepares a load action.
    pub fn navigate_explorer(
        &mut self,
        category: CloudCategory,
        path: Vec<String>,
    ) -> Option<UiAction> {
        self.explorer.category = category;
        self.explorer.path = path;
        self.explorer.search.clear();
        self.explorer.selected.clear();
        self.reload_explorer(false)
    }

    pub fn apply_event(&mut self, event: BackendEvent) {
        match event {
            BackendEvent::Environment(status) => {
                if self.installing_rclone && status.rclone_installed {
                    self.installing_rclone = false;
                }
                self.system = status;
            }
            BackendEvent::Remotes(list) => {
                self.remotes = list;
                self.auth_busy = None;
                if self.transfer_form.remote.is_empty() {
                    if let Some(first) = self.remotes.first() {
                        self.transfer_form.remote = first.name.clone();
                    }
                }
            }
            BackendEvent::Providers(list) => {
                if let Some(new_cloud) = &mut self.new_cloud {
                    if new_cloud.provider.is_empty()
                        || !list.iter().any(|p| p.id == new_cloud.provider)
                    {
                        new_cloud.provider = list
                            .first()
                            .map(|p| p.id.clone())
                            .unwrap_or_else(|| "drive".to_string());
                    }
                }
                self.providers = list;
            }
            BackendEvent::Toast { kind, message } => {
                if self.new_cloud.as_ref().is_some_and(|n| n.busy) {
                    match kind {
                        ToastKind::Success => self.new_cloud = None,
                        ToastKind::Error => {
                            if let Some(n) = self.new_cloud.as_mut() {
                                n.busy = false;
                            }
                        }
                        ToastKind::Info => {}
                    }
                }
                if kind != ToastKind::Info {
                    self.installing_rclone = false;
                }
                self.toast(kind, message);
            }
            BackendEvent::About {
                remote,
                about,
                provenance,
            } => {
                self.about_map.insert(remote.clone(), about.clone());
                if let Some(modal) = &mut self.about_modal {
                    if modal.remote == remote {
                        modal.about = Some(about);
                        modal.loading = false;
                        modal.provenance = Some(provenance);
                    }
                }
            }
            BackendEvent::ExplorerEntries {
                request_id,
                entries,
            } => {
                if self.explorer.request_id.as_deref() == Some(request_id.as_str()) {
                    self.explorer.entries.extend(entries);
                }
            }
            BackendEvent::ExplorerDone {
                request_id,
                total: _,
                provenance,
                error,
            } => {
                if self.explorer.request_id.as_deref() == Some(request_id.as_str()) {
                    self.explorer.loading = false;
                    self.explorer.provenance = Some(provenance);
                    if let Some(err) = error {
                        self.explorer.error = Some(err.clone());
                        self.toast(ToastKind::Error, err);
                    } else {
                        self.explorer.error = None;
                    }
                }
            }
            BackendEvent::Transfers(list) => {
                self.transfers = list;
            }
            BackendEvent::TransferUpdate(job) => {
                if let Some(existing) = self.transfers.iter_mut().find(|j| j.id == job.id) {
                    *existing = job;
                } else {
                    self.transfers.push(job);
                }
                self.transfers.sort_by(|a, b| b.created_at.cmp(&a.created_at));
            }
            BackendEvent::Preview { request_id, result } => {
                if let Some(modal) = &mut self.preview_modal {
                    if modal.request_id == request_id {
                        modal.loading = false;
                        match result {
                            Ok(preview) => {
                                modal.result = Some(preview);
                                modal.error = None;
                            }
                            Err(e) => {
                                modal.error = Some(e);
                            }
                        }
                    }
                }
            }
            BackendEvent::ShareLink { request_id, result } => {
                if let Some(modal) = &mut self.share_modal {
                    if modal.request_id == request_id {
                        modal.loading = false;
                        match result {
                            Ok(link) => {
                                modal.link = Some(link);
                                modal.error = None;
                            }
                            Err(e) => modal.error = Some(e),
                        }
                    }
                }
            }
            BackendEvent::CacheSnapshot(snapshot) => {
                self.vfs_scanning = false;
                self.cache = snapshot;
            }
            BackendEvent::StorageItem {
                request_id,
                remote: _,
                path: _,
                item,
            } => {
                if self.storage_view.request_id.as_deref() == Some(request_id.as_str()) {
                    if let Some(existing) =
                        self.storage_view.items.iter_mut().find(|i| i.path == item.path)
                    {
                        *existing = item;
                    } else {
                        self.storage_view.items.push(item);
                    }
                }
            }
            BackendEvent::StorageAnalysisDone {
                request_id,
                remote: _,
                path: _,
                error,
            } => {
                if self.storage_view.request_id.as_deref() == Some(request_id.as_str()) {
                    self.storage_view.loading = false;
                    if let Some(err) = error {
                        self.storage_view.error = Some(err.clone());
                        self.toast(ToastKind::Error, err);
                    }
                }
            }
            BackendEvent::ExplorerRefresh { remote } => {
                if self.explorer.remote.as_deref() == Some(remote.as_str())
                    && self.page == Page::Explorer
                {
                    if let Some(action) = self.reload_explorer(true) {
                        self.pending_actions.push(action);
                    }
                }
            }
            BackendEvent::TrayStatus(_) => {}
            BackendEvent::SyncPairs(list) => {
                self.sync_pairs = list;
            }
        }
    }
}

//! Cloud explorer orchestration.
//!
//! All reads go through `rdrive-cache` (or the mounted folder fast-path, which
//! is also registered in the cache). All mutations invalidate the affected
//! cache entries through `rdrive_cache::rules`.

use rdrive_cache::rules::after_cloud_mutation;
use rdrive_cache::{policy_for, CacheKey, CacheManager, Lookup};
use rdrive_core::{
    BackendEvent, CacheProvenance, CloudCategory, CloudEntry, FilePreview, PathTarget,
    RemoteAbout, StorageUsageItem, TransferJob,
};
use rdrive_mount::MountManager;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone)]
pub struct ExplorerRequest {
    pub request_id: String,
    pub remote: String,
    pub path: String,
    pub category: CloudCategory,
    pub force_refresh: bool,
}

pub struct Explorer {
    cache: Arc<CacheManager>,
    mounts: Arc<MountManager>,
}

impl Explorer {
    pub fn new(cache: Arc<CacheManager>, mounts: Arc<MountManager>) -> Self {
        Self { cache, mounts }
    }

    /// Emits entries + done events over `tx`. Streams live listings and serves
    /// cached ones with explicit provenance.
    pub async fn load_stream(
        self: &Arc<Self>,
        req: ExplorerRequest,
        tx: UnboundedSender<BackendEvent>,
    ) {
        let key = CacheKey::listing(&req.remote, &req.path, req.category);
        let policy = policy_for(&key);

        match self.cache.lookup::<Vec<CloudEntry>>(&key, req.force_refresh) {
            Lookup::Fresh { value, .. } => {
                let total = value.len();
                let _ = tx.send(BackendEvent::ExplorerEntries {
                    request_id: req.request_id.clone(),
                    entries: value,
                });
                let _ = tx.send(BackendEvent::ExplorerDone {
                    request_id: req.request_id.clone(),
                    total,
                    provenance: CacheProvenance::Hit,
                    error: None,
                });
                return;
            }
            Lookup::Stale { value, .. } => {
                let total = value.len();
                let _ = tx.send(BackendEvent::ExplorerEntries {
                    request_id: req.request_id.clone(),
                    entries: value,
                });
                let _ = tx.send(BackendEvent::ExplorerDone {
                    request_id: req.request_id.clone(),
                    total,
                    provenance: CacheProvenance::Stale,
                    error: None,
                });
                // Revalidate in the background so the next read is fresh.
                let this = Arc::clone(self);
                let req_bg = ExplorerRequest {
                    request_id: format!("{}::bg", req.request_id),
                    force_refresh: true,
                    ..req
                };
                tokio::spawn(async move {
                    let _ = this.fetch_live(&req_bg, key, policy, None).await;
                });
                return;
            }
            Lookup::Missing => {}
        }

        // Single-flight: if another request is already fetching this key, wait
        // for it and then use whatever it stored.
        let _guard = if req.force_refresh {
            None
        } else {
            Some(self.cache.single_flight(&key).await)
        };

        if !req.force_refresh {
            if let Lookup::Fresh { value, .. } = self.cache.lookup::<Vec<CloudEntry>>(&key, false) {
                let total = value.len();
                let _ = tx.send(BackendEvent::ExplorerEntries {
                    request_id: req.request_id.clone(),
                    entries: value,
                });
                let _ = tx.send(BackendEvent::ExplorerDone {
                    request_id: req.request_id.clone(),
                    total,
                    provenance: CacheProvenance::Hit,
                    error: None,
                });
                return;
            }
        }

        let provenance = if req.force_refresh {
            CacheProvenance::Bypass
        } else {
            CacheProvenance::Miss
        };
        let _ = self.fetch_live(&req, key, policy, Some((tx, provenance))).await;
    }

    /// Fetches live data. When `emit` is `Some`, entries are streamed and a
    /// terminal `ExplorerDone` is sent. Always stores the result in the cache
    /// on success.
    async fn fetch_live(
        &self,
        req: &ExplorerRequest,
        key: CacheKey,
        policy: rdrive_cache::CachePolicy,
        emit: Option<(UnboundedSender<BackendEvent>, CacheProvenance)>,
    ) -> Result<Vec<CloudEntry>, String> {
        let mut entries: Vec<CloudEntry> = Vec::new();
        let mut provenance = emit.as_ref().map(|(_, p)| *p);

        let result: Result<usize, String> = if req.category == CloudCategory::Shared && req.path.is_empty() {
            match rdrive_rclone::list_shared_drives(&req.remote).await {
                Ok(drives) => {
                    entries = drives
                        .into_iter()
                        .map(|d| CloudEntry {
                            name: d.name.clone(),
                            path: d.name,
                            size: 0,
                            is_dir: true,
                            mod_time: String::new(),
                        })
                        .collect();
                    if let Some((tx, _)) = &emit {
                        let _ = tx.send(BackendEvent::ExplorerEntries {
                            request_id: req.request_id.clone(),
                            entries: entries.clone(),
                        });
                    }
                    Ok(entries.len())
                }
                Err(e) => Err(e),
            }
        } else if req.category == CloudCategory::MyDrive && req.path.trim_matches('/').is_empty() {
            // Local mount fast-path: if mounted, the VFS cache already knows
            // this directory. Bounded + on a blocking thread so a stalled FUSE
            // mount never blocks the async runtime.
            let mount_dir = self.mounts.mount_point(&req.remote);
            let fast = match mount_dir {
                Some(base) => read_mount_dir(base, req.path.clone()).await,
                None => None,
            };
            if let Some(mut mounted_entries) = fast {
                rdrive_rclone::sort_entries(&mut mounted_entries, req.category);
                entries = mounted_entries;
                provenance = emit.as_ref().map(|_| CacheProvenance::Mount);
                if let Some((tx, _)) = &emit {
                    let _ = tx.send(BackendEvent::ExplorerEntries {
                        request_id: req.request_id.clone(),
                        entries: entries.clone(),
                    });
                }
                Ok(entries.len())
            } else {
                self.fetch_lsjson(req, &mut entries, emit.as_ref()).await
            }
        } else if req.category == CloudCategory::MyDrive
            || req.category == CloudCategory::SharedWithMe
            || req.category == CloudCategory::Starred
            || req.category == CloudCategory::Shared
        {
            self.fetch_lsjson(req, &mut entries, emit.as_ref()).await
        } else {
            // Recent / Trash: always via backend query (never the mount).
            match rdrive_rclone::query_recent_or_trash(&req.remote, req.category).await {
                Ok(mut items) => {
                    items.sort_by(|a, b| b.mod_time.cmp(&a.mod_time));
                    entries = items;
                    if let Some((tx, _)) = &emit {
                        let _ = tx.send(BackendEvent::ExplorerEntries {
                            request_id: req.request_id.clone(),
                            entries: entries.clone(),
                        });
                    }
                    Ok(entries.len())
                }
                Err(e) => Err(e),
            }
        };

        match result {
            Ok(total) => {
                self.cache.store(key, &entries, policy);
                let final_prov = provenance.unwrap_or(CacheProvenance::Miss);
                if let Some((tx, _)) = emit {
                    let _ = tx.send(BackendEvent::ExplorerDone {
                        request_id: req.request_id.clone(),
                        total,
                        provenance: final_prov,
                        error: None,
                    });
                }
                Ok(entries)
            }
            Err(e) => {
                if let Some((tx, p)) = emit {
                    let _ = tx.send(BackendEvent::ExplorerDone {
                        request_id: req.request_id.clone(),
                        total: 0,
                        provenance: p,
                        error: Some(e.clone()),
                    });
                }
                Err(e)
            }
        }
    }

    async fn fetch_lsjson(
        &self,
        req: &ExplorerRequest,
        entries: &mut Vec<CloudEntry>,
        emit: Option<&(UnboundedSender<BackendEvent>, CacheProvenance)>,
    ) -> Result<usize, String> {
        let collected = Arc::new(std::sync::Mutex::new(Vec::<CloudEntry>::new()));
        let collected_cb = Arc::clone(&collected);
        let tx_cb = emit.map(|(tx, _)| tx.clone());
        let request_id = req.request_id.clone();
        let on_entry = move |entry: CloudEntry| {
            if let Some(tx) = &tx_cb {
                let _ = tx.send(BackendEvent::ExplorerEntries {
                    request_id: request_id.clone(),
                    entries: vec![entry.clone()],
                });
            }
            collected_cb.lock().unwrap().push(entry);
        };
        let path = req.path.clone();
        let count = rdrive_rclone::lsjson_stream(&req.remote, &path, req.category, &on_entry).await?;
        let mut list = collected.lock().unwrap().clone();
        rdrive_rclone::sort_entries(&mut list, req.category);
        // If we streamed entries unsorted, cached copy is sorted for next read.
        *entries = list;
        Ok(count)
    }

    // -----------------------------------------------------------------------
    // About (cached metadata)
    // -----------------------------------------------------------------------

    pub async fn get_about(
        &self,
        remote: &str,
        force_refresh: bool,
    ) -> (RemoteAbout, CacheProvenance) {
        let key = CacheKey::about(remote);
        let policy = policy_for(&key);
        match self.cache.lookup::<RemoteAbout>(&key, force_refresh) {
            Lookup::Fresh { value, .. } => (value, CacheProvenance::Hit),
            Lookup::Stale { value, .. } => (value, CacheProvenance::Stale),
            Lookup::Missing => {
                let provenance = if force_refresh {
                    CacheProvenance::Bypass
                } else {
                    CacheProvenance::Miss
                };
                match rdrive_rclone::get_remote_about(remote).await {
                    Ok(about) => {
                        self.cache.store(key, &about, policy);
                        (about, provenance)
                    }
                    Err(e) => {
                        tracing::warn!("about falhou para {remote}: {e}");
                        (RemoteAbout::default(), provenance)
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Mutations (always invalidate cache)
    // -----------------------------------------------------------------------

    pub async fn create_folder(&self, remote: &str, path: &str) -> Result<String, String> {
        let res = rdrive_rclone::create_folder(remote, path).await?;
        after_cloud_mutation(&self.cache, remote);
        Ok(res)
    }

    pub async fn delete_paths(
        &self,
        remote: &str,
        targets: &[PathTarget],
    ) -> Result<String, String> {
        let pairs: Vec<(String, bool)> = targets
            .iter()
            .map(|t| (t.path.clone(), t.is_dir))
            .collect();
        let res = rdrive_rclone::delete_paths(remote, &pairs).await?;
        after_cloud_mutation(&self.cache, remote);
        Ok(res)
    }

    pub async fn transfer_path(
        &self,
        remote: &str,
        source: &str,
        destination: &str,
        is_dir: bool,
        move_instead: bool,
    ) -> Result<String, String> {
        let res =
            rdrive_rclone::transfer_path(remote, source, destination, is_dir, move_instead).await?;
        after_cloud_mutation(&self.cache, remote);
        Ok(res)
    }

    pub async fn empty_trash(&self, remote: &str) -> Result<String, String> {
        let res = rdrive_rclone::empty_trash(remote).await?;
        after_cloud_mutation(&self.cache, remote);
        Ok(res)
    }

    pub async fn untrash_paths(&self, remote: &str, paths: &[String]) -> Result<String, String> {
        let res = rdrive_rclone::untrash_paths(remote, paths).await?;
        after_cloud_mutation(&self.cache, remote);
        Ok(res)
    }

    pub async fn download_file(&self, remote: &str, path: &str) -> Result<String, String> {
        rdrive_rclone::download_file(remote, path).await
    }

    pub async fn share_link(&self, remote: &str, path: &str) -> Result<String, String> {
        rdrive_rclone::create_share_link(remote, path).await
    }

    /// Progressive storage breakdown for a folder: lists its children,
    /// returns cached folder sizes instantly and computes missing folder sizes
    /// with limited concurrency, caching each result as it arrives.
    pub async fn analyze_storage(
        self: &Arc<Self>,
        request_id: String,
        remote: String,
        path: String,
        force_refresh: bool,
        tx: UnboundedSender<BackendEvent>,
    ) {
        let parent = path.trim_matches('/').to_string();
        // Cache the folder listing too, so reopening the storage view is fast.
        let listing_key = CacheKey::listing(&remote, &parent, CloudCategory::MyDrive);
        let listing_policy = policy_for(&listing_key);
        let entries = match self
            .cache
            .lookup::<Vec<CloudEntry>>(&listing_key, force_refresh)
        {
            Lookup::Fresh { value, .. } | Lookup::Stale { value, .. } => value,
            Lookup::Missing => {
                match rdrive_rclone::list_cloud_files(&remote, &parent, CloudCategory::MyDrive)
                    .await
                {
                    Ok(e) => {
                        self.cache.store(listing_key, &e, listing_policy);
                        e
                    }
                    Err(e) => {
                        let _ = tx.send(BackendEvent::StorageAnalysisDone {
                            request_id,
                            remote,
                            path: parent,
                            error: Some(e),
                        });
                        return;
                    }
                }
            }
        };

        let mut pending_dirs: Vec<(String, CacheKey, rdrive_cache::CachePolicy, String)> =
            Vec::new();
        for entry in entries {
            let full_path = if parent.is_empty() {
                entry.name.clone()
            } else {
                format!("{parent}/{}", entry.name)
            };
            if entry.is_dir {
                let key = CacheKey::storage_size(&remote, &full_path);
                let policy = policy_for(&key);
                match self.cache.lookup::<u64>(&key, force_refresh) {
                    Lookup::Fresh { value, .. } | Lookup::Stale { value, .. } => {
                        let _ = tx.send(BackendEvent::StorageItem {
                            request_id: request_id.clone(),
                            remote: remote.clone(),
                            path: parent.clone(),
                            item: StorageUsageItem {
                                name: entry.name,
                                path: full_path,
                                is_dir: true,
                                bytes: Some(value),
                                pending: false,
                                from_cache: true,
                            },
                        });
                    }
                    Lookup::Missing => {
                        let _ = tx.send(BackendEvent::StorageItem {
                            request_id: request_id.clone(),
                            remote: remote.clone(),
                            path: parent.clone(),
                            item: StorageUsageItem {
                                name: entry.name.clone(),
                                path: full_path.clone(),
                                is_dir: true,
                                bytes: None,
                                pending: true,
                                from_cache: false,
                            },
                        });
                        pending_dirs.push((entry.name, key, policy, full_path));
                    }
                }
            } else {
                let _ = tx.send(BackendEvent::StorageItem {
                    request_id: request_id.clone(),
                    remote: remote.clone(),
                    path: parent.clone(),
                    item: StorageUsageItem {
                        name: entry.name,
                        path: full_path,
                        is_dir: false,
                        bytes: Some(entry.size.max(0) as u64),
                        pending: false,
                        from_cache: false,
                    },
                });
            }
        }

        let semaphore = Arc::new(tokio::sync::Semaphore::new(3));
        let mut handles = Vec::new();
        for (name, key, policy, full_path) in pending_dirs {
            let semaphore = Arc::clone(&semaphore);
            let cache = Arc::clone(&self.cache);
            let tx = tx.clone();
            let remote = remote.clone();
            let request_id = request_id.clone();
            let parent = parent.clone();
            handles.push(tokio::spawn(async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return;
                };
                let (bytes, pending) = match rdrive_rclone::size_path(&remote, &full_path).await {
                    Ok(bytes) => {
                        cache.store(key, &bytes, policy);
                        (Some(bytes), false)
                    }
                    Err(e) => {
                        tracing::warn!("Falha ao calcular tamanho de '{full_path}': {e}");
                        (None, false)
                    }
                };
                let _ = tx.send(BackendEvent::StorageItem {
                    request_id,
                    remote,
                    path: parent,
                    item: StorageUsageItem {
                        name,
                        path: full_path,
                        is_dir: true,
                        bytes,
                        pending,
                        from_cache: false,
                    },
                });
            }));
        }

        let tx_done = tx.clone();
        tokio::spawn(async move {
            for handle in handles {
                let _ = handle.await;
            }
            let _ = tx_done.send(BackendEvent::StorageAnalysisDone {
                request_id,
                remote,
                path: parent,
                error: None,
            });
        });
    }

    pub async fn preview_file(
        &self,
        remote: &str,
        path: &str,
        force_refresh: bool,
    ) -> Result<FilePreview, String> {
        let key = CacheKey::preview(remote, path);
        let policy = policy_for(&key);
        match self.cache.lookup::<FilePreview>(&key, force_refresh) {
            Lookup::Fresh { value, .. } | Lookup::Stale { value, .. } => Ok(value),
            Lookup::Missing => {
                let preview = rdrive_rclone::preview_file(remote, path).await?;
                self.cache.store(key, &preview, policy);
                Ok(preview)
            }
        }
    }
}

/// Reads a directory from the mounted drive on a blocking thread, bounded by a
/// timeout so a stalled FUSE/WinFsp call falls back to a live listing.
async fn read_mount_dir(base: PathBuf, path: String) -> Option<Vec<CloudEntry>> {
    let trimmed = path.trim_start_matches('/').to_string();
    let target_dir = if trimmed.is_empty() {
        base
    } else {
        base.join(&trimmed)
    };
    let blocking = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<CloudEntry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&target_dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mod_time = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| {
                    chrono::DateTime::<chrono::Utc>::from_timestamp(d.as_secs() as i64, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            out.push(CloudEntry {
                name: name.clone(),
                path: name,
                size: if meta.is_dir() { 0 } else { meta.len() as i64 },
                is_dir: meta.is_dir(),
                mod_time,
            });
        }
        Ok(out)
    });

    match tokio::time::timeout(Duration::from_secs(4), blocking).await {
        Ok(Ok(Ok(entries))) => Some(entries),
        _ => None,
    }
}

/// Helper for the transfers form: builds the remote/local rclone arguments for
/// an upload or download job.
pub fn transfer_spec(
    remote: &str,
    direction: &str,
    local_path: &str,
    remote_path: &str,
) -> (String, String, TransferJobDirection) {
    let remote_target = format!("{}:{}", remote, remote_path.trim_start_matches('/'));
    if direction == "upload" {
        (
            local_path.to_string(),
            remote_target,
            TransferJobDirection::Upload,
        )
    } else {
        (
            remote_target,
            local_path.to_string(),
            TransferJobDirection::Download,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferJobDirection {
    Upload,
    Download,
}

/// Keeps the unused import warning away when only TransferJob is referenced.
#[allow(dead_code)]
fn _assert_transfer_job_type(_: &TransferJob) {}

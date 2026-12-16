//! Backend wiring: receives `UiAction`s, calls the domain crates and emits
//! `BackendEvent`s. Keeps no cache of its own (everything goes through
//! `rdrive-cache`).

use rdrive_cache::{CacheKey, CacheManager, VfsCacheConfig};
use rdrive_config::ConfigStore;
use rdrive_core::{
    AppSettings, BackendEvent, CacheProvenance, MountSettings, PathTarget, ToastKind, UiAction,
};
use rdrive_explorer::{Explorer, ExplorerRequest};
use rdrive_mount::MountManager;
use rdrive_sync::SyncManager;
use rdrive_transfers::TransferManager;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub struct Backend {
    pub config: Arc<ConfigStore>,
    pub cache: Arc<CacheManager>,
    pub mounts: Arc<MountManager>,
    pub explorer: Arc<Explorer>,
    pub transfers: Arc<TransferManager>,
    pub tx: UnboundedSender<BackendEvent>,
    /// Only one interactive OAuth flow can run at a time (rclone's callback
    /// webserver listens on a fixed local port).
    pub auth_lock: tokio::sync::Mutex<()>,
    /// Local WebDAV bridge exposing TeraBox remotes to the official rclone.
    terabox_bridge: tokio::sync::Mutex<Option<rdrive_terabox::BridgeHandle>>,
    /// Crash-safe versioned folder synchronization manager.
    pub sync: Arc<SyncManager>,
}

impl Backend {
    pub fn toast(&self, kind: ToastKind, message: impl Into<String>) {
        let _ = self.tx.send(BackendEvent::Toast {
            kind,
            message: message.into(),
        });
    }

    pub fn send_error(&self, message: impl Into<String>) {
        self.toast(ToastKind::Error, message);
    }

    pub fn vfs_config_for(settings: &MountSettings) -> VfsCacheConfig {
        VfsCacheConfig {
            cache_dir: settings.cache_dir.clone(),
            mode: settings.vfs_cache_mode.clone(),
            max_size_gb: settings.vfs_cache_max_size_gb,
            max_age: "24h".to_string(),
        }
    }

    async fn send_snapshot_scan(&self) {
        let cache = Arc::clone(&self.cache);
        let _ = tokio::task::spawn_blocking(move || cache.scan_vfs()).await;
        let _ = self
            .tx
            .send(BackendEvent::CacheSnapshot(self.cache.snapshot()));
    }

    async fn refresh_environment(&self) {
        let env = rdrive_platform::check_system_environment().await;
        let _ = self.tx.send(BackendEvent::Environment(env));
    }

    /// Starts/updates the local Rust WebDAV bridge for TeraBox remotes and
    /// rewrites the merged rclone config used by data commands.
    async fn sync_terabox_bridge(&self) -> Result<(), String> {
        let remotes = rdrive_rclone::terabox_remotes().await;
        let mut configs = HashMap::new();
        for remote in &remotes {
            configs.insert(
                remote.name.clone(),
                rdrive_terabox::TeraBoxConfig {
                    cookie: remote.cookie.clone(),
                    domain: remote.domain.clone(),
                    delete_permanently: remote.delete_permanently,
                    upload_threads: remote.upload_threads,
                    user_agent: remote.user_agent.clone(),
                    remote_name: Some(remote.name.clone()),
                },
            );
        }
        let mut guard = self.terabox_bridge.lock().await;
        if configs.is_empty() {
            if let Some(handle) = guard.take() {
                handle.abort();
            }
            rdrive_rclone::set_active_config(None);
            return Ok(());
        }
        if let Some(handle) = guard.as_ref() {
            handle.update_accounts(configs).await?;
        } else {
            let handle = rdrive_terabox::BridgeHandle::start_persistent(configs).await?;
            *guard = Some(handle);
        }
        let handle = guard
            .as_ref()
            .ok_or_else(|| "Bridge TeraBox não iniciada.".to_string())?;
        let mut endpoints = HashMap::new();
        for remote in &remotes {
            endpoints.insert(remote.name.clone(), handle.endpoint_for(&remote.name));
        }
        let path = rdrive_rclone::write_bridge_config(&endpoints).await?;
        rdrive_rclone::set_active_config(Some(path));
        Ok(())
    }

    async fn sync_terabox_bridge_or_error(&self) {
        if let Err(e) = self.sync_terabox_bridge().await {
            self.send_error(format!("Bridge TeraBox: {e}"));
        }
    }

    async fn refresh_remotes(&self) {
        match rdrive_rclone::list_remotes().await {
            Ok(mut remotes) => {
                self.mounts.enrich(&mut remotes);
                // OneDrive remotes created via `rclone config create` may be
                // missing drive_id/drive_type; repair them before listing.
                for r in remotes.iter_mut() {
                    if r.r#type == "onedrive" && r.needs_auth {
                        match rdrive_rclone::ensure_onedrive_drive_config(&r.name).await {
                            Ok(true) => {
                                r.needs_auth = false;
                                let _ = self.tx.send(BackendEvent::Toast {
                                    kind: ToastKind::Success,
                                    message: format!(
                                        "Configuração do OneDrive '{}' concluída.",
                                        r.name
                                    ),
                                });
                            }
                            Ok(false) => {}
                            Err(e) => {
                                tracing::warn!(
                                    "Não foi possível completar a configuração do OneDrive '{}': {e}",
                                    r.name
                                );
                            }
                        }
                    }
                }
                let usable: Vec<String> = remotes
                    .iter()
                    .filter(|r| !r.needs_auth)
                    .map(|r| r.name.clone())
                    .collect();
                let _ = self.tx.send(BackendEvent::Remotes(remotes));
                // Fetch storage usage automatically for every usable remote
                // (e.g. right after a login completes), in parallel.
                for remote in usable {
                    let explorer = Arc::clone(&self.explorer);
                    let tx = self.tx.clone();
                    tokio::spawn(async move {
                        let (about, provenance) = explorer.get_about(&remote, false).await;
                        let _ = tx.send(BackendEvent::About {
                            remote,
                            about,
                            provenance,
                        });
                    });
                }
            }
            Err(e) => self.send_error(format!("Não foi possível listar as nuvens: {e}")),
        }
    }

    async fn refresh_transfers(&self) {
        let _ = self.tx.send(BackendEvent::Transfers(self.transfers.list()));
    }

    /// Existing rclone mount processes are adopted across restarts/hot-swaps.
    /// TeraBox mounts depend on the current local WebDAV bridge URL/token, so
    /// remount them once the bridge is ready instead of leaving stale mounts
    /// that fail every write/delete with EIO/hangs.
    async fn remount_adopted_terabox_mounts(self: &Arc<Self>) {
        let adopted = self.mounts.take_adopted();
        if adopted.is_empty() {
            return;
        }
        let terabox_names: std::collections::HashSet<String> = rdrive_rclone::terabox_remotes()
            .await
            .into_iter()
            .map(|r| r.name)
            .collect();
        for remote in adopted {
            if !terabox_names.contains(&remote) {
                continue;
            }
            let previous = self.mounts.mount_point(&remote);
            let settings = self.config.mount_settings(&remote);
            if let Err(e) = self.mounts.unmount(&remote).await {
                tracing::warn!("Falha ao desmontar TeraBox antigo '{remote}': {e}");
                continue;
            }
            let mut effective = settings.clone();
            let has_custom = effective
                .custom_mount_point
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if !has_custom {
                if let Some(prev) = previous {
                    effective.custom_mount_point = Some(prev.to_string_lossy().to_string());
                }
            }
            let vfs = Backend::vfs_config_for(&settings);
            self.cache.update_vfs_config(vfs.clone());
            match self.mounts.mount(&remote, &effective, &vfs).await {
                Ok(msg) => {
                    self.toast(
                        ToastKind::Info,
                        format!("Montagem TeraBox '{remote}' reconectada ao bridge atual: {msg}"),
                    );
                }
                Err(e) => {
                    self.send_error(format!(
                        "Falha ao reconectar montagem TeraBox '{remote}': {e}"
                    ));
                }
            }
        }
    }

    pub async fn refresh_all(self: &Arc<Self>) {
        self.sync_terabox_bridge_or_error().await;
        self.remount_adopted_terabox_mounts().await;
        self.sync.start_workers();
        self.refresh_environment().await;
        let providers = rdrive_rclone::list_providers().await;
        let _ = self.tx.send(BackendEvent::Providers(providers));
        self.refresh_remotes().await;
        self.refresh_transfers().await;
        self.send_snapshot_scan().await;
    }
}

pub fn spawn_backend(
    runtime: &tokio::runtime::Runtime,
    mut action_rx: UnboundedReceiver<UiAction>,
    tx: UnboundedSender<BackendEvent>,
    config: Arc<ConfigStore>,
    cache: Arc<CacheManager>,
    mounts: Arc<MountManager>,
    explorer: Arc<Explorer>,
    transfers: Arc<TransferManager>,
) {
    let sync = SyncManager::load();
    sync.set_event_sender(tx.clone());
    let backend = Arc::new(Backend {
        config,
        cache: Arc::clone(&cache),
        mounts: Arc::clone(&mounts),
        explorer,
        transfers,
        tx: tx.clone(),
        auth_lock: tokio::sync::Mutex::new(()),
        terabox_bridge: tokio::sync::Mutex::new(None),
        sync,
    });

    // While any remote is mounted, rescan rclone's VFS cache directory every
    // few seconds so files read through the mounted drive show up live in the
    // cache counters (they are not explicit transfer-queue jobs).
    {
        let vfs_cache = Arc::clone(&cache);
        let vfs_mounts = Arc::clone(&mounts);
        let vfs_tx = tx.clone();
        runtime.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(4));
            interval.tick().await;
            let mut last_sig: Option<(u64, u64, Vec<(String, u64, u64)>)> = None;
            loop {
                interval.tick().await;
                if vfs_mounts.active_remotes().is_empty() {
                    last_sig = None;
                    continue;
                }
                let cache_for_scan = Arc::clone(&vfs_cache);
                let Ok(info) = tokio::task::spawn_blocking(move || cache_for_scan.scan_vfs()).await
                else {
                    continue;
                };
                let sig = (
                    info.total_bytes,
                    info.file_count,
                    info.remotes
                        .iter()
                        .map(|r| (r.remote.clone(), r.bytes, r.files))
                        .collect::<Vec<_>>(),
                );
                if last_sig.as_ref() != Some(&sig) {
                    last_sig = Some(sig);
                    let _ = vfs_tx.send(BackendEvent::CacheSnapshot(vfs_cache.snapshot()));
                }
            }
        });
    }

    // Detect builds running inside a cloud mount and offer to keep target/
    // and node_modules/ on a local disk.
    {
        let roots_mounts = Arc::clone(&mounts);
        let cfg = Arc::clone(&backend.config);
        rdrive_buildguard::spawn_watcher(
            runtime,
            tx.clone(),
            move || {
                roots_mounts
                    .active_mounts()
                    .iter()
                    .map(|m| m.mount_point.to_string_lossy().to_string())
                    .collect()
            },
            move || cfg.snapshot().build_redirect,
            rdrive_platform::notify,
        );
    }

    // Initial refresh + periodic self-healing of `keep_mounted` remotes.
    let start_backend = Arc::clone(&backend);
    runtime.spawn(async move {
        start_backend.refresh_all().await;
    });

    let heal_backend = Arc::clone(&backend);
    runtime.spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(20));
        ticker.tick().await; // skip immediate tick
        loop {
            ticker.tick().await;
            let settings_snapshot = heal_backend.config.snapshot();
            let desired: Vec<(String, MountSettings)> = settings_snapshot
                .mount_settings
                .iter()
                .filter(|(_, s)| s.keep_mounted)
                .map(|(r, s)| (r.clone(), s.clone()))
                .collect();
            if desired.is_empty() {
                continue;
            }
            let vfs = Backend::vfs_config_for(&desired[0].1);
            let results = heal_backend.mounts.heal(&desired, &vfs).await;
            if results.is_empty() {
                continue;
            }
            for (remote, res) in results {
                if let Ok(msg) = res {
                    heal_backend.toast(ToastKind::Success, format!("{remote}: {msg}"));
                    rdrive_platform::notify(
                        "Rdrive",
                        &format!("Nuvem '{remote}' foi remontada automaticamente."),
                    );
                }
            }
            heal_backend.refresh_remotes().await;
        }
    });

    runtime.spawn(async move {
        while let Some(action) = action_rx.recv().await {
            let backend = Arc::clone(&backend);
            tokio::spawn(async move {
                handle_action(backend, action).await;
            });
        }
    });
}

async fn handle_action(backend: Arc<Backend>, action: UiAction) {
    match action {
        UiAction::RefreshEnvironment => backend.refresh_environment().await,
        UiAction::RefreshRemotes => backend.refresh_remotes().await,
        UiAction::RefreshProviders => {
            let providers = rdrive_rclone::list_providers().await;
            let _ = backend.tx.send(BackendEvent::Providers(providers));
        }
        UiAction::RefreshAll => backend.refresh_all().await,
        UiAction::CancelAuth => {
            let cancelled = rdrive_rclone::cancel_active_auth();
            let killed = rdrive_rclone::cleanup_stale_auth_attempts().await;
            if cancelled || killed {
                backend.toast(ToastKind::Info, rdrive_rclone::AUTH_CANCELLED);
            }
            backend.refresh_remotes().await;
        }
        UiAction::CreateRemote {
            name,
            provider,
            options,
        } => {
            // Starting a new login implicitly cancels any previous/stale
            // attempt (e.g. browser tab closed without finishing) so it never
            // blocks with "authentication already in progress".
            rdrive_rclone::cancel_active_auth();
            let _ = rdrive_rclone::cleanup_stale_auth_attempts().await;
            let _auth_guard = backend.auth_lock.lock().await;
            let is_oauth = rdrive_rclone::list_providers()
                .await
                .iter()
                .find(|p| p.id == provider)
                .is_some_and(|p| p.oauth);
            if is_oauth {
                backend.toast(
                    ToastKind::Info,
                    format!("A abrir autorização para '{name}' no navegador..."),
                );
            }
            match rdrive_rclone::create_remote(name.clone(), provider, options).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    backend.sync_terabox_bridge_or_error().await;
                    backend.refresh_remotes().await;
                }
                Err(e) if e == rdrive_rclone::AUTH_CANCELLED => {
                    backend.toast(ToastKind::Info, e);
                    backend.refresh_remotes().await;
                }
                Err(e) => {
                    backend.send_error(e);
                    // A failed/cancelled OAuth may have left (or just cleaned
                    // up) a partial config entry: refresh the list.
                    backend.refresh_remotes().await;
                }
            }
        }
        UiAction::ReconnectRemote { remote } => {
            rdrive_rclone::cancel_active_auth();
            let _ = rdrive_rclone::cleanup_stale_auth_attempts().await;
            let _auth_guard = backend.auth_lock.lock().await;
            backend.toast(
                ToastKind::Info,
                format!("A abrir autorização para '{remote}' no navegador..."),
            );
            match rdrive_rclone::reconnect_remote(&remote).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    backend.refresh_remotes().await;
                }
                Err(e) if e == rdrive_rclone::AUTH_CANCELLED => {
                    backend.toast(ToastKind::Info, e);
                    backend.refresh_remotes().await;
                }
                Err(e) => {
                    backend.send_error(e);
                    backend.refresh_remotes().await;
                }
            }
        }
        UiAction::UpdateTeraBoxCookie { remote, cookie } => {
            match rdrive_rclone::update_terabox_cookie(&remote, &cookie).await {
                Ok(msg) => {
                    let mounted = backend.mounts.mount_point(&remote).is_some();
                    backend.cache.invalidate_remote(&remote);
                    backend.sync_terabox_bridge_or_error().await;
                    let message = if mounted {
                        format!("{msg} Desmonte e volte a montar para aplicar a nova sessão.")
                    } else {
                        msg
                    };
                    backend.toast(ToastKind::Success, message);
                    backend.refresh_remotes().await;
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::DeleteRemote { remote } => {
            if backend.mounts.mount_point(&remote).is_some() {
                backend.send_error("Desmonte o drive antes de removê-lo.");
                return;
            }
            match rdrive_rclone::delete_remote(remote.clone()).await {
                Ok(msg) => {
                    backend.cache.invalidate_remote(&remote);
                    backend.sync_terabox_bridge_or_error().await;
                    backend.toast(ToastKind::Success, msg);
                    backend.refresh_remotes().await;
                    let _ = backend
                        .tx
                        .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::SaveMountSettings { remote, settings } => {
            backend.config.set_mount_settings(&remote, settings.clone());
            backend
                .cache
                .update_vfs_config(Backend::vfs_config_for(&settings));
            backend.toast(
                ToastKind::Success,
                format!("Definições de '{remote}' guardadas."),
            );
            backend.send_snapshot_scan().await;
        }
        UiAction::MountRemote { remote, settings } => {
            if rdrive_rclone::needs_auth(&remote).await {
                backend.send_error(format!(
                    "Configuração de '{remote}' incompleta (login não concluído ou campos obrigatórios em falta). Conclua a configuração antes de montar."
                ));
                backend.refresh_remotes().await;
                return;
            }
            backend.config.set_mount_settings(&remote, settings.clone());
            let vfs = Backend::vfs_config_for(&settings);
            backend.cache.update_vfs_config(vfs.clone());
            match backend.mounts.mount(&remote, &settings, &vfs).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    backend.refresh_remotes().await;
                    backend.send_snapshot_scan().await;
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::RemountRemote { remote, settings } => {
            if rdrive_rclone::needs_auth(&remote).await {
                backend.send_error(format!(
                    "Configuração de '{remote}' incompleta. Conclua a configuração antes de montar."
                ));
                backend.refresh_remotes().await;
                return;
            }
            backend.toast(ToastKind::Info, format!("A remontar '{remote}'..."));
            let previous_mount = backend.mounts.mount_point(&remote);
            if previous_mount.is_some() {
                if let Err(e) = backend.mounts.unmount(&remote).await {
                    backend.send_error(format!("Falha ao desmontar antes de remontar: {e}"));
                    backend.refresh_remotes().await;
                    return;
                }
            }
            backend.config.set_mount_settings(&remote, settings.clone());
            let vfs = Backend::vfs_config_for(&settings);
            backend.cache.update_vfs_config(vfs.clone());
            // Keep the same mount point/letter when remounting, so switching
            // between network drive and local disk does not shuffle letters.
            let mut effective = settings.clone();
            let has_custom = effective
                .custom_mount_point
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if !has_custom {
                if let Some(prev) = previous_mount {
                    effective.custom_mount_point =
                        Some(prev.to_string_lossy().to_string());
                }
            }
            match backend.mounts.mount(&remote, &effective, &vfs).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    backend.refresh_remotes().await;
                    backend.send_snapshot_scan().await;
                }
                Err(e) => {
                    backend.send_error(e);
                    backend.refresh_remotes().await;
                }
            }
        }
        UiAction::UnmountRemote { remote } => {
            match backend.mounts.unmount(&remote).await {
                Ok(msg) => {
                    // A manual unmount turns off self-healing for this remote.
                    let mut settings = backend.config.mount_settings(&remote);
                    if settings.keep_mounted {
                        settings.keep_mounted = false;
                        backend.config.set_mount_settings(&remote, settings);
                    }
                    backend.toast(ToastKind::Success, msg);
                    backend.refresh_remotes().await;
                    backend.send_snapshot_scan().await;
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::AnalyzeStorage {
            request_id,
            remote,
            path,
            force,
        } => {
            backend
                .explorer
                .analyze_storage(request_id, remote, path, force, backend.tx.clone())
                .await;
        }
        UiAction::RefreshAbout { remote } => {
            let (about, provenance) = backend.explorer.get_about(&remote, false).await;
            let _ = backend.tx.send(BackendEvent::About {
                remote,
                about,
                provenance,
            });
            let _ = backend
                .tx
                .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
        }
        UiAction::InstallRclone => match rdrive_platform::install_rclone().await {
            Ok(msg) => {
                backend.toast(ToastKind::Success, msg);
                backend.refresh_environment().await;
                backend.refresh_remotes().await;
            }
            Err(e) => backend.send_error(e),
        },
        UiAction::LoadExplorer {
            request_id,
            remote,
            path,
            category,
            force,
        } => {
            let req = ExplorerRequest {
                request_id,
                remote,
                path,
                category,
                force_refresh: force,
            };
            backend
                .explorer
                .load_stream(req, backend.tx.clone())
                .await;
            let _ = backend
                .tx
                .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
        }
        UiAction::RefreshTransfers => backend.refresh_transfers().await,
        UiAction::StartTransfer {
            remote,
            direction,
            source,
            dest,
            job_id,
        } => {
            match backend
                .transfers
                .start(remote, direction, source, dest, job_id)
                .await
            {
                Ok(_) => {
                    backend.toast(ToastKind::Success, "Transferência iniciada.");
                    backend.refresh_transfers().await;
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::PauseTransfer { job_id } => match backend.transfers.pause(&job_id) {
            Ok(msg) => backend.toast(ToastKind::Info, msg),
            Err(e) => backend.send_error(e),
        },
        UiAction::CancelTransfer { job_id } => match backend.transfers.cancel(&job_id) {
            Ok(msg) => backend.toast(ToastKind::Info, msg),
            Err(e) => backend.send_error(e),
        },
        UiAction::CreateFolder { remote, path } => {
            match backend.explorer.create_folder(&remote, &path).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    let _ = backend
                        .tx
                        .send(BackendEvent::ExplorerRefresh { remote });
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::DeletePaths { remote, targets } => {
            let targets: Vec<PathTarget> = targets;
            match backend.explorer.delete_paths(&remote, &targets).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    let _ = backend
                        .tx
                        .send(BackendEvent::ExplorerRefresh { remote });
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::TransferPath {
            remote,
            source,
            destination,
            is_dir,
            move_instead,
        } => {
            match backend
                .explorer
                .transfer_path(&remote, &source, &destination, is_dir, move_instead)
                .await
            {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    let _ = backend
                        .tx
                        .send(BackendEvent::ExplorerRefresh { remote });
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::DownloadFile { remote, path } => {
            match backend.explorer.download_file(&remote, &path).await {
                Ok(msg) => backend.toast(ToastKind::Success, msg),
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::PreviewFile {
            request_id,
            remote,
            path,
        } => {
            let result = backend
                .explorer
                .preview_file(&remote, &path, false)
                .await
                .map_err(|e| e.to_string());
            let _ = backend
                .tx
                .send(BackendEvent::Preview { request_id, result });
            let _ = backend
                .tx
                .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
        }
        UiAction::ShareLink {
            request_id,
            remote,
            path,
        } => {
            let result = backend.explorer.share_link(&remote, &path).await;
            let _ = backend
                .tx
                .send(BackendEvent::ShareLink { request_id, result });
        }
        UiAction::EmptyTrash { remote } => match backend.explorer.empty_trash(&remote).await {
            Ok(msg) => {
                backend.toast(ToastKind::Success, msg);
                let _ = backend
                    .tx
                    .send(BackendEvent::ExplorerRefresh { remote });
            }
            Err(e) => backend.send_error(e),
        },
        UiAction::UntrashPaths { remote, paths } => {
            match backend.explorer.untrash_paths(&remote, &paths).await {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    let _ = backend
                        .tx
                        .send(BackendEvent::ExplorerRefresh { remote });
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::RefreshCache => {
            let _ = backend
                .tx
                .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
        }
        UiAction::ScanVfsCache => {
            backend.send_snapshot_scan().await;
        }
        UiAction::ClearMetadataCache => {
            let removed = backend.cache.clear();
            backend.toast(
                ToastKind::Success,
                format!("Cache de metadados limpo ({removed} entrada(s) removida(s))."),
            );
            let _ = backend
                .tx
                .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
        }
        UiAction::ClearVfsCache { remote } => {
            let mounted = backend.mounts.active_remotes();
            match backend.cache.clear_vfs(remote.as_deref(), &mounted) {
                Ok(msg) => {
                    backend.toast(ToastKind::Success, msg);
                    let _ = backend
                        .tx
                        .send(BackendEvent::CacheSnapshot(backend.cache.snapshot()));
                }
                Err(e) => backend.send_error(e.to_string()),
            }
        }
        UiAction::CreateSyncPair {
            name,
            local_path,
            remote,
            remote_path,
            auto_watch,
            delete_remote,
            verify_remote,
        } => match backend
            .sync
            .create_pair(
                name,
                local_path,
                remote,
                remote_path,
                auto_watch,
                delete_remote,
                verify_remote,
            )
            .await
        {
            Ok(pair) => {
                backend.toast(
                    ToastKind::Success,
                    format!("Sincronização '{}' criada.", pair.name),
                );
                backend.cache.invalidate_remote(&pair.remote);
            }
            Err(e) => backend.send_error(e),
        },
        UiAction::UpdateSyncPair { pair } => match backend.sync.update_pair(pair).await {
            Ok(pair) => backend.toast(
                ToastKind::Success,
                format!("Sincronização '{}' atualizada.", pair.name),
            ),
            Err(e) => backend.send_error(e),
        },
        UiAction::DeleteSyncPair { pair_id } => match backend.sync.delete_pair(&pair_id).await {
            Ok(msg) => backend.toast(ToastKind::Success, msg),
            Err(e) => backend.send_error(e),
        },
        UiAction::SyncNow { pair_id } => {
            let remote = backend
                .sync
                .list_views()
                .into_iter()
                .find(|v| v.pair.id == pair_id)
                .map(|v| v.pair.remote);
            match backend.sync.sync_now(&pair_id).await {
                Ok(msg) => {
                    if let Some(remote) = remote {
                        backend.cache.invalidate_remote(&remote);
                    }
                    backend.toast(ToastKind::Success, msg);
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::PauseSyncPair { pair_id } => match backend.sync.pause_pair(&pair_id).await {
            Ok(msg) => backend.toast(ToastKind::Info, msg),
            Err(e) => backend.send_error(e),
        },
        UiAction::ResumeSyncPair { pair_id } => match backend.sync.resume_pair(&pair_id).await {
            Ok(msg) => backend.toast(ToastKind::Info, msg),
            Err(e) => backend.send_error(e),
        },
        UiAction::VerifySyncPair { pair_id } => {
            let remote = backend
                .sync
                .list_views()
                .into_iter()
                .find(|v| v.pair.id == pair_id)
                .map(|v| v.pair.remote);
            backend.toast(ToastKind::Info, "A verificar integridade na nuvem...");
            match backend.sync.verify_pair(&pair_id).await {
                Ok(msg) => {
                    if let Some(remote) = remote {
                        backend.cache.invalidate_remote(&remote);
                    }
                    backend.toast(ToastKind::Success, msg);
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::RestoreSyncSnapshot {
            pair_id,
            snapshot_id,
        } => {
            let remote = backend
                .sync
                .list_views()
                .into_iter()
                .find(|v| v.pair.id == pair_id)
                .map(|v| v.pair.remote);
            match backend.sync.restore_snapshot(&pair_id, &snapshot_id).await {
                Ok(msg) => {
                    if let Some(remote) = remote {
                        backend.cache.invalidate_remote(&remote);
                    }
                    backend.toast(ToastKind::Success, msg);
                }
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::RefreshSync => backend.sync.publish(),
        UiAction::RunSpeedTest { remote, options } => {
            let result = rdrive_speedtest::run_speed_test(&remote, options).await;
            let _ = backend
                .tx
                .send(BackendEvent::SpeedTest { remote, result });
        }
        UiAction::SaveSettings { settings } => {
            let saved: AppSettings = backend.config.replace(settings);
            let _ = saved;
        }
        UiAction::SetAutostart { enabled } => {
            match rdrive_platform::set_autostart(enabled) {
                Ok(()) => backend.toast(
                    ToastKind::Success,
                    if enabled {
                        "Autostart ativado."
                    } else {
                        "Autostart desativado."
                    },
                ),
                Err(e) => backend.send_error(e),
            }
        }
        UiAction::UpdateTrayStatus { text } => {
            let _ = backend.tx.send(BackendEvent::TrayStatus(text));
        }
        UiAction::OpenUrl { url } => {
            if let Err(e) = rdrive_platform::open_path(&url) {
                backend.send_error(e);
            }
        }
        UiAction::ApplyBuildRedirect {
            project_path,
            kind,
            target_dir,
        } => {
            let (p, t) = (project_path.clone(), target_dir.clone());
            let result = tokio::task::spawn_blocking(move || {
                rdrive_buildguard::apply_redirect(
                    std::path::Path::new(&p),
                    kind,
                    std::path::Path::new(&t),
                )
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = backend.tx.send(BackendEvent::BuildRedirectDone {
                project_path,
                kind,
                target_dir: Some(target_dir),
                local_copy: false,
                result,
            });
        }
        UiAction::RemoveBuildRedirect { project_path, kind } => {
            let p = project_path.clone();
            let result = tokio::task::spawn_blocking(move || {
                rdrive_buildguard::remove_redirect(std::path::Path::new(&p), kind)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = backend.tx.send(BackendEvent::BuildRedirectDone {
                project_path,
                kind,
                target_dir: None,
                local_copy: false,
                result,
            });
        }
        UiAction::CreateLocalWorkspace {
            project_path,
            kind,
            local_dir,
        } => {
            let result = create_local_workspace(&backend, &project_path, &local_dir).await;
            let _ = backend.tx.send(BackendEvent::BuildRedirectDone {
                project_path,
                kind,
                target_dir: Some(local_dir),
                local_copy: true,
                result,
            });
        }
        UiAction::Quit => {}
    }
}

/// Helper used by the app to know which cache entry is displayed when forcing
/// a refresh (kept here so the cache key type is referenced by the app layer).
#[allow(dead_code)]
/// Copies a cloud project to `local_dir` and keeps it synced back to the
/// cloud, leaving `node_modules` out of both the copy and the sync.
async fn create_local_workspace(
    backend: &Arc<Backend>,
    project: &str,
    local_dir: &str,
) -> Result<String, String> {
    const SKIP: [&str; 1] = ["node_modules"];
    let (remote, rel) = backend
        .mounts
        .active_mounts()
        .into_iter()
        .find_map(|m| {
            rdrive_core::relative_to(project, &m.mount_point.to_string_lossy())
                .map(|rel| (m.remote, rel))
        })
        .ok_or("O projeto não está num drive montado pelo Rdrive.")?;
    let (src, dst) = (project.to_string(), local_dir.to_string());
    let copied = tokio::task::spawn_blocking(move || {
        rdrive_buildguard::copy_project(
            std::path::Path::new(&src),
            std::path::Path::new(&dst),
            &SKIP,
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    let name = std::path::Path::new(local_dir)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    // Local -> cloud. Deleting a file in the copy deletes it in the cloud too,
    // but only files this sync uploaded itself (cloud-only files are left alone).
    backend
        .sync
        .create_pair_with_excludes(
            name,
            local_dir.to_string(),
            remote.clone(),
            rel,
            true,
            true,
            false,
            SKIP.iter().map(|s| s.to_string()).collect(),
        )
        .await?;
    backend.cache.invalidate_remote(&remote);
    Ok(format!(
        "Cópia local criada em {local_dir} ({copied} arquivos) e sincronizada com a nuvem. \
         Abra o projeto por lá e rode o npm install nela."
    ))
}

pub fn listing_key(remote: &str, path: &str, category: rdrive_core::CloudCategory) -> CacheKey {
    CacheKey::listing(remote, path, category)
}

#[allow(dead_code)]
fn _provenance_is_copy(p: CacheProvenance) -> CacheProvenance {
    p
}

//! Crash-safe, versioned automatic folder synchronization.
//!
//! The engine mirrors a local folder to a cloud folder with a Git-like object
//! store under `<remote>:.rdrive-sync/<pair-id>/`:
//!
//! - every file is content-addressed by SHA-256 and uploaded first to a
//!   temporary staging object, verified, then promoted to `objects/<sha256>`;
//! - the visible target file is copied from that verified object and verified
//!   again before the sync is committed;
//! - a journal is persisted before every remote mutation so an interrupted
//!   upload (power loss/crash) is cleaned up and resumed safely on next start;
//! - every completed sync creates an immutable snapshot manifest (local and
//!   remote) that can be restored later.

pub mod storage;

pub use storage::{RcloneStorage, RemoteStorage};

use chrono::{DateTime, Local, Utc};
use notify::Watcher;
use rdrive_core::{
    BackendEvent, SyncPair, SyncPairView, SyncSnapshotInfo, SyncStatus,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Mutex as AsyncMutex;

pub fn sync_root_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive")
        .join("sync")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestEntry {
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SnapshotFile {
    id: String,
    #[serde(default)]
    parent: Option<String>,
    created_at: String,
    #[serde(default)]
    message: Option<String>,
    files: BTreeMap<String, ManifestEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum JournalStep {
    UploadObject,
    VerifyObject,
    MoveObject,
    UpdateTarget,
    VerifyTarget,
    DeleteTarget,
    UploadSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Journal {
    #[serde(default)]
    rel_path: Option<String>,
    sha256: String,
    #[serde(default)]
    size: u64,
    step: JournalStep,
    #[serde(default)]
    staging: String,
    #[serde(default)]
    object: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    snapshot_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PairPersistState {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    snapshot_id: Option<String>,
    #[serde(default)]
    files: BTreeMap<String, ManifestEntry>,
    #[serde(default)]
    snapshots: Vec<SyncSnapshotInfo>,
    #[serde(default)]
    last_sync_at: Option<String>,
    #[serde(default)]
    journal: Option<Journal>,
}

fn default_version() -> u32 {
    1
}

impl Default for PairPersistState {
    fn default() -> Self {
        Self {
            version: 1,
            snapshot_id: None,
            files: BTreeMap::new(),
            snapshots: Vec::new(),
            last_sync_at: None,
            journal: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct StatusFields {
    status: SyncStatus,
    current_file: Option<String>,
    pending_files: usize,
    bytes_done: u64,
    bytes_total: u64,
    last_snapshot: Option<SyncSnapshotInfo>,
    last_sync_at: Option<String>,
    error: Option<String>,
    snapshots: Vec<SyncSnapshotInfo>,
    repaired_files: u64,
    /// Cloud versions preserved as conflict copies in the current sync.
    conflict_files: u64,
}

struct PairRuntime {
    state: AsyncMutex<PairPersistState>,
    lock: AsyncMutex<()>,
    status: Mutex<StatusFields>,
    paused: AtomicBool,
}

impl PairRuntime {
    fn from_state(state: PairPersistState) -> Self {
        let mut status = StatusFields {
            last_sync_at: state.last_sync_at.clone(),
            snapshots: state.snapshots.clone(),
            last_snapshot: state.snapshots.first().cloned(),
            ..Default::default()
        };
        status.status = SyncStatus::Idle;
        Self {
            state: AsyncMutex::new(state),
            lock: AsyncMutex::new(()),
            status: Mutex::new(status),
            paused: AtomicBool::new(false),
        }
    }
}

struct Inner {
    storage: Arc<dyn RemoteStorage>,
    root: PathBuf,
    config: Mutex<Vec<SyncPair>>,
    runtimes: Mutex<HashMap<String, Arc<PairRuntime>>>,
    events: Mutex<Option<UnboundedSender<BackendEvent>>>,
    workers: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    started: AtomicBool,
}

pub struct SyncManager {
    inner: Arc<Inner>,
}

// ---------------------------------------------------------------------------
// Small filesystem helpers
// ---------------------------------------------------------------------------

pub fn sha256_file_sync(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("Abrir '{}': {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Ler '{}': {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub async fn sha256_file(path: &Path) -> Result<String, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || sha256_file_sync(&path))
        .await
        .map_err(|e| format!("Falha ao calcular SHA-256: {e}"))?
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "tmp".to_string());
    let tmp = path.with_file_name(format!(".{file_name}.tmp"));
    {
        let mut file = std::fs::File::create(&tmp)
            .map_err(|e| format!("Criar {}: {e}", tmp.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("Escrever {}: {e}", tmp.display()))?;
        let _ = file.sync_all();
    }
    if std::fs::rename(&tmp, path).is_err() {
        std::fs::copy(&tmp, path)
            .map_err(|e| format!("Substituir {}: {e}", path.display()))?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

fn pairs_path(root: &Path) -> PathBuf {
    root.join("pairs.json")
}

fn pair_dir(root: &Path, pair_id: &str) -> PathBuf {
    root.join("pairs").join(pair_id)
}

fn state_path(root: &Path, pair_id: &str) -> PathBuf {
    pair_dir(root, pair_id).join("state.json")
}

fn snapshots_dir(root: &Path, pair_id: &str) -> PathBuf {
    pair_dir(root, pair_id).join("snapshots")
}

fn snapshot_local_path(root: &Path, pair_id: &str, snapshot_id: &str) -> PathBuf {
    snapshots_dir(root, pair_id).join(format!("{snapshot_id}.json"))
}

fn load_pairs(root: &Path) -> Vec<SyncPair> {
    std::fs::read_to_string(pairs_path(root))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<SyncPair>>(&s).ok())
        .unwrap_or_default()
}

fn save_pairs(root: &Path, pairs: &[SyncPair]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(pairs)
        .map_err(|e| format!("Serializar sincronizações: {e}"))?;
    atomic_write(&pairs_path(root), json.as_bytes())
}

fn load_pair_state(root: &Path, pair: &SyncPair) -> PairPersistState {
    std::fs::read_to_string(state_path(root, &pair.id))
        .ok()
        .and_then(|s| serde_json::from_str::<PairPersistState>(&s).ok())
        .map(|mut st| {
            if st.version == 0 {
                st.version = 1;
            }
            st
        })
        .unwrap_or_default()
}

fn normalize_remote_path(path: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    let normalized = path.trim().replace('\\', "/");
    for part in normalized.split('/') {
        let part = part.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err("O caminho na nuvem não pode conter '..'.".to_string());
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

fn join_rel(base: &str, rel: &str) -> String {
    let base = base.trim_matches('/');
    let rel = rel.trim_start_matches('/');
    if base.is_empty() {
        rel.to_string()
    } else if rel.is_empty() {
        base.to_string()
    } else {
        format!("{base}/{rel}")
    }
}

fn remote_target(remote: &str, path: &str) -> String {
    let path = path.trim_matches('/');
    if path.is_empty() {
        format!("{remote}:")
    } else {
        format!("{remote}:{path}")
    }
}

fn hidden_base(pair: &SyncPair) -> String {
    format!(".rdrive-sync/{}", pair.id)
}

fn staging_target(pair: &SyncPair, marker: &str) -> String {
    remote_target(
        &pair.remote,
        &format!("{}/staging/{marker}.part", hidden_base(pair)),
    )
}

fn object_target(pair: &SyncPair, sha256: &str) -> String {
    remote_target(
        &pair.remote,
        &format!("{}/objects/{sha256}", hidden_base(pair)),
    )
}

fn snapshot_remote_target(pair: &SyncPair, snapshot_id: &str) -> String {
    remote_target(
        &pair.remote,
        &format!("{}/snapshots/{snapshot_id}.json", hidden_base(pair)),
    )
}

/// `src/a.txt` -> `src/a.nuvem-conflito-20261215-231500.txt`.
fn conflict_rel(rel: &str, stamp: &str) -> String {
    let (dir, file) = match rel.rfind('/') {
        Some(i) => (&rel[..=i], &rel[i + 1..]),
        None => ("", rel),
    };
    match file.rfind('.') {
        Some(i) if i > 0 => format!("{dir}{}.nuvem-conflito-{stamp}{}", &file[..i], &file[i..]),
        _ => format!("{dir}{file}.nuvem-conflito-{stamp}"),
    }
}

fn target_remote_target(pair: &SyncPair, rel: &str) -> String {
    remote_target(&pair.remote, &join_rel(&pair.remote_path, rel))
}

fn local_path_for(root: &Path, rel: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in rel.split('/') {
        if !part.is_empty() {
            path.push(part);
        }
    }
    path
}

fn scan_local_manifest(
    root: &Path,
    excludes: &[String],
) -> Result<BTreeMap<String, ManifestEntry>, String> {
    fn walk(
        root: &Path,
        dir: &Path,
        excludes: &[String],
        out: &mut BTreeMap<String, ManifestEntry>,
    ) -> Result<(), String> {
        let entries = std::fs::read_dir(dir)
            .map_err(|e| format!("Ler pasta '{}': {e}", dir.display()))?;
        for entry in entries {
            let entry = match entry {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("Ler pasta '{}': {e}", dir.display())),
            };
            let path = entry.path();
            if !excludes.is_empty() {
                let skip = path
                    .file_name()
                    .is_some_and(|n| excludes.iter().any(|x| n.to_string_lossy() == x.as_str()));
                if skip {
                    continue;
                }
            }
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("Ler '{}': {e}", path.display())),
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(root, &path, excludes, out)?;
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.ends_with(".rdrive-sync-tmp") {
                continue;
            }
            let rel_path = match path.strip_prefix(root) {
                Ok(p) => p,
                Err(_) => continue,
            };
            let rel = rel_path
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("/");
            if rel.is_empty() {
                continue;
            }
            let sha256 = match sha256_file_sync(&path) {
                Ok(h) => h,
                Err(_) if !path.exists() => continue,
                Err(e) => return Err(e),
            };
            out.insert(
                rel,
                ManifestEntry {
                    sha256,
                    size: meta.len(),
                },
            );
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(root, root, excludes, &mut out)?;
    Ok(out)
}

fn short_hash(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let hex = format!("{:x}", hasher.finalize());
    hex[..12].to_string()
}

// ---------------------------------------------------------------------------
// SyncManager
// ---------------------------------------------------------------------------

impl SyncManager {
    pub fn load() -> Arc<Self> {
        Self::with_storage(Arc::new(RcloneStorage), sync_root_dir())
    }

    pub fn with_storage(storage: Arc<dyn RemoteStorage>, root: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&root);
        let pairs = load_pairs(&root);
        let mut runtimes = HashMap::new();
        for pair in &pairs {
            let state = load_pair_state(&root, pair);
            runtimes.insert(pair.id.clone(), Arc::new(PairRuntime::from_state(state)));
        }
        Arc::new(Self {
            inner: Arc::new(Inner {
                storage,
                root,
                config: Mutex::new(pairs),
                runtimes: Mutex::new(runtimes),
                events: Mutex::new(None),
                workers: Mutex::new(HashMap::new()),
                started: AtomicBool::new(false),
            }),
        })
    }

    pub fn set_event_sender(&self, tx: UnboundedSender<BackendEvent>) {
        *self.inner.events.lock().unwrap() = Some(tx);
        self.publish();
    }

    pub fn list_views(&self) -> Vec<SyncPairView> {
        let pairs = self.inner.config.lock().unwrap().clone();
        let runtimes = self.inner.runtimes.lock().unwrap();
        let mut views = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let Some(rt) = runtimes.get(&pair.id) else {
                continue;
            };
            let st = rt.status.lock().unwrap().clone();
            views.push(SyncPairView {
                pair,
                status: st.status,
                current_file: st.current_file,
                pending_files: st.pending_files,
                bytes_done: st.bytes_done,
                bytes_total: st.bytes_total,
                last_snapshot: st.last_snapshot,
                last_sync_at: st.last_sync_at,
                error: st.error,
                snapshots: st.snapshots,
                repaired_files: st.repaired_files,
                conflict_files: st.conflict_files,
            });
        }
        views
    }

    pub fn publish(&self) {
        if let Some(tx) = self.inner.events.lock().unwrap().as_ref() {
            let _ = tx.send(BackendEvent::SyncPairs(self.list_views()));
        }
    }

    fn get_pair(&self, pair_id: &str) -> Option<SyncPair> {
        self.inner
            .config
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.id == pair_id)
            .cloned()
    }

    fn get_runtime(&self, pair_id: &str) -> Option<Arc<PairRuntime>> {
        self.inner.runtimes.lock().unwrap().get(pair_id).cloned()
    }

    fn update_status(&self, rt: &PairRuntime, f: impl FnOnce(&mut StatusFields)) {
        {
            let mut guard = rt.status.lock().unwrap();
            f(&mut guard);
        }
        self.publish();
    }

    async fn persist_state(
        &self,
        pair: &SyncPair,
        rt: &PairRuntime,
        state: &PairPersistState,
    ) -> Result<(), String> {
        let path = state_path(&self.inner.root, &pair.id);
        let json = serde_json::to_string_pretty(state)
            .map_err(|e| format!("Serializar estado da sincronização: {e}"))?;
        tokio::task::spawn_blocking(move || atomic_write(&path, json.as_bytes()))
            .await
            .map_err(|e| format!("Persistir estado: {e}"))??;
        *rt.state.lock().await = state.clone();
        Ok(())
    }

    pub async fn create_pair(
        self: &Arc<Self>,
        name: String,
        local_path: String,
        remote: String,
        remote_path: String,
        auto_watch: bool,
        delete_remote: bool,
        verify_remote: bool,
    ) -> Result<SyncPair, String> {
        self.create_pair_with_excludes(
            name,
            local_path,
            remote,
            remote_path,
            auto_watch,
            delete_remote,
            verify_remote,
            Vec::new(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_pair_with_excludes(
        self: &Arc<Self>,
        name: String,
        local_path: String,
        remote: String,
        remote_path: String,
        auto_watch: bool,
        delete_remote: bool,
        verify_remote: bool,
        excludes: Vec<String>,
    ) -> Result<SyncPair, String> {
        let local_path = local_path.trim().to_string();
        if local_path.is_empty() || !Path::new(&local_path).is_dir() {
            return Err("Selecione uma pasta local existente para sincronizar.".to_string());
        }
        let remote = remote.trim().trim_end_matches(':').to_string();
        if remote.is_empty() {
            return Err("Selecione uma nuvem para sincronizar.".to_string());
        }
        let remote_path = normalize_remote_path(&remote_path)?;
        let mut name = name.trim().to_string();
        if name.is_empty() {
            name = Path::new(&local_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Pasta sincronizada".to_string());
        }
        let pair = SyncPair {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            local_path,
            remote,
            remote_path,
            enabled: true,
            auto_watch,
            delete_remote,
            verify_remote,
            keep_versions: true,
            excludes,
        };
        {
            let mut config = self.inner.config.lock().unwrap();
            config.push(pair.clone());
            save_pairs(&self.inner.root, &config)?;
        }
        let state = PairPersistState::default();
        let rt = Arc::new(PairRuntime::from_state(state));
        self.persist_state(&pair, &rt, &PairPersistState::default()).await?;
        self.inner
            .runtimes
            .lock()
            .unwrap()
            .insert(pair.id.clone(), rt);
        if self.inner.started.load(Ordering::SeqCst) {
            self.restart_worker(&pair.id);
        }
        self.publish();
        Ok(pair)
    }

    pub async fn update_pair(
        self: &Arc<Self>,
        pair: SyncPair,
    ) -> Result<SyncPair, String> {
        let local_path = pair.local_path.trim().to_string();
        if local_path.is_empty() || !Path::new(&local_path).is_dir() {
            return Err("A pasta local não existe.".to_string());
        }
        let remote_path = normalize_remote_path(&pair.remote_path)?;
        let mut updated = pair;
        updated.local_path = local_path;
        updated.remote = updated.remote.trim().trim_end_matches(':').to_string();
        updated.remote_path = remote_path;
        {
            let mut config = self.inner.config.lock().unwrap();
            let Some(existing) = config.iter_mut().find(|p| p.id == updated.id) else {
                return Err("Sincronização não encontrada.".to_string());
            };
            *existing = updated.clone();
            save_pairs(&self.inner.root, &config)?;
        }
        if self.inner.started.load(Ordering::SeqCst) {
            self.restart_worker(&updated.id);
        }
        self.publish();
        Ok(updated)
    }

    pub async fn delete_pair(self: &Arc<Self>, pair_id: &str) -> Result<String, String> {
        if let Some(handle) = self.inner.workers.lock().unwrap().remove(pair_id) {
            handle.abort();
        }
        {
            let mut config = self.inner.config.lock().unwrap();
            let before = config.len();
            config.retain(|p| p.id != pair_id);
            if config.len() == before {
                return Err("Sincronização não encontrada.".to_string());
            }
            save_pairs(&self.inner.root, &config)?;
        }
        self.inner.runtimes.lock().unwrap().remove(pair_id);
        let dir = pair_dir(&self.inner.root, pair_id);
        let _ = tokio::fs::remove_dir_all(dir).await;
        self.publish();
        Ok("Configuração de sincronização removida (os ficheiros não foram apagados).".to_string())
    }

    pub fn start_workers(self: &Arc<Self>) {
        if self.inner.started.swap(true, Ordering::SeqCst) {
            self.publish();
            return;
        }
        let ids: Vec<String> = self
            .inner
            .config
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.id.clone())
            .collect();
        for id in &ids {
            self.restart_worker(id);
        }
        self.publish();
    }

    fn restart_worker(self: &Arc<Self>, pair_id: &str) {
        if let Some(handle) = self.inner.workers.lock().unwrap().remove(pair_id) {
            handle.abort();
        }
        let Some(pair) = self.get_pair(pair_id) else {
            return;
        };
        if !pair.enabled {
            return;
        }
        let Some(rt) = self.get_runtime(pair_id) else {
            return;
        };
        if rt.paused.load(Ordering::SeqCst) {
            return;
        }
        let manager = Arc::clone(self);
        let id = pair_id.to_string();
        let handle = tokio::spawn(async move {
            manager.worker_loop(id, pair).await;
        });
        self.inner
            .workers
            .lock()
            .unwrap()
            .insert(pair_id.to_string(), handle);
    }

    async fn worker_loop(self: Arc<Self>, pair_id: String, pair: SyncPair) {
        let Some(rt) = self.get_runtime(&pair_id) else {
            return;
        };
        if !rt.paused.load(Ordering::SeqCst) {
            let _ = self.sync_pair(&pair_id, false).await;
        }
        if !pair.auto_watch {
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let event_tx = tx.clone();
        let watch_excludes = pair.excludes.clone();
        let watcher = match notify::recommended_watcher(
            move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res {
                    // Ignore churn inside excluded folders (e.g. npm install).
                    let relevant = event.paths.is_empty()
                        || event.paths.iter().any(|p| {
                            !p.components().any(|c| {
                                watch_excludes
                                    .iter()
                                    .any(|x| c.as_os_str().to_string_lossy() == x.as_str())
                            })
                        });
                    if relevant {
                        let _ = event_tx.send(());
                    }
                }
            },
        ) {
            Ok(mut watcher) => match watcher.watch(
                Path::new(&pair.local_path),
                notify::RecursiveMode::Recursive,
            ) {
                Ok(()) => Some(watcher),
                Err(e) => {
                    tracing::warn!(
                        "Watcher de sincronização '{}' indisponível: {e}",
                        pair.name
                    );
                    None
                }
            },
            Err(e) => {
                tracing::warn!("Watcher de sincronização '{}' falhou: {e}", pair.name);
                None
            }
        };
        let _watcher = watcher;
        let _keep_tx = tx;
        let mut interval = tokio::time::interval(Duration::from_secs(120));
        interval.tick().await;
        loop {
            tokio::select! {
                maybe = rx.recv() => {
                    if maybe.is_none() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(1400)).await;
                    while rx.try_recv().is_ok() {}
                    if rt.paused.load(Ordering::SeqCst) {
                        continue;
                    }
                    let _ = self.sync_pair(&pair_id, false).await;
                }
                _ = interval.tick() => {
                    if rt.paused.load(Ordering::SeqCst) {
                        continue;
                    }
                    let _ = self.sync_pair(&pair_id, false).await;
                }
            }
        }
    }

    pub async fn pause_pair(&self, pair_id: &str) -> Result<String, String> {
        let pair = self
            .get_pair(pair_id)
            .ok_or_else(|| "Sincronização não encontrada.".to_string())?;
        let rt = self
            .get_runtime(pair_id)
            .ok_or_else(|| "Sincronização não encontrada.".to_string())?;
        rt.paused.store(true, Ordering::SeqCst);
        self.update_status(&rt, |s| {
            s.status = SyncStatus::Paused;
            s.error = None;
        });
        Ok(format!("Sincronização '{}' pausada.", pair.name))
    }

    pub async fn resume_pair(self: &Arc<Self>, pair_id: &str) -> Result<String, String> {
        let pair = self
            .get_pair(pair_id)
            .ok_or_else(|| "Sincronização não encontrada.".to_string())?;
        let rt = self
            .get_runtime(pair_id)
            .ok_or_else(|| "Sincronização não encontrada.".to_string())?;
        rt.paused.store(false, Ordering::SeqCst);
        self.update_status(&rt, |s| {
            s.status = SyncStatus::Idle;
            s.error = None;
        });
        if self.inner.started.load(Ordering::SeqCst) {
            self.restart_worker(pair_id);
        }
        Ok(format!("Sincronização '{}' retomada.", pair.name))
    }

    pub async fn sync_now(&self, pair_id: &str) -> Result<String, String> {
        self.sync_pair(pair_id, true).await
    }

    async fn sync_pair(&self, pair_id: &str, manual: bool) -> Result<String, String> {
        let Some(pair) = self.get_pair(pair_id) else {
            return Err("Sincronização não encontrada.".to_string());
        };
        let Some(rt) = self.get_runtime(pair_id) else {
            return Err("Sincronização não encontrada.".to_string());
        };
        let _guard = rt.lock.lock().await;
        self.update_status(&rt, |s| {
            s.status = SyncStatus::Scanning;
            s.current_file = None;
            s.pending_files = 0;
            s.bytes_done = 0;
            s.bytes_total = 0;
            s.error = None;
            s.repaired_files = 0;
            s.conflict_files = 0;
        });
        let result = self.run_sync(&pair, &rt, manual).await;
        match &result {
            Ok(_) => {
                self.update_status(&rt, |s| {
                    s.status = SyncStatus::Idle;
                    s.current_file = None;
                    s.pending_files = 0;
                });
            }
            Err(e) => {
                self.update_status(&rt, |s| {
                    s.status = SyncStatus::Error;
                    s.error = Some(e.clone());
                    s.current_file = None;
                });
            }
        }
        result
    }

    async fn recover_journal(
        &self,
        pair: &SyncPair,
        rt: &PairRuntime,
        state: &mut PairPersistState,
    ) -> Result<(), String> {
        let Some(journal) = state.journal.clone() else {
            return Ok(());
        };
        if !journal.staging.is_empty() {
            let _ = self.inner.storage.delete(&journal.staging).await;
        }
        if matches!(
            journal.step,
            JournalStep::MoveObject
                | JournalStep::UpdateTarget
                | JournalStep::VerifyTarget
                | JournalStep::UploadSnapshot
        ) && !journal.object.is_empty()
            && !journal.sha256.is_empty()
        {
            if self.inner.storage.exists(&journal.object).await.unwrap_or(false) {
                match self.inner.storage.sha256(&journal.object).await {
                    Ok(hash) if hash == journal.sha256 => {}
                    _ => {
                        let _ = self.inner.storage.delete(&journal.object).await;
                    }
                }
            }
        }
        state.journal = None;
        self.persist_state(pair, rt, state).await?;
        Ok(())
    }

    async fn run_sync(
        &self,
        pair: &SyncPair,
        rt: &PairRuntime,
        manual: bool,
    ) -> Result<String, String> {
        let local_root = PathBuf::from(&pair.local_path);
        if !local_root.is_dir() {
            return Err(format!("Pasta local não encontrada: {}", pair.local_path));
        }
        let mut state = rt.state.lock().await.clone();
        self.recover_journal(pair, rt, &mut state).await?;

        let scan_root = local_root.clone();
        let scan_excludes = pair.excludes.clone();
        let local_manifest = tokio::task::spawn_blocking(move || {
            scan_local_manifest(&scan_root, &scan_excludes)
        })
            .await
            .map_err(|e| format!("Falha ao analisar a pasta local: {e}"))??;

        let mut changes: Vec<(String, ManifestEntry)> = Vec::new();
        for (rel, entry) in &local_manifest {
            if state.files.get(rel) != Some(entry) {
                changes.push((rel.clone(), entry.clone()));
            }
        }
        let mut deletions: Vec<String> = state
            .files
            .keys()
            .filter(|rel| !local_manifest.contains_key(*rel))
            .cloned()
            .collect();
        deletions.sort();

        if changes.is_empty() && deletions.is_empty() {
            state.last_sync_at = Some(Utc::now().to_rfc3339());
            self.persist_state(pair, rt, &state).await?;
            self.update_status(rt, |s| {
                s.status = SyncStatus::Idle;
                s.last_sync_at = state.last_sync_at.clone();
                s.error = None;
                s.current_file = None;
                s.pending_files = 0;
                s.bytes_done = 0;
                s.bytes_total = 0;
            });
            return Ok("Sem alterações para sincronizar.".to_string());
        }

        if let Some(provider) = rdrive_rclone::remote_provider(&pair.remote).await {
            let limit = rdrive_core::cloud_limit(&provider);
            if let Some(max_bytes) = limit.max_file_bytes {
                for (rel, entry) in &changes {
                    if entry.size > max_bytes {
                        return Err(format!(
                            "O ficheiro '{rel}' ({} ) excede o limite seguro de {} do {}. Usa a página Transferências para dividir automaticamente em partes.",
                            rdrive_core::format_bytes(entry.size),
                            limit.max_file_label,
                            limit.label
                        ));
                    }
                }
            }
        }

        let bytes_total: u64 = changes.iter().map(|(_, e)| e.size).sum();
        let total_ops = changes.len() + deletions.len();
        self.update_status(rt, |s| {
            s.status = SyncStatus::Syncing;
            s.pending_files = total_ops;
            s.bytes_done = 0;
            s.bytes_total = bytes_total;
            s.error = None;
            s.repaired_files = 0;
        });

        let mut bytes_done = 0u64;
        let mut pending = total_ops;
        for (rel, entry) in &changes {
            self.update_status(rt, |s| {
                s.status = SyncStatus::Syncing;
                s.current_file = Some(rel.clone());
                s.pending_files = pending;
                s.bytes_done = bytes_done;
            });
            let local_path = local_path_for(&local_root, rel);
            self.sync_one_file(pair, rt, &mut state, rel, entry, &local_path)
                .await?;
            bytes_done += entry.size;
            pending = pending.saturating_sub(1);
        }

        for rel in &deletions {
            self.update_status(rt, |s| {
                s.status = SyncStatus::Syncing;
                s.current_file = Some(rel.clone());
                s.pending_files = pending;
                s.bytes_done = bytes_done;
            });
            if pair.delete_remote {
                self.delete_remote_file(pair, rt, &mut state, rel).await?;
            }
            pending = pending.saturating_sub(1);
        }

        // Commit snapshot (local manifest + remote manifest).
        let now = Utc::now();
        let manifest_json = serde_json::to_vec(&local_manifest)
            .map_err(|e| format!("Serializar manifesto: {e}"))?;
        let snapshot_id = format!(
            "{}-{}",
            now.format("%Y%m%d-%H%M%S"),
            short_hash(&manifest_json)[..8].to_string()
        );
        let snapshot = SnapshotFile {
            id: snapshot_id.clone(),
            parent: state.snapshot_id.clone(),
            created_at: now.to_rfc3339(),
            message: manual.then(|| "Sincronização manual".to_string()),
            files: local_manifest.clone(),
        };
        let snapshot_bytes = serde_json::to_vec_pretty(&snapshot)
            .map_err(|e| format!("Serializar versão: {e}"))?;
        let snapshot_sha = {
            let mut h = Sha256::new();
            h.update(&snapshot_bytes);
            format!("{:x}", h.finalize())
        };
        let snap_dir = snapshots_dir(&self.inner.root, &pair.id);
        tokio::fs::create_dir_all(&snap_dir)
            .await
            .map_err(|e| format!("Criar {}: {e}", snap_dir.display()))?;
        let local_tmp = snap_dir.join(format!(".{snapshot_id}.json.rdrive-sync-tmp"));
        tokio::fs::write(&local_tmp, &snapshot_bytes)
            .await
            .map_err(|e| format!("Escrever snapshot local: {e}"))?;
        let staging = staging_target(pair, &format!("snap-{snapshot_id}"));
        let remote_snapshot = snapshot_remote_target(pair, &snapshot_id);
        let journal = Journal {
            rel_path: None,
            sha256: snapshot_sha.clone(),
            size: snapshot_bytes.len() as u64,
            step: JournalStep::UploadSnapshot,
            staging: staging.clone(),
            object: remote_snapshot.clone(),
            target: remote_snapshot.clone(),
            snapshot_id: Some(snapshot_id.clone()),
        };
        state.journal = Some(journal);
        self.persist_state(pair, rt, &state).await?;
        let upload_result = async {
            self.inner.storage.upload(&local_tmp, &staging).await?;
            let staged_hash = self.inner.storage.sha256(&staging).await?;
            if staged_hash != snapshot_sha {
                let _ = self.inner.storage.delete(&staging).await;
                return Err("Hash do manifesto remoto não coincide.".to_string());
            }
            self.inner.storage.rename(&staging, &remote_snapshot).await?;
            if pair.verify_remote {
                let remote_hash = self.inner.storage.sha256(&remote_snapshot).await?;
                if remote_hash != snapshot_sha {
                    let _ = self.inner.storage.delete(&remote_snapshot).await;
                    return Err("Hash do manifesto remoto promovido não coincide.".to_string());
                }
            }
            Ok::<(), String>(())
        }
        .await;
        if let Err(e) = upload_result {
            let _ = tokio::fs::remove_file(&local_tmp).await;
            return Err(format!("Falha ao guardar versão na nuvem: {e}"));
        }
        let local_snapshot = snapshot_local_path(&self.inner.root, &pair.id, &snapshot_id);
        if tokio::fs::rename(&local_tmp, &local_snapshot).await.is_err() {
            tokio::fs::copy(&local_tmp, &local_snapshot)
                .await
                .map_err(|e| format!("Guardar snapshot local: {e}"))?;
            let _ = tokio::fs::remove_file(&local_tmp).await;
        }

        let info = SyncSnapshotInfo {
            id: snapshot_id.clone(),
            created_at: snapshot.created_at.clone(),
            files: local_manifest.len(),
            bytes: local_manifest.values().map(|e| e.size).sum(),
            message: snapshot.message.clone(),
        };
        state.files = local_manifest;
        state.snapshot_id = Some(snapshot_id.clone());
        state.last_sync_at = Some(Utc::now().to_rfc3339());
        state.snapshots.insert(0, info.clone());
        state.journal = None;
        self.persist_state(pair, rt, &state).await?;
        self.update_status(rt, |s| {
            s.status = SyncStatus::Idle;
            s.current_file = None;
            s.pending_files = 0;
            s.bytes_done = bytes_total;
            s.bytes_total = bytes_total;
            s.last_snapshot = Some(info.clone());
            s.last_sync_at = state.last_sync_at.clone();
            s.snapshots = state.snapshots.clone();
            s.error = None;
        });
        let conflicts = rt.status.lock().unwrap().conflict_files;
        let conflict_note = if conflicts > 0 {
            format!(" {conflicts} conflito(s): versão da nuvem guardada como '*.nuvem-conflito-*'.")
        } else {
            String::new()
        };
        Ok(format!(
            "Sincronizado: {} alteração(ões), {} remoção(ões), versão {}.{conflict_note}",
            changes.len(),
            deletions.len(),
            snapshot_id
        ))
    }

    async fn sync_one_file(
        &self,
        pair: &SyncPair,
        rt: &PairRuntime,
        state: &mut PairPersistState,
        rel: &str,
        entry: &ManifestEntry,
        local_path: &Path,
    ) -> Result<(), String> {
        let local_hash = sha256_file(local_path).await?;
        if local_hash != entry.sha256 {
            return Err(format!(
                "O ficheiro local '{rel}' mudou durante a sincronização; será reanalisado."
            ));
        }
        let staging = staging_target(pair, &entry.sha256);
        let object = object_target(pair, &entry.sha256);
        let target = target_remote_target(pair, rel);

        let mut object_ok = false;
        if self.inner.storage.exists(&object).await? {
            if pair.verify_remote {
                let hash = self.inner.storage.sha256(&object).await?;
                if hash == entry.sha256 {
                    object_ok = true;
                } else {
                    let _ = self.inner.storage.delete(&object).await;
                }
            } else {
                object_ok = true;
            }
        }

        if !object_ok {
            let _ = self.inner.storage.delete(&staging).await;
            let mut uploaded = false;
            let mut last_err = String::new();
            for _attempt in 0..3 {
                state.journal = Some(Journal {
                    rel_path: Some(rel.to_string()),
                    sha256: entry.sha256.clone(),
                    size: entry.size,
                    step: JournalStep::UploadObject,
                    staging: staging.clone(),
                    object: object.clone(),
                    target: target.clone(),
                    snapshot_id: None,
                });
                self.persist_state(pair, rt, state).await?;
                if let Err(e) = self.inner.storage.upload(local_path, &staging).await {
                    last_err = e;
                    let _ = self.inner.storage.delete(&staging).await;
                    state.journal = None;
                    let _ = self.persist_state(pair, rt, state).await;
                    continue;
                }
                let after_hash = sha256_file(local_path).await?;
                if after_hash != entry.sha256 {
                    let _ = self.inner.storage.delete(&staging).await;
                    state.journal = None;
                    let _ = self.persist_state(pair, rt, state).await;
                    return Err(format!(
                        "O ficheiro local '{rel}' mudou durante o envio; envio cancelado por segurança."
                    ));
                }
                state.journal = Some(Journal {
                    step: JournalStep::VerifyObject,
                    ..state.journal.clone().unwrap()
                });
                self.persist_state(pair, rt, state).await?;
                match self.inner.storage.sha256(&staging).await {
                    Ok(hash) if hash == entry.sha256 => {}
                    Ok(hash) => {
                        last_err = format!(
                            "hash recebido não coincide (esperado {}, obtido {})",
                            entry.sha256, hash
                        );
                        let _ = self.inner.storage.delete(&staging).await;
                        state.journal = None;
                        let _ = self.persist_state(pair, rt, state).await;
                        continue;
                    }
                    Err(e) => {
                        last_err = e;
                        let _ = self.inner.storage.delete(&staging).await;
                        state.journal = None;
                        let _ = self.persist_state(pair, rt, state).await;
                        continue;
                    }
                }
                state.journal = Some(Journal {
                    step: JournalStep::MoveObject,
                    ..state.journal.clone().unwrap()
                });
                self.persist_state(pair, rt, state).await?;
                if let Err(e) = self.inner.storage.rename(&staging, &object).await {
                    last_err = e;
                    let _ = self.inner.storage.delete(&staging).await;
                    state.journal = None;
                    let _ = self.persist_state(pair, rt, state).await;
                    continue;
                }
                if pair.verify_remote {
                    match self.inner.storage.sha256(&object).await {
                        Ok(hash) if hash == entry.sha256 => {
                            uploaded = true;
                            break;
                        }
                        Ok(hash) => {
                            last_err = format!("objeto promovido com hash inválido ({hash})");
                            let _ = self.inner.storage.delete(&object).await;
                        }
                        Err(e) => {
                            last_err = e;
                            let _ = self.inner.storage.delete(&object).await;
                        }
                    }
                    state.journal = None;
                    let _ = self.persist_state(pair, rt, state).await;
                } else {
                    uploaded = true;
                    break;
                }
            }
            if !uploaded {
                state.journal = None;
                let _ = self.persist_state(pair, rt, state).await;
                return Err(format!("Falha ao enviar '{rel}': {last_err}"));
            }
        }

        // Conflict guard: if the cloud copy of a previously synced file was
        // changed by someone else since our last sync, keep that version as a
        // conflict copy instead of silently overwriting it.
        if let Some(prev) = state.files.get(rel).map(|e| e.sha256.clone()) {
            if prev != entry.sha256 && self.inner.storage.exists(&target).await? {
                let remote_hash = self.inner.storage.sha256(&target).await.map_err(|e| {
                    format!("Não foi possível verificar '{rel}' na nuvem antes de sobrescrever: {e}")
                })?;
                if remote_hash != prev && remote_hash != entry.sha256 {
                    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
                    let conflict = target_remote_target(pair, &conflict_rel(rel, &stamp));
                    self.inner.storage.rename(&target, &conflict).await.map_err(|e| {
                        format!(
                            "Conflito em '{rel}': a nuvem foi alterada e a versão dela não pôde ser preservada ({e}). Nada foi sobrescrito."
                        )
                    })?;
                    self.update_status(rt, |s| s.conflict_files += 1);
                }
            }
        }

        if pair.verify_remote && self.inner.storage.exists(&target).await? {
            match self.inner.storage.sha256(&target).await {
                Ok(hash) if hash == entry.sha256 => {
                    state.journal = None;
                    self.persist_state(pair, rt, state).await?;
                    return Ok(());
                }
                Ok(_) | Err(_) => {
                    let _ = self.inner.storage.delete(&target).await;
                }
            }
        }

        let mut target_ok = false;
        let mut last_err = String::new();
        for _attempt in 0..3 {
            state.journal = Some(Journal {
                rel_path: Some(rel.to_string()),
                sha256: entry.sha256.clone(),
                size: entry.size,
                step: JournalStep::UpdateTarget,
                staging: staging.clone(),
                object: object.clone(),
                target: target.clone(),
                snapshot_id: None,
            });
            self.persist_state(pair, rt, state).await?;
            if let Err(e) = self.inner.storage.copy(&object, &target).await {
                last_err = e;
                state.journal = None;
                let _ = self.persist_state(pair, rt, state).await;
                continue;
            }
            state.journal = Some(Journal {
                step: JournalStep::VerifyTarget,
                ..state.journal.clone().unwrap()
            });
            self.persist_state(pair, rt, state).await?;
            if pair.verify_remote {
                match self.inner.storage.sha256(&target).await {
                    Ok(hash) if hash == entry.sha256 => {
                        target_ok = true;
                        break;
                    }
                    Ok(hash) => {
                        last_err = format!("ficheiro na nuvem corrompido (hash {hash}); a limpar");
                        let _ = self.inner.storage.delete(&target).await;
                    }
                    Err(e) => {
                        last_err = e;
                        let _ = self.inner.storage.delete(&target).await;
                    }
                }
                state.journal = None;
                let _ = self.persist_state(pair, rt, state).await;
            } else {
                target_ok = true;
                break;
            }
        }
        if !target_ok {
            state.journal = None;
            let _ = self.persist_state(pair, rt, state).await;
            return Err(format!("Falha ao finalizar '{rel}' na nuvem: {last_err}"));
        }
        state.journal = None;
        self.persist_state(pair, rt, state).await?;
        Ok(())
    }

    async fn delete_remote_file(
        &self,
        pair: &SyncPair,
        rt: &PairRuntime,
        state: &mut PairPersistState,
        rel: &str,
    ) -> Result<(), String> {
        let target = target_remote_target(pair, rel);
        state.journal = Some(Journal {
            rel_path: Some(rel.to_string()),
            sha256: String::new(),
            size: 0,
            step: JournalStep::DeleteTarget,
            staging: String::new(),
            object: String::new(),
            target: target.clone(),
            snapshot_id: None,
        });
        self.persist_state(pair, rt, state).await?;
        let mut last_err = String::new();
        for _ in 0..2 {
            if !self.inner.storage.exists(&target).await? {
                state.journal = None;
                self.persist_state(pair, rt, state).await?;
                return Ok(());
            }
            if let Err(e) = self.inner.storage.delete(&target).await {
                last_err = e;
                continue;
            }
            if !self.inner.storage.exists(&target).await? {
                state.journal = None;
                self.persist_state(pair, rt, state).await?;
                return Ok(());
            }
            last_err = "o ficheiro continua presente na nuvem".to_string();
        }
        Err(format!("Falha ao remover '{rel}' da nuvem: {last_err}"))
    }

    pub async fn verify_pair(&self, pair_id: &str) -> Result<String, String> {
        let Some(pair) = self.get_pair(pair_id) else {
            return Err("Sincronização não encontrada.".to_string());
        };
        let Some(rt) = self.get_runtime(pair_id) else {
            return Err("Sincronização não encontrada.".to_string());
        };
        let _guard = rt.lock.lock().await;
        self.update_status(&rt, |s| {
            s.status = SyncStatus::Verifying;
            s.current_file = None;
            s.error = None;
            s.repaired_files = 0;
        });
        let result = self.run_verify(&pair, &rt).await;
        match &result {
            Ok(_) => self.update_status(&rt, |s| {
                s.status = SyncStatus::Idle;
                s.current_file = None;
                s.pending_files = 0;
            }),
            Err(e) => self.update_status(&rt, |s| {
                s.status = SyncStatus::Error;
                s.error = Some(e.clone());
                s.current_file = None;
            }),
        }
        result
    }

    async fn run_verify(&self, pair: &SyncPair, rt: &PairRuntime) -> Result<String, String> {
        let mut state = rt.state.lock().await.clone();
        self.recover_journal(pair, rt, &mut state).await?;
        if state.snapshot_id.is_none() && state.files.is_empty() {
            // Nothing committed yet: perform a normal sync while the pair
            // lock is already held.
            return self.run_sync(pair, rt, false).await;
        }
        let files = state.files.clone();
        let local_root = PathBuf::from(&pair.local_path);
        let mut corrupted = 0u64;
        let mut repaired = 0u64;
        let mut errors = Vec::new();
        for (rel, entry) in &files {
            self.update_status(rt, |s| {
                s.status = SyncStatus::Verifying;
                s.current_file = Some(rel.clone());
            });
            let target = target_remote_target(pair, rel);
            let target_ok = match self.inner.storage.exists(&target).await {
                Ok(false) => false,
                Ok(true) => match self.inner.storage.sha256(&target).await {
                    Ok(hash) => hash == entry.sha256,
                    Err(e) => {
                        errors.push(format!("{rel}: {e}"));
                        false
                    }
                },
                Err(e) => {
                    errors.push(format!("{rel}: {e}"));
                    false
                }
            };
            if target_ok {
                continue;
            }
            corrupted += 1;
            let _ = self.inner.storage.delete(&target).await;
            let local_path = local_path_for(&local_root, rel);
            if local_path.is_file() {
                match sha256_file(&local_path).await {
                    Ok(local_hash) if local_hash == entry.sha256 => {
                        match self
                            .sync_one_file(pair, rt, &mut state, rel, entry, &local_path)
                            .await
                        {
                            Ok(()) => repaired += 1,
                            Err(e) => errors.push(format!("{rel}: {e}")),
                        }
                    }
                    Ok(_) => errors.push(format!(
                        "{rel}: ficheiro local alterado; sincroniza mais tarde"
                    )),
                    Err(e) => errors.push(format!("{rel}: {e}")),
                }
            } else {
                errors.push(format!("{rel}: cópia local ausente"));
            }
        }
        self.update_status(rt, |s| {
            s.repaired_files = repaired;
            s.current_file = None;
            s.pending_files = 0;
        });
        if errors.is_empty() {
            Ok(format!(
                "Verificação concluída: {repaired} reparado(s) de {corrupted} corrompido(s)/em falta."
            ))
        } else {
            Err(format!(
                "Verificação: {repaired} reparado(s), {corrupted} com problemas: {}",
                errors.join("; ")
            ))
        }
    }

    pub async fn restore_snapshot(
        &self,
        pair_id: &str,
        snapshot_id: &str,
    ) -> Result<String, String> {
        let Some(pair) = self.get_pair(pair_id) else {
            return Err("Sincronização não encontrada.".to_string());
        };
        let Some(rt) = self.get_runtime(pair_id) else {
            return Err("Sincronização não encontrada.".to_string());
        };
        let _guard = rt.lock.lock().await;
        let snapshot_path = snapshot_local_path(&self.inner.root, pair_id, snapshot_id);
        let snapshot_text = tokio::fs::read_to_string(&snapshot_path)
            .await
            .map_err(|e| format!("Versão '{snapshot_id}' não encontrada localmente: {e}"))?;
        let snapshot: SnapshotFile = serde_json::from_str(&snapshot_text)
            .map_err(|e| format!("Versão '{snapshot_id}' inválida: {e}"))?;
        self.update_status(&rt, |s| {
            s.status = SyncStatus::Verifying;
            s.current_file = None;
            s.error = None;
            s.pending_files = snapshot.files.len();
        });
        let result = self
            .run_restore(&pair, &rt, &snapshot)
            .await;
        match &result {
            Ok(_) => self.update_status(&rt, |s| {
                s.status = SyncStatus::Idle;
                s.current_file = None;
                s.pending_files = 0;
                s.error = None;
            }),
            Err(e) => self.update_status(&rt, |s| {
                s.status = SyncStatus::Error;
                s.error = Some(e.clone());
                s.current_file = None;
            }),
        }
        result
    }

    async fn run_restore(
        &self,
        pair: &SyncPair,
        rt: &PairRuntime,
        snapshot: &SnapshotFile,
    ) -> Result<String, String> {
        let mut state = rt.state.lock().await.clone();
        self.recover_journal(pair, rt, &mut state).await?;
        let local_root = PathBuf::from(&pair.local_path);
        let mut restored = 0usize;
        for (rel, entry) in &snapshot.files {
            self.update_status(rt, |s| {
                s.status = SyncStatus::Verifying;
                s.current_file = Some(rel.clone());
            });
            let object = object_target(pair, &entry.sha256);
            let object_ok = match self.inner.storage.exists(&object).await {
                Ok(true) => self
                    .inner
                    .storage
                    .sha256(&object)
                    .await
                    .map(|h| h == entry.sha256)
                    .unwrap_or(false),
                _ => false,
            };
            if !object_ok {
                return Err(format!(
                    "Objeto {} da versão {} em falta ou corrompido na nuvem.",
                    entry.sha256, snapshot.id
                ));
            }
            let target = target_remote_target(pair, rel);
            let mut ok = false;
            let mut last_err = String::new();
            for _ in 0..3 {
                if let Err(e) = self.inner.storage.copy(&object, &target).await {
                    last_err = e;
                    continue;
                }
                match self.inner.storage.sha256(&target).await {
                    Ok(hash) if hash == entry.sha256 => {
                        ok = true;
                        break;
                    }
                    Ok(hash) => {
                        last_err = format!("hash remoto inválido ({hash})");
                        let _ = self.inner.storage.delete(&target).await;
                    }
                    Err(e) => {
                        last_err = e;
                        let _ = self.inner.storage.delete(&target).await;
                    }
                }
            }
            if !ok {
                return Err(format!("Falha ao restaurar '{rel}' na nuvem: {last_err}"));
            }
            let local_path = local_path_for(&local_root, rel);
            if let Some(parent) = local_path.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
            }
            let tmp_name = format!(
                ".{}.rdrive-sync-tmp",
                local_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "restore".to_string())
            );
            let tmp = local_path.with_file_name(tmp_name);
            let _ = tokio::fs::remove_file(&tmp).await;
            self.inner
                .storage
                .download(&object, &tmp)
                .await
                .map_err(|e| format!("Falha ao descarregar '{rel}' para restauro: {e}"))?;
            let hash = sha256_file(&tmp).await?;
            if hash != entry.sha256 {
                let _ = tokio::fs::remove_file(&tmp).await;
                return Err(format!("Hash local inválido ao restaurar '{rel}'."));
            }
            if local_path.exists() {
                let _ = tokio::fs::remove_file(&local_path).await;
            }
            tokio::fs::rename(&tmp, &local_path)
                .await
                .map_err(|e| format!("Substituir '{}': {e}", local_path.display()))?;
            restored += 1;
        }
        for rel in state
            .files
            .keys()
            .filter(|rel| !snapshot.files.contains_key(*rel))
            .cloned()
            .collect::<Vec<_>>()
        {
            let target = target_remote_target(pair, &rel);
            let _ = self.inner.storage.delete(&target).await;
            if pair.verify_remote && self.inner.storage.exists(&target).await.unwrap_or(false) {
                return Err(format!(
                    "Não foi possível remover '{rel}' da nuvem ao restaurar a versão."
                ));
            }
            let local_path = local_path_for(&local_root, &rel);
            let _ = tokio::fs::remove_file(&local_path).await;
        }
        state.files = snapshot.files.clone();
        state.snapshot_id = Some(snapshot.id.clone());
        state.last_sync_at = Some(Utc::now().to_rfc3339());
        state.journal = None;
        if !state.snapshots.iter().any(|s| s.id == snapshot.id) {
            state.snapshots.insert(
                0,
                SyncSnapshotInfo {
                    id: snapshot.id.clone(),
                    created_at: snapshot.created_at.clone(),
                    files: snapshot.files.len(),
                    bytes: snapshot.files.values().map(|e| e.size).sum(),
                    message: snapshot.message.clone(),
                },
            );
        }
        self.persist_state(pair, rt, &state).await?;
        let restored_info = state
            .snapshots
            .iter()
            .find(|s| s.id == snapshot.id)
            .cloned();
        self.update_status(rt, |s| {
            s.status = SyncStatus::Idle;
            s.current_file = None;
            s.pending_files = 0;
            s.last_sync_at = state.last_sync_at.clone();
            s.snapshots = state.snapshots.clone();
            s.last_snapshot = restored_info;
            s.error = None;
        });
        Ok(format!(
            "Versão {} restaurada ({} ficheiro(s)) na nuvem e localmente.",
            snapshot.id, restored
        ))
    }
}

/// Convenience for formatting timestamps in UI contexts if needed.
pub fn format_local_time(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| rfc3339.to_string())
}

// Keep async_trait referenced for downstream implementors.
#[allow(dead_code)]
fn _assert_trait_object(_: &dyn RemoteStorage) {}

#[allow(dead_code)]
fn _assert_send_sync<T: Send + Sync>() {}

#[allow(dead_code)]
fn _check_sync_manager_send_sync() {
    _assert_send_sync::<SyncManager>();
}

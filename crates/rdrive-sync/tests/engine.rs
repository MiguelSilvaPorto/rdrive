use async_trait::async_trait;
use rdrive_sync::{sha256_file_sync, RemoteStorage, RcloneStorage, SyncManager};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rdrive-sync-test-{tag}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sha(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// In-memory-ish remote storage backed by a local directory. Targets have the
/// form `remote:path/in/remote`.
#[derive(Clone)]
struct FakeStorage {
    root: PathBuf,
    uploads: Arc<AtomicUsize>,
    fail_upload_after_write: Arc<AtomicUsize>,
    fail_sha_once: Arc<AtomicUsize>,
    _locks: Arc<Mutex<HashMap<String, ()>>>,
}

impl FakeStorage {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            uploads: Arc::new(AtomicUsize::new(0)),
            fail_upload_after_write: Arc::new(AtomicUsize::new(0)),
            fail_sha_once: Arc::new(AtomicUsize::new(0)),
            _locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn path_for(&self, target: &str) -> PathBuf {
        let path = target.split_once(':').map(|(_, p)| p).unwrap_or(target);
        let mut out = self.root.clone();
        for part in path.trim_matches('/').split('/') {
            if !part.is_empty() {
                out.push(part);
            }
        }
        out
    }

    fn write_raw(&self, target: &str, bytes: &[u8]) {
        let path = self.path_for(target);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    fn read_raw(&self, target: &str) -> Option<Vec<u8>> {
        std::fs::read(self.path_for(target)).ok()
    }

    fn corrupt(&self, target: &str) {
        self.write_raw(target, b"corrupted-remotely-by-test");
    }
}

#[async_trait]
impl RemoteStorage for FakeStorage {
    async fn exists(&self, target: &str) -> Result<bool, String> {
        Ok(self.path_for(target).is_file())
    }

    async fn sha256(&self, target: &str) -> Result<String, String> {
        if self.fail_sha_once.load(Ordering::SeqCst) > 0 {
            self.fail_sha_once.fetch_sub(1, Ordering::SeqCst);
            return Err("simulated transient hash failure".to_string());
        }
        let path = self.path_for(target);
        if !path.is_file() {
            return Err(format!("missing remote object: {target}"));
        }
        sha256_file_sync(&path)
    }

    async fn upload(&self, local: &Path, target: &str) -> Result<(), String> {
        self.uploads.fetch_add(1, Ordering::SeqCst);
        let bytes = std::fs::read(local).map_err(|e| e.to_string())?;
        if self.fail_upload_after_write.load(Ordering::SeqCst) > 0 {
            self.fail_upload_after_write.fetch_sub(1, Ordering::SeqCst);
            // Simulate a power cut mid-upload: partial/corrupted staging file.
            self.write_raw(target, &bytes[..bytes.len().min(4)]);
            return Err("simulated power loss during upload".to_string());
        }
        self.write_raw(target, &bytes);
        Ok(())
    }

    async fn download(&self, target: &str, local: &Path) -> Result<(), String> {
        let bytes = self.read_raw(target).ok_or_else(|| "missing".to_string())?;
        if let Some(parent) = local.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(local, bytes).map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn copy(&self, src: &str, dst: &str) -> Result<(), String> {
        let bytes = self.read_raw(src).ok_or_else(|| format!("missing src {src}"))?;
        self.write_raw(dst, &bytes);
        Ok(())
    }

    async fn rename(&self, src: &str, dst: &str) -> Result<(), String> {
        let bytes = self.read_raw(src).ok_or_else(|| format!("missing src {src}"))?;
        self.write_raw(dst, &bytes);
        let _ = std::fs::remove_file(self.path_for(src));
        Ok(())
    }

    async fn delete(&self, target: &str) -> Result<(), String> {
        let path = self.path_for(target);
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_versions_corruption_repair_and_restore() {
    let root = temp_dir("versions");
    let local = temp_dir("versions-local");
    let remote = temp_dir("versions-remote");
    std::fs::write(local.join("a.txt"), b"version one").unwrap();
    std::fs::create_dir_all(local.join("sub")).unwrap();
    std::fs::write(local.join("sub").join("b.bin"), b"binary content").unwrap();

    let storage = FakeStorage::new(remote.clone());
    let manager = SyncManager::with_storage(Arc::new(storage.clone()), root.clone());
    let pair = manager
        .create_pair(
            "projeto".to_string(),
            local.to_string_lossy().to_string(),
            "test".to_string(),
            "backup/projeto".to_string(),
            false,
            true,
            true,
        )
        .await
        .unwrap();

    let summary = manager.sync_now(&pair.id).await.unwrap();
    assert!(summary.contains("versão"), "{summary}");
    let v1_target_a = "test:backup/projeto/a.txt";
    assert_eq!(storage.read_raw(v1_target_a).unwrap(), b"version one");
    let v1_sha = sha(b"version one");
    assert_eq!(
        storage.sha256(&format!("test:.rdrive-sync/{}/objects/{v1_sha}", pair.id)).await.unwrap(),
        v1_sha
    );
    let views = manager.list_views();
    assert_eq!(views.len(), 1);
    let v1_snapshot = views[0].last_snapshot.clone().unwrap().id;
    assert_eq!(views[0].status, rdrive_core::SyncStatus::Idle);

    // Second version: modify one file, delete another, add a new one.
    std::fs::write(local.join("a.txt"), b"version two").unwrap();
    std::fs::remove_file(local.join("sub").join("b.bin")).unwrap();
    std::fs::write(local.join("c.txt"), b"new file").unwrap();
    manager.sync_now(&pair.id).await.unwrap();
    assert_eq!(storage.read_raw(v1_target_a).unwrap(), b"version two");
    assert!(!storage.exists("test:backup/projeto/sub/b.bin").await.unwrap());
    assert_eq!(storage.read_raw("test:backup/projeto/c.txt").unwrap(), b"new file");
    let views = manager.list_views();
    let v2_snapshot = views[0].last_snapshot.clone().unwrap().id;
    assert_ne!(v1_snapshot, v2_snapshot);
    assert_eq!(views[0].snapshots.len(), 2);
    // Old object preserved for version v1.
    assert!(storage.exists(&format!("test:.rdrive-sync/{}/objects/{v1_sha}", pair.id)).await.unwrap());

    // Corrupt a visible remote file and the object store copy; verify repairs both.
    let v2_sha = sha(b"version two");
    let object_v2 = format!("test:.rdrive-sync/{}/objects/{v2_sha}", pair.id);
    storage.corrupt(v1_target_a);
    storage.corrupt(&object_v2);
    let verify = manager.verify_pair(&pair.id).await.unwrap();
    assert!(verify.contains("1 reparado"), "{verify}");
    assert_eq!(storage.sha256(&object_v2).await.unwrap(), v2_sha);
    assert_eq!(storage.sha256(v1_target_a).await.unwrap(), v2_sha);
    assert_eq!(manager.list_views()[0].repaired_files, 1);

    // Restore the first version (cloud and local) by snapshot id.
    let restore = manager.restore_snapshot(&pair.id, &v1_snapshot).await.unwrap();
    assert!(restore.contains("restaurada"), "{restore}");
    assert_eq!(std::fs::read(local.join("a.txt")).unwrap(), b"version one");
    assert!(local.join("sub").join("b.bin").is_file());
    assert!(!local.join("c.txt").exists());
    assert_eq!(storage.read_raw(v1_target_a).unwrap(), b"version one");
    assert!(!storage.exists("test:backup/projeto/c.txt").await.unwrap());
    assert!(storage.exists("test:backup/projeto/sub/b.bin").await.unwrap());
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(local);
    let _ = std::fs::remove_dir_all(remote);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovers_interrupted_upload_journal_and_corrupted_cloud_file() {
    let root = temp_dir("recover");
    let local = temp_dir("recover-local");
    let remote = temp_dir("recover-remote");
    std::fs::write(local.join("doc.txt"), b"old content").unwrap();
    let storage = FakeStorage::new(remote.clone());
    let manager = SyncManager::with_storage(Arc::new(storage.clone()), root.clone());
    let pair = manager
        .create_pair(
            "docs".to_string(),
            local.to_string_lossy().to_string(),
            "test".to_string(),
            "backup/docs".to_string(),
            false,
            true,
            true,
        )
        .await
        .unwrap();
    manager.sync_now(&pair.id).await.unwrap();
    let old_snapshot = manager.list_views()[0].last_snapshot.clone().unwrap().id;

    // Simulate power cut during next upload: local changed, journal persisted,
    // staging corrupted, and visible cloud file corrupted too.
    std::fs::write(local.join("doc.txt"), b"new content after power cut").unwrap();
    let new_sha = sha(b"new content after power cut");
    let state_path = root
        .join("pairs")
        .join(&pair.id)
        .join("state.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    let staging = format!("test:.rdrive-sync/{}/staging/{new_sha}.part", pair.id);
    let object = format!("test:.rdrive-sync/{}/objects/{new_sha}", pair.id);
    let target = "test:backup/docs/doc.txt".to_string();
    state["journal"] = serde_json::json!({
        "rel_path": "doc.txt",
        "sha256": new_sha,
        "size": 27,
        "step": "verify_object",
        "staging": staging,
        "object": object,
        "target": target,
        "snapshot_id": null,
    });
    std::fs::write(&state_path, serde_json::to_string_pretty(&state).unwrap()).unwrap();
    storage.write_raw(&staging, b"partial");
    storage.corrupt(&target);

    // Startup/manual sync must clean staging, re-upload, verify and commit.
    let summary = manager.sync_now(&pair.id).await.unwrap();
    assert!(summary.contains("versão"), "{summary}");
    assert!(!storage.exists(&staging).await.unwrap());
    assert_eq!(storage.sha256(&target).await.unwrap(), new_sha);
    assert_eq!(storage.sha256(&object).await.unwrap(), new_sha);
    assert_eq!(storage.read_raw(&target).unwrap(), b"new content after power cut");
    let new_snapshot = manager.list_views()[0].last_snapshot.clone().unwrap().id;
    assert_ne!(old_snapshot, new_snapshot);
    // Verify status is clean and no journal remains on disk.
    let state_after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    assert!(state_after.get("journal").is_none() || state_after["journal"].is_null());
    // A failed upload is retried transparently.
    std::fs::write(local.join("doc.txt"), b"retry content").unwrap();
    storage.fail_upload_after_write.store(1, Ordering::SeqCst);
    manager.sync_now(&pair.id).await.unwrap();
    assert_eq!(storage.read_raw(&target).unwrap(), b"retry content");
    assert_eq!(storage.uploads.load(Ordering::SeqCst) >= 4, true);
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(local);
    let _ = std::fs::remove_dir_all(remote);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rclone_storage_roundtrip_against_local_alias_remote() {
    let dir = temp_dir("rclone-storage");
    let remote_root = dir.join("remote");
    std::fs::create_dir_all(&remote_root).unwrap();
    let conf = dir.join("rclone.conf");
    let remote_str = remote_root.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &conf,
        format!("[loc]\ntype = alias\nremote = {remote_str}\n"),
    )
    .unwrap();
    let previous = std::env::var("RCLONE_CONFIG").ok();
    std::env::set_var("RCLONE_CONFIG", &conf);
    let storage = RcloneStorage;
    let local = dir.join("source.bin");
    std::fs::write(&local, b"rclone storage test").unwrap();
    let target = "loc:folder/file.bin";
    assert!(!storage.exists(target).await.unwrap());
    storage.upload(&local, target).await.unwrap();
    assert!(storage.exists(target).await.unwrap());
    assert_eq!(storage.sha256(target).await.unwrap(), sha(b"rclone storage test"));
    storage.copy(target, "loc:folder/copy.bin").await.unwrap();
    storage
        .rename("loc:folder/copy.bin", "loc:folder/moved.bin")
        .await
        .unwrap();
    assert!(storage.exists("loc:folder/moved.bin").await.unwrap());
    let back = dir.join("back.bin");
    storage.download("loc:folder/moved.bin", &back).await.unwrap();
    assert_eq!(std::fs::read(&back).unwrap(), b"rclone storage test");
    storage.delete("loc:folder/moved.bin").await.unwrap();
    storage.delete("loc:folder/moved.bin").await.unwrap();
    assert!(!storage.exists("loc:folder/moved.bin").await.unwrap());
    match previous {
        Some(v) => std::env::set_var("RCLONE_CONFIG", v),
        None => std::env::remove_var("RCLONE_CONFIG"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn excluded_folders_are_not_synced() {
    let root = temp_dir("excl");
    let local = temp_dir("excl-local");
    let remote = temp_dir("excl-remote");
    std::fs::create_dir_all(local.join("node_modules").join("dep")).unwrap();
    std::fs::create_dir_all(local.join("src")).unwrap();
    std::fs::write(local.join("node_modules").join("dep").join("i.js"), b"junk").unwrap();
    std::fs::write(local.join("src").join("app.js"), b"code").unwrap();
    std::fs::write(local.join("package.json"), b"{}").unwrap();

    let storage = FakeStorage::new(remote.clone());
    let manager = SyncManager::with_storage(Arc::new(storage.clone()), root);
    let pair = manager
        .create_pair_with_excludes(
            "p".to_string(),
            local.to_string_lossy().to_string(),
            "test".to_string(),
            "proj".to_string(),
            false,
            false,
            false,
            vec!["node_modules".to_string()],
        )
        .await
        .unwrap();
    manager.sync_now(&pair.id).await.unwrap();
    assert_eq!(storage.read_raw("test:proj/src/app.js").unwrap(), b"code");
    assert!(storage.read_raw("test:proj/package.json").is_some());
    assert!(!storage.exists("test:proj/node_modules/dep/i.js").await.unwrap());
}

fn find_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                find_files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_edit_is_preserved_as_conflict_copy() {
    let root = temp_dir("conf");
    let local = temp_dir("conf-local");
    let remote = temp_dir("conf-remote");
    std::fs::write(local.join("a.txt"), b"one").unwrap();
    std::fs::write(local.join("keep.txt"), b"untouched").unwrap();
    let storage = FakeStorage::new(remote.clone());
    let manager = SyncManager::with_storage(Arc::new(storage.clone()), root);
    let pair = manager
        .create_pair(
            "p".to_string(),
            local.to_string_lossy().to_string(),
            "test".to_string(),
            "proj".to_string(),
            false,
            true,
            true,
        )
        .await
        .unwrap();
    manager.sync_now(&pair.id).await.unwrap();

    // Someone edits a.txt in the cloud AND the user edits it locally.
    storage.write_raw("test:proj/a.txt", b"cloud edit");
    std::fs::write(local.join("a.txt"), b"local edit").unwrap();
    let summary = manager.sync_now(&pair.id).await.unwrap();
    assert!(summary.contains("conflito"), "{summary}");
    assert_eq!(storage.read_raw("test:proj/a.txt").unwrap(), b"local edit");
    let mut files = Vec::new();
    find_files(&remote, &mut files);
    let conflict = files
        .iter()
        .find(|p| p.to_string_lossy().contains("nuvem-conflito"))
        .expect("conflict copy must exist");
    assert!(conflict.to_string_lossy().ends_with(".txt"));
    assert_eq!(std::fs::read(conflict).unwrap(), b"cloud edit");
    assert_eq!(manager.list_views()[0].conflict_files, 1);

    // A plain local edit with an untouched cloud copy is NOT a conflict.
    std::fs::write(local.join("keep.txt"), b"edited").unwrap();
    let summary = manager.sync_now(&pair.id).await.unwrap();
    assert!(!summary.contains("conflito"), "{summary}");
    assert_eq!(manager.list_views()[0].conflict_files, 0);
}

//! Opt-in live sync test against TeraBox through the Rust WebDAV bridge.
//!
//! RDRIVE_TB_COOKIE="ndus=..." cargo test -p rdrive-sync --test terabox_live -- --ignored --nocapture

use rdrive_sync::{sha256_file_sync, RcloneStorage, RemoteStorage, SyncManager};
use rdrive_terabox::{BridgeHandle, TeraBoxConfig};
use std::collections::HashMap;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rdrive-sync-live-{tag}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn live_sync_roundtrip_terabox() {
    let cookie = std::env::var("RDRIVE_TB_COOKIE").expect("RDRIVE_TB_COOKIE not set");
    let config = TeraBoxConfig {
        cookie,
        ..Default::default()
    };
    let mut accounts = HashMap::new();
    accounts.insert("terabox".to_string(), config);
    let bridge = BridgeHandle::start(accounts).await.expect("bridge start");
    let endpoint = bridge.endpoint_for("terabox");
    let work = temp_dir("work");
    let conf = work.join("rclone.conf");
    std::fs::write(
        &conf,
        format!("[terabox]\ntype = webdav\nurl = {endpoint}\nvendor = other\n"),
    )
    .unwrap();
    let previous_conf = std::env::var("RCLONE_CONFIG").ok();
    std::env::set_var("RCLONE_CONFIG", &conf);

    let id = uuid::Uuid::new_v4().simple().to_string();
    let remote_dir = format!("rdrive-sync-live-{id}");
    let local = work.join("local");
    std::fs::create_dir_all(local.join("sub")).unwrap();
    std::fs::write(local.join("a.txt"), b"live sync v1").unwrap();
    std::fs::write(local.join("sub").join("b.txt"), b"nested content").unwrap();
    let sync_root = work.join("sync-state");

    let result = async {
        let manager = SyncManager::with_storage(
            std::sync::Arc::new(RcloneStorage),
            sync_root.clone(),
        );
        let pair = manager
            .create_pair(
                "live".to_string(),
                local.to_string_lossy().to_string(),
                "terabox".to_string(),
                remote_dir.clone(),
                false,
                true,
                true,
            )
            .await?;
        let storage = RcloneStorage;
        let target_a = format!("terabox:{remote_dir}/a.txt");
        let summary1 = manager.sync_now(&pair.id).await?;
        println!("sync v1: {summary1}");
        assert!(summary1.contains("versão"));
        assert_eq!(storage.sha256(&target_a).await?, sha256_file_sync(&local.join("a.txt"))?);
        let v1 = manager.list_views()[0].last_snapshot.clone().unwrap().id;

        std::fs::write(local.join("a.txt"), b"live sync version two").unwrap();
        std::fs::remove_file(local.join("sub").join("b.txt")).unwrap();
        std::fs::write(local.join("c.txt"), b"new live file").unwrap();
        let summary2 = manager.sync_now(&pair.id).await?;
        println!("sync v2: {summary2}");
        assert!(summary2.contains("versão"));
        assert!(!storage.exists(&format!("terabox:{remote_dir}/sub/b.txt")).await?);
        let c_target = format!("terabox:{remote_dir}/c.txt");
        let c_check = work.join("c-check.txt");
        storage.download(&c_target, &c_check).await?;
        assert_eq!(std::fs::read(&c_check).unwrap(), b"new live file");

        // Corrupt the target in the cloud and verify/repair.
        let bad = work.join("bad.bin");
        std::fs::write(&bad, b"corrupted").unwrap();
        storage.upload(&bad, &target_a).await?;
        let verify = manager.verify_pair(&pair.id).await?;
        println!("verify: {verify}");
        assert!(verify.contains("reparado"));
        assert_eq!(
            storage.sha256(&target_a).await?,
            sha256_file_sync(&local.join("a.txt"))?
        );

        // Restore v1 and verify local + remote content.
        let restore = manager.restore_snapshot(&pair.id, &v1).await?;
        println!("restore: {restore}");
        assert_eq!(std::fs::read(local.join("a.txt")).unwrap(), b"live sync v1");
        assert!(local.join("sub").join("b.txt").is_file());
        assert!(!local.join("c.txt").exists());
        assert_eq!(storage.sha256(&target_a).await?, sha256_bytes(b"live sync v1"));
        Ok::<(), String>(())
    }
    .await;

    // Best-effort remote cleanup of the temporary folder and hidden store.
    let mut cleanup_paths = vec![remote_dir.clone()];
    let pair_id = manager_pair_id(&sync_root);
    if !pair_id.is_empty() {
        cleanup_paths.push(format!(".rdrive-sync/{pair_id}"));
    }
    for path in cleanup_paths {
        let mut cmd = rdrive_rclone::data_command();
        cmd.arg("purge").arg(format!("terabox:{path}"));
        let _ = cmd.output().await;
    }
    let _ = std::fs::remove_dir_all(&work);
    match previous_conf {
        Some(v) => std::env::set_var("RCLONE_CONFIG", v),
        None => std::env::remove_var("RCLONE_CONFIG"),
    }
    bridge.abort();
    result.expect("live sync");
}

fn sha256_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn manager_pair_id(sync_root: &std::path::Path) -> String {
    let pairs: Vec<serde_json::Value> = std::fs::read_to_string(sync_root.join("pairs.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    pairs
        .first()
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}



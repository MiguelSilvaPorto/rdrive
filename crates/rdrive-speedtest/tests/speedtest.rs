use rdrive_core::SpeedTestOptions;
use rdrive_speedtest::run_speed_test;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rdrive-speedtest-{tag}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn speed_test_roundtrip_against_local_alias_remote() {
    let dir = temp_dir("alias");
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

    let report = run_speed_test(
        "loc",
        SpeedTestOptions {
            single_mb: 1,
            parallel_files: 2,
            parallel_file_mb: 1,
            transfers: 2,
        },
    )
    .await
    .expect("speed test");
    assert!(report.integrity_ok);
    assert!(report.cleanup_ok);
    assert!(report.single_upload_mb_s > 0.0);
    assert!(report.single_download_mb_s > 0.0);
    assert!(report.parallel_upload_mb_s > 0.0);
    assert!(report.parallel_download_mb_s > 0.0);
    assert_eq!(report.upload_bytes, 3 * 1024 * 1024);
    assert_eq!(report.download_bytes, 3 * 1024 * 1024);
    // Remote test folder must be cleaned up by purge.
    assert!(!remote_root.join(".rdrive-speedtest").exists());

    match previous {
        Some(v) => std::env::set_var("RCLONE_CONFIG", v),
        None => std::env::remove_var("RCLONE_CONFIG"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

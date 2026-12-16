//! Opt-in live speed test against TeraBox through the Rust WebDAV bridge.
//!
//! RDRIVE_TB_COOKIE="ndus=..." cargo test -p rdrive-speedtest --test terabox_live -- --ignored --nocapture

use rdrive_core::SpeedTestOptions;
use rdrive_speedtest::run_speed_test;
use rdrive_terabox::{BridgeHandle, TeraBoxConfig};
use std::collections::HashMap;
use std::path::PathBuf;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn live_speed_test_terabox() {
    let cookie = std::env::var("RDRIVE_TB_COOKIE").expect("RDRIVE_TB_COOKIE not set");
    let config = TeraBoxConfig {
        cookie,
        ..Default::default()
    };
    let mut accounts = HashMap::new();
    accounts.insert("terabox".to_string(), config);
    let bridge = BridgeHandle::start(accounts).await.expect("bridge start");
    let work: PathBuf = std::env::temp_dir().join(format!(
        "rdrive-speedtest-live-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&work).unwrap();
    let conf = work.join("rclone.conf");
    std::fs::write(
        &conf,
        format!(
            "[terabox]\ntype = webdav\nurl = {}\nvendor = other\n",
            bridge.endpoint_for("terabox")
        ),
    )
    .unwrap();
    let previous = std::env::var("RCLONE_CONFIG").ok();
    std::env::set_var("RCLONE_CONFIG", &conf);

    let report = run_speed_test(
        "terabox",
        SpeedTestOptions {
            single_mb: 1,
            parallel_files: 2,
            parallel_file_mb: 1,
            transfers: 2,
        },
    )
    .await
    .expect("live speed test");
    println!(
        "single up {:.2} MB/s / down {:.2} MB/s ; parallel up {:.2} MB/s / down {:.2} MB/s",
        report.single_upload_mb_s,
        report.single_download_mb_s,
        report.parallel_upload_mb_s,
        report.parallel_download_mb_s
    );
    assert!(report.integrity_ok);
    assert!(report.cleanup_ok);

    match previous {
        Some(v) => std::env::set_var("RCLONE_CONFIG", v),
        None => std::env::remove_var("RCLONE_CONFIG"),
    }
    let _ = std::fs::remove_dir_all(work);
    bridge.abort();
}

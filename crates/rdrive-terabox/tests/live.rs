//! Opt-in live checks against TeraBox + official rclone WebDAV backend.
//!
//! Run with:
//!   RDRIVE_TB_COOKIE="ndus=..." cargo test -p rdrive-terabox --test live -- --ignored --nocapture

use rdrive_terabox::{BridgeHandle, TeraBoxClient, TeraBoxConfig};
use std::collections::HashMap;
use std::process::Command;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn live_terabox_bridge_with_official_rclone() {
    let cookie = std::env::var("RDRIVE_TB_COOKIE").expect("RDRIVE_TB_COOKIE not set");
    let config = TeraBoxConfig {
        cookie: cookie.clone(),
        ..Default::default()
    };
    let client = TeraBoxClient::new(config.clone()).expect("client");
    client.check_login().await.expect("check_login");
    let quota = client.quota().await.expect("quota");
    println!("quota total={} used={}", quota.total, quota.used);
    let root = client.list("/").await.expect("list root");
    println!("root entries={}", root.len());

    let mut accounts = HashMap::new();
    accounts.insert("terabox".to_string(), config);
    let bridge = BridgeHandle::start(accounts).await.expect("bridge start");
    let endpoint = bridge.endpoint_for("terabox");
    let tmp = std::env::temp_dir().join(format!(
        "rdrive-tb-live-{}.conf",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::write(
        &tmp,
        format!("[terabox]\ntype = webdav\nurl = {endpoint}\nvendor = other\n"),
    )
    .unwrap();
    let rclone = std::env::var("RDRIVE_RCLONE_BIN").unwrap_or_else(|_| "rclone".to_string());
    let conf = tmp.to_string_lossy().to_string();
    for args in [
        vec![
            "lsd", "terabox:", "--config", &conf, "--timeout", "90s", "--contimeout", "10s",
            "--retries", "1", "--low-level-retries", "1",
        ],
        vec![
            "lsjson", "terabox:", "--max-depth", "1", "--config", &conf, "--timeout", "90s",
            "--contimeout", "10s", "--retries", "1", "--low-level-retries", "1",
        ],
        vec![
            "about", "terabox:", "--json", "--config", &conf, "--timeout", "90s",
            "--contimeout", "10s", "--retries", "1", "--low-level-retries", "1",
        ],
    ] {
        let output = Command::new(&rclone)
            .args(&args)
            .output()
            .expect("spawn rclone");
        println!(
            "rclone {}\nstatus={}\nstdout={}\nstderr={}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.status.success(), "rclone command failed");
    }
    let _ = std::fs::remove_file(&tmp);
    bridge.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn live_terabox_roundtrip_temp_folder() {
    let cookie = std::env::var("RDRIVE_TB_COOKIE").expect("RDRIVE_TB_COOKIE not set");
    let config = TeraBoxConfig {
        cookie,
        ..Default::default()
    };
    let client = TeraBoxClient::new(config.clone()).expect("client");
    let mut accounts = HashMap::new();
    accounts.insert("terabox".to_string(), config);
    let bridge = BridgeHandle::start(accounts).await.expect("bridge start");
    let endpoint = bridge.endpoint_for("terabox");
    let id = uuid::Uuid::new_v4().simple().to_string();
    let remote_dir = format!("rdrive-rust-test-{id}");
    let tmp_dir = std::env::temp_dir().join(format!("rdrive-tb-rw-{id}"));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let local_src = tmp_dir.join("src.bin");
    let data: Vec<u8> = (0..(4 * 1024 * 1024 + 123))
        .map(|i| ((i * 31 + 7) % 251) as u8)
        .collect();
    std::fs::write(&local_src, &data).unwrap();
    let local_back = tmp_dir.join("back.bin");
    let conf_path = tmp_dir.join("rclone.conf");
    std::fs::write(
        &conf_path,
        format!("[terabox]\ntype = webdav\nurl = {endpoint}\nvendor = other\n"),
    )
    .unwrap();
    let conf = conf_path.to_string_lossy().to_string();
    let rclone = std::env::var("RDRIVE_RCLONE_BIN").unwrap_or_else(|_| "rclone".to_string());
    let run = |args: Vec<String>| {
        let rclone = rclone.clone();
        async move {
            let output = tokio::process::Command::new(&rclone)
                .args(&args)
                .output()
                .await
                .expect("spawn rclone");
            println!(
                "rclone {}\nstatus={}\nstdout={}\nstderr={}",
                args.join(" "),
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            output
        }
    };
    let base_flags = [
        "--config",
        &conf,
        "--timeout",
        "90s",
        "--contimeout",
        "10s",
        "--retries",
        "1",
        "--low-level-retries",
        "1",
    ];
    let mut failed = None;
    let mkdir = run(
        ["mkdir", &format!("terabox:{remote_dir}")]
            .iter()
            .map(|s| s.to_string())
            .chain(base_flags.iter().map(|s| s.to_string()))
            .collect::<Vec<_>>(),
    )
    .await;
    if !mkdir.status.success() {
        failed = Some("mkdir failed".to_string());
    }
    if failed.is_none() {
        let remote_file = format!("terabox:{remote_dir}/src.bin");
        let src = local_src.to_string_lossy().to_string();
        let copy = run(
            ["copyto", &src, &remote_file]
                .iter()
                .map(|s| s.to_string())
                .chain(base_flags.iter().map(|s| s.to_string()))
                .collect::<Vec<_>>(),
        )
        .await;
        if !copy.status.success() {
            failed = Some("upload failed".to_string());
        }
    }
    if failed.is_none() {
        let local_small = tmp_dir.join("small.txt");
        let small_data = b"hello terabox rust bridge";
        std::fs::write(&local_small, small_data).unwrap();
        let remote_small = format!("terabox:{remote_dir}/small.txt");
        let src = local_small.to_string_lossy().to_string();
        let copy = run(
            ["copyto", &src, &remote_small]
                .iter()
                .map(|s| s.to_string())
                .chain(base_flags.iter().map(|s| s.to_string()))
                .collect::<Vec<_>>(),
        )
        .await;
        if !copy.status.success() {
            failed = Some("small upload failed".to_string());
        } else {
            let back_small = tmp_dir.join("small-back.txt").to_string_lossy().to_string();
            let copy = run(
                ["copyto", &remote_small, &back_small]
                    .iter()
                    .map(|s| s.to_string())
                    .chain(base_flags.iter().map(|s| s.to_string()))
                    .collect::<Vec<_>>(),
            )
            .await;
            if !copy.status.success()
                || std::fs::read(&back_small).ok().as_deref() != Some(small_data.as_slice())
            {
                failed = Some("small download mismatch".to_string());
            }
        }
    }
    if failed.is_none() {
        let remote_file = format!("terabox:{remote_dir}/src.bin");
        let cat = run(
            ["cat", &remote_file, "--head", "64"]
                .iter()
                .map(|s| s.to_string())
                .chain(base_flags.iter().map(|s| s.to_string()))
                .collect::<Vec<_>>(),
        )
        .await;
        if !cat.status.success() || cat.stdout.as_slice() != &data[..64] {
            failed = Some("range preview failed".to_string());
        }
    }
    if failed.is_none() {
        let remote_file = format!("terabox:{remote_dir}/src.bin");
        let back = local_back.to_string_lossy().to_string();
        let copy = run(
            ["copyto", &remote_file, &back]
                .iter()
                .map(|s| s.to_string())
                .chain(base_flags.iter().map(|s| s.to_string()))
                .collect::<Vec<_>>(),
        )
        .await;
        if !copy.status.success() || std::fs::read(&local_back).ok().as_deref() != Some(data.as_slice()) {
            failed = Some("download mismatch".to_string());
        }
    }
    if failed.is_none() {
        let remote_file = format!("terabox:{remote_dir}/src.bin");
        let remote_copy = format!("terabox:{remote_dir}/copy.bin");
        let remote_moved = format!("terabox:{remote_dir}/moved.bin");
        let copy = run(
            ["copyto", &remote_file, &remote_copy]
                .iter()
                .map(|s| s.to_string())
                .chain(base_flags.iter().map(|s| s.to_string()))
                .collect::<Vec<_>>(),
        )
        .await;
        if !copy.status.success() {
            failed = Some("server-side copy failed".to_string());
        } else {
            let mv = run(
                ["moveto", &remote_copy, &remote_moved]
                    .iter()
                    .map(|s| s.to_string())
                    .chain(base_flags.iter().map(|s| s.to_string()))
                    .collect::<Vec<_>>(),
            )
            .await;
            if !mv.status.success() {
                failed = Some("server-side move failed".to_string());
            }
        }
    }
    if failed.is_none() {
        let cleanup = run(
            ["deletefile", &format!("terabox:{remote_dir}/src.bin"), "--config", &conf]
                .iter()
                .map(|s| s.to_string())
                .chain(base_flags[2..].iter().map(|s| s.to_string()))
                .collect::<Vec<_>>(),
        )
        .await;
        if !cleanup.status.success() {
            failed = Some("delete failed".to_string());
        }
    }
    // Always try to remove the temporary remote folder (recursive delete).
    if let Err(e) = client.delete_paths(&[format!("/{remote_dir}")]).await {
        eprintln!("cleanup warning: {e}");
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    bridge.abort();
    if let Some(err) = failed {
        panic!("roundtrip failed: {err}");
    }
}

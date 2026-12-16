use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn terabox_config_is_written_and_exposed_through_webdav_bridge_config() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("rdrive-rclone-test-{stamp}"));
    std::fs::create_dir_all(&dir).unwrap();
    let conf = dir.join("rclone.conf");
    std::fs::write(
        &conf,
        "[other]\ntype = local\n\n[terabox]\ntype = terabox\ncookie = ndus=abc; lang=en\n",
    )
    .unwrap();
    let previous = std::env::var("RCLONE_CONFIG").ok();
    std::env::set_var("RCLONE_CONFIG", &conf);

    let remotes = rdrive_rclone::terabox_remotes().await;
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "terabox");
    assert_eq!(remotes[0].cookie, "ndus=abc; lang=en");

    let created = rdrive_rclone::create_remote(
        "tb2".to_string(),
        "terabox".to_string(),
        vec![("cookie".to_string(), "ndus=xyz".to_string())],
    )
    .await
    .expect("create terabox remote");
    assert!(created.contains("tb2"));
    let remotes = rdrive_rclone::terabox_remotes().await;
    assert_eq!(remotes.len(), 2);
    assert!(remotes.iter().any(|r| r.name == "tb2"));

    let endpoints = HashMap::from([
        (
            "terabox".to_string(),
            "http://127.0.0.1:12345/tok/terabox".to_string(),
        ),
        (
            "tb2".to_string(),
            "http://127.0.0.1:12345/tok/tb2".to_string(),
        ),
    ]);
    let bridge_conf = rdrive_rclone::write_bridge_config(&endpoints)
        .await
        .expect("bridge config");
    let rendered = std::fs::read_to_string(&bridge_conf).unwrap();
    assert!(rendered.contains("[other]"));
    assert!(rendered.contains("type = local"));
    assert!(rendered.contains("[terabox]"));
    assert!(rendered.contains("type = webdav"));
    assert!(rendered.contains("url = http://127.0.0.1:12345/tok/terabox"));
    assert!(rendered.contains("vendor = other"));
    assert!(rendered.contains("url = http://127.0.0.1:12345/tok/tb2"));
    assert!(!rendered.contains("type = terabox"));

    rdrive_rclone::delete_remote("tb2".to_string())
        .await
        .expect("delete terabox remote");
    let after = std::fs::read_to_string(&conf).unwrap();
    assert!(!after.contains("[tb2]"));
    assert!(after.contains("[terabox]"));

    // Full cookies and names with spaces are normalized automatically.
    rdrive_rclone::delete_remote("terabox".to_string())
        .await
        .expect("delete seed terabox remote");
    let created = rdrive_rclone::create_remote(
        "Meu TeraBox HDD".to_string(),
        "terabox".to_string(),
        vec![(
            "cookie".to_string(),
            "Cookie: ndus=FullCookieValue12345678901234567890; lang=pt; Path=/; HttpOnly".to_string(),
        )],
    )
    .await
    .expect("create with full cookie");
    assert!(created.contains("Meu_TeraBox_HDD"), "{created}");
    let remotes = rdrive_rclone::terabox_remotes().await;
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "Meu_TeraBox_HDD");
    assert_eq!(
        remotes[0].cookie,
        "ndus=FullCookieValue12345678901234567890; lang=pt"
    );
    rdrive_rclone::update_terabox_cookie(
        "Meu_TeraBox_HDD",
        "ndus=UpdatedCookie123456789012345678901234; lang=en\nlang=pt",
    )
    .await
    .expect("update with full cookie");
    let remotes = rdrive_rclone::terabox_remotes().await;
    assert_eq!(
        remotes[0].cookie,
        "ndus=UpdatedCookie123456789012345678901234; lang=en"
    );

    // Pasting the cookie in the Nome field moves it to Cookie and falls back
    // to a safe default remote name.
    rdrive_rclone::delete_remote("Meu_TeraBox_HDD".to_string())
        .await
        .expect("delete named terabox remote");
    let cookie_in_name = "ndus=CookieInName123456789012345678901234; lang=en; Path=/";
    let created = rdrive_rclone::create_remote(
        cookie_in_name.to_string(),
        "terabox".to_string(),
        vec![],
    )
    .await
    .expect("cookie pasted in name");
    assert!(created.contains("terabox"), "{created}");
    let remotes = rdrive_rclone::terabox_remotes().await;
    assert_eq!(remotes[0].name, "terabox");
    assert_eq!(
        remotes[0].cookie,
        "ndus=CookieInName123456789012345678901234; lang=en"
    );

    match previous {
        Some(v) => std::env::set_var("RCLONE_CONFIG", v),
        None => std::env::remove_var("RCLONE_CONFIG"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&bridge_conf);
}

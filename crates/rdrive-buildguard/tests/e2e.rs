//! End-to-end: a real `cargo build` inside a fake "mount" is detected, then
//! redirected to a local dir, and the next build writes artifacts there.

use rdrive_core::{ArtifactKind, BackendEvent, BuildRedirectSettings};
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
fn detects_cargo_in_mount_and_redirects_target() {
    let root = std::env::temp_dir().join(format!("rdrive-e2e-{}", std::process::id()));
    let mount = root.join("fake-mount");
    let project = mount.join("demo");
    let local = root.join("local-cache").join("target");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(
        project.join("Cargo.toml"),
        "[package]\nname=\"demo\"\nversion=\"0.1.0\"\nedition=\"2021\"\nbuild=\"build.rs\"\n",
    )
    .unwrap();
    std::fs::write(project.join("src/main.rs"), "fn main(){}").unwrap();
    // Keeps cargo alive long enough for the 3 s poll to see it.
    std::fs::write(
        project.join("build.rs"),
        "fn main(){ std::thread::sleep(std::time::Duration::from_secs(9)); }",
    )
    .unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mount_text = mount.to_string_lossy().to_string();
    rdrive_buildguard::spawn_watcher(
        &rt,
        tx,
        move || vec![mount_text.clone()],
        || BuildRedirectSettings::default(),
        |_, _| {},
    );

    let cargo = |dir: &std::path::Path| {
        let mut c = Command::new("cargo");
        c.args(["build", "--offline", "--quiet"])
            .current_dir(dir)
            .env_remove("CARGO_TARGET_DIR")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    };
    let mut child = cargo(&project).spawn().unwrap();

    let prompt = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(25), async {
            loop {
                if let Some(BackendEvent::BuildRedirectPrompt(p)) = rx.recv().await {
                    return p;
                }
            }
        })
        .await
        .expect("no prompt within 25s")
    });
    let _ = child.kill();
    let _ = child.wait();

    assert_eq!(prompt.kind, ArtifactKind::CargoTarget);
    assert!(prompt.trigger.to_lowercase().contains("cargo") || prompt.trigger.to_lowercase().contains("rustc"));
    assert_eq!(
        prompt.project_path.replace('\\', "/").to_lowercase(),
        project.to_string_lossy().replace('\\', "/").to_lowercase()
    );

    rdrive_buildguard::apply_redirect(&project, ArtifactKind::CargoTarget, &local).unwrap();
    // Faster build for the second run.
    std::fs::write(project.join("build.rs"), "fn main(){}").unwrap();
    assert!(cargo(&project).status().unwrap().success());
    assert!(local.join("debug").is_dir(), "artifacts must land in the local dir");
    assert!(!project.join("target").join("debug").exists(), "nothing should be built in the mount");

    rdrive_buildguard::remove_redirect(&project, ArtifactKind::CargoTarget).unwrap();
    assert!(!rdrive_buildguard::is_redirected(&project, ArtifactKind::CargoTarget));
    let _ = std::fs::remove_dir_all(&root);
}

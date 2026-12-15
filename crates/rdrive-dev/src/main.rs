//! `rdrive-dev` — hot-swap development runner.
//!
//! How it works:
//! 1. The running app is never executed from `target/`: it runs from a
//!    versioned copy in `.rdrive-dev/runs/`. That means the Cargo linker can
//!    overwrite `target/debug/rdrive-app(.exe)` freely while the old app is
//!    still open on screen.
//! 2. A file watcher detects source changes under `crates/` and `Cargo.toml`.
//! 3. `cargo build -p rdrive-app` runs in the background (using Cargo's normal
//!    incremental cache), while the old app stays open and usable.
//! 4. On a successful build the new binary is copied to a fresh versioned
//!    path, spawned, and the old process is closed right after — instant swap.
//!    On a failed build the old app keeps running untouched.

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn main() {
    if let Err(e) = run() {
        eprintln!("[rdrive-dev] erro fatal: {e}");
        std::process::exit(1);
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn target_dir(root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => root.join("target"),
    }
}

fn app_binary(root: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "Rdrive.exe" } else { "Rdrive" };
    target_dir(root).join("debug").join(exe)
}

fn runnable_file_name() -> &'static str {
    if cfg!(windows) {
        "Rdrive.exe"
    } else {
        "Rdrive"
    }
}

fn runs_dir(root: &Path) -> PathBuf {
    root.join(".rdrive-dev").join("runs")
}

fn timestamp_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn run() -> Result<(), String> {
    let root = workspace_root();
    let runs = runs_dir(&root);
    std::fs::create_dir_all(&runs).map_err(|e| format!("criar {}: {e}", runs.display()))?;

    println!("[rdrive-dev] workspace: {}", root.display());

    let (tx, rx) = mpsc::channel::<()>();
    let mut watcher: RecommendedWatcher = notify::recommended_watcher(move |res: Result<Event, _>| {
        if let Ok(event) = res {
            if is_relevant(&event) {
                let _ = tx.send(());
            }
        }
    })
    .map_err(|e| format!("watcher: {e}"))?;

    let crates_dir = root.join("crates");
    watcher
        .watch(&crates_dir, RecursiveMode::Recursive)
        .map_err(|e| format!("watch {}: {e}", crates_dir.display()))?;
    // Watch the root non-recursively only to catch Cargo.toml edits (never
    // target/ or .rdrive-dev/).
    let _ = watcher.watch(&root, RecursiveMode::NonRecursive);

    // Initial build (uses Cargo cache; fast after the first time).
    cargo_build(&root)?;
    let mut current: Option<Child> = None;
    spawn_new(&root, &runs, &mut current)?;
    println!("[rdrive-dev] app em execução. Altere ficheiros em crates/ para hot-swap. Ctrl+C para sair.");

    loop {
        // Wait for a relevant change, then debounce bursts of file events.
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => {
                reap_if_exited(&mut current);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let mut deadline = Instant::now() + Duration::from_millis(280);
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            if rx.recv_timeout(remaining).is_err() {
                break;
            }
            deadline = Instant::now() + Duration::from_millis(280);
        }

        println!("\n[rdrive-dev] alteração detetada — a compilar em segundo plano (a app atual continua aberta)...");
        let started = Instant::now();
        match cargo_build(&root) {
            Ok(()) => {
                println!(
                    "[rdrive-dev] build concluído em {:.1}s — a trocar para a nova versão...",
                    started.elapsed().as_secs_f32()
                );
                match spawn_new(&root, &runs, &mut current) {
                    Ok(()) => {
                        if let Some(child) = current.as_ref() {
                            println!("[rdrive-dev] hot-swap concluído (PID {}).", child.id());
                        }
                    }
                    Err(e) => {
                        eprintln!("[rdrive-dev] falha no swap: {e}");
                    }
                }
            }
            Err(e) => {
                eprintln!(
                    "[rdrive-dev] build falhou ({e}). A versão anterior continua aberta e funcional."
                );
            }
        }

        // Drain any events produced while building (e.g. editor saves during
        // compilation) and trigger another rebuild if needed.
        while rx.try_recv().is_ok() {}
    }

    if let Some(mut child) = current {
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok(())
}

fn is_relevant(event: &Event) -> bool {
    if event.paths.is_empty() {
        return false;
    }
    event.paths.iter().any(|p| {
        let s = p.to_string_lossy().replace('\\', "/");
        if s.contains("/.rdrive-dev/") || s.contains("/target/") {
            return false;
        }
        if s.contains("/crates/") {
            // Ignore editor temp/swap files.
            !(s.ends_with('~') || s.ends_with(".swp") || s.ends_with(".tmp"))
        } else {
            // Root-level watch: only manifests/config changes.
            s.ends_with("/Cargo.toml")
                || s.ends_with("/.cargo/config.toml")
                || s == "Cargo.toml"
                || s.ends_with("Cargo.toml")
        }
    })
}

fn cargo_bin() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string())
}

fn reap_if_exited(current: &mut Option<Child>) {
    if let Some(child) = current.as_mut() {
        if let Ok(Some(_)) = child.try_wait() {
            println!("[rdrive-dev] a app foi fechada; aguardando alterações para a reabrir.");
            *current = None;
        }
    }
}

fn cargo_build(root: &Path) -> Result<(), String> {
    let status = Command::new(cargo_bin())
        .current_dir(root)
        .args(["build", "-p", "rdrive-app"])
        .status()
        .map_err(|e| format!("executar cargo build: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build falhou ({status})"));
    }
    Ok(())
}

fn spawn_new(root: &Path, runs: &Path, current: &mut Option<Child>) -> Result<(), String> {
    let built = app_binary(root);
    if !built.exists() {
        return Err(format!("binário não encontrado: {}", built.display()));
    }

    // Each run lives in its own timestamped folder but always uses the same
    // executable name (Rdrive.exe), so Task Manager shows "Rdrive" with its
    // embedded icon while Cargo remains free to overwrite target/debug.
    let dir_name = format!("run-{}", timestamp_millis());
    let run_dir = runs.join(&dir_name);
    std::fs::create_dir_all(&run_dir)
        .map_err(|e| format!("criar {}: {e}", run_dir.display()))?;
    let runnable = run_dir.join(runnable_file_name());
    std::fs::copy(&built, &runnable)
        .map_err(|e| format!("copiar binário para {}: {e}", runnable.display()))?;

    let child = Command::new(&runnable)
        .current_dir(root)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("iniciar {}: {e}", runnable.display()))?;

    // Let the new window come up before closing the old one so the swap feels
    // instant and never leaves the user without a window.
    std::thread::sleep(Duration::from_millis(220));
    if let Some(mut old) = current.take() {
        let _ = old.kill();
        let _ = old.wait();
    }
    *current = Some(child);

    cleanup_old_runs(runs, &dir_name);
    Ok(())
}

fn cleanup_old_runs(runs: &Path, keep_dir: &str) {
    let Ok(entries) = std::fs::read_dir(runs) else {
        return;
    };
    let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            if name == keep_dir {
                return None;
            }
            let modified = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((modified, p))
        })
        .collect();
    dirs.sort_by_key(|(t, _)| *t);
    // Keep the 2 most recent old run folders; delete older ones (best effort).
    let cutoff = dirs.len().saturating_sub(2);
    for (_, path) in dirs.into_iter().take(cutoff) {
        let _ = std::fs::remove_dir_all(&path);
    }
    // Clean up legacy flat copies from older versions of the dev runner.
    if let Ok(entries) = std::fs::read_dir(runs) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

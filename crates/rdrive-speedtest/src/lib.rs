//! Real-network upload/download speed test against a configured cloud remote.
//!
//! Works before or after mounting because it talks to the remote through the
//! same rclone data config (including the TeraBox Rust WebDAV bridge). Tests
//! single-file and multi-file transfers, verifies downloaded bytes by SHA-256
//! and always cleans up the temporary remote folder and local files.

use chrono::Utc;
use rdrive_core::{SpeedTestOptions, SpeedTestReport};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;
use tokio::process::Command;

const MIB: u64 = 1024 * 1024;

fn sha256_file_sync(path: &Path) -> Result<String, String> {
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

fn create_random_file_sync(path: &Path, size: u64) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
    }
    let mut file = std::fs::File::create(path)
        .map_err(|e| format!("Criar '{}': {e}", path.display()))?;
    let mut state: u64 = 0x9E3779B97F4A7C15
        ^ (size.wrapping_mul(0xD6E8FEB86659FD93))
        ^ (path.to_string_lossy().len() as u64);
    let mut buf = vec![0u8; 128 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        let chunk = remaining.min(buf.len() as u64) as usize;
        for i in 0..chunk {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            buf[i] = (state >> 24) as u8;
        }
        file.write_all(&buf[..chunk])
            .map_err(|e| format!("Escrever '{}': {e}", path.display()))?;
        remaining -= chunk as u64;
    }
    file.sync_all().ok();
    Ok(())
}

fn rclone() -> Command {
    let mut cmd = rdrive_rclone::data_command();
    cmd.kill_on_drop(true);
    cmd
}

async fn run_rclone(operation: &str, mut cmd: Command) -> Result<(), String> {
    let output = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Falha ao iniciar rclone ({operation}): {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    Err(format!("rclone {operation}: {detail}"))
}

fn add_common_flags(cmd: &mut Command) {
    cmd.arg("--retries")
        .arg("1")
        .arg("--low-level-retries")
        .arg("2")
        .arg("--contimeout")
        .arg("15s")
        .arg("--timeout")
        .arg("120s");
}

async fn timed_copyto(src: &str, dst: &str, transfers: Option<u32>) -> Result<f64, String> {
    let mut cmd = rclone();
    cmd.arg("copyto").arg(src).arg(dst);
    if let Some(t) = transfers {
        cmd.arg("--transfers")
            .arg(t.max(1).to_string())
            .arg("--checkers")
            .arg(t.max(1).to_string());
    }
    add_common_flags(&mut cmd);
    let started = Instant::now();
    run_rclone("copyto", cmd).await?;
    Ok(started.elapsed().as_secs_f64().max(0.001))
}

async fn timed_copy_dir(src: &str, dst: &str, transfers: u32) -> Result<f64, String> {
    let mut cmd = rclone();
    cmd.arg("copy").arg(src).arg(dst);
    cmd.arg("--transfers")
        .arg(transfers.max(1).to_string())
        .arg("--checkers")
        .arg(transfers.max(1).to_string());
    add_common_flags(&mut cmd);
    let started = Instant::now();
    run_rclone("copy", cmd).await?;
    Ok(started.elapsed().as_secs_f64().max(0.001))
}

fn mb_per_second(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.0 {
        0.0
    } else {
        bytes as f64 / MIB as f64 / secs
    }
}

pub async fn run_speed_test(
    remote: &str,
    options: SpeedTestOptions,
) -> Result<SpeedTestReport, String> {
    let options = options.clamped();
    let remote = remote.trim().trim_end_matches(':').to_string();
    if remote.is_empty() {
        return Err("Remote inválido para teste de velocidade.".to_string());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let local_root: PathBuf = std::env::temp_dir().join(format!("rdrive-speedtest-{id}"));
    let single_path = local_root.join("single.bin");
    let parallel_dir = local_root.join("parallel");
    let down_single_path = local_root.join("down-single.bin");
    let down_parallel_dir = local_root.join("down-parallel");
    let single_size = options.single_mb as u64 * MIB;
    let parallel_file_size = options.parallel_file_mb as u64 * MIB;
    let parallel_total = parallel_file_size * options.parallel_files as u64;
    let remote_base = format!("{remote}:.rdrive-speedtest/{id}");
    let remote_single = format!("{remote_base}/single.bin");
    let remote_parallel_parent = format!("{remote_base}/parallel/");
    let remote_parallel_copy_target = format!("{remote_base}/parallel");

    let inner = async {
        let create_root = local_root.clone();
        let single_path_c = single_path.clone();
        let parallel_dir_c = parallel_dir.clone();
        let parallel_files = options.parallel_files;
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            std::fs::create_dir_all(&create_root)
                .map_err(|e| format!("Criar pasta local do teste: {e}"))?;
            create_random_file_sync(&single_path_c, single_size)?;
            for i in 0..parallel_files {
                create_random_file_sync(
                    &parallel_dir_c.join(format!("file-{i:02}.bin")),
                    parallel_file_size,
                )?;
            }
            Ok(())
        })
        .await
        .map_err(|e| format!("Falha ao gerar ficheiros de teste: {e}"))??;

        let single_hash = {
            let p = single_path.clone();
            tokio::task::spawn_blocking(move || sha256_file_sync(&p))
                .await
                .map_err(|e| format!("Hash local: {e}"))??
        };

        // 1. Upload single file.
        let single_local_str = single_path.to_string_lossy().to_string();
        let single_upload_secs = timed_copyto(&single_local_str, &remote_single, None).await?;

        // 2. Download single file and verify integrity.
        let down_single_str = down_single_path.to_string_lossy().to_string();
        let single_download_secs =
            timed_copyto(&remote_single, &down_single_str, None).await?;
        let down_hash = {
            let p = down_single_path.clone();
            tokio::task::spawn_blocking(move || sha256_file_sync(&p))
                .await
                .map_err(|e| format!("Hash download: {e}"))??
        };
        if down_hash != single_hash {
            return Err("O ficheiro descarregado não coincide com o enviado (SHA-256 diferente).".to_string());
        }

        // 3. Parallel upload of multiple files.
        let parallel_dir_str = parallel_dir.to_string_lossy().to_string();
        let parallel_upload_secs =
            timed_copy_dir(&parallel_dir_str, &remote_parallel_copy_target, options.transfers)
                .await?;

        // 4. Parallel download of multiple files.
        let down_parallel_str = down_parallel_dir.to_string_lossy().to_string();
        let _ = std::fs::remove_dir_all(&down_parallel_dir);
        let parallel_download_secs = timed_copy_dir(
            &remote_parallel_parent,
            &down_parallel_str,
            options.transfers,
        )
        .await?;
        for i in 0..options.parallel_files {
            let name = format!("file-{i:02}.bin");
            let expected_file = parallel_dir.join(&name);
            let actual_file = down_parallel_dir.join(&name);
            let (expected, actual) = tokio::task::spawn_blocking(move || {
                (
                    sha256_file_sync(&expected_file),
                    sha256_file_sync(&actual_file),
                )
            })
            .await
            .map_err(|e| format!("Verificação paralela: {e}"))?;
            if expected? != actual? {
                return Err(format!(
                    "O ficheiro paralelo '{name}' não chegou íntegro (SHA-256 diferente)."
                ));
            }
        }

        Ok::<SpeedTestReport, String>(SpeedTestReport {
            remote: remote.clone(),
            tested_at: Utc::now().to_rfc3339(),
            single_upload_mb_s: mb_per_second(single_size, single_upload_secs),
            single_download_mb_s: mb_per_second(single_size, single_download_secs),
            parallel_upload_mb_s: mb_per_second(parallel_total, parallel_upload_secs),
            parallel_download_mb_s: mb_per_second(parallel_total, parallel_download_secs),
            single_upload_secs,
            single_download_secs,
            parallel_upload_secs,
            parallel_download_secs,
            upload_bytes: single_size + parallel_total,
            download_bytes: single_size + parallel_total,
            parallel_files: options.parallel_files,
            parallel_file_mb: options.parallel_file_mb,
            transfers: options.transfers,
            integrity_ok: true,
            cleanup_ok: false,
        })
    }
    .await;

    // Cleanup remote test folder and local temp files even on failure.
    let mut cleanup_cmd = rclone();
    cleanup_cmd.arg("purge").arg(&remote_base);
    add_common_flags(&mut cleanup_cmd);
    let remote_cleanup = run_rclone("purge", cleanup_cmd).await.is_ok();
    // Remove the empty parent folder too when possible (harmless if others exist).
    let mut rmdir_cmd = rclone();
    rmdir_cmd
        .arg("rmdir")
        .arg(format!("{remote}:.rdrive-speedtest"));
    add_common_flags(&mut rmdir_cmd);
    let _ = run_rclone("rmdir", rmdir_cmd).await;
    let local_cleanup = tokio::task::spawn_blocking({
        let dir = local_root.clone();
        move || std::fs::remove_dir_all(&dir).is_ok() || !dir.exists()
    })
    .await
    .unwrap_or(false);
    let cleanup_ok = remote_cleanup && local_cleanup;

    match inner {
        Ok(mut report) => {
            report.cleanup_ok = cleanup_ok;
            Ok(report)
        }
        Err(e) => {
            if !remote_cleanup {
                Err(format!("{e} (atenção: não foi possível limpar a pasta temporária na nuvem)"))
            } else {
                Err(e)
            }
        }
    }
}

pub fn format_speed(mb_s: f64) -> String {
    if mb_s >= 1.0 {
        format!("{:.2} MB/s", mb_s)
    } else {
        format!("{:.0} KB/s", mb_s * 1024.0)
    }
}

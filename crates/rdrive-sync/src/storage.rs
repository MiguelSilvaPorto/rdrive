//! Remote storage abstraction used by the sync engine.
//!
//! `RcloneStorage` is the production implementation (through the official
//! rclone CLI, including the local TeraBox WebDAV bridge when active). Tests
//! can provide their own implementation to inject crashes/corruption.

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Stdio;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

#[async_trait]
pub trait RemoteStorage: Send + Sync {
    /// Returns true when the remote target exists (file).
    async fn exists(&self, target: &str) -> Result<bool, String>;
    /// Returns the lowercase SHA-256 of the remote file bytes.
    async fn sha256(&self, target: &str) -> Result<String, String>;
    /// Uploads a local file to the remote target (overwrites).
    async fn upload(&self, local: &Path, target: &str) -> Result<(), String>;
    /// Downloads a remote file to a local path (overwrites).
    async fn download(&self, target: &str, local: &Path) -> Result<(), String>;
    /// Server-side copy (fallback upload/download handled by rclone).
    async fn copy(&self, src: &str, dst: &str) -> Result<(), String>;
    /// Server-side move/rename.
    async fn rename(&self, src: &str, dst: &str) -> Result<(), String>;
    /// Deletes a remote file; deleting a missing target is a no-op.
    async fn delete(&self, target: &str) -> Result<(), String>;
}

fn cmd() -> Command {
    let mut cmd = rdrive_rclone::data_command();
    cmd.kill_on_drop(true);
    cmd
}

fn looks_not_found(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "not found",
        "directory not found",
        "object not found",
        "no such file",
        "doesn't exist",
        "does not exist",
        "404",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn parse_sha256_line(text: &str) -> Option<String> {
    for line in text.lines() {
        let token = line.split_whitespace().next()?;
        if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(token.to_ascii_lowercase());
        }
    }
    None
}

async fn run_command(mut cmd: Command, operation: &str) -> Result<std::process::Output, String> {
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Falha ao executar rclone ({operation}): {e}"))?;
    Ok(output)
}

fn error_from_output(operation: &str, output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr.trim()
    } else {
        stdout.trim()
    };
    if detail.is_empty() {
        format!("rclone {operation} terminou com erro ({})", output.status)
    } else {
        format!("rclone {operation}: {detail}")
    }
}

pub struct RcloneStorage;

#[async_trait]
impl RemoteStorage for RcloneStorage {
    async fn exists(&self, target: &str) -> Result<bool, String> {
        let mut cmd = cmd();
        cmd.arg("lsjson").arg("--stat").arg(target);
        let output = run_command(cmd, "lsjson --stat").await?;
        if output.status.success() {
            return Ok(true);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if looks_not_found(&stderr) {
            Ok(false)
        } else {
            Err(error_from_output("lsjson --stat", &output))
        }
    }

    async fn sha256(&self, target: &str) -> Result<String, String> {
        // Fast path: ask the backend/rclone for SHA-256 when supported.
        let mut command = cmd();
        command.arg("hashsum").arg("sha256").arg(target);
        let output = run_command(command, "hashsum sha256").await?;
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(hash) = parse_sha256_line(&stdout) {
                return Ok(hash);
            }
        }
        // Robust fallback: stream the actual remote bytes and hash them
        // locally, so unsupported backends are still verified end-to-end.
        let mut command = cmd();
        command
            .arg("cat")
            .arg(target)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| format!("Falha ao executar rclone cat: {e}"))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "stdout indisponível no rclone cat".to_string())?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| "stderr indisponível no rclone cat".to_string())?;
        let read_stdout = async move {
            let mut hasher = Sha256::new();
            let mut buf = vec![0u8; 128 * 1024];
            loop {
                let n = stdout
                    .read(&mut buf)
                    .await
                    .map_err(|e| format!("Erro ao ler saída do rclone cat: {e}"))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            Ok::<String, String>(format!("{:x}", hasher.finalize()))
        };
        let read_stderr = async move {
            let mut text = String::new();
            stderr
                .read_to_string(&mut text)
                .await
                .map_err(|e| format!("Erro ao ler stderr do rclone cat: {e}"))?;
            Ok::<String, String>(text)
        };
        let (hash_res, stderr_res) = tokio::join!(read_stdout, read_stderr);
        let status = child
            .wait()
            .await
            .map_err(|e| format!("Falha ao aguardar rclone cat: {e}"))?;
        let hash = hash_res?;
        let stderr_text = stderr_res?;
        if !status.success() {
            return Err(format!("rclone cat: {}", stderr_text.trim()));
        }
        Ok(hash)
    }

    async fn upload(&self, local: &Path, target: &str) -> Result<(), String> {
        let mut cmd = cmd();
        cmd.arg("copyto")
            .arg(local)
            .arg(target);
        let output = run_command(cmd, "copyto upload").await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(error_from_output("copyto upload", &output))
        }
    }

    async fn download(&self, target: &str, local: &Path) -> Result<(), String> {
        if let Some(parent) = local.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("Criar {}: {e}", parent.display()))?;
        }
        let _ = tokio::fs::remove_file(local).await;
        let mut cmd = cmd();
        cmd.arg("copyto").arg(target).arg(local);
        let output = run_command(cmd, "copyto download").await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(error_from_output("copyto download", &output))
        }
    }

    async fn copy(&self, src: &str, dst: &str) -> Result<(), String> {
        let mut cmd = cmd();
        cmd.arg("copyto").arg(src).arg(dst);
        let output = run_command(cmd, "copyto").await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(error_from_output("copyto", &output))
        }
    }

    async fn rename(&self, src: &str, dst: &str) -> Result<(), String> {
        let mut cmd = cmd();
        cmd.arg("moveto").arg(src).arg(dst);
        let output = run_command(cmd, "moveto").await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(error_from_output("moveto", &output))
        }
    }

    async fn delete(&self, target: &str) -> Result<(), String> {
        let mut cmd = cmd();
        cmd.arg("deletefile").arg(target);
        let output = run_command(cmd, "deletefile").await?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if looks_not_found(&stderr) {
            Ok(())
        } else {
            Err(error_from_output("deletefile", &output))
        }
    }
}

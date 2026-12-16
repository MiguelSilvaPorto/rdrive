//! Resumable transfer queue backed by `rclone copy --progress`.
//!
//! Jobs are persisted to `<config_dir>/rdrive/transfers.json`. Pausing kills
//! the rclone process but keeps the job record; resuming re-runs the same copy
//! invocation, and rclone skips already completed files (`--partial-suffix`
//! prevents half-uploaded files from being treated as complete).

use rdrive_core::{BackendEvent, TransferJob, TransferStatus};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use sysinfo::{Pid, ProcessesToUpdate, System};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

fn transfers_file() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
    let dir = base.join("rdrive");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("transfers.json")
}

fn persist(jobs: &HashMap<String, TransferJob>) {
    if let Ok(json) = serde_json::to_string_pretty(&jobs.values().collect::<Vec<_>>()) {
        let _ = std::fs::write(transfers_file(), json);
    }
}

fn load_persisted_jobs() -> HashMap<String, TransferJob> {
    let mut map = HashMap::new();
    if let Ok(content) = std::fs::read_to_string(transfers_file()) {
        if let Ok(jobs) = serde_json::from_str::<Vec<TransferJob>>(&content) {
            for mut job in jobs {
                if job.status == TransferStatus::Running {
                    job.status = TransferStatus::Interrupted;
                }
                map.insert(job.id.clone(), job);
            }
        }
    }
    map
}

fn kill_pid(pid: u32) {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    if let Some(proc) = sys.process(Pid::from_u32(pid)) {
        let _ = proc.kill();
    }
}

pub struct TransferManager {
    jobs: Mutex<HashMap<String, TransferJob>>,
    pids: Mutex<HashMap<String, u32>>,
    split_dirs: Mutex<HashMap<String, PathBuf>>,
    events: Mutex<Option<UnboundedSender<BackendEvent>>>,
}

fn split_file_sync(
    source: &Path,
    part_max: u64,
    dest_dir: &Path,
) -> Result<(usize, u64), String> {
    let file_name = source
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "Ficheiro sem nome para dividir.".to_string())?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Criar pasta de partes: {e}"))?;
    let mut input = std::fs::File::open(source)
        .map_err(|e| format!("Abrir '{}': {e}", source.display()))?;
    let total_size = input
        .metadata()
        .map_err(|e| format!("Metadados de '{}': {e}", source.display()))?
        .len();
    let part_max = part_max.max(1);
    let mut whole_hash = Sha256::new();
    let mut parts = Vec::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut remaining = total_size;
    let mut index = 0usize;
    while remaining > 0 {
        let target_len = remaining.min(part_max);
        let part_name = format!("{file_name}.rdrive-part{:04}", index + 1);
        let part_path = dest_dir.join(&part_name);
        let mut part_file = std::fs::File::create(&part_path)
            .map_err(|e| format!("Criar '{}': {e}", part_path.display()))?;
        let mut part_hash = Sha256::new();
        let mut part_written = 0u64;
        while part_written < target_len {
            let to_read = (target_len - part_written).min(buf.len() as u64) as usize;
            let n = input
                .read(&mut buf[..to_read])
                .map_err(|e| format!("Ler '{}': {e}", source.display()))?;
            if n == 0 {
                return Err("Ficheiro encurtou durante a divisão.".to_string());
            }
            part_file
                .write_all(&buf[..n])
                .map_err(|e| format!("Escrever '{}': {e}", part_path.display()))?;
            whole_hash.update(&buf[..n]);
            part_hash.update(&buf[..n]);
            part_written += n as u64;
        }
        part_file.sync_all().ok();
        parts.push(serde_json::json!({
            "name": part_name,
            "size": part_written,
            "sha256": format!("{:x}", part_hash.finalize()),
        }));
        remaining -= part_written;
        index += 1;
    }
    let manifest = serde_json::json!({
        "format": "rdrive-split-v1",
        "original_name": file_name,
        "original_size": total_size,
        "original_sha256": format!("{:x}", whole_hash.finalize()),
        "part_max": part_max,
        "created_at": chrono::Local::now().to_rfc3339(),
        "parts": parts,
    });
    let manifest_path = dest_dir.join(format!("{file_name}.rdrive-manifest.json"));
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_default().as_bytes(),
    )
    .map_err(|e| format!("Escrever manifesto '{}': {e}", manifest_path.display()))?;
    Ok((index, total_size))
}

fn cleanup_split_dir(map: &Mutex<HashMap<String, PathBuf>>, job_id: &str) {
    if let Some(dir) = map.lock().unwrap().remove(job_id) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

impl TransferManager {
    pub fn load() -> Arc<Self> {
        Arc::new(Self {
            jobs: Mutex::new(load_persisted_jobs()),
            pids: Mutex::new(HashMap::new()),
            split_dirs: Mutex::new(HashMap::new()),
            events: Mutex::new(None),
        })
    }

    pub fn set_event_sender(&self, tx: UnboundedSender<BackendEvent>) {
        *self.events.lock().unwrap() = Some(tx);
    }

    fn emit(&self, event: BackendEvent) {
        if let Some(tx) = self.events.lock().unwrap().as_ref() {
            let _ = tx.send(event);
        }
    }

    pub fn list(&self) -> Vec<TransferJob> {
        let jobs = self.jobs.lock().unwrap();
        let mut list: Vec<TransferJob> = jobs.values().cloned().collect();
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        list
    }

    pub fn running_summary(&self) -> Option<String> {
        let list = self.list();
        let running: Vec<&TransferJob> = list
            .iter()
            .filter(|j| j.status == TransferStatus::Running)
            .collect();
        if running.is_empty() {
            return None;
        }
        let speeds: Vec<String> = running
            .iter()
            .map(|j| format!("{} ({:.0}%)", j.speed, j.progress_pct))
            .collect();
        Some(format!(
            "{} transferência(s): {}",
            running.len(),
            speeds.join(", ")
        ))
    }

    pub async fn start(
        self: &Arc<Self>,
        remote: String,
        direction: String,
        source: String,
        dest: String,
        job_id: Option<String>,
    ) -> Result<String, String> {
        let id = job_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        {
            let jobs = self.jobs.lock().unwrap();
            if let Some(existing) = jobs.get(&id) {
                if existing.status == TransferStatus::Running {
                    return Err("Esta transferência já está em andamento.".to_string());
                }
            }
        }

        // Respect the cloud provider's safe single-file limit: split oversized
        // upload files into parts + a manifest so the upload succeeds without
        // abusing the provider and risking account restrictions.
        let mut source_effective = source.clone();
        let mut note: Option<String> = None;
        let mut split_dir_for_job: Option<PathBuf> = None;
        if direction == "upload" {
            let local_path = PathBuf::from(&source);
            if local_path.is_file() {
                if let Some(provider) = rdrive_rclone::remote_provider(&remote).await {
                    let limit = rdrive_core::cloud_limit(&provider);
                    if let (Some(max_bytes), Some(part_bytes)) =
                        (limit.max_file_bytes, rdrive_core::split_part_bytes(&limit))
                    {
                        if local_path
                            .metadata()
                            .map(|m| m.len() > max_bytes)
                            .unwrap_or(false)
                        {
                            let split_dir =
                                std::env::temp_dir().join(format!("rdrive-split-{id}"));
                            let src = local_path.clone();
                            let dest_dir = split_dir.clone();
                            let file_label = local_path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| source.clone());
                            let (parts, total) = tokio::task::spawn_blocking(move || {
                                split_file_sync(&src, part_bytes, &dest_dir)
                            })
                            .await
                            .map_err(|e| format!("Falha ao dividir ficheiro: {e}"))??;
                            note = Some(format!(
                                "Ficheiro '{}' ({} ) acima do limite de {} do {}: dividido em {} parte(s) + manifesto .rdrive-manifest.json.",
                                file_label,
                                rdrive_core::format_bytes(total),
                                limit.max_file_label,
                                limit.label,
                                parts
                            ));
                            source_effective = split_dir.to_string_lossy().to_string();
                            split_dir_for_job = Some(split_dir);
                        }
                    }
                }
            }
        }

        let job = TransferJob {
            id: id.clone(),
            remote: remote.clone(),
            direction: direction.clone(),
            source: source.clone(),
            dest: dest.clone(),
            status: TransferStatus::Running,
            progress_pct: 0.0,
            bytes_done: "0".to_string(),
            bytes_total: "?".to_string(),
            speed: "0 B/s".to_string(),
            eta: "-".to_string(),
            error: None,
            note: note.clone(),
            created_at: chrono::Local::now().to_rfc3339(),
        };

        {
            let mut jobs = self.jobs.lock().unwrap();
            jobs.insert(id.clone(), job.clone());
            persist(&jobs);
        }
        if let Some(dir) = &split_dir_for_job {
            self.split_dirs
                .lock()
                .unwrap()
                .insert(id.clone(), dir.clone());
        }
        self.emit(BackendEvent::TransferUpdate(job));

        let mut cmd = Command::new(rdrive_rclone::rclone_bin());
        rdrive_rclone::apply_config(&mut cmd);
        let mut child = cmd
            .arg("copy")
            .arg(&source_effective)
            .arg(&dest)
            .arg("--progress")
            .arg("--stats")
            .arg("1s")
            .arg("--stats-one-line")
            .arg("--partial-suffix")
            .arg(".rdrive-partial")
            .arg("--transfers")
            .arg("4")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Falha ao iniciar rclone copy: {e}"))?;

        let pid = child.id().ok_or("Não foi possível obter o PID do processo")?;
        self.pids.lock().unwrap().insert(id.clone(), pid);

        let stderr = child.stderr.take().ok_or("stderr indisponível")?;
        let stats_re = Regex::new(
            r"Transferred:\s*([\d.,]+\s*\w+)\s*/\s*([\d.,]+\s*\w+),\s*(\d+)%,\s*([\d.,]+\s*\w+/s),\s*ETA\s*(\S+)",
        )
        .unwrap();

        let manager = Arc::clone(self);
        let id_task = id.clone();

        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                if let Some(caps) = stats_re.captures(&line) {
                    let updated = {
                        let mut jobs = manager.jobs.lock().unwrap();
                        match jobs.get_mut(&id_task) {
                            Some(job) => {
                                job.bytes_done = caps[1].trim().to_string();
                                job.bytes_total = caps[2].trim().to_string();
                                job.progress_pct =
                                    caps[3].parse().unwrap_or(job.progress_pct);
                                job.speed = caps[4].trim().to_string();
                                job.eta = caps[5].trim().to_string();
                                let cloned = job.clone();
                                persist(&jobs);
                                cloned
                            }
                            None => continue,
                        }
                    };
                    manager.emit(BackendEvent::TransferUpdate(updated));
                }
            }

            let status = child.wait().await;
            manager.pids.lock().unwrap().remove(&id_task);
            cleanup_split_dir(&manager.split_dirs, &id_task);
            let updated = {
                let mut jobs = manager.jobs.lock().unwrap();
                match jobs.get_mut(&id_task) {
                    Some(job) => {
                        match job.status {
                            TransferStatus::Paused | TransferStatus::Interrupted => {}
                            _ => {
                                job.status = match status {
                                    Ok(s) if s.success() => TransferStatus::Completed,
                                    Ok(s) => {
                                        job.error = Some(format!("rclone terminou com {s}"));
                                        TransferStatus::Failed
                                    }
                                    Err(e) => {
                                        job.error = Some(e.to_string());
                                        TransferStatus::Failed
                                    }
                                };
                                if job.status == TransferStatus::Completed {
                                    job.progress_pct = 100.0;
                                }
                            }
                        }
                        let cloned = job.clone();
                        persist(&jobs);
                        cloned
                    }
                    None => return,
                }
            };
            manager.emit(BackendEvent::TransferUpdate(updated));
        });

        Ok(id)
    }

    pub fn pause(&self, job_id: &str) -> Result<String, String> {
        if let Some(pid) = self.pids.lock().unwrap().remove(job_id) {
            kill_pid(pid);
        }
        cleanup_split_dir(&self.split_dirs, job_id);
        let mut jobs = self.jobs.lock().unwrap();
        if let Some(job) = jobs.get_mut(job_id) {
            job.status = TransferStatus::Paused;
            let cloned = job.clone();
            persist(&jobs);
            drop(jobs);
            self.emit(BackendEvent::TransferUpdate(cloned));
            Ok("Transferência pausada. Os arquivos já copiados foram preservados.".to_string())
        } else {
            Err("Transferência não encontrada.".to_string())
        }
    }

    pub fn cancel(&self, job_id: &str) -> Result<String, String> {
        if let Some(pid) = self.pids.lock().unwrap().remove(job_id) {
            kill_pid(pid);
        }
        cleanup_split_dir(&self.split_dirs, job_id);
        let mut jobs = self.jobs.lock().unwrap();
        jobs.remove(job_id);
        persist(&jobs);
        drop(jobs);
        self.emit(BackendEvent::Transfers(self.list()));
        Ok("Transferência removida.".to_string())
    }

    /// Kills every running transfer process (app exit) keeping jobs resumable.
    pub fn interrupt_all(&self) {
        let mut pids = self.pids.lock().unwrap();
        for (_, pid) in pids.drain() {
            kill_pid(pid);
        }
        let mut split = self.split_dirs.lock().unwrap();
        for (_, dir) in split.drain() {
            let _ = std::fs::remove_dir_all(dir);
        }
        let mut jobs = self.jobs.lock().unwrap();
        for job in jobs.values_mut() {
            if job.status == TransferStatus::Running {
                job.status = TransferStatus::Interrupted;
            }
        }
        persist(&jobs);
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn splits_oversized_file_into_parts_and_manifest() {
        let dir = std::env::temp_dir().join(format!(
            "rdrive-split-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("big.bin");
        let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7 + 3) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        let out = dir.join("parts");
        let (parts, total) = split_file_sync(&source, 4096, &out).unwrap();
        assert_eq!(parts, 3);
        assert_eq!(total, data.len() as u64);

        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(out.join("big.bin.rdrive-manifest.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["format"], "rdrive-split-v1");
        assert_eq!(manifest["original_name"], "big.bin");
        assert_eq!(manifest["original_size"], data.len() as u64);
        assert_eq!(manifest["parts"].as_array().unwrap().len(), 3);
        let mut joined = Vec::new();
        for (idx, part) in manifest["parts"].as_array().unwrap().iter().enumerate() {
            let name = part["name"].as_str().unwrap();
            assert_eq!(name, format!("big.bin.rdrive-part{:04}", idx + 1));
            let bytes = std::fs::read(out.join(name)).unwrap();
            assert_eq!(bytes.len() as u64, part["size"].as_u64().unwrap());
            assert!(bytes.len() as u64 <= 4096);
            let hash = {
                let mut h = Sha256::new();
                h.update(&bytes);
                format!("{:x}", h.finalize())
            };
            assert_eq!(hash, part["sha256"].as_str().unwrap());
            joined.extend_from_slice(&bytes);
        }
        assert_eq!(joined, data);
        let whole = {
            let mut h = Sha256::new();
            h.update(&data);
            format!("{:x}", h.finalize())
        };
        assert_eq!(whole, manifest["original_sha256"].as_str().unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}

//! Resumable transfer queue backed by `rclone copy --progress`.
//!
//! Jobs are persisted to `<config_dir>/rdrive/transfers.json`. Pausing kills
//! the rclone process but keeps the job record; resuming re-runs the same copy
//! invocation, and rclone skips already completed files (`--partial-suffix`
//! prevents half-uploaded files from being treated as complete).

use rdrive_core::{BackendEvent, TransferJob, TransferStatus};
use regex::Regex;
use std::collections::HashMap;
use std::path::PathBuf;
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
    events: Mutex<Option<UnboundedSender<BackendEvent>>>,
}

impl TransferManager {
    pub fn load() -> Arc<Self> {
        Arc::new(Self {
            jobs: Mutex::new(load_persisted_jobs()),
            pids: Mutex::new(HashMap::new()),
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
            created_at: chrono::Local::now().to_rfc3339(),
        };

        {
            let mut jobs = self.jobs.lock().unwrap();
            jobs.insert(id.clone(), job.clone());
            persist(&jobs);
        }
        self.emit(BackendEvent::TransferUpdate(job));

        let mut cmd = Command::new(rdrive_rclone::rclone_bin());
        rdrive_rclone::apply_config(&mut cmd);
        let mut child = cmd
            .arg("copy")
            .arg(&source)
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
        let mut jobs = self.jobs.lock().unwrap();
        for job in jobs.values_mut() {
            if job.status == TransferStatus::Running {
                job.status = TransferStatus::Interrupted;
            }
        }
        persist(&jobs);
    }
}

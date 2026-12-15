//! Persistent app settings (replaces the old browser `localStorage`).
//!
//! Stored as JSON at `<config_dir>/rdrive/settings.json`.
//! Everything is written atomically (temp file + rename).

use rdrive_core::{AppSettings, MountSettings};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub fn app_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("rdrive")
}

pub fn settings_path() -> PathBuf {
    app_config_dir().join("settings.json")
}

pub struct ConfigStore {
    path: PathBuf,
    settings: Mutex<AppSettings>,
}

impl ConfigStore {
    pub fn load() -> Self {
        Self::load_from(settings_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let settings = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            settings: Mutex::new(settings),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn snapshot(&self) -> AppSettings {
        self.settings.lock().unwrap().clone()
    }

    pub fn replace(&self, settings: AppSettings) -> AppSettings {
        {
            let mut guard = self.settings.lock().unwrap();
            *guard = settings;
        }
        self.save();
        self.snapshot()
    }

    pub fn update(&self, f: impl FnOnce(&mut AppSettings)) -> AppSettings {
        {
            let mut guard = self.settings.lock().unwrap();
            f(&mut guard);
        }
        self.save();
        self.snapshot()
    }

    pub fn mount_settings(&self, remote: &str) -> MountSettings {
        self.settings
            .lock()
            .unwrap()
            .mount_settings
            .get(remote)
            .cloned()
            .unwrap_or_default()
    }

    pub fn set_mount_settings(&self, remote: &str, settings: MountSettings) -> AppSettings {
        self.update(|s| {
            s.mount_settings.insert(remote.to_string(), settings);
        })
    }

    fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = match serde_json::to_string_pretty(&*self.settings.lock().unwrap()) {
            Ok(j) => j,
            Err(e) => {
                tracing::warn!("Falha ao serializar settings: {e}");
                return;
            }
        };
        let tmp = self.path.with_extension("json.tmp");
        if let Err(e) = std::fs::write(&tmp, json) {
            tracing::warn!("Falha ao escrever settings: {e}");
            return;
        }
        if std::fs::rename(&tmp, &self.path).is_err() {
            // Windows fallback when rename cannot overwrite.
            let _ = std::fs::copy(&tmp, &self.path);
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

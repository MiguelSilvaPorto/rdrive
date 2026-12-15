//! `rdrive-cache` — the single owner of every cache in Rdrive.
//!
//! Two layers are covered here so nothing is cached "somewhere else":
//!
//! 1. **Metadata cache** (owned by us): listings, storage info, shared drives,
//!    previews. Every value read through this manager reports its
//!    [`CacheProvenance`] so the UI can show whether data is cached or live.
//! 2. **rclone VFS cache** (owned by rclone on disk): we own its configuration
//!    (`VfsCacheConfig`), can inspect what is really on disk (`vfs::scan`) and
//!    clear it safely when the remote is not mounted.
//!
//! No other crate is allowed to keep its own cache of cloud data.

pub mod key;
pub mod policy;
pub mod rules;
pub mod vfs;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rdrive_core::{
    CacheEntryInfo, CacheProvenance, CacheSnapshot, CloudCategory, RdriveError, RdriveResult,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

pub use key::CacheKey;
pub use policy::{policy_for, CachePolicy};
pub use vfs::{scan_vfs, VfsCacheConfig};

const DEFAULT_MAX_ENTRIES: usize = 512;
const DEFAULT_MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CacheMeta {
    pub stored_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub ttl_secs: u64,
}

/// Result of looking a key up in the metadata cache.
#[derive(Debug)]
pub enum Lookup<T> {
    Fresh { value: T, meta: CacheMeta },
    Stale { value: T, meta: CacheMeta },
    Missing,
}

impl<T> Lookup<T> {
    pub fn provenance(&self) -> CacheProvenance {
        match self {
            Self::Fresh { .. } => CacheProvenance::Hit,
            Self::Stale { .. } => CacheProvenance::Stale,
            Self::Missing => CacheProvenance::Miss,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }
}

#[derive(Debug, Clone)]
struct StoredEntry {
    value: serde_json::Value,
    stored_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    ttl_secs: u64,
    size_bytes: usize,
    last_used: u64,
}

#[derive(Debug, Default)]
struct Stats {
    hits: u64,
    misses: u64,
    stales: u64,
    bypasses: u64,
    stores: u64,
    invalidations: u64,
    evictions: u64,
}

struct Inner {
    entries: HashMap<CacheKey, StoredEntry>,
    stats: Stats,
    access_counter: u64,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    vfs_config: VfsCacheConfig,
    vfs_info: rdrive_core::VfsCacheInfo,
}

pub struct CacheManager {
    inner: Mutex<Inner>,
    inflight: Mutex<HashMap<CacheKey, Arc<AsyncMutex<()>>>>,
}

impl Default for CacheManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CacheManager {
    pub fn new() -> Self {
        Self::with_config(VfsCacheConfig::default())
    }

    pub fn with_config(vfs_config: VfsCacheConfig) -> Self {
        let mut vfs_info = rdrive_core::VfsCacheInfo::default();
        vfs_info.path = vfs_config.effective_dir().to_string_lossy().to_string();
        vfs_info.configured_mode = vfs_config.effective_mode().to_string();
        vfs_info.configured_max_gb = vfs_config.max_size_gb;
        Self {
            inner: Mutex::new(Inner {
                entries: HashMap::new(),
                stats: Stats::default(),
                access_counter: 0,
                total_bytes: 0,
                max_entries: DEFAULT_MAX_ENTRIES,
                max_bytes: DEFAULT_MAX_BYTES,
                vfs_config,
                vfs_info,
            }),
            inflight: Mutex::new(HashMap::new()),
        }
    }

    pub fn vfs_config(&self) -> VfsCacheConfig {
        self.inner.lock().unwrap().vfs_config.clone()
    }

    pub fn update_vfs_config(&self, config: VfsCacheConfig) {
        let mut inner = self.inner.lock().unwrap();
        inner.vfs_info.path = config.effective_dir().to_string_lossy().to_string();
        inner.vfs_info.configured_mode = config.effective_mode().to_string();
        inner.vfs_info.configured_max_gb = config.max_size_gb;
        inner.vfs_config = config;
    }

    /// Look up a key. Handles hit/miss/stale counters and provenance.
    ///
    /// `force_refresh` counts as a cache bypass and returns `Missing` so the
    /// caller fetches live data and stores it afterwards.
    pub fn lookup<T: DeserializeOwned>(&self, key: &CacheKey, force_refresh: bool) -> Lookup<T> {
        let mut inner = self.inner.lock().unwrap();
        if force_refresh {
            inner.stats.bypasses += 1;
            tracing::debug!(target: "rdrive::cache", key = %key.display(), "bypass");
            return Lookup::Missing;
        }

        let now = Utc::now();
        let policy = policy::policy_for(key);
        if !inner.entries.contains_key(key) {
            inner.stats.misses += 1;
            tracing::debug!(target: "rdrive::cache", key = %key.display(), "miss");
            return Lookup::Missing;
        }
        inner.access_counter += 1;
        let access = inner.access_counter;
        let entry = inner.entries.get_mut(key).expect("checked above");
        entry.last_used = access;
        let expired = now >= entry.expires_at;
        let meta = CacheMeta {
            stored_at: entry.stored_at,
            expires_at: entry.expires_at,
            ttl_secs: entry.ttl_secs,
        };

        if expired && !policy.stale_while_revalidate {
            inner.stats.misses += 1;
            tracing::debug!(target: "rdrive::cache", key = %key.display(), "miss (expirado)");
            return Lookup::Missing;
        }

        let value = match serde_json::from_value::<T>(entry.value.clone()) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(target: "rdrive::cache", key = %key.display(), "entrada inválida removida: {e}");
                inner.stats.misses += 1;
                return Lookup::Missing;
            }
        };

        if expired {
            inner.stats.stales += 1;
            tracing::debug!(target: "rdrive::cache", key = %key.display(), "stale");
            Lookup::Stale { value, meta }
        } else {
            inner.stats.hits += 1;
            tracing::debug!(target: "rdrive::cache", key = %key.display(), "hit");
            Lookup::Fresh { value, meta }
        }
    }

    pub fn store<T: Serialize>(&self, key: CacheKey, value: &T, policy: CachePolicy) {
        let json = match serde_json::to_value(value) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(target: "rdrive::cache", key = %key.display(), "falha ao serializar: {e}");
                return;
            }
        };
        let size_bytes = serde_json::to_string(&json).map(|s| s.len()).unwrap_or(0);
        let now = Utc::now();
        let ttl_secs = policy.ttl.as_secs();

        let mut inner = self.inner.lock().unwrap();
        inner.access_counter += 1;
        let access = inner.access_counter;

        if let Some(old) = inner.entries.remove(&key) {
            inner.total_bytes = inner.total_bytes.saturating_sub(old.size_bytes);
        }
        let entry = StoredEntry {
            value: json,
            stored_at: now,
            expires_at: now + ChronoDuration::seconds(ttl_secs as i64),
            ttl_secs,
            size_bytes,
            last_used: access,
        };
        inner.total_bytes += size_bytes;
        inner.entries.insert(key.clone(), entry);
        inner.stats.stores += 1;
        tracing::debug!(target: "rdrive::cache", key = %key.display(), size = size_bytes, ttl = ttl_secs, "store");

        Self::evict_locked(&mut inner);
    }

    fn evict_locked(inner: &mut Inner) {
        while inner.entries.len() > inner.max_entries || inner.total_bytes > inner.max_bytes {
            let Some(lru_key) = inner
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = inner.entries.remove(&lru_key) {
                inner.total_bytes = inner.total_bytes.saturating_sub(removed.size_bytes);
                inner.stats.evictions += 1;
                tracing::debug!(target: "rdrive::cache", key = %lru_key.display(), "evict (LRU)");
            }
        }
    }

    pub fn invalidate(&self, key: &CacheKey) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if let Some(old) = inner.entries.remove(key) {
            inner.total_bytes = inner.total_bytes.saturating_sub(old.size_bytes);
            inner.stats.invalidations += 1;
            tracing::debug!(target: "rdrive::cache", key = %key.display(), "invalidate");
            true
        } else {
            false
        }
    }

    pub fn invalidate_where(&self, pred: impl Fn(&CacheKey) -> bool) -> usize {
        let mut inner = self.inner.lock().unwrap();
        let keys: Vec<CacheKey> = inner.entries.keys().filter(|k| pred(k)).cloned().collect();
        let mut count = 0;
        for key in keys {
            if let Some(old) = inner.entries.remove(&key) {
                inner.total_bytes = inner.total_bytes.saturating_sub(old.size_bytes);
                inner.stats.invalidations += 1;
                count += 1;
                tracing::debug!(target: "rdrive::cache", key = %key.display(), "invalidate");
            }
        }
        count
    }

    /// Invalidates every metadata entry tied to a remote (listings, about,
    /// shared drives, previews). Used after any cloud mutation.
    pub fn invalidate_remote(&self, remote: &str) -> usize {
        self.invalidate_where(|k| k.remote() == remote)
    }

    pub fn clear(&self) -> usize {
        let mut inner = self.inner.lock().unwrap();
        let count = inner.entries.len();
        inner.entries.clear();
        inner.total_bytes = 0;
        inner.stats.invalidations += count as u64;
        count
    }

    pub fn snapshot(&self) -> CacheSnapshot {
        let inner = self.inner.lock().unwrap();
        let now = Utc::now();
        let mut entries: Vec<CacheEntryInfo> = inner
            .entries
            .iter()
            .map(|(key, entry)| CacheEntryInfo {
                key: key.display(),
                namespace: key.namespace().to_string(),
                size_bytes: entry.size_bytes,
                stored_at: entry.stored_at.to_rfc3339(),
                expires_at: entry.expires_at.to_rfc3339(),
                ttl_secs: entry.ttl_secs,
                is_expired: now >= entry.expires_at,
            })
            .collect();
        entries.sort_by(|a, b| a.key.cmp(&b.key));

        CacheSnapshot {
            total_entries: entries.len(),
            total_size_bytes: entries.iter().map(|e| e.size_bytes).sum(),
            entries,
            hits: inner.stats.hits,
            misses: inner.stats.misses,
            stales: inner.stats.stales,
            bypasses: inner.stats.bypasses,
            stores: inner.stats.stores,
            invalidations: inner.stats.invalidations,
            evictions: inner.stats.evictions,
            vfs: inner.vfs_info.clone(),
        }
    }

    /// Scans the rclone VFS cache directory on disk and stores the result in
    /// the snapshot. Blocking (filesystem walk): call from `spawn_blocking`.
    pub fn scan_vfs(&self) -> rdrive_core::VfsCacheInfo {
        let config = self.vfs_config();
        let info = scan_vfs(&config);
        self.inner.lock().unwrap().vfs_info = info.clone();
        info
    }

    /// Clears rclone's VFS cache directory. Refuses to clear a remote that is
    /// currently mounted (rclone may still be reading/writing those files).
    pub fn clear_vfs(
        &self,
        remote: Option<&str>,
        mounted_remotes: &[String],
    ) -> RdriveResult<String> {
        let config = self.vfs_config();
        match remote {
            Some(remote) => {
                if mounted_remotes.iter().any(|r| r == remote) {
                    return Err(RdriveError::msg(format!(
                        "Desmonte '{remote}' antes de limpar o cache VFS desse remote."
                    )));
                }
            }
            None => {
                if !mounted_remotes.is_empty() {
                    let list = mounted_remotes.join(", ");
                    return Err(RdriveError::msg(format!(
                        "Desmonte todas as nuvens antes de limpar todo o cache VFS (montadas: {list})."
                    )));
                }
            }
        }
        let root = config.effective_dir();
        vfs::clear_vfs_dir(&root, remote)?;
        self.scan_vfs();
        Ok(match remote {
            Some(r) => format!("Cache VFS de '{r}' limpo."),
            None => "Cache VFS do rclone limpo.".to_string(),
        })
    }

    /// Single-flight guard: concurrent requests for the same key wait for the
    /// first one to finish fetching instead of duplicating API calls.
    pub async fn single_flight(&self, key: &CacheKey) -> OwnedMutexGuard<()> {
        let lock = {
            let mut map = self.inflight.lock().unwrap();
            if map.len() > 64 {
                map.retain(|_, v| Arc::strong_count(v) > 1);
            }
            map.entry(key.clone())
                .or_insert_with(|| Arc::new(AsyncMutex::new(())))
                .clone()
        };
        lock.lock_owned().await
    }
}

/// Convenience: namespace label for a category key.
pub fn listing_namespace(category: CloudCategory) -> &'static str {
    category.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdrive_core::CloudCategory;

    #[test]
    fn lookup_reports_fresh_stale_and_bypass() {
        let cache = CacheManager::new();

        let about = CacheKey::about("gdrive");
        assert!(cache.lookup::<String>(&about, false).is_missing());
        cache.store(about.clone(), &"ok".to_string(), policy_for(&about));
        match cache.lookup::<String>(&about, false) {
            Lookup::Fresh { value, .. } => assert_eq!(value, "ok"),
            other => panic!("esperado Fresh, obtido {other:?}"),
        }
        // Forced refresh bypasses the cache and counts as a bypass.
        assert!(cache.lookup::<String>(&about, true).is_missing());
        assert_eq!(cache.snapshot().bypasses, 1);
        assert_eq!(cache.snapshot().hits, 1);
        assert_eq!(cache.snapshot().misses, 1);

        // Trash listings use stale-while-revalidate: an expired entry is
        // returned as Stale instead of a blocking miss.
        let trash = CacheKey::listing("gdrive", "", CloudCategory::Trash);
        cache.store(trash.clone(), &vec!["x"], policy::CachePolicy::ttl_secs(0));
        match cache.lookup::<Vec<String>>(&trash, false) {
            Lookup::Stale { value, .. } => assert_eq!(value, vec!["x".to_string()]),
            other => panic!("esperado Stale, obtido {other:?}"),
        }
        assert_eq!(cache.snapshot().stales, 1);
    }

    #[test]
    fn vfs_clear_all_is_blocked_while_any_remote_is_mounted() {
        let cache = CacheManager::new();
        let err = cache
            .clear_vfs(None, &["gdrive".to_string()])
            .expect_err("limpar tudo com remote montado deve falhar");
        assert!(err.to_string().contains("Desmonte todas"));
        assert!(cache.clear_vfs(None, &[]).is_ok());
    }
}

use serde::{Deserialize, Serialize};

/// Where a value returned to the caller actually came from.
///
/// Every read that goes through `rdrive-cache` carries one of these so the UI
/// can be explicit about "this is cached" vs "this is live data".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheProvenance {
    /// Served from cache, still within TTL.
    Hit,
    /// Served from cache past its TTL, revalidation scheduled in background.
    Stale,
    /// Not cached; fetched live and stored.
    Miss,
    /// Cache explicitly bypassed (forced refresh / uncacheable operation).
    Bypass,
    /// Read straight from the mounted FUSE/WinFsp folder (not metadata cache).
    Mount,
}

impl CacheProvenance {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hit => "cache",
            Self::Stale => "cache (desatualizado)",
            Self::Miss => "ao vivo",
            Self::Bypass => "ao vivo (sem cache)",
            Self::Mount => "pasta montada",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntryInfo {
    pub key: String,
    pub namespace: String,
    pub size_bytes: usize,
    pub stored_at: String,
    pub expires_at: String,
    pub ttl_secs: u64,
    pub is_expired: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RemoteCacheUsage {
    pub remote: String,
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VfsCacheInfo {
    pub path: String,
    pub total_bytes: u64,
    pub file_count: u64,
    pub remotes: Vec<RemoteCacheUsage>,
    pub scanned_at: String,
    pub configured_max_gb: Option<f64>,
    pub configured_mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CacheSnapshot {
    pub entries: Vec<CacheEntryInfo>,
    pub total_entries: usize,
    pub total_size_bytes: usize,
    pub hits: u64,
    pub misses: u64,
    pub stales: u64,
    pub bypasses: u64,
    pub stores: u64,
    pub invalidations: u64,
    pub evictions: u64,
    pub vfs: VfsCacheInfo,
}

use crate::CacheKey;
use rdrive_core::CloudCategory;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePolicy {
    pub ttl: Duration,
    /// When expired, serve the stale value immediately and refresh in the
    /// background instead of blocking on the network.
    pub stale_while_revalidate: bool,
}

impl CachePolicy {
    pub fn ttl_secs(secs: u64) -> Self {
        Self {
            ttl: Duration::from_secs(secs),
            stale_while_revalidate: false,
        }
    }

    pub fn swr_secs(secs: u64) -> Self {
        Self {
            ttl: Duration::from_secs(secs),
            stale_while_revalidate: true,
        }
    }
}

/// Default policy per cache key type. This is the single place to tune TTLs.
pub fn policy_for(key: &CacheKey) -> CachePolicy {
    match key {
        CacheKey::Listing { category, .. } => match category {
            CloudCategory::MyDrive
            | CloudCategory::Shared
            | CloudCategory::SharedWithMe
            | CloudCategory::Starred => CachePolicy::ttl_secs(45),
            // Recent/Trash cannot be served from the mount and can be slow on
            // the Drive API: serve stale immediately and refresh behind.
            CloudCategory::Recent | CloudCategory::Trash => CachePolicy::swr_secs(120),
        },
        CacheKey::About { .. } => CachePolicy::ttl_secs(60),
        CacheKey::SharedDrives { .. } => CachePolicy::ttl_secs(300),
        CacheKey::Preview { .. } => CachePolicy::ttl_secs(300),
        // Storage breakdown scans are expensive: keep folder sizes cached so
        // reopening/revisiting a folder is instant and scanning happens
        // gradually/incrementally.
        CacheKey::StorageSize { .. } => CachePolicy::ttl_secs(600),
    }
}

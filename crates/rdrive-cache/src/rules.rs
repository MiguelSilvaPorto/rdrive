//! Explicit invalidation rules: which cache keys a mutation affects.
//!
//! Keeping this in one place makes it easy to audit why something was (or
//! wasn't) invalidated. The safe default after any cloud mutation is to drop
//! every metadata entry of that remote, because folder sizes, listings and
//! "recent" ordering can all be affected.

use crate::CacheManager;

/// Call after any successful mutation on `remote` (create/delete/move/upload/
/// download-to-cloud/empty trash/untrash).
pub fn after_cloud_mutation(cache: &CacheManager, remote: &str) -> usize {
    cache.invalidate_remote(remote)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::CacheKey;
    use crate::policy::CachePolicy;
    use rdrive_core::CloudCategory;

    #[test]
    fn mutation_invalidates_all_entries_of_remote_only() {
        let cache = CacheManager::new();
        cache.store(
            CacheKey::listing("gdrive", "/Docs", CloudCategory::MyDrive),
            &vec!["a"],
            CachePolicy::ttl_secs(60),
        );
        cache.store(
            CacheKey::listing("gdrive", "", CloudCategory::Trash),
            &vec!["b"],
            CachePolicy::ttl_secs(60),
        );
        cache.store(
            CacheKey::about("onedrive"),
            &"other",
            CachePolicy::ttl_secs(60),
        );

        let removed = after_cloud_mutation(&cache, "gdrive");
        assert_eq!(removed, 2);
        assert_eq!(cache.snapshot().total_entries, 1);
    }
}

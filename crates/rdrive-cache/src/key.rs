use rdrive_core::CloudCategory;
use std::fmt;

/// Typed cache keys. No free-form strings anywhere else in the codebase.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CacheKey {
    Listing {
        remote: String,
        path: String,
        category: CloudCategory,
    },
    About {
        remote: String,
    },
    SharedDrives {
        remote: String,
    },
    Preview {
        remote: String,
        path: String,
    },
    /// Cached recursive size of a folder (for the storage breakdown).
    StorageSize {
        remote: String,
        path: String,
    },
}

impl CacheKey {
    pub fn listing(remote: impl Into<String>, path: impl Into<String>, category: CloudCategory) -> Self {
        Self::Listing {
            remote: remote.into(),
            path: normalize_path(&path.into()),
            category,
        }
    }

    pub fn about(remote: impl Into<String>) -> Self {
        Self::About { remote: remote.into() }
    }

    pub fn shared_drives(remote: impl Into<String>) -> Self {
        Self::SharedDrives { remote: remote.into() }
    }

    pub fn preview(remote: impl Into<String>, path: impl Into<String>) -> Self {
        Self::Preview {
            remote: remote.into(),
            path: normalize_path(&path.into()),
        }
    }

    pub fn storage_size(remote: impl Into<String>, path: impl Into<String>) -> Self {
        Self::StorageSize {
            remote: remote.into(),
            path: normalize_path(&path.into()),
        }
    }

    pub fn remote(&self) -> &str {
        match self {
            Self::Listing { remote, .. }
            | Self::About { remote }
            | Self::SharedDrives { remote }
            | Self::Preview { remote, .. }
            | Self::StorageSize { remote, .. } => remote,
        }
    }

    pub fn namespace(&self) -> &'static str {
        match self {
            Self::Listing { .. } => "listing",
            Self::About { .. } => "about",
            Self::SharedDrives { .. } => "shared_drives",
            Self::Preview { .. } => "preview",
            Self::StorageSize { .. } => "storage_size",
        }
    }

    pub fn display(&self) -> String {
        match self {
            Self::Listing {
                remote,
                path,
                category,
            } => format!(
                "listing:{remote}:{}:{}",
                category.as_str(),
                if path.is_empty() { "/" } else { path }
            ),
            Self::About { remote } => format!("about:{remote}"),
            Self::SharedDrives { remote } => format!("shared_drives:{remote}"),
            Self::Preview { remote, path } => format!("preview:{remote}:{path}"),
            Self::StorageSize { remote, path } => {
                format!("storage_size:{remote}:{}", if path.is_empty() { "/" } else { path })
            }
        }
    }
}

impl fmt::Display for CacheKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display())
    }
}

fn normalize_path(path: &str) -> String {
    path.trim().trim_matches('/').to_string()
}

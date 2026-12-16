//! `rdrive-core` — pure domain types shared by every crate.
//!
//! Rules:
//! - No I/O, no async runtime, no UI, no rclone knowledge.
//! - Everything that crosses a crate boundary is defined here.

pub mod actions;
pub mod cache_dto;
pub mod error;
pub mod events;
pub mod models;
pub mod terabox;

pub use actions::{PathTarget, UiAction};
pub use models::StorageUsageItem;
pub use cache_dto::{
    CacheEntryInfo, CacheProvenance, CacheSnapshot, RemoteCacheUsage, VfsCacheInfo,
};
pub use error::{RdriveError, RdriveResult};
pub use events::{BackendEvent, ToastKind};
pub use terabox::{
    is_valid_remote_name, looks_like_terabox_cookie, normalize_terabox_cookie,
    sanitize_remote_name, NormalizedTeraBoxCookie,
};
pub use models::{
    format_bytes, AppSettings, CloudCategory, CloudEntry, CloudProvider, FilePreview,
    MountSettings, ProviderOption, RemoteAbout, RemoteDrive, SharedDriveEntry, SyncPair,
    SyncPairView, SyncSnapshotInfo, SyncStatus, SystemStatus, ThemePreference, TransferJob,
    TransferStatus,
};

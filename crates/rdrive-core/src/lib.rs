//! `rdrive-core` — pure domain types shared by every crate.
//!
//! Rules:
//! - No I/O, no async runtime, no UI, no rclone knowledge.
//! - Everything that crosses a crate boundary is defined here.

pub mod actions;
pub mod build_redirect;
pub mod cache_dto;
pub mod cloud_limits;
pub mod error;
pub mod events;
pub mod models;
pub mod terabox;

pub use actions::{PathTarget, UiAction};
pub use build_redirect::{
    classify_builder, is_under, relative_to, project_key, project_slug, ArtifactKind, BuildRedirectPrompt,
    BuildRedirectSettings, RedirectRecord,
};
pub use cloud_limits::{
    cloud_limit, cloud_limits_catalog, format_limit_bytes, split_part_bytes, CloudLimitInfo,
};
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
    MountSettings, ProviderOption, RemoteAbout, RemoteDrive, SharedDriveEntry,
    SpeedTestOptions, SpeedTestReport, SyncPair, SyncPairView, SyncSnapshotInfo, SyncStatus,
    SystemStatus, ThemePreference, TransferJob, TransferStatus,
};

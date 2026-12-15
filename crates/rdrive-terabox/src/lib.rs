//! Native Rust implementation of TeraBox support for Rdrive.
//!
//! `TeraBoxClient` talks to the TeraBox web API using the browser session
//! cookie, and `BridgeHandle` exposes the configured TeraBox remotes as a
//! local WebDAV server so the official rclone engine can mount, browse and
//! transfer files through its built-in `webdav` backend.

pub mod client;
pub mod server;

pub use client::{
    DownloadInfo, Item, Quota, TBResult, TeraBoxClient, TeraBoxConfig, TeraBoxError,
};
pub use server::{BridgeHandle, BridgeState};

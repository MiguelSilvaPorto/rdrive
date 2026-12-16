//! `rdrive-buildguard` — keeps build artifacts (`target/`, `node_modules/`)
//! off cloud mounts.
//!
//! * [`spawn_watcher`] spots `cargo`/`rustc`/`npm install`… running inside a
//!   mounted drive and emits a `BuildRedirectPrompt` event.
//! * [`apply_redirect`] / [`remove_redirect`] do the actual redirection.

mod redirect;
mod watcher;

pub use redirect::{
    apply_redirect, copy_project, default_base_dir, is_redirected, remove_redirect,
    suggested_target_dir, suggested_workspace_dir,
};
pub use watcher::{find_project_root, spawn_watcher};

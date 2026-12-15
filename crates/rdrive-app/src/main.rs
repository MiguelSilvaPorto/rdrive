mod app;
mod backend;

use app::{initial_vfs_config, AppInit, RdriveApp};
use rdrive_cache::CacheManager;
use rdrive_config::ConfigStore;
use rdrive_explorer::Explorer;
use rdrive_mount::MountManager;
use rdrive_transfers::TransferManager;
use rdrive_ui::ViewModel;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

fn main() -> eframe::Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,rdrive_cache=debug"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let start_hidden = std::env::args().any(|a| a == "--minimized");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("falha ao criar runtime tokio");

    let (action_tx, action_rx) = tokio::sync::mpsc::unbounded_channel();
    let (event_tx, event_rx) = tokio::sync::mpsc::unbounded_channel();

    let config = Arc::new(ConfigStore::load());
    let initial_settings = config.snapshot();
    let cache = Arc::new(CacheManager::with_config(initial_vfs_config(
        &initial_settings,
    )));
    let mounts = Arc::new(MountManager::new());
    let explorer = Arc::new(Explorer::new(cache.clone(), mounts.clone()));
    let transfers = TransferManager::load();
    transfers.set_event_sender(event_tx.clone());

    backend::spawn_backend(
        &runtime,
        action_rx,
        event_tx,
        config,
        cache,
        mounts.clone(),
        explorer,
        transfers.clone(),
    );

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([840.0, 560.0])
        .with_title("Rdrive")
        .with_visible(!start_hidden);
    let initial_dark = !matches!(
        initial_settings.theme,
        rdrive_core::ThemePreference::Light
    );
    if let Some(icon) = app::window_icon(initial_dark) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let init = AppInit {
        vm: ViewModel::new(initial_settings),
        action_tx,
        event_rx,
        runtime,
        mounts,
        transfers,
        start_hidden,
    };

    eframe::run_native(
        "Rdrive",
        options,
        Box::new(move |cc| Ok(Box::new(RdriveApp::new(cc, init)))),
    )
}

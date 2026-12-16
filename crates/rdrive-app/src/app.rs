use crate::backend::Backend;
use eframe::egui;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use muda::{Menu, MenuEvent, MenuItem};
use rdrive_cache::VfsCacheConfig;
use rdrive_core::{AppSettings, BackendEvent, UiAction};
use rdrive_mount::MountManager;
use rdrive_transfers::TransferManager;
use rdrive_ui::ViewModel;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub fn initial_vfs_config(settings: &AppSettings) -> VfsCacheConfig {
    let mut config = VfsCacheConfig::default();
    if let Some((_, ms)) = settings.mount_settings.iter().next() {
        config.cache_dir = ms.cache_dir.clone();
        config.mode = ms.vfs_cache_mode.clone();
        config.max_size_gb = ms.vfs_cache_max_size_gb;
    }
    let _ = Backend::vfs_config_for(&rdrive_core::MountSettings::default());
    config
}

pub struct AppInit {
    pub vm: ViewModel,
    pub action_tx: UnboundedSender<UiAction>,
    pub event_rx: UnboundedReceiver<BackendEvent>,
    pub runtime: tokio::runtime::Runtime,
    pub mounts: Arc<MountManager>,
    pub transfers: Arc<TransferManager>,
    pub start_hidden: bool,
}

struct TrayState {
    tray: tray_icon::TrayIcon,
    show_id: muda::MenuId,
    quit_id: muda::MenuId,
    _menu: Menu,
}

pub struct RdriveApp {
    vm: ViewModel,
    action_tx: UnboundedSender<UiAction>,
    event_rx: UnboundedReceiver<BackendEvent>,
    runtime: tokio::runtime::Runtime,
    mounts: Arc<MountManager>,
    transfers: Arc<TransferManager>,
    tray: Option<TrayState>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    hotkey_id: Option<u32>,
    window_visible: bool,
    quitting: bool,
    last_tray_text: String,
    icon_dark: bool,
}

impl RdriveApp {
    pub fn new(cc: &eframe::CreationContext<'_>, init: AppInit) -> Self {
        rdrive_ui::init(&cc.egui_ctx);
        let initial_dark =
            rdrive_ui::theme::effective_dark(&cc.egui_ctx, init.vm.settings.theme);
        let (tray, hotkey_manager, hotkey_id) = init_tray_and_hotkey(initial_dark);
        Self {
            vm: init.vm,
            action_tx: init.action_tx,
            event_rx: init.event_rx,
            runtime: init.runtime,
            mounts: init.mounts,
            transfers: init.transfers,
            tray,
            _hotkey_manager: hotkey_manager,
            hotkey_id,
            window_visible: !init.start_hidden,
            quitting: false,
            last_tray_text: "Rdrive".to_string(),
            icon_dark: initial_dark,
        }
    }

    fn toggle_window(&mut self, ctx: &egui::Context) {
        self.window_visible = !self.window_visible;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.window_visible));
        if self.window_visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.window_visible = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn poll_tray_and_hotkeys(&mut self, ctx: &egui::Context) {
        while let Ok(event) = tray_icon::TrayIconEvent::receiver().try_recv() {
            if let tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = event
            {
                self.toggle_window(ctx);
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if let Some(tray) = &self.tray {
                if event.id == tray.show_id {
                    self.show_window(ctx);
                } else if event.id == tray.quit_id {
                    self.quit();
                }
            }
        }
        if let Some(hotkey_id) = self.hotkey_id {
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.id() == hotkey_id && event.state() == HotKeyState::Pressed {
                    self.toggle_window(ctx);
                }
            }
        }
    }

    fn update_tray_tooltip(&mut self) {
        let Some(tray) = &self.tray else {
            return;
        };
        let text = if self.vm.settings.tray_speed {
            self.transfers
                .running_summary()
                .map(|s| format!("Rdrive\n{s}"))
                .unwrap_or_else(|| "Rdrive".to_string())
        } else {
            "Rdrive".to_string()
        };
        if text != self.last_tray_text {
            self.last_tray_text = text.clone();
            let _ = tray.tray.set_tooltip(Some(text));
        }
    }

    fn quit(&mut self) {
        self.quitting = true;
        let mounts = Arc::clone(&self.mounts);
        let transfers = Arc::clone(&self.transfers);
        self.runtime.block_on(async move {
            mounts.unmount_all().await;
            transfers.interrupt_all();
        });
        std::process::exit(0);
    }
}

impl eframe::App for RdriveApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Close button hides to tray instead of quitting.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            self.window_visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        self.poll_tray_and_hotkeys(ctx);

        while let Ok(event) = self.event_rx.try_recv() {
            self.vm.apply_event(event);
        }
        if std::mem::take(&mut self.vm.wants_attention) {
            self.show_window(ctx);
        }

        // Switch the taskbar window icon and tray icon between the light and
        // dark variants together with the app theme.
        let desired_dark = rdrive_ui::theme::effective_dark(ctx, self.vm.settings.theme);
        if desired_dark != self.icon_dark {
            self.icon_dark = desired_dark;
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(
                window_icon(desired_dark).map(Arc::new),
            ));
            if let Some(tray) = &self.tray {
                if let Some(icon) = make_tray_icon(desired_dark) {
                    let _ = tray.tray.set_icon(Some(icon));
                }
            }
        }

        let actions = rdrive_ui::draw(ctx, &mut self.vm);
        for action in actions {
            match action {
                UiAction::Quit => self.quit(),
                other => {
                    let _ = self.action_tx.send(other);
                }
            }
        }

        self.update_tray_tooltip();

        // While the pointer is moving or dragging (e.g. moving a modal/window),
        // repaint immediately at display rate instead of waiting for the idle
        // polling timer, so windows follow the cursor without lag.
        let pointer_active = ctx.input(|i| {
            i.pointer.any_down() || i.pointer.delta() != egui::Vec2::ZERO
        });
        if pointer_active {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

impl Drop for RdriveApp {
    fn drop(&mut self) {
        if !self.quitting {
            let mounts = Arc::clone(&self.mounts);
            let transfers = Arc::clone(&self.transfers);
            self.runtime.block_on(async move {
                mounts.unmount_all().await;
                transfers.interrupt_all();
            });
        }
    }
}

/// Decodes one of the embedded PNG icons into raw RGBA.
fn icon_rgba(png_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

/// Window / taskbar icon (the Google-coloured "R"), light or dark variant.
pub fn window_icon(dark: bool) -> Option<egui::IconData> {
    let bytes: &[u8] = if dark {
        include_bytes!("../../../assets/icons/icon-dark-256.png")
    } else {
        include_bytes!("../../../assets/icons/icon-light-256.png")
    };
    let (rgba, width, height) = icon_rgba(bytes)?;
    Some(egui::IconData {
        rgba,
        width,
        height,
    })
}

fn make_tray_icon(dark: bool) -> Option<tray_icon::Icon> {
    let bytes: &[u8] = if dark {
        include_bytes!("../../../assets/icons/icon-dark-32.png")
    } else {
        include_bytes!("../../../assets/icons/icon-light-32.png")
    };
    let (rgba, width, height) = icon_rgba(bytes)?;
    tray_icon::Icon::from_rgba(rgba, width, height).ok()
}

fn init_tray_and_hotkey(dark: bool) -> (
    Option<TrayState>,
    Option<GlobalHotKeyManager>,
    Option<u32>,
) {
    // Global shortcut Shift+Alt+D.
    let (manager, hotkey_id) = match GlobalHotKeyManager::new() {
        Ok(manager) => {
            let hotkey = HotKey::new(Some(Modifiers::SHIFT | Modifiers::ALT), Code::KeyD);
            let id = hotkey.id();
            if let Err(e) = manager.register(hotkey) {
                eprintln!("[Rdrive] Falha ao registar atalho global Shift+Alt+D: {e}");
                (Some(manager), None)
            } else {
                (Some(manager), Some(id))
            }
        }
        Err(e) => {
            eprintln!("[Rdrive] Atalho global indisponível: {e}");
            (None, None)
        }
    };

    let tray = (|| -> Option<TrayState> {
        let icon = make_tray_icon(dark)?;
        let menu = Menu::new();
        let show_item = MenuItem::new("Mostrar Rdrive", true, None);
        let quit_item = MenuItem::new("Sair", true, None);
        let show_id = show_item.id().clone();
        let quit_id = quit_item.id().clone();
        menu.append(&show_item).ok()?;
        menu.append(&quit_item).ok()?;

        let tray = tray_icon::TrayIconBuilder::new()
            .with_icon(icon)
            .with_menu(Box::new(menu.clone()))
            .with_tooltip("Rdrive")
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        Some(TrayState {
            tray,
            show_id,
            quit_id,
            _menu: menu,
        })
    })();

    (tray, manager, hotkey_id)
}

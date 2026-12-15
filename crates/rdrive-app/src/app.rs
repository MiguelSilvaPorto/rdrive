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
}

impl RdriveApp {
    pub fn new(cc: &eframe::CreationContext<'_>, init: AppInit) -> Self {
        rdrive_ui::init(&cc.egui_ctx);
        let (tray, hotkey_manager, hotkey_id) = init_tray_and_hotkey();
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
        ctx.request_repaint_after(Duration::from_millis(200));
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

fn make_tray_icon() -> Option<tray_icon::Icon> {
    let w = 32usize;
    let h = 32usize;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            if dx * dx + dy * dy > 14.8 * 14.8 {
                continue;
            }
            let cloud = ((x as f32 - 11.5).powi(2) + (y as f32 - 18.5).powi(2) <= 5.8 * 5.8)
                || ((x as f32 - 17.0).powi(2) + (y as f32 - 14.0).powi(2) <= 7.2 * 7.2)
                || ((x as f32 - 22.5).powi(2) + (y as f32 - 18.5).powi(2) <= 5.2 * 5.2)
                || (x >= 11 && x <= 24 && y >= 18 && y <= 23);
            let (r, g, b) = if cloud {
                (255u8, 255u8, 255u8)
            } else {
                (66u8, 133u8, 244u8)
            };
            let i = (y * w + x) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    tray_icon::Icon::from_rgba(rgba, w as u32, h as u32).ok()
}

fn init_tray_and_hotkey() -> (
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
        let icon = make_tray_icon()?;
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

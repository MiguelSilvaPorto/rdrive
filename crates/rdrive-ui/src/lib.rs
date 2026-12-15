//! `rdrive-ui` — egui interface. Depends only on `rdrive-core` (plus eframe):
//! it receives a `ViewModel`, renders it and returns `UiAction`s.

pub mod pages;
pub mod theme;
pub mod viewmodel;
pub mod widgets;

pub use viewmodel::ViewModel;
use rdrive_core::{ToastKind, UiAction};

pub fn draw(ctx: &eframe::egui::Context, vm: &mut ViewModel) -> Vec<UiAction> {
    theme::apply_theme(ctx, vm.settings.theme);
    vm.prune_toasts();
    let mut actions: Vec<UiAction> = Vec::new();

    draw_topbar(ctx, vm, &mut actions);
    draw_sidebar(ctx, vm, &mut actions);
    eframe::egui::CentralPanel::default().show(ctx, |ui| {
        pages::draw_page(ui, vm, &mut actions);
    });
    pages::draw_modals(ctx, vm, &mut actions);
    draw_toasts(ctx, vm);

    actions.extend(vm.pending_actions.drain(..));
    actions
}

fn draw_topbar(ctx: &eframe::egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    use eframe::egui;
    egui::TopBottomPanel::top("topbar").show(ctx, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("☁ Rdrive").strong().size(19.0));
            ui.separator();

            if vm.system.rclone_installed {
                let version = vm
                    .system
                    .rclone_version
                    .clone()
                    .unwrap_or_else(|| "rclone".to_string());
                ui.label(egui::RichText::new(version).small());
            } else {
                ui.label(
                    egui::RichText::new("rclone não instalado")
                        .small()
                        .color(theme::danger_color(ui.visuals().dark_mode)),
                );
            }

            if vm.system.rclone_installed && !vm.system.fuse_installed {
                ui.label(
                    egui::RichText::new(format!("{} em falta", vm.system.mount_backend))
                        .small()
                        .color(theme::warn_color(ui.visuals().dark_mode)),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dark_now = ui.visuals().dark_mode;
                if ui.button(if dark_now { "☀" } else { "🌙" }).on_hover_text("Alternar tema").clicked() {
                    vm.settings.theme = if dark_now {
                        rdrive_core::ThemePreference::Light
                    } else {
                        rdrive_core::ThemePreference::Dark
                    };
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
                if ui.button("＋ Nova nuvem").clicked() {
                    let provider = vm
                        .providers
                        .first()
                        .map(|p| p.id.clone())
                        .unwrap_or_else(|| "drive".to_string());
                    vm.new_cloud = Some(viewmodel::NewCloudDraft {
                        name: String::new(),
                        provider,
                        busy: false,
                    });
                }
                if ui.button("⟳ Atualizar").clicked() {
                    actions.push(UiAction::RefreshAll);
                }
                if !vm.system.rclone_installed {
                    let btn = ui.add_enabled(!vm.installing_rclone, egui::Button::new("Instalar rclone"));
                    if btn.clicked() {
                        vm.installing_rclone = true;
                        actions.push(UiAction::InstallRclone);
                    }
                }
            });
        });
        ui.add_space(4.0);
    });
}

fn draw_sidebar(ctx: &eframe::egui::Context, vm: &mut ViewModel, _actions: &mut [UiAction]) {
    use eframe::egui;
    use viewmodel::Page;

    egui::SidePanel::left("sidebar")
        .resizable(false)
        .default_width(190.0)
        .show(ctx, |ui| {
            ui.add_space(8.0);
            let items: [(Page, &str); 5] = [
                (Page::Clouds, "☁  Nuvens"),
                (Page::Explorer, "📂  Explorador"),
                (Page::Transfers, "⇅  Transferências"),
                (Page::Cache, "🗄  Cache"),
                (Page::Settings, "⚙  Definições"),
            ];
            for (page, label) in items {
                let selected = vm.page == page;
                let mut text = label.to_string();
                if page == Page::Transfers {
                    let running = vm
                        .transfers
                        .iter()
                        .filter(|t| t.status == rdrive_core::TransferStatus::Running)
                        .count();
                    if running > 0 {
                        text = format!("{label}  ({running})");
                    }
                }
                if ui.selectable_label(selected, text).clicked() {
                    vm.page = page;
                }
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(egui::RichText::new("ESTADO").small().strong());
            let mounted = vm.remotes.iter().filter(|r| r.is_mounted).count();
            ui.label(format!("Nuvens: {}", vm.remotes.len()));
            ui.label(format!("Montadas: {mounted}"));
            ui.label(format!("Entradas em cache: {}", vm.cache.total_entries));
            ui.label(
                egui::RichText::new(format!("Cache: {}", rdrive_core::format_bytes(vm.cache.total_size_bytes as u64)))
                    .small(),
            );

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Atalho global: Shift+Alt+D")
                        .small()
                        .color(theme::muted_color(ui.visuals().dark_mode)),
                );
                ui.label(
                    egui::RichText::new("v0.2 — 100% Rust")
                        .small()
                        .color(theme::muted_color(ui.visuals().dark_mode)),
                );
            });
        });
}

fn draw_toasts(ctx: &eframe::egui::Context, vm: &ViewModel) {
    use eframe::egui;
    if vm.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::new("rdrive-toasts"))
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            for toast in &vm.toasts {
                let color = match toast.kind {
                    ToastKind::Info => theme::accent(),
                    ToastKind::Success => theme::success_color(dark),
                    ToastKind::Error => theme::danger_color(dark),
                };
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(egui::RichText::new(&toast.message).color(color));
                });
            }
        });
}

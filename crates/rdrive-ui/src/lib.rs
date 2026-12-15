//! `rdrive-ui` — egui interface. Depends only on `rdrive-core` (plus eframe):
//! it receives a `ViewModel`, renders it and returns `UiAction`s.

pub mod pages;
pub mod theme;
pub mod viewmodel;
pub mod widgets;

pub use viewmodel::ViewModel;
use eframe::egui::{self, Color32, RichText, Stroke};
use egui_phosphor::regular as ph;
use rdrive_core::{ToastKind, UiAction};
use widgets::{icon_button, nav_button, BtnKind};

/// One-time UI initialisation (fonts/spacing). Call once before the first frame.
pub fn init(ctx: &egui::Context) {
    theme::init(ctx);
}

/// Returns a cached texture for the coloured "R" app icon (light or dark tile).
pub(crate) fn app_icon_texture(ctx: &egui::Context, dark: bool) -> egui::TextureHandle {
    let key = if dark {
        "rdrive-icon-dark"
    } else {
        "rdrive-icon-light"
    };
    let id = egui::Id::new(key);
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return tex;
    }
    let bytes: &[u8] = if dark {
        include_bytes!("../../../assets/icons/icon-dark-64.png")
    } else {
        include_bytes!("../../../assets/icons/icon-light-64.png")
    };
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("embedded Rdrive icon")
        .to_rgba8();
    let (w, h) = decoded.dimensions();
    let color_image =
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], decoded.as_raw());
    let tex = ctx.load_texture(key, color_image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

pub fn draw(ctx: &eframe::egui::Context, vm: &mut ViewModel) -> Vec<UiAction> {
    theme::apply_theme(ctx, vm.settings.theme);
    vm.prune_toasts();
    let mut actions: Vec<UiAction> = Vec::new();

    draw_topbar(ctx, vm, &mut actions);
    draw_sidebar(ctx, vm, &mut actions);
    egui::CentralPanel::default().show(ctx, |ui| {
        pages::draw_page(ui, vm, &mut actions);
    });
    pages::draw_modals(ctx, vm, &mut actions);
    draw_toasts(ctx, vm);

    actions.extend(vm.pending_actions.drain(..));
    actions
}

fn draw_topbar(ctx: &egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ctx.style().visuals.dark_mode;
    let icon_tex = app_icon_texture(ctx, theme::effective_dark(ctx, vm.settings.theme));
    egui::TopBottomPanel::top("topbar")
        .frame(
            egui::Frame::new()
                .fill(theme::header_fill(dark))
                .inner_margin(egui::Margin::symmetric(16, 8))
                .stroke(Stroke::new(1.0_f32, theme::card_border(dark))),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new((icon_tex.id(), egui::vec2(26.0, 26.0))));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Rdrive")
                        .strong()
                        .size(19.0)
                        .color(theme::accent()),
                );

                ui.add_space(6.0);
                let sep_color = if dark {
                    Color32::from_rgb(58, 64, 78)
                } else {
                    Color32::from_rgb(214, 220, 232)
                };
                ui.label(RichText::new("│").color(sep_color).size(16.0));

                if vm.system.rclone_installed {
                    let version = vm
                        .system
                        .rclone_version
                        .clone()
                        .unwrap_or_else(|| "rclone".to_string());
                    ui.label(
                        RichText::new(version)
                            .small()
                            .color(theme::muted_color(dark)),
                    );
                } else {
                    ui.label(
                        RichText::new("rclone não instalado")
                            .small()
                            .color(theme::danger_color(dark)),
                    );
                }

                if vm.system.rclone_installed && !vm.system.fuse_installed {
                    let label = format!("{} em falta", vm.system.mount_backend);
                    let (bg, fg) = if dark {
                        (
                            Color32::from_rgb(66, 52, 22),
                            Color32::from_rgb(245, 200, 110),
                        )
                    } else {
                        (
                            Color32::from_rgb(255, 243, 214),
                            Color32::from_rgb(150, 100, 10),
                        )
                    };
                    egui::Frame::new()
                        .fill(bg)
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(RichText::new(label).small().strong().color(fg));
                        });
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dark_now = ui.visuals().dark_mode;
                    let theme_icon = if dark_now { ph::SUN } else { ph::MOON };
                    if icon_button(ui, theme_icon, "Alternar tema", BtnKind::Ghost).clicked() {
                        vm.settings.theme = if dark_now {
                            rdrive_core::ThemePreference::Light
                        } else {
                            rdrive_core::ThemePreference::Dark
                        };
                        actions.push(UiAction::SaveSettings {
                            settings: vm.settings.clone(),
                        });
                    }
                    if icon_button(ui, ph::GEAR, "Definições", BtnKind::Ghost).clicked() {
                        vm.page = viewmodel::Page::Settings;
                    }
                });
            });
        });
}

fn draw_sidebar(ctx: &egui::Context, vm: &mut ViewModel, _actions: &mut [UiAction]) {
    use viewmodel::Page;

    let dark = ctx.style().visuals.dark_mode;
    let side_fill = if dark {
        Color32::from_rgb(21, 23, 28)
    } else {
        Color32::from_rgb(250, 251, 254)
    };
    egui::SidePanel::left("sidebar")
        .resizable(false)
        .default_width(205.0)
        .frame(
            egui::Frame::new()
                .fill(side_fill)
                .inner_margin(egui::Margin::symmetric(10, 12))
                .stroke(Stroke::NONE),
        )
        .show(ctx, |ui| {
            widgets::section_label(ui, "NAVEGAÇÃO");
            ui.add_space(2.0);

            let items: [(Page, &str, &str); 5] = [
                (Page::Clouds, ph::CLOUD, "Nuvens"),
                (Page::Explorer, ph::FOLDER_OPEN, "Explorador"),
                (Page::Transfers, ph::ARROWS_LEFT_RIGHT, "Transferências"),
                (Page::Cache, ph::DATABASE, "Cache"),
                (Page::Settings, ph::GEAR, "Definições"),
            ];
            for (page, icon, label) in items {
                let selected = vm.page == page;
                let mut label_owned = label.to_string();
                if page == Page::Transfers {
                    let running = vm
                        .transfers
                        .iter()
                        .filter(|t| t.status == rdrive_core::TransferStatus::Running)
                        .count();
                    if running > 0 {
                        label_owned = format!("{label}  ({running})");
                    }
                }
                if nav_button(ui, icon, &label_owned, selected).clicked() {
                    vm.page = page;
                }
                ui.add_space(2.0);
            }

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);
            widgets::section_label(ui, "ESTADO");
            ui.add_space(2.0);
            let mounted = vm.remotes.iter().filter(|r| r.is_mounted).count();
            status_row(ui, dark, ph::CLOUD, &format!("Nuvens: {}", vm.remotes.len()));
            status_row(
                ui,
                dark,
                ph::HARD_DRIVES,
                &format!("Montadas: {mounted}"),
            );
            status_row(
                ui,
                dark,
                ph::STACK,
                &format!("Cache: {} entradas", vm.cache.total_entries),
            );
            ui.label(
                RichText::new(format!(
                    "{} em metadados",
                    rdrive_core::format_bytes(vm.cache.total_size_bytes as u64)
                ))
                .small()
                .color(theme::muted_color(dark)),
            );

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Atalho global: Shift+Alt+D")
                        .small()
                        .color(theme::muted_color(dark)),
                );
                ui.label(
                    RichText::new("v0.2 — 100% Rust")
                        .small()
                        .color(theme::muted_color(dark)),
                );
            });
        });
}

fn status_row(ui: &mut egui::Ui, dark: bool, icon: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(icon)
                .size(13.0)
                .color(theme::muted_color(dark)),
        );
        ui.label(RichText::new(text).size(12.5));
    });
    ui.add_space(2.0);
}

fn draw_toasts(ctx: &egui::Context, vm: &ViewModel) {
    if vm.toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::new("rdrive-toasts"))
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let dark = ui.visuals().dark_mode;
            ui.set_max_width(420.0);
            for toast in &vm.toasts {
                let color = match toast.kind {
                    ToastKind::Info => theme::accent(),
                    ToastKind::Success => theme::success_color(dark),
                    ToastKind::Error => theme::danger_color(dark),
                };
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(400.0);
                    ui.horizontal(|ui| {
                        let icon = match toast.kind {
                            ToastKind::Info => ph::INFO,
                            ToastKind::Success => ph::CHECK_CIRCLE,
                            ToastKind::Error => ph::WARNING,
                        };
                        ui.label(RichText::new(icon).color(color).size(15.0));
                        ui.add(
                            egui::Label::new(RichText::new(&toast.message).color(color)).wrap(),
                        );
                    });
                });
                ui.add_space(4.0);
            }
        });
}

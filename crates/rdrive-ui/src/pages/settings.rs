use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{button, card, BtnKind};
use eframe::egui::{self, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{ThemePreference, UiAction};

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(4.0);
    ui.label(RichText::new("Definições").strong().size(24.0));
    ui.add_space(8.0);

    egui::ScrollArea::vertical()
        .id_salt("settings-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Aspeto").strong().size(15.0));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Tema").small().color(theme::muted_color(dark)));
                    for (pref, icon) in [
                        (ThemePreference::Light, ph::SUN),
                        (ThemePreference::Dark, ph::MOON),
                        (ThemePreference::System, ph::DESKTOP),
                    ] {
                        let active = vm.settings.theme == pref;
                        if button(
                            ui,
                            format!("{icon}  {}", pref.label()),
                            if active {
                                BtnKind::Primary
                            } else {
                                BtnKind::Secondary
                            },
                        )
                        .clicked()
                            && !active
                        {
                            vm.settings.theme = pref;
                            actions.push(UiAction::SaveSettings {
                                settings: vm.settings.clone(),
                            });
                        }
                    }
                });
                ui.add_space(4.0);
                if ui
                    .checkbox(
                        &mut vm.settings.tray_speed,
                        "Mostrar velocidade das transferências no tooltip do tray",
                    )
                    .changed()
                {
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
            });

            ui.add_space(10.0);
            super::build_redirect::draw_settings_card(ui, vm, actions);

            ui.add_space(10.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Sistema").strong().size(15.0));
                ui.add_space(6.0);
                if ui
                    .checkbox(
                        &mut vm.settings.autostart,
                        "Iniciar automaticamente com o sistema",
                    )
                    .changed()
                {
                    actions.push(UiAction::SetAutostart {
                        enabled: vm.settings.autostart,
                    });
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
                ui.add_space(4.0);
                if button(
                    ui,
                    format!("{}  Rever tour de boas-vindas", ph::ARROW_CLOCKWISE),
                    BtnKind::Secondary,
                )
                .clicked()
                {
                    vm.settings.onboarding_done = false;
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
            });

            ui.add_space(10.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Ambiente").strong().size(15.0));
                ui.add_space(6.0);
                env_row(
                    ui,
                    dark,
                    ph::DESKTOP,
                    "Sistema operativo",
                    if vm.system.os.is_empty() {
                        "—"
                    } else {
                        &vm.system.os
                    },
                );
                env_row(
                    ui,
                    dark,
                    ph::CLOUD,
                    "rclone",
                    &vm
                        .system
                        .rclone_version
                        .clone()
                        .unwrap_or_else(|| "não instalado".to_string()),
                );
                env_row(
                    ui,
                    dark,
                    ph::HARD_DRIVES,
                    "Backend de montagem",
                    &vm.system.mount_backend,
                );
                env_row(
                    ui,
                    dark,
                    ph::CHECK_CIRCLE,
                    "Backend disponível",
                    if vm.system.fuse_installed {
                        "sim"
                    } else {
                        "não"
                    },
                );
                env_row(
                    ui,
                    dark,
                    ph::GEAR,
                    "Config rclone",
                    &vm.system.config_path,
                );
                env_row(
                    ui,
                    dark,
                    ph::DATABASE,
                    "Definições guardadas em",
                    &config_path_hint(),
                );
            });

            ui.add_space(10.0);
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Sobre").strong().size(15.0));
                ui.add_space(4.0);
                ui.label("Rdrive v0.2 — aplicação nativa 100% Rust (egui/eframe), com o rclone como motor externo.");
                ui.label(
                    RichText::new("Arquitetura em workspace: core, config, cache, rclone, mount, transfers, explorer, platform, ui, app.")
                        .small()
                        .color(theme::muted_color(dark)),
                );
            });
            ui.add_space(12.0);
        });
}

fn env_row(ui: &mut egui::Ui, dark: bool, icon: &str, label: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(icon)
                .size(13.0)
                .color(theme::muted_color(dark)),
        );
        ui.label(
            RichText::new(format!("{label}:"))
                .small()
                .color(theme::muted_color(dark)),
        );
        ui.label(RichText::new(value).small());
    });
}

fn config_path_hint() -> String {
    std::env::var("APPDATA")
        .map(|p| format!("{p}\\rdrive\\settings.json"))
        .unwrap_or_else(|_| "~/.config/rdrive/settings.json".to_string())
}

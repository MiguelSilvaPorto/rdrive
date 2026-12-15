use crate::theme;
use crate::viewmodel::ViewModel;
use eframe::egui::{self, RichText};
use rdrive_core::{ThemePreference, UiAction};

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(6.0);
    ui.heading("Definições");
    ui.add_space(6.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Aspeto").strong());
                ui.horizontal_wrapped(|ui| {
                    ui.label("Tema:");
                    for pref in [
                        ThemePreference::Light,
                        ThemePreference::Dark,
                        ThemePreference::System,
                    ] {
                        if ui
                            .selectable_label(vm.settings.theme == pref, pref.label())
                            .clicked()
                            && vm.settings.theme != pref
                        {
                            vm.settings.theme = pref;
                            actions.push(UiAction::SaveSettings {
                                settings: vm.settings.clone(),
                            });
                        }
                    }
                });
                if ui
                    .checkbox(&mut vm.settings.tray_speed, "Mostrar velocidade das transferências no tooltip do tray")
                    .changed()
                {
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
            });

            ui.add_space(8.0);
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Sistema").strong());
                if ui
                    .checkbox(&mut vm.settings.autostart, "Iniciar automaticamente com o sistema")
                    .changed()
                {
                    actions.push(UiAction::SetAutostart {
                        enabled: vm.settings.autostart,
                    });
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
                if ui.button("Rever tour de boas-vindas").clicked() {
                    vm.settings.onboarding_done = false;
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
            });

            ui.add_space(8.0);
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Ambiente").strong());
                ui.label(format!(
                    "Sistema operativo: {}",
                    if vm.system.os.is_empty() { "—" } else { &vm.system.os }
                ));
                ui.label(format!(
                    "rclone: {}",
                    vm.system
                        .rclone_version
                        .clone()
                        .unwrap_or_else(|| "não instalado".to_string())
                ));
                ui.label(format!("Backend de montagem: {}", vm.system.mount_backend));
                ui.label(format!(
                    "Backend disponível: {}",
                    if vm.system.fuse_installed { "sim" } else { "não" }
                ));
                ui.label(format!("Config rclone: {}", vm.system.config_path));
                ui.label(
                    RichText::new(format!("Definições guardadas em: {}", config_path_hint()))
                        .small()
                        .color(theme::muted_color(dark)),
                );
            });

            ui.add_space(8.0);
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Sobre").strong());
                ui.label("Rdrive v0.2 — aplicação nativa 100% Rust (egui/eframe), com o rclone como motor externo.");
                ui.label(
                    RichText::new("Arquitetura em workspace: core, config, cache, rclone, mount, transfers, explorer, platform, ui, app.")
                        .small()
                        .color(theme::muted_color(dark)),
                );
            });
        });
}

fn config_path_hint() -> String {
    dirs_config_rdrive()
}

fn dirs_config_rdrive() -> String {
    std::env::var("APPDATA")
        .map(|p| format!("{p}\\rdrive\\settings.json"))
        .unwrap_or_else(|_| "~/.config/rdrive/settings.json".to_string())
}

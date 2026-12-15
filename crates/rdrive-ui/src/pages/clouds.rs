use crate::theme;
use crate::viewmodel::{AboutModal, MountDraft, ViewModel};
use crate::widgets::{kind_display_name, provider_label};
use eframe::egui::{self, RichText};
use rdrive_core::{format_bytes, MountSettings, RemoteDrive, UiAction};
use std::collections::BTreeMap;

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.heading("Nuvens");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("＋ Nova nuvem").clicked() {
                let provider = vm
                    .providers
                    .first()
                    .map(|p| p.id.clone())
                    .unwrap_or_else(|| "drive".to_string());
                vm.new_cloud = Some(crate::viewmodel::NewCloudDraft {
                    name: String::new(),
                    provider,
                    busy: false,
                });
            }
            if ui.button("⟳ Atualizar").clicked() {
                actions.push(UiAction::RefreshAll);
            }
            if ui.button("⚙ Cache VFS").clicked() {
                vm.page = crate::viewmodel::Page::Cache;
                actions.push(UiAction::ScanVfsCache);
            }
        });
    });
    ui.add_space(4.0);

    if !vm.system.rclone_installed {
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("O rclone ainda não está instalado. É o motor necessário para aceder às nuvens.")
                        .color(theme::warn_color(dark)),
                );
                let btn = ui.add_enabled(!vm.installing_rclone, egui::Button::new("Instalar rclone"));
                if btn.clicked() {
                    vm.installing_rclone = true;
                    actions.push(UiAction::InstallRclone);
                }
                if vm.installing_rclone {
                    ui.spinner();
                    ui.label("A instalar...");
                }
            });
        });
        ui.add_space(6.0);
    } else if !vm.system.fuse_installed {
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                let hint = if vm.system.os == "windows" {
                    "O WinFsp não foi encontrado. Necessário para montar nuvens como discos no Windows."
                } else {
                    "O fusermount (fuse3) não foi encontrado. Necessário para montar nuvens no Linux."
                };
                ui.label(RichText::new(hint).color(theme::warn_color(dark)));
                if vm.system.os == "windows" && ui.button("Abrir winfsp.dev").clicked() {
                    actions.push(UiAction::OpenUrl {
                        url: "https://winfsp.dev/".to_string(),
                    });
                }
            });
        });
        ui.add_space(6.0);
    }

    if vm.remotes.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("☁").size(42.0));
            ui.label(RichText::new("Nenhuma nuvem configurada").strong().size(17.0));
            ui.label(
                RichText::new("Adicione uma conta (Google Drive, OneDrive, Dropbox, ...) para começar.")
                    .color(theme::muted_color(dark)),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let total_width = 260.0;
                ui.add_space((ui.available_width() - total_width).max(0.0) / 2.0);
                if ui.button("＋ Nova nuvem").clicked() {
                    let provider = vm
                        .providers
                        .first()
                        .map(|p| p.id.clone())
                        .unwrap_or_else(|| "drive".to_string());
                    vm.new_cloud = Some(crate::viewmodel::NewCloudDraft {
                        name: String::new(),
                        provider,
                        busy: false,
                    });
                }
                if ui.button("⟳ Atualizar").clicked() {
                    actions.push(UiAction::RefreshAll);
                }
            });
        });
        return;
    }

    let remotes = vm.remotes.clone();
    let mut grouped: BTreeMap<String, Vec<RemoteDrive>> = BTreeMap::new();
    for remote in remotes {
        grouped
            .entry(remote.r#type.clone())
            .or_default()
            .push(remote);
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (kind, list) in grouped {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("{}  ·  {}", provider_label(&kind), list.len()))
                        .strong()
                        .size(14.0)
                        .color(theme::muted_color(dark)),
                );
                ui.add_space(2.0);
                for remote in list {
                    draw_remote_card(ui, vm, actions, &remote, dark);
                    ui.add_space(6.0);
                }
            }
            ui.add_space(12.0);
        });
}

fn draw_remote_card(
    ui: &mut egui::Ui,
    vm: &mut ViewModel,
    actions: &mut Vec<UiAction>,
    remote: &RemoteDrive,
    dark: bool,
) {
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(&remote.name).strong().size(16.0));
            ui.label(
                RichText::new(kind_display_name(&remote.r#type))
                    .small()
                    .color(theme::muted_color(dark)),
            );
            if remote.is_mounted {
                let mount_point = remote.mount_point.clone().unwrap_or_default();
                ui.label(
                    RichText::new(format!("● Montado em {mount_point}"))
                        .small()
                        .color(theme::success_color(dark)),
                );
            } else {
                ui.label(
                    RichText::new("○ Desmontado")
                        .small()
                        .color(theme::muted_color(dark)),
                );
            }
        });

        if let Some(about) = vm.about_map.get(&remote.name).cloned() {
            if let Some(total) = about.total.filter(|t| *t > 0) {
                let used = about.used.unwrap_or(0).max(0) as f32;
                let fraction = (used / total as f32).clamp(0.0, 1.0);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(fraction).show_percentage());
                    let used_txt = format_bytes(about.used.unwrap_or(0).max(0) as u64);
                    let total_txt = format_bytes(total.max(0) as u64);
                    let free_txt = about
                        .free
                        .map(|f| format!(" · {} livres", format_bytes(f.max(0) as u64)))
                        .unwrap_or_default();
                    ui.label(RichText::new(format!("{used_txt} de {total_txt}{free_txt}")).small());
                });
            } else if let Some(used) = about.used {
                ui.label(RichText::new(format!("Usado: {}", format_bytes(used.max(0) as u64))).small());
            }
        }

        ui.add_space(6.0);
        let saved_settings: MountSettings = vm
            .settings
            .mount_settings
            .get(&remote.name)
            .cloned()
            .unwrap_or_default();
        let details_tooltip = {
            let mut parts = vec![format!("Cache VFS: {}", saved_settings.vfs_cache_mode)];
            if let Some(gb) = saved_settings.vfs_cache_max_size_gb {
                parts.push(format!("máx. {gb} GB"));
            }
            if saved_settings.read_only {
                parts.push("somente leitura".to_string());
            }
            if saved_settings.keep_mounted {
                parts.push("manter sempre montado".to_string());
            }
            parts.join(" · ")
        };

        ui.horizontal_wrapped(|ui| {
            if remote.is_mounted {
                if ui.button("⏏ Desmontar").clicked() {
                    actions.push(UiAction::UnmountRemote {
                        remote: remote.name.clone(),
                    });
                }
            } else {
                let btn = ui
                    .button("▶ Montar")
                    .on_hover_text(details_tooltip.clone());
                if btn.clicked() {
                    actions.push(UiAction::MountRemote {
                        remote: remote.name.clone(),
                        settings: saved_settings.clone(),
                    });
                }
            }
            if let Some(mount_point) = remote.mount_point.clone() {
                if ui.button("🗂 Abrir pasta").clicked() {
                    actions.push(UiAction::OpenUrl { url: mount_point });
                }
            }
            if ui.button("📂 Explorar").clicked() {
                let action = vm.open_explorer(&remote.name);
                actions.push(action);
            }
            if ui.button("💾 Armazenamento").clicked() {
                vm.about_modal = Some(AboutModal {
                    remote: remote.name.clone(),
                    loading: true,
                    about: vm.about_map.get(&remote.name).cloned(),
                    provenance: None,
                });
                actions.push(UiAction::RefreshAbout {
                    remote: remote.name.clone(),
                });
            }
            if ui.button("⚙ Definições").clicked() {
                vm.mount_modal = Some(MountDraft::new(remote.name.clone(), saved_settings.clone()));
            }
            let remove_btn = ui.add_enabled(!remote.is_mounted, egui::Button::new("🗑 Remover"));
            if remove_btn.clicked() {
                vm.confirm_delete_remote = Some(remote.name.clone());
            }
        });
    });
}

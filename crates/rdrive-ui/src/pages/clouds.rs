use crate::theme;
use crate::viewmodel::{AboutModal, CookieDraft, MountDraft, SpeedTestDraft, ViewModel};
use crate::widgets::{
    button, button_enabled, card, kind_display_name, provider_icon, provider_label, BtnKind,
};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{format_bytes, MountSettings, RemoteDrive, UiAction};
use std::collections::BTreeMap;

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Nuvens").strong().size(24.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, format!("{}  Nova nuvem", ph::PLUS), BtnKind::Primary).clicked() {
                open_new_cloud_modal(vm);
            }
            if button(
                ui,
                format!("{}  Atualizar", ph::ARROW_CLOCKWISE),
                BtnKind::Secondary,
            )
            .clicked()
            {
                actions.push(UiAction::RefreshAll);
            }
            if button(
                ui,
                format!("{}  Cache VFS", ph::DATABASE),
                BtnKind::Secondary,
            )
            .clicked()
            {
                vm.page = crate::viewmodel::Page::Cache;
                actions.push(UiAction::ScanVfsCache);
            }
            if button(
                ui,
                format!("{}  Catálogo de limites", ph::INFO),
                BtnKind::Secondary,
            )
            .clicked()
            {
                vm.cloud_limits_open = true;
            }
        });
    });
    ui.add_space(6.0);

    if !vm.system.rclone_installed {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(ph::WARNING)
                        .size(16.0)
                        .color(theme::warn_color(dark)),
                );
                ui.label(
                    RichText::new("O rclone ainda não está instalado. É o motor necessário para aceder às nuvens.")
                        .color(theme::warn_color(dark)),
                );
                if vm.installing_rclone {
                    ui.spinner();
                    ui.label("A instalar...");
                } else if button(ui, "Instalar rclone", BtnKind::Primary).clicked() {
                    vm.installing_rclone = true;
                    actions.push(UiAction::InstallRclone);
                }
            });
        });
        ui.add_space(8.0);
    } else if !vm.system.fuse_installed {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let hint = if vm.system.os == "windows" {
                    "O WinFsp não foi encontrado. Necessário para montar nuvens como discos no Windows."
                } else {
                    "O fusermount (fuse3) não foi encontrado. Necessário para montar nuvens no Linux."
                };
                ui.label(
                    RichText::new(ph::WARNING)
                        .size(16.0)
                        .color(theme::warn_color(dark)),
                );
                ui.label(RichText::new(hint).color(theme::warn_color(dark)));
                if vm.system.os == "windows"
                    && button(
                        ui,
                        format!("{}  Abrir winfsp.dev", ph::GLOBE),
                        BtnKind::Secondary,
                    )
                    .clicked()
                {
                    actions.push(UiAction::OpenUrl {
                        url: "https://winfsp.dev/".to_string(),
                    });
                }
            });
        });
        ui.add_space(8.0);
    }

    if vm.remotes.is_empty() {
        // Centre the empty state both horizontally and vertically in the
        // remaining area, slightly above the geometric centre so it reads as
        // balanced next to the header and warning banner.
        let avail = ui.available_size();
        let block_height = 210.0;
        let top = ((avail.y - block_height) * 0.40).max(20.0);
        let badge_bg = if dark {
            Color32::from_rgb(28, 46, 82)
        } else {
            Color32::from_rgb(226, 238, 255)
        };
        ui.allocate_ui_with_layout(
            avail,
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.add_space(top);
                // Compact rounded-square badge (not stretched across the page).
                let (badge_rect, _) = ui.allocate_exact_size(
                    egui::vec2(76.0, 76.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(
                    badge_rect,
                    egui::CornerRadius::same(22),
                    badge_bg,
                );
                ui.painter().text(
                    badge_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    ph::CLOUD,
                    egui::FontId::proportional(38.0),
                    theme::accent(),
                );
                ui.add_space(14.0);
                ui.label(
                    RichText::new("Nenhuma nuvem configurada")
                        .strong()
                        .size(21.0),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Adicione uma conta (Google Drive, OneDrive, Dropbox, ...) para começar.",
                    )
                    .size(14.0)
                    .color(theme::muted_color(dark)),
                );
                ui.add_space(18.0);
                if button(ui, format!("{}  Nova nuvem", ph::PLUS), BtnKind::Primary).clicked() {
                    open_new_cloud_modal(vm);
                }
            },
        );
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
        .id_salt("clouds-remotes-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (kind, list) in grouped {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{}  ·  {}", provider_label(&kind), list.len()))
                        .strong()
                        .size(13.0)
                        .color(theme::muted_color(dark)),
                );
                ui.add_space(2.0);
                for remote in list {
                    draw_remote_card(ui, vm, actions, &remote, dark);
                    ui.add_space(8.0);
                }
            }
            ui.add_space(12.0);
        });
}

fn open_new_cloud_modal(vm: &mut ViewModel) {
    let provider = vm
        .providers
        .first()
        .map(|p| p.id.clone())
        .unwrap_or_else(|| "drive".to_string());
    vm.new_cloud = Some(crate::viewmodel::NewCloudDraft {
        name: String::new(),
        provider,
        provider_filter: String::new(),
        provider_open: false,
        option_values: std::collections::HashMap::new(),
        busy: false,
    });
}

fn draw_remote_card(
    ui: &mut egui::Ui,
    vm: &mut ViewModel,
    actions: &mut Vec<UiAction>,
    remote: &RemoteDrive,
    dark: bool,
) {
    let remote_is_oauth = vm
        .providers
        .iter()
        .any(|p| p.id == remote.r#type && p.oauth);
    let auth_busy = vm.auth_busy.as_deref() == Some(remote.name.as_str());
    let saved_for_status = vm
        .settings
        .mount_settings
        .get(&remote.name)
        .cloned()
        .unwrap_or_default();
    card(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal_wrapped(|ui| {
            provider_icon(ui, &remote.r#type, 20.0);
            ui.label(RichText::new(&remote.name).strong().size(16.0));
            ui.label(
                RichText::new(kind_display_name(&remote.r#type))
                    .small()
                    .color(theme::muted_color(dark)),
            );

            if remote.needs_auth {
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
                        let text = if remote_is_oauth {
                            format!("{} Login não concluído", ph::WARNING)
                        } else if remote.r#type == "terabox" {
                            format!("{} Cookie em falta", ph::WARNING)
                        } else {
                            format!("{} Configuração incompleta", ph::WARNING)
                        };
                        ui.label(RichText::new(text).small().strong().color(fg));
                    });
            } else if remote.is_mounted {
                let mount_point = remote.mount_point.clone().unwrap_or_default();
                let (bg, fg) = if dark {
                    (
                        Color32::from_rgb(24, 58, 40),
                        Color32::from_rgb(120, 220, 155),
                    )
                } else {
                    (
                        Color32::from_rgb(225, 247, 233),
                        Color32::from_rgb(25, 130, 70),
                    )
                };
                egui::Frame::new()
                    .fill(bg)
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        let mode_label = if cfg!(windows) {
                            if saved_for_status.network_mode {
                                " · Unidade de rede"
                            } else {
                                " · Disco local"
                            }
                        } else {
                            ""
                        };
                        ui.label(
                            RichText::new(format!(
                                "● Montado em {mount_point}{mode_label}"
                            ))
                            .small()
                            .strong()
                            .color(fg),
                        );
                    });
            } else {
                ui.label(
                    RichText::new("○ Desmontado")
                        .small()
                        .color(theme::muted_color(dark)),
                );
            }
        });

        if remote.needs_auth {
            ui.add_space(4.0);
            let hint = if remote_is_oauth {
                "A autorização OAuth não foi concluída (este remote ainda não tem token de acesso). Volte a autenticar ou remova-o — não é possível montar nem explorar enquanto o login não terminar."
            } else if remote.r#type == "terabox" {
                "O cookie de sessão do TeraBox está em falta. Usa «Atualizar cookie» para colar um cookie novo copiado pela extensão — não é possível montar nem explorar sem sessão válida."
            } else {
                "Faltam campos obrigatórios na configuração deste remote (ex.: URL, host ou credenciais). Complete com `rclone config` ou remova-o — não é possível montar nem explorar enquanto a configuração estiver incompleta."
            };
            ui.label(RichText::new(hint).small().color(theme::warn_color(dark)));
        }

        if !remote.needs_auth {
            match vm.about_map.get(&remote.name).cloned() {
                Some(about) if about.total.is_some_and(|t| t > 0) => {
                    let total = about.total.unwrap_or(0).max(0);
                    let used = about.used.unwrap_or(0).max(0);
                    let fraction = (used as f32 / total as f32).clamp(0.0, 1.0);
                    let used_txt = format_bytes(used as u64);
                    let total_txt = format_bytes(total as u64);
                    let free_txt = about
                        .free
                        .map(|f| format!(" · {} livres", format_bytes(f.max(0) as u64)))
                        .unwrap_or_default();
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(ph::HARD_DRIVES)
                                .size(14.0)
                                .color(theme::muted_color(dark)),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Armazenamento: {used_txt} de {total_txt}{free_txt}"
                            ))
                            .small()
                            .color(theme::muted_color(dark)),
                        );
                    });
                    ui.add_space(2.0);
                    ui.add(egui::ProgressBar::new(fraction).show_percentage());
                }
                Some(about) if about.used.is_some() => {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(ph::HARD_DRIVES)
                                .size(14.0)
                                .color(theme::muted_color(dark)),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Armazenamento usado: {}",
                                format_bytes(about.used.unwrap_or(0).max(0) as u64)
                            ))
                            .small()
                            .color(theme::muted_color(dark)),
                        );
                    });
                }
                Some(_) => {}
                None => {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new("A consultar armazenamento...")
                                .small()
                                .color(theme::muted_color(dark)),
                        );
                    });
                }
            }
        }

        let limit = rdrive_core::cloud_limit(&remote.r#type);
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "{}  Limite por ficheiro: {} ({})",
                ph::INFO,
                limit.max_file_label,
                limit.label
            ))
            .small()
            .color(theme::muted_color(dark)),
        )
        .on_hover_text(limit.notes.clone());

        ui.add_space(10.0);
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
            if remote.needs_auth {
                if remote_is_oauth {
                    if auth_busy {
                        ui.spinner();
                        ui.label(
                            RichText::new("A autenticar no navegador...")
                                .small()
                                .color(theme::muted_color(dark)),
                        );
                        if button(ui, "Cancelar", BtnKind::Ghost).clicked() {
                            actions.push(UiAction::CancelAuth);
                        }
                    } else if button(
                        ui,
                        format!("{}  Reautenticar", ph::ARROW_CLOCKWISE),
                        BtnKind::Primary,
                    )
                    .clicked()
                    {
                        vm.auth_busy = Some(remote.name.clone());
                        actions.push(UiAction::ReconnectRemote {
                            remote: remote.name.clone(),
                        });
                    }
                }
            } else if remote.is_mounted {
                if button(
                    ui,
                    format!("{}  Desmontar", ph::EJECT),
                    BtnKind::Secondary,
                )
                .clicked()
                {
                    actions.push(UiAction::UnmountRemote {
                        remote: remote.name.clone(),
                    });
                }
                if let Some(mount_point) = remote.mount_point.clone() {
                    if button(
                        ui,
                        format!("{}  Abrir pasta", ph::FOLDER_OPEN),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::OpenUrl { url: mount_point });
                    }
                }
            } else {
                let mount_btn = button(ui, format!("{}  Montar", ph::PLAY), BtnKind::Primary)
                    .on_hover_text(details_tooltip);
                if mount_btn.clicked() {
                    actions.push(UiAction::MountRemote {
                        remote: remote.name.clone(),
                        settings: saved_settings.clone(),
                    });
                }
            }

            let usable = !remote.needs_auth;
            if button_enabled(
                ui,
                format!("{}  Explorar", ph::FOLDER),
                BtnKind::Secondary,
                usable,
            )
            .clicked()
            {
                let action = vm.open_explorer(&remote.name);
                actions.push(action);
            }
            if button_enabled(
                ui,
                format!("{}  Armazenamento", ph::CHART_PIE_SLICE),
                BtnKind::Ghost,
                usable,
            )
            .clicked()
            {
                vm.about_modal = Some(AboutModal {
                    remote: remote.name.clone(),
                    loading: true,
                    about: vm.about_map.get(&remote.name).cloned(),
                    provenance: None,
                });
                actions.push(UiAction::RefreshAbout {
                    remote: remote.name.clone(),
                });
                let analyze = vm.begin_storage_view(&remote.name);
                actions.push(analyze);
                actions.push(UiAction::ScanVfsCache);
            }
            if button_enabled(
                ui,
                format!("{}  Velocidade", ph::LIGHTNING),
                BtnKind::Ghost,
                usable,
            )
            .clicked()
            {
                vm.speed_test_modal = Some(SpeedTestDraft::new(remote.name.clone()));
            }
            if button(
                ui,
                format!("{}  Definições", ph::GEAR),
                BtnKind::Ghost,
            )
            .clicked()
            {
                vm.mount_modal = Some(MountDraft::new(remote.name.clone(), saved_settings.clone()));
            }
            if remote.r#type == "terabox"
                && button(
                    ui,
                    format!("{}  Atualizar cookie", ph::LOCK),
                    BtnKind::Ghost,
                )
                .clicked()
            {
                vm.terabox_cookie_modal = Some(CookieDraft {
                    remote: remote.name.clone(),
                    cookie: String::new(),
                });
            }
            if button_enabled(
                ui,
                format!("{}  Remover", ph::TRASH),
                BtnKind::Danger,
                !remote.is_mounted,
            )
            .clicked()
            {
                vm.confirm_delete_remote = Some(remote.name.clone());
            }
        });
    });
}

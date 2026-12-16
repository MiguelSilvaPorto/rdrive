use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{button, button_enabled, card, human_iso, BtnKind};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{format_bytes, SyncPairView, SyncStatus, UiAction};

fn status_color(status: SyncStatus, dark: bool) -> (Color32, Color32) {
    match status {
        SyncStatus::Idle => {
            if dark {
                (
                    Color32::from_rgb(24, 58, 40),
                    Color32::from_rgb(120, 220, 155),
                )
            } else {
                (
                    Color32::from_rgb(225, 247, 233),
                    Color32::from_rgb(25, 130, 70),
                )
            }
        }
        SyncStatus::Scanning | SyncStatus::Syncing | SyncStatus::Verifying => {
            if dark {
                (
                    Color32::from_rgb(26, 46, 74),
                    Color32::from_rgb(130, 180, 250),
                )
            } else {
                (
                    Color32::from_rgb(228, 239, 255),
                    Color32::from_rgb(35, 105, 200),
                )
            }
        }
        SyncStatus::Paused => {
            if dark {
                (
                    Color32::from_rgb(66, 52, 22),
                    Color32::from_rgb(245, 200, 110),
                )
            } else {
                (
                    Color32::from_rgb(255, 243, 214),
                    Color32::from_rgb(150, 100, 10),
                )
            }
        }
        SyncStatus::Error => {
            if dark {
                (
                    Color32::from_rgb(70, 30, 34),
                    Color32::from_rgb(246, 150, 150),
                )
            } else {
                (
                    Color32::from_rgb(255, 232, 232),
                    Color32::from_rgb(170, 45, 45),
                )
            }
        }
    }
}

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Sincronização automática").strong().size(24.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(
                ui,
                format!("{}  Atualizar", ph::ARROW_CLOCKWISE),
                BtnKind::Secondary,
            )
            .clicked()
            {
                actions.push(UiAction::RefreshSync);
            }
        });
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "Sincroniza qualquer pasta local com a nuvem em segundo plano. Cada ficheiro é enviado para um objeto temporário, verificado por SHA-256, promovido para um armazenamento endereçado por conteúdo e só depois copiado para o destino final. Se o PC desligar a meio, o jornal persistente limpa o parcial/corrompido e retoma. Cada sincronização concluída cria uma versão restaurável.",
        )
        .small()
        .color(theme::muted_color(dark)),
    );
    ui.add_space(8.0);

    let remotes = vm.remotes.clone();
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Nova sincronização").strong().size(15.0));
        ui.add_space(4.0);
        if remotes.is_empty() {
            ui.label(
                RichText::new("Adicione uma nuvem primeiro para poder criar uma sincronização.")
                    .color(theme::muted_color(dark)),
            );
            return;
        }
        if vm.sync_form.remote.is_empty() {
            vm.sync_form.remote = remotes[0].name.clone();
        }
        egui::Grid::new("sync-new-grid")
            .num_columns(2)
            .spacing([8.0, 5.0])
            .show(ui, |ui| {
                ui.label("Nome:");
                ui.add(
                    egui::TextEdit::singleline(&mut vm.sync_form.name)
                        .hint_text("ex.: Projeto X")
                        .desired_width(260.0),
                );
                ui.end_row();

                ui.label("Pasta local:");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut vm.sync_form.local_path)
                            .hint_text("C:\\Users\\...\\Projetos\\X")
                            .desired_width(300.0),
                    );
                    if button(ui, format!("{}  Escolher...", ph::FOLDER_OPEN), BtnKind::Secondary)
                        .clicked()
                    {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            vm.sync_form.local_path = folder.to_string_lossy().to_string();
                            if vm.sync_form.name.trim().is_empty() {
                                vm.sync_form.name = folder
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                            }
                        }
                    }
                });
                ui.end_row();

                ui.label("Nuvem:");
                egui::ComboBox::from_id_salt("sync-remote")
                    .width(260.0)
                    .selected_text(vm.sync_form.remote.clone())
                    .show_ui(ui, |ui| {
                        for r in &remotes {
                            ui.selectable_value(
                                &mut vm.sync_form.remote,
                                r.name.clone(),
                                format!("{} ({})", r.name, r.r#type),
                            );
                        }
                    });
                ui.end_row();

                ui.label("Pasta na nuvem:");
                ui.add(
                    egui::TextEdit::singleline(&mut vm.sync_form.remote_path)
                        .hint_text("vazio = raiz; ex.: Backups/Projeto")
                        .desired_width(300.0),
                );
                ui.end_row();
            });
        ui.add_space(4.0);
        ui.checkbox(
            &mut vm.sync_form.auto_watch,
            "Sincronizar automaticamente (watcher + verificação periódica)",
        );
        ui.checkbox(
            &mut vm.sync_form.delete_remote,
            "Remover na nuvem ficheiros apagados localmente (versões antigas ficam no histórico)",
        );
        ui.checkbox(
            &mut vm.sync_form.verify_remote,
            "Verificar integridade na nuvem após cada envio (SHA-256)",
        );
        ui.add_space(4.0);
        let can_create = !vm.sync_form.local_path.trim().is_empty()
            && !vm.sync_form.remote.trim().is_empty();
        if button_enabled(
            ui,
            format!("{}  Criar sincronização", ph::PLUS),
            BtnKind::Primary,
            can_create,
        )
        .clicked()
        {
            actions.push(UiAction::CreateSyncPair {
                name: vm.sync_form.name.trim().to_string(),
                local_path: vm.sync_form.local_path.trim().to_string(),
                remote: vm.sync_form.remote.trim().to_string(),
                remote_path: vm.sync_form.remote_path.trim().to_string(),
                auto_watch: vm.sync_form.auto_watch,
                delete_remote: vm.sync_form.delete_remote,
                verify_remote: vm.sync_form.verify_remote,
            });
            vm.sync_form.name.clear();
            vm.sync_form.local_path.clear();
            vm.sync_form.remote_path.clear();
        }
    });

    ui.add_space(10.0);
    let pairs = vm.sync_pairs.clone();
    if pairs.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(ph::CLOUD_ARROW_UP)
                    .size(36.0)
                    .color(theme::muted_color(dark)),
            );
            ui.add_space(4.0);
            ui.label(RichText::new("Sem sincronizações configuradas").strong().size(16.0));
            ui.label(
                RichText::new(
                    "Escolhe uma pasta local e uma nuvem acima para começar.",
                )
                .color(theme::muted_color(dark)),
            );
        });
        return;
    }

    for view in pairs {
        draw_pair_card(ui, vm, actions, &view, dark);
        ui.add_space(8.0);
    }
}

fn draw_pair_card(
    ui: &mut egui::Ui,
    vm: &mut ViewModel,
    actions: &mut Vec<UiAction>,
    view: &SyncPairView,
    dark: bool,
) {
    let pair = &view.pair;
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{}  {}", ph::CLOUD_ARROW_UP, pair.name))
                    .strong()
                    .size(16.0),
            );
            let (bg, fg) = status_color(view.status, dark);
            egui::Frame::new()
                .fill(bg)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(view.status.label())
                            .small()
                            .strong()
                            .color(fg),
                    );
                });
            if view.conflict_files > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} {} conflito(s): versão da nuvem guardada como *.nuvem-conflito-*",
                        ph::WARNING,
                        view.conflict_files
                    ))
                    .small()
                    .color(theme::warn_color(dark)),
                );
            }
            if view.repaired_files > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} {} reparado(s)",
                        ph::WRENCH,
                        view.repaired_files
                    ))
                    .small()
                    .color(theme::muted_color(dark)),
                );
            }
        });
        ui.label(
            RichText::new(format!(
                "{}  →  {}:{}",
                pair.local_path,
                pair.remote,
                pair.remote_path
            ))
            .small()
            .monospace()
            .color(theme::muted_color(dark)),
        );

        if let Some(error) = &view.error {
            ui.add_space(2.0);
            ui.label(
                RichText::new(error)
                    .small()
                    .color(theme::danger_color(dark)),
            );
        }

        if view.status == SyncStatus::Syncing
            || view.status == SyncStatus::Verifying
            || view.status == SyncStatus::Scanning
        {
            ui.add_space(4.0);
            if let Some(current) = &view.current_file {
                ui.label(
                    RichText::new(format!("{} {}", ph::FILE, current))
                        .small()
                        .color(theme::muted_color(dark)),
                );
            }
            if view.bytes_total > 0 {
                let frac = (view.bytes_done as f32 / view.bytes_total as f32).clamp(0.0, 1.0);
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(format!(
                            "{} / {}  ({} restante(s))",
                            format_bytes(view.bytes_done),
                            format_bytes(view.bytes_total),
                            view.pending_files
                        ))
                        .desired_width(ui.available_width().min(520.0)),
                );
            } else if view.pending_files > 0 {
                ui.label(
                    RichText::new(format!("{} operação(ões) pendente(s)", view.pending_files))
                        .small()
                        .color(theme::muted_color(dark)),
                );
            }
        }

        if let Some(snapshot) = &view.last_snapshot {
            ui.add_space(3.0);
            ui.label(
                RichText::new(format!(
                    "{} Última versão: {}  ·  {} ficheiro(s)  ·  {}",
                    ph::CLOCK_COUNTER_CLOCKWISE,
                    snapshot.id,
                    snapshot.files,
                    format_bytes(snapshot.bytes)
                ))
                .small()
                .color(theme::muted_color(dark)),
            );
        } else {
            ui.label(
                RichText::new("Ainda sem versões sincronizadas.")
                    .small()
                    .color(theme::muted_color(dark)),
            );
        }
        if let Some(last_sync) = &view.last_sync_at {
            ui.label(
                RichText::new(format!("Última análise: {}", human_iso(last_sync)))
                    .small()
                    .color(theme::muted_color(dark)),
            );
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                format!("{}  Sincronizar agora", ph::PLAY),
                BtnKind::Primary,
            )
            .clicked()
            {
                actions.push(UiAction::SyncNow {
                    pair_id: pair.id.clone(),
                });
            }
            if view.status == SyncStatus::Paused {
                if button(
                    ui,
                    format!("{}  Retomar", ph::PLAY),
                    BtnKind::Secondary,
                )
                .clicked()
                {
                    actions.push(UiAction::ResumeSyncPair {
                        pair_id: pair.id.clone(),
                    });
                }
            } else if button(
                ui,
                format!("{}  Pausar", ph::PAUSE),
                BtnKind::Secondary,
            )
            .clicked()
            {
                actions.push(UiAction::PauseSyncPair {
                    pair_id: pair.id.clone(),
                });
            }
            if button(
                ui,
                format!("{}  Verificar", ph::SHIELD_CHECK),
                BtnKind::Secondary,
            )
            .clicked()
            {
                actions.push(UiAction::VerifySyncPair {
                    pair_id: pair.id.clone(),
                });
            }
            if button(
                ui,
                format!("{}  Remover", ph::TRASH),
                BtnKind::Danger,
            )
            .clicked()
            {
                vm.confirm_delete_sync = Some(pair.id.clone());
            }
        });

        ui.add_space(4.0);
        if !view.snapshots.is_empty() {
            egui::CollapsingHeader::new(format!(
                "{}  Histórico de versões ({})",
                ph::GIT_BRANCH,
                view.snapshots.len()
            ))
            .id_salt(format!("sync-snapshots-{}", pair.id))
            .default_open(false)
            .show(ui, |ui| {
                for snapshot in view.snapshots.iter().take(20) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(&snapshot.id)
                                .monospace()
                                .small()
                                .strong(),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}  ·  {} ficheiro(s)  ·  {}",
                                human_iso(&snapshot.created_at),
                                snapshot.files,
                                format_bytes(snapshot.bytes)
                            ))
                            .small()
                            .color(theme::muted_color(dark)),
                        );
                        if button(
                            ui,
                            format!("{}  Restaurar", ph::ARROW_CLOCKWISE),
                            BtnKind::Ghost,
                        )
                        .clicked()
                        {
                            vm.confirm_restore_sync =
                                Some((pair.id.clone(), snapshot.id.clone()));
                        }
                    });
                }
            });
        }
    });
}

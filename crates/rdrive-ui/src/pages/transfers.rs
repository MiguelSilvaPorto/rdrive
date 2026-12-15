use crate::theme;
use crate::widgets::provider_label;
use crate::viewmodel::ViewModel;
use eframe::egui::{self, RichText};
use rdrive_core::{TransferStatus, UiAction};

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.heading("Transferências");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("⟳ Atualizar").clicked() {
                actions.push(UiAction::RefreshTransfers);
            }
        });
    });
    ui.add_space(6.0);

    let remotes = vm.remotes.clone();
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Nova transferência").strong());
        ui.add_space(4.0);
        if remotes.is_empty() {
            ui.label(
                RichText::new("Adicione uma nuvem primeiro para poder transferir ficheiros.")
                    .color(theme::muted_color(dark)),
            );
            return;
        }
        if vm.transfer_form.remote.is_empty() {
            vm.transfer_form.remote = remotes[0].name.clone();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Nuvem:");
            egui::ComboBox::from_id_salt("transfer-remote")
                .selected_text(vm.transfer_form.remote.clone())
                .show_ui(ui, |ui| {
                    for r in &remotes {
                        ui.selectable_value(
                            &mut vm.transfer_form.remote,
                            r.name.clone(),
                            format!("{} ({})", r.name, provider_label(&r.r#type)),
                        );
                    }
                });
            ui.label("Direção:");
            ui.selectable_value(
                &mut vm.transfer_form.direction,
                "upload".to_string(),
                "⬆ Upload (local → nuvem)",
            );
            ui.selectable_value(
                &mut vm.transfer_form.direction,
                "download".to_string(),
                "⬇ Download (nuvem → local)",
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Caminho local:");
            ui.add(
                egui::TextEdit::singleline(&mut vm.transfer_form.local_path)
                    .hint_text(if vm.transfer_form.direction == "upload" {
                        "Ex.: C:\\Users\\...\\Documentos"
                    } else {
                        "Ex.: C:\\Users\\...\\Downloads"
                    })
                    .desired_width(260.0),
            );
            ui.label("Caminho na nuvem:");
            ui.add(
                egui::TextEdit::singleline(&mut vm.transfer_form.remote_path)
                    .hint_text("Ex.: Backups/2026")
                    .desired_width(200.0),
            );
            let can_start = !vm.transfer_form.remote.is_empty()
                && !vm.transfer_form.local_path.trim().is_empty();
            if ui
                .add_enabled(can_start, egui::Button::new("▶ Iniciar"))
                .clicked()
            {
                let remote = vm.transfer_form.remote.clone();
                let remote_target = format!(
                    "{}:{}",
                    remote,
                    vm.transfer_form.remote_path.trim().trim_start_matches('/')
                );
                let local = vm.transfer_form.local_path.trim().to_string();
                let (direction, source, dest) = if vm.transfer_form.direction == "upload" {
                    ("upload".to_string(), local, remote_target)
                } else {
                    ("download".to_string(), remote_target, local)
                };
                actions.push(UiAction::StartTransfer {
                    remote,
                    direction,
                    source,
                    dest,
                    job_id: None,
                });
            }
        });
        ui.label(
            RichText::new("As transferências usam `rclone copy` com ficheiros parciais .rdrive-partial; pausar e retomar não perde o progresso.")
                .small()
                .color(theme::muted_color(dark)),
        );
    });

    ui.add_space(8.0);
    let jobs = vm.transfers.clone();
    if jobs.is_empty() {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Sem transferências").color(theme::muted_color(dark)));
            ui.label(
                RichText::new("As transferências iniciadas aparecem aqui e continuam em segundo plano.")
                    .small()
                    .color(theme::muted_color(dark)),
            );
        });
        return;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for job in jobs {
                ui.group(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let arrow = if job.direction == "upload" { "⬆" } else { "⬇" };
                        ui.label(RichText::new(format!("{arrow} {}", job.remote)).strong());
                        let (status_color, status_text) = match job.status {
                            TransferStatus::Running => (theme::accent(), "Em curso"),
                            TransferStatus::Paused => (theme::warn_color(dark), "Pausada"),
                            TransferStatus::Interrupted => (theme::warn_color(dark), "Interrompida"),
                            TransferStatus::Completed => (theme::success_color(dark), "Concluída"),
                            TransferStatus::Failed => (theme::danger_color(dark), "Falhou"),
                        };
                        ui.label(RichText::new(status_text).small().color(status_color));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("🗑 Cancelar").clicked() {
                                actions.push(UiAction::CancelTransfer {
                                    job_id: job.id.clone(),
                                });
                            }
                            match job.status {
                                TransferStatus::Running => {
                                    if ui.button("⏸ Pausar").clicked() {
                                        actions.push(UiAction::PauseTransfer {
                                            job_id: job.id.clone(),
                                        });
                                    }
                                }
                                TransferStatus::Paused
                                | TransferStatus::Interrupted
                                | TransferStatus::Failed => {
                                    if ui.button("▶ Retomar").clicked() {
                                        actions.push(UiAction::StartTransfer {
                                            remote: job.remote.clone(),
                                            direction: job.direction.clone(),
                                            source: job.source.clone(),
                                            dest: job.dest.clone(),
                                            job_id: Some(job.id.clone()),
                                        });
                                    }
                                }
                                TransferStatus::Completed => {}
                            }
                        });
                    });
                    ui.label(
                        RichText::new(format!("{}  →  {}", job.source, job.dest))
                            .small()
                            .color(theme::muted_color(dark)),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::ProgressBar::new((job.progress_pct / 100.0).clamp(0.0, 1.0))
                            .show_percentage()
                            .text(format!("{} / {}", job.bytes_done, job.bytes_total)),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Velocidade: {}  ·  ETA: {}", job.speed, job.eta))
                                .small(),
                        );
                        if let Some(err) = &job.error {
                            ui.label(
                                RichText::new(format!("Erro: {err}"))
                                    .small()
                                    .color(theme::danger_color(dark)),
                            );
                        }
                    });
                });
                ui.add_space(6.0);
            }
        });
}

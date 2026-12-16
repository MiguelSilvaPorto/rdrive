use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{
    button, button_enabled, card, human_iso, provider_icon, provider_label, BtnKind,
};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{format_bytes, TransferStatus, UiAction};

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Transferências").strong().size(24.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(
                ui,
                format!("{}  Atualizar", ph::ARROW_CLOCKWISE),
                BtnKind::Secondary,
            )
            .clicked()
            {
                actions.push(UiAction::RefreshTransfers);
            }
        });
    });
    ui.add_space(6.0);

    // Live rclone VFS cache activity from mounted drives (files opened
    // directly in Explorer are downloaded into rclone's VFS cache, not via
    // this app's transfer queue).
    let vfs = vm.cache.vfs.clone();
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!("{}  Cache VFS da montagem", ph::DATABASE))
                    .strong()
                    .size(14.0)
                    .color(theme::accent()),
            );
            ui.label(
                RichText::new(format!(
                    "{} em {} ficheiro(s)",
                    format_bytes(vfs.total_bytes),
                    vfs.file_count
                ))
                .strong(),
            );
            if !vfs.scanned_at.is_empty() {
                ui.label(
                    RichText::new(format!("· analisado {}", human_iso(&vfs.scanned_at)))
                        .small()
                        .color(theme::muted_color(dark)),
                );
            }
        });
        ui.label(
            RichText::new("Ficheiros abertos diretamente na pasta montada são descarregados pelo rclone para o cache VFS e contam aqui automaticamente enquanto a nuvem estiver montada. A fila abaixo é apenas para transferências agendadas (pausar/retomar).")
                .small()
                .color(theme::muted_color(dark)),
        );
    });

    ui.add_space(8.0);
    let remotes = vm.remotes.clone();
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Nova transferência").strong().size(15.0));
        ui.add_space(6.0);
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
            ui.label(RichText::new("Nuvem").small().color(theme::muted_color(dark)));
            egui::ComboBox::from_id_salt("transfer-remote")
                .selected_text(vm.transfer_form.remote.clone())
                .show_ui(ui, |ui| {
                    for r in &remotes {
                        let mut pick_icon = false;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if provider_icon(ui, &r.r#type, 18.0)
                                .interact(egui::Sense::click())
                                .clicked()
                            {
                                pick_icon = true;
                            }
                            ui.selectable_value(
                                &mut vm.transfer_form.remote,
                                r.name.clone(),
                                format!("{} ({})", r.name, provider_label(&r.r#type)),
                            );
                        });
                        if pick_icon {
                            vm.transfer_form.remote = r.name.clone();
                        }
                    }
                });
            ui.add_space(8.0);
            ui.label(
                RichText::new("Direção")
                    .small()
                    .color(theme::muted_color(dark)),
            );
            let upload = vm.transfer_form.direction == "upload";
            if button_enabled(
                ui,
                format!("{}  Upload", ph::CLOUD_ARROW_UP),
                if upload { BtnKind::Primary } else { BtnKind::Secondary },
                true,
            )
            .clicked()
                && !upload
            {
                vm.transfer_form.direction = "upload".to_string();
            }
            if button_enabled(
                ui,
                format!("{}  Download", ph::CLOUD_ARROW_DOWN),
                if !upload { BtnKind::Primary } else { BtnKind::Secondary },
                true,
            )
            .clicked()
                && upload
            {
                vm.transfer_form.direction = "download".to_string();
            }
        });
        let provider = remotes
            .iter()
            .find(|r| r.name == vm.transfer_form.remote)
            .map(|r| r.r#type.clone())
            .unwrap_or_default();
        let limit = rdrive_core::cloud_limit(&provider);
        ui.label(
            RichText::new(format!(
                "{}  Limite por ficheiro em {}: {}. Ficheiros maiores são divididos automaticamente em partes + manifesto (respeitando o limite, sem tentar burlar a nuvem).",
                ph::INFO,
                limit.label,
                limit.max_file_label
            ))
            .small()
            .color(theme::muted_color(dark)),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Caminho local")
                    .small()
                    .color(theme::muted_color(dark)),
            );
            ui.add(
                egui::TextEdit::singleline(&mut vm.transfer_form.local_path)
                    .hint_text(if vm.transfer_form.direction == "upload" {
                        "Ex.: C:\\Users\\...\\Documentos"
                    } else {
                        "Ex.: C:\\Users\\...\\Downloads"
                    })
                    .desired_width(250.0),
            );
            ui.label(
                RichText::new("Caminho na nuvem")
                    .small()
                    .color(theme::muted_color(dark)),
            );
            ui.add(
                egui::TextEdit::singleline(&mut vm.transfer_form.remote_path)
                    .hint_text("Ex.: Backups/2026")
                    .desired_width(170.0),
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let can_start = !vm.transfer_form.remote.is_empty()
                && !vm.transfer_form.local_path.trim().is_empty();
            if button_enabled(
                ui,
                format!("{}  Iniciar transferência", ph::PLAY),
                BtnKind::Primary,
                can_start,
            )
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
        ui.add_space(2.0);
        ui.label(
            RichText::new("Usa `rclone copy` com ficheiros parciais .rdrive-partial; pausar e retomar não perde o progresso.")
                .small()
                .color(theme::muted_color(dark)),
        );
    });

    ui.add_space(10.0);
    let jobs = vm.transfers.clone();
    if jobs.is_empty() {
        ui.add_space(28.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(ph::ARROWS_LEFT_RIGHT)
                    .size(36.0)
                    .color(theme::muted_color(dark)),
            );
            ui.add_space(4.0);
            ui.label(RichText::new("Sem transferências").strong().size(16.0));
            ui.label(
                RichText::new(
                    "As transferências iniciadas aparecem aqui e continuam em segundo plano.",
                )
                .small()
                .color(theme::muted_color(dark)),
            );
        });
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt("transfers-list-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for job in jobs {
                card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let upload = job.direction == "upload";
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(if upload {
                                ph::CLOUD_ARROW_UP
                            } else {
                                ph::CLOUD_ARROW_DOWN
                            })
                            .size(16.0)
                            .color(theme::accent()),
                        );
                        ui.label(RichText::new(&job.remote).strong().size(15.0));
                        let (bg, fg, status_text) = match job.status {
                            TransferStatus::Running => {
                                (Color32::from_rgb(28, 46, 84), Color32::from_rgb(140, 185, 255), "Em curso")
                            }
                            TransferStatus::Paused => {
                                (Color32::from_rgb(66, 52, 22), Color32::from_rgb(245, 200, 110), "Pausada")
                            }
                            TransferStatus::Interrupted => {
                                (Color32::from_rgb(66, 52, 22), Color32::from_rgb(245, 200, 110), "Interrompida")
                            }
                            TransferStatus::Completed => {
                                (Color32::from_rgb(24, 58, 40), Color32::from_rgb(120, 220, 155), "Concluída")
                            }
                            TransferStatus::Failed => {
                                (Color32::from_rgb(62, 32, 36), Color32::from_rgb(250, 170, 170), "Falhou")
                            }
                        };
                        let (bg, fg) = if dark {
                            (bg, fg)
                        } else {
                            match job.status {
                                TransferStatus::Running => (
                                    Color32::from_rgb(226, 238, 255),
                                    Color32::from_rgb(35, 92, 190),
                                ),
                                TransferStatus::Paused | TransferStatus::Interrupted => (
                                    Color32::from_rgb(255, 243, 214),
                                    Color32::from_rgb(150, 100, 10),
                                ),
                                TransferStatus::Completed => (
                                    Color32::from_rgb(225, 247, 233),
                                    Color32::from_rgb(25, 130, 70),
                                ),
                                TransferStatus::Failed => (
                                    Color32::from_rgb(255, 232, 232),
                                    Color32::from_rgb(180, 38, 38),
                                ),
                            }
                        };
                        egui::Frame::new()
                            .fill(bg)
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(status_text).small().strong().color(fg));
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if button(ui, format!("{}  Cancelar", ph::TRASH), BtnKind::Danger)
                                .clicked()
                            {
                                actions.push(UiAction::CancelTransfer {
                                    job_id: job.id.clone(),
                                });
                            }
                            match job.status {
                                TransferStatus::Running => {
                                    if button(
                                        ui,
                                        format!("{}  Pausar", ph::PAUSE),
                                        BtnKind::Secondary,
                                    )
                                    .clicked()
                                    {
                                        actions.push(UiAction::PauseTransfer {
                                            job_id: job.id.clone(),
                                        });
                                    }
                                }
                                TransferStatus::Paused
                                | TransferStatus::Interrupted
                                | TransferStatus::Failed => {
                                    if button(
                                        ui,
                                        format!("{}  Retomar", ph::PLAY),
                                        BtnKind::Primary,
                                    )
                                    .clicked()
                                    {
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
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("{}  →  {}", job.source, job.dest))
                            .small()
                            .color(theme::muted_color(dark)),
                    );
                    if let Some(note) = &job.note {
                        ui.label(
                            RichText::new(note)
                                .small()
                                .color(theme::warn_color(dark)),
                        );
                    }
                    ui.add_space(6.0);
                    ui.add(
                        egui::ProgressBar::new((job.progress_pct / 100.0).clamp(0.0, 1.0))
                            .show_percentage()
                            .text(format!("{} / {}", job.bytes_done, job.bytes_total)),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Velocidade: {}  ·  ETA: {}",
                                job.speed, job.eta
                            ))
                            .small()
                            .color(theme::muted_color(dark)),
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
                ui.add_space(8.0);
            }
        });
}

use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{button, button_enabled, card, human_iso, icon_button, BtnKind};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{format_bytes, UiAction};

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Cache").strong().size(24.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(
                ui,
                format!("{}  Atualizar", ph::ARROW_CLOCKWISE),
                BtnKind::Secondary,
            )
            .clicked()
            {
                actions.push(UiAction::RefreshCache);
            }
        });
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new("Aqui vê exatamente o que está em cache: metadados da app (listagens, armazenamento, pré-visualizações) e o cache VFS em disco do rclone. Todas as leituras indicam a sua origem no explorador.")
            .small()
            .color(theme::muted_color(dark)),
    );
    ui.add_space(8.0);

    let snap = vm.cache.clone();
    // Responsive grid: at most 4 stat cards per row so nothing overflows even
    // on narrow windows; 8 cards become 2 neat rows of 4.
    let card_inner_w = 112.0;
    let card_total_w = card_inner_w + 28.0;
    let gap = 8.0;
    let avail = ui.available_width();
    let cols = (((avail + gap) / (card_total_w + gap)).floor() as usize).clamp(1, 4);
    let stats: [(&str, String, &str); 8] = [
        ("Entradas", snap.total_entries.to_string(), ph::STACK),
        (
            "Metadados",
            format_bytes(snap.total_size_bytes as u64),
            ph::DATABASE,
        ),
        ("Hits", snap.hits.to_string(), ph::CHECK_CIRCLE),
        ("Misses", snap.misses.to_string(), ph::CIRCLE),
        ("Stale", snap.stales.to_string(), ph::CLOCK_COUNTER_CLOCKWISE),
        ("Bypass", snap.bypasses.to_string(), ph::LIGHTNING),
        ("Invalidações", snap.invalidations.to_string(), ph::X_CIRCLE),
        ("Evicções", snap.evictions.to_string(), ph::TRASH),
    ];
    egui::Grid::new("cache-stats-grid")
        .num_columns(cols)
        .spacing([gap, gap])
        .show(ui, |ui| {
            for (i, (label, value, icon)) in stats.iter().enumerate() {
                stat_card(ui, card_inner_w, label, value, icon);
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });

    ui.add_space(10.0);
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Cache de metadados").strong().size(15.0));
            if button_enabled(
                ui,
                format!("{}  Limpar cache de metadados", ph::TRASH),
                BtnKind::Danger,
                !snap.entries.is_empty(),
            )
            .clicked()
            {
                actions.push(UiAction::ClearMetadataCache);
            }
        });
        ui.add_space(4.0);
        if snap.entries.is_empty() {
            ui.label(
                RichText::new("Nenhuma entrada em cache. Navegue no explorador para gerar cache.")
                    .small()
                    .color(theme::muted_color(dark)),
            );
        } else {
            egui::ScrollArea::both()
                .id_salt("cache-entries-scroll")
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("cache-entries-grid")
                        .num_columns(5)
                        .striped(true)
                        .spacing([14.0, 5.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Chave").strong().small());
                            ui.label(RichText::new("Tipo").strong().small());
                            ui.label(RichText::new("Tamanho").strong().small());
                            ui.label(RichText::new("TTL").strong().small());
                            ui.label(RichText::new("Estado").strong().small());
                            ui.end_row();
                            for entry in &snap.entries {
                                ui.label(RichText::new(&entry.key).monospace().small());
                                ui.label(RichText::new(&entry.namespace).small());
                                ui.label(
                                    RichText::new(format_bytes(entry.size_bytes as u64)).small(),
                                );
                                ui.label(RichText::new(format!("{}s", entry.ttl_secs)).small());
                                if entry.is_expired {
                                    ui.label(
                                        RichText::new("expirado")
                                            .small()
                                            .color(theme::warn_color(dark)),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("válido")
                                            .small()
                                            .color(theme::success_color(dark)),
                                    );
                                }
                                ui.end_row();
                            }
                        });
                });
        }
    });

    ui.add_space(10.0);
    let vfs = snap.vfs.clone();
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Cache VFS do rclone (em disco)")
                    .strong()
                    .size(15.0),
            );
            if button_enabled(
                ui,
                format!("{}  Analisar disco", ph::ARROW_CLOCKWISE),
                BtnKind::Secondary,
                !vm.vfs_scanning,
            )
            .clicked()
            {
                vm.vfs_scanning = true;
                actions.push(UiAction::ScanVfsCache);
            }
            if button(
                ui,
                format!("{}  Limpar todo o cache VFS", ph::TRASH),
                BtnKind::Danger,
            )
            .clicked()
            {
                actions.push(UiAction::ClearVfsCache { remote: None });
            }
        });
        ui.add_space(4.0);
        info_row(ui, dark, ph::FOLDER, "Pasta", &vfs.path);
        ui.horizontal_wrapped(|ui| {
            info_row(
                ui,
                dark,
                ph::GEAR,
                "Modo",
                if vfs.configured_mode.is_empty() {
                    "full"
                } else {
                    &vfs.configured_mode
                },
            );
            if let Some(max) = vfs.configured_max_gb {
                info_row(ui, dark, ph::DATABASE, "Limite", &format!("{max} GB"));
            }
            info_row(
                ui,
                dark,
                ph::HARD_DRIVES,
                "Em disco",
                &format_bytes(vfs.total_bytes),
            );
            info_row(
                ui,
                dark,
                ph::FILES,
                "Ficheiros",
                &vfs.file_count.to_string(),
            );
            if !vfs.scanned_at.is_empty() {
                info_row(
                    ui,
                    dark,
                    ph::CLOCK_COUNTER_CLOCKWISE,
                    "Analisado",
                    &human_iso(&vfs.scanned_at),
                );
            } else {
                ui.label(
                    RichText::new("Ainda não analisado")
                        .small()
                        .color(theme::warn_color(dark)),
                );
            }
            if vm.vfs_scanning {
                ui.spinner();
            }
        });
        ui.add_space(6.0);
        if vfs.remotes.is_empty() {
            ui.label(
                RichText::new("Nenhum ficheiro em cache VFS (ou a pasta ainda não existe).")
                    .small()
                    .color(theme::muted_color(dark)),
            );
        } else {
            egui::ScrollArea::horizontal()
                .id_salt("vfs-remotes-scroll")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("vfs-remotes-grid")
                        .num_columns(4)
                        .striped(true)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Remote").strong().small());
                            ui.label(RichText::new("Tamanho").strong().small());
                            ui.label(RichText::new("Ficheiros").strong().small());
                            ui.label(RichText::new("Ações").strong().small());
                            ui.end_row();
                            for usage in &vfs.remotes {
                                ui.label(RichText::new(&usage.remote).strong().small());
                                ui.label(RichText::new(format_bytes(usage.bytes)).small());
                                ui.label(RichText::new(usage.files.to_string()).small());
                                if icon_button(
                                    ui,
                                    ph::TRASH,
                                    "Limpar cache VFS deste remote",
                                    BtnKind::Danger,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::ClearVfsCache {
                                        remote: Some(usage.remote.clone()),
                                    });
                                }
                                ui.end_row();
                            }
                        });
                });
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new("Nota: o cache VFS de um remote montado não pode ser limpo enquanto estiver em uso — desmonte primeiro. Isto evita corromper ficheiros que o rclone está a ler/escrever.")
                .small()
                .color(theme::muted_color(dark)),
        );
    });
}

fn stat_card(ui: &mut egui::Ui, width: f32, label: &str, value: &str, icon: &str) {
    let dark = ui.visuals().dark_mode;
    card(ui, |ui| {
        ui.set_width(width);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(icon)
                        .size(13.0)
                        .color(theme::accent()),
                );
                ui.label(
                    RichText::new(label)
                        .size(11.0)
                        .color(theme::muted_color(dark)),
                );
            });
            ui.label(RichText::new(value).strong().size(17.0));
        });
    });
}

fn info_row(ui: &mut egui::Ui, dark: bool, icon: &str, label: &str, value: &str) {
    ui.horizontal(|ui| {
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
        ui.label(RichText::new(value).small().color(Color32::from_gray(if dark { 215 } else { 55 })));
    });
}

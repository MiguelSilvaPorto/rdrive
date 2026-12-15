use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::human_iso;
use eframe::egui::{self, RichText};
use rdrive_core::{format_bytes, UiAction};

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.heading("Cache");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("⟳ Atualizar").clicked() {
                actions.push(UiAction::RefreshCache);
            }
        });
    });
    ui.label(
        RichText::new("Aqui vê exatamente o que está em cache: metadados da app (listagens, armazenamento, pré-visualizações) e o cache VFS em disco do rclone. Todas as leituras indicam a sua origem no explorador.")
            .small()
            .color(theme::muted_color(dark)),
    );
    ui.add_space(6.0);

    let snap = vm.cache.clone();
    ui.horizontal_wrapped(|ui| {
        stat_card(ui, "Entradas", &snap.total_entries.to_string());
        stat_card(ui, "Tamanho metadados", &format_bytes(snap.total_size_bytes as u64));
        stat_card(ui, "Hits", &snap.hits.to_string());
        stat_card(ui, "Misses", &snap.misses.to_string());
        stat_card(ui, "Stale", &snap.stales.to_string());
        stat_card(ui, "Bypass", &snap.bypasses.to_string());
        stat_card(ui, "Invalidações", &snap.invalidations.to_string());
        stat_card(ui, "Evicções LRU", &snap.evictions.to_string());
    });

    ui.add_space(8.0);
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Cache de metadados").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("🗑 Limpar cache de metadados").clicked() {
                    actions.push(UiAction::ClearMetadataCache);
                }
            });
        });
        ui.add_space(4.0);
        if snap.entries.is_empty() {
            ui.label(
                RichText::new("Nenhuma entrada em cache. Navegue no explorador para gerar cache.")
                    .small()
                    .color(theme::muted_color(dark)),
            );
        } else {
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("cache-entries-grid")
                        .num_columns(5)
                        .striped(true)
                        .spacing([14.0, 4.0])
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
                                ui.label(RichText::new(format_bytes(entry.size_bytes as u64)).small());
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
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Cache VFS do rclone (em disco)").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("🗑 Limpar todo o cache VFS").clicked() {
                    actions.push(UiAction::ClearVfsCache { remote: None });
                }
                let btn = ui.add_enabled(!vm.vfs_scanning, egui::Button::new("⟳ Analisar disco"));
                if btn.clicked() {
                    vm.vfs_scanning = true;
                    actions.push(UiAction::ScanVfsCache);
                }
            });
        });
        ui.label(
            RichText::new(format!("Pasta: {}", vfs.path))
                .small()
                .monospace(),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Modo: {}", if vfs.configured_mode.is_empty() { "full" } else { &vfs.configured_mode }));
            if let Some(max) = vfs.configured_max_gb {
                ui.label(format!("· Limite: {max} GB"));
            }
            ui.label(format!("· Em disco: {}", format_bytes(vfs.total_bytes)));
            ui.label(format!("· Ficheiros: {}", vfs.file_count));
            if !vfs.scanned_at.is_empty() {
                ui.label(
                    RichText::new(format!("· Analisado em {}", human_iso(&vfs.scanned_at)))
                        .small()
                        .color(theme::muted_color(dark)),
                );
            } else {
                ui.label(
                    RichText::new("· Ainda não analisado")
                        .small()
                        .color(theme::warn_color(dark)),
                );
            }
            if vm.vfs_scanning {
                ui.spinner();
            }
        });
        if vfs.remotes.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Nenhum ficheiro em cache VFS (ou a pasta ainda não existe).")
                    .small()
                    .color(theme::muted_color(dark)),
            );
        } else {
            ui.add_space(4.0);
            egui::Grid::new("vfs-remotes-grid")
                .num_columns(4)
                .striped(true)
                .spacing([14.0, 4.0])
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
                        if ui.small_button("Limpar este remote").clicked() {
                            actions.push(UiAction::ClearVfsCache {
                                remote: Some(usage.remote.clone()),
                            });
                        }
                        ui.end_row();
                    }
                });
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new("Nota: o cache VFS de um remote montado não pode ser limpo enquanto estiver em uso — desmonte primeiro. Isto evita corromper ficheiros que o rclone está a ler/escrever.")
                .small()
                .color(theme::muted_color(dark)),
        );
    });
}

fn stat_card(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.group(|ui| {
        ui.set_min_width(108.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(value).strong().size(16.0));
            ui.label(RichText::new(label).small());
        });
    });
}

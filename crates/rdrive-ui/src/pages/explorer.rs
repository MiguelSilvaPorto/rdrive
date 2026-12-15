use crate::theme;
use crate::viewmodel::{MoveDraft, PreviewDraft, ShareDraft, SortKey, ViewModel};
use crate::widgets::{
    button, button_enabled, card, category_supported_for_provider, entry_icon, format_size,
    icon_button, provider_icon, provider_label, short_date, BtnKind,
};
use eframe::egui::{self, Color32, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{CloudCategory, CloudEntry, PathTarget, UiAction};

fn entry_key(entry: &CloudEntry) -> String {
    if entry.path.is_empty() {
        entry.name.clone()
    } else {
        entry.path.clone()
    }
}

fn full_path(base: &str, entry: &CloudEntry) -> String {
    if base.is_empty() {
        entry.name.clone()
    } else {
        format!("{base}/{}", entry.name)
    }
}

fn open_preview(
    vm: &mut ViewModel,
    actions: &mut Vec<UiAction>,
    remote: &str,
    path: String,
    name: String,
) {
    let request_id = vm.next_id();
    vm.preview_modal = Some(PreviewDraft {
        name,
        loading: true,
        result: None,
        error: None,
        request_id: request_id.clone(),
    });
    actions.push(UiAction::PreviewFile {
        request_id,
        remote: remote.to_string(),
        path,
    });
}

pub fn draw(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    let remotes = vm.remotes.clone();

    if remotes.is_empty() {
        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(ph::FOLDER_OPEN)
                    .size(42.0)
                    .color(theme::muted_color(dark)),
            );
            ui.label(RichText::new("Nenhuma nuvem disponível").strong().size(17.0));
            ui.add_space(4.0);
            if button(ui, "Ir para Nuvens", BtnKind::Secondary).clicked() {
                vm.page = crate::viewmodel::Page::Clouds;
            }
        });
        return;
    }

    // Ensure a valid remote is selected.
    let current_valid = vm
        .explorer
        .remote
        .as_ref()
        .is_some_and(|r| remotes.iter().any(|x| &x.name == r));
    if !current_valid {
        let first = remotes[0].name.clone();
        vm.explorer.remote = Some(first.clone());
        vm.explorer.category = CloudCategory::MyDrive;
        vm.explorer.path.clear();
        vm.explorer.entries.clear();
        vm.explorer.request_id = None;
        vm.transfer_form.remote = first;
    }
    if vm.explorer.request_id.is_none() && !vm.explorer.loading {
        if let Some(action) = vm.reload_explorer(false) {
            actions.push(action);
        }
    }

    let remote_name = vm.explorer.remote.clone().unwrap_or_default();
    let remote_kind = remotes
        .iter()
        .find(|r| r.name == remote_name)
        .map(|r| r.r#type.clone())
        .unwrap_or_default();
    let is_mounted = remotes
        .iter()
        .find(|r| r.name == remote_name)
        .is_some_and(|r| r.is_mounted);

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Explorador").strong().size(24.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(
                ui,
                format!("{}  Nova pasta", ph::FOLDER_PLUS),
                BtnKind::Primary,
            )
            .clicked()
            {
                vm.new_folder_name = Some(String::new());
            }
            if button(
                ui,
                format!("{}  Transferir", ph::ARROWS_LEFT_RIGHT),
                BtnKind::Secondary,
            )
            .clicked()
            {
                vm.transfer_form.remote = remote_name.clone();
                vm.transfer_form.direction = "upload".to_string();
                vm.transfer_form.remote_path = vm.explorer.path_string();
                vm.page = crate::viewmodel::Page::Transfers;
            }
        });
    });
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Nuvem:").small().color(theme::muted_color(dark)));
        let mut selected = remote_name.clone();
        egui::ComboBox::from_id_salt("explorer-remote-select")
            .selected_text(format!(
                "{} ({})",
                selected,
                provider_label(&remote_kind)
            ))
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
                            &mut selected,
                            r.name.clone(),
                            format!("{} · {}", r.name, provider_label(&r.r#type)),
                        );
                    });
                    if pick_icon {
                        selected = r.name.clone();
                    }
                }
            });
        if selected != remote_name {
            vm.explorer.remote = Some(selected.clone());
            vm.explorer.category = CloudCategory::MyDrive;
            vm.explorer.path.clear();
            vm.explorer.search.clear();
            vm.explorer.request_id = None;
            vm.transfer_form.remote = selected;
            if let Some(a) = vm.reload_explorer(false) {
                actions.push(a);
            }
        }
        if is_mounted {
            ui.label(
                RichText::new(format!("● montada"))
                    .small()
                    .color(theme::success_color(dark)),
            );
        }
    });

    ui.add_space(4.0);
    let mut new_category: Option<CloudCategory> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for cat in CloudCategory::ALL {
            let supported = category_supported_for_provider(cat, &remote_kind);
            let active = vm.explorer.category == cat;
            let resp = button_enabled(
                ui,
                cat.label(),
                if active {
                    BtnKind::Primary
                } else {
                    BtnKind::Secondary
                },
                supported,
            );
            if resp.clicked() && !active {
                new_category = Some(cat);
            }
        }
    });
    if let Some(cat) = new_category {
        let nav = vm.navigate_explorer(cat, Vec::new());
        if let Some(a) = nav {
            actions.push(a);
        }
    }
    let category = vm.explorer.category;

    ui.add_space(6.0);
    // Breadcrumb + refresh.
    let mut nav_to: Option<Vec<String>> = None;
    ui.horizontal_wrapped(|ui| {
        if button_enabled(
            ui,
            "Subir",
            BtnKind::Secondary,
            !vm.explorer.path.is_empty(),
        )
        .clicked()
        {
            let mut p = vm.explorer.path.clone();
            p.pop();
            nav_to = Some(p);
        }
        if icon_button(ui, ph::ARROW_CLOCKWISE, "Atualizar pasta", BtnKind::Ghost).clicked() {
            if let Some(a) = vm.reload_explorer(true) {
                actions.push(a);
            }
        }
        if ui
            .selectable_label(vm.explorer.path.is_empty(), format!("{}:", remote_name))
            .clicked()
        {
            nav_to = Some(Vec::new());
        }
        for (i, seg) in vm.explorer.path.clone().iter().enumerate() {
            ui.label(RichText::new("/").color(theme::muted_color(dark)));
            let is_last = i + 1 == vm.explorer.path.len();
            if ui.selectable_label(is_last, seg).clicked() && !is_last {
                nav_to = Some(vm.explorer.path[..=i].to_vec());
            }
        }
        if let Some(p) = nav_to {
            let action = vm.navigate_explorer(category, p);
            if let Some(a) = action {
                actions.push(a);
            }
        }
        if vm.explorer.loading {
            ui.spinner();
            ui.label("A carregar...");
        }
        if let Some(prov) = vm.explorer.provenance {
            let (bg, fg) = provenance_colors(prov, dark);
            egui::Frame::new()
                .fill(bg)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("Origem: {}", prov.label()))
                            .small()
                            .strong()
                            .color(fg),
                    );
                });
        }
    });

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(ph::MAGNIFYING_GLASS)
                .size(15.0)
                .color(theme::muted_color(dark)),
        );
        ui.add(
            egui::TextEdit::singleline(&mut vm.explorer.search)
                .hint_text("Procurar nesta pasta...")
                .desired_width(170.0),
        );
        ui.label(RichText::new("Ordenar:").small().color(theme::muted_color(dark)));
        egui::ComboBox::from_id_salt("explorer-sort")
            .selected_text(vm.explorer.sort.label())
            .show_ui(ui, |ui| {
                for key in [SortKey::Name, SortKey::Size, SortKey::Date, SortKey::Type] {
                    ui.selectable_value(&mut vm.explorer.sort, key, key.label());
                }
            });
        let sort_icon = if vm.explorer.sort_desc {
            ph::SORT_DESCENDING
        } else {
            ph::SORT_ASCENDING
        };
        if icon_button(
            ui,
            sort_icon,
            if vm.explorer.sort_desc {
                "Ordem descendente"
            } else {
                "Ordem ascendente"
            },
            BtnKind::Ghost,
        )
        .clicked()
        {
            vm.explorer.sort_desc = !vm.explorer.sort_desc;
        }
        if icon_button(
            ui,
            if vm.explorer.grid {
                ph::LIST
            } else {
                ph::SQUARES_FOUR
            },
            if vm.explorer.grid {
                "Vista em lista"
            } else {
                "Vista em grade"
            },
            BtnKind::Ghost,
        )
        .clicked()
        {
            vm.explorer.grid = !vm.explorer.grid;
        }
        if category == CloudCategory::Trash && !vm.explorer.entries.is_empty() {
            if button(
                ui,
                format!("{}  Esvaziar lixeira", ph::TRASH),
                BtnKind::Danger,
            )
            .clicked()
            {
                vm.confirm_empty_trash = Some(remote_name.clone());
            }
        }
    });

    // Selection action bar.
    let base = vm.explorer.path_string();
    let selected_entries: Vec<CloudEntry> = vm
        .explorer
        .entries
        .iter()
        .filter(|e| vm.explorer.selected.contains(&entry_key(e)))
        .cloned()
        .collect();

    if !selected_entries.is_empty() {
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} selecionado(s)",
                        selected_entries.len()
                    ))
                    .strong(),
                );
                let single = selected_entries.len() == 1;
                let navigable = category == CloudCategory::MyDrive;
                if single && selected_entries[0].is_dir && navigable {
                    if button(
                        ui,
                        format!("{}  Abrir", ph::FOLDER_OPEN),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        let mut p = vm.explorer.path.clone();
                        p.push(selected_entries[0].name.clone());
                        if let Some(a) = vm.navigate_explorer(category, p) {
                            actions.push(a);
                        }
                    }
                }
                if single && !selected_entries[0].is_dir {
                    if button(
                        ui,
                        format!("{}  Pré-visualizar", ph::EYE),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        let e = &selected_entries[0];
                        open_preview(
                            vm,
                            actions,
                            &remote_name,
                            full_path(&base, e),
                            e.name.clone(),
                        );
                    }
                    if button(
                        ui,
                        format!("{}  Descarregar", ph::DOWNLOAD_SIMPLE),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        let e = &selected_entries[0];
                        actions.push(UiAction::DownloadFile {
                            remote: remote_name.clone(),
                            path: full_path(&base, e),
                        });
                    }
                }
                if single {
                    let e = &selected_entries[0];
                    if button(
                        ui,
                        format!("{}  Link de partilha", ph::LINK),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        let request_id = vm.next_id();
                        vm.share_modal = Some(ShareDraft {
                            remote: remote_name.clone(),
                            path: full_path(&base, e),
                            loading: true,
                            link: None,
                            error: None,
                            request_id: request_id.clone(),
                        });
                        actions.push(UiAction::ShareLink {
                            request_id,
                            remote: remote_name.clone(),
                            path: full_path(&base, e),
                        });
                    }
                    if button(
                        ui,
                        format!("{}  Mover/Copiar", ph::ARROWS_LEFT_RIGHT),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        vm.move_modal = Some(MoveDraft {
                            source: full_path(&base, e),
                            destination: String::new(),
                            is_dir: e.is_dir,
                            move_instead: false,
                        });
                    }
                }
                if category == CloudCategory::Trash {
                    if button(
                        ui,
                        format!("{}  Restaurar", ph::ARROW_BEND_UP_LEFT),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::UntrashPaths {
                            remote: remote_name.clone(),
                            paths: selected_entries
                                .iter()
                                .map(|e| full_path(&base, e))
                                .collect(),
                        });
                        vm.explorer.selected.clear();
                    }
                }
                if button(ui, format!("{}  Apagar", ph::TRASH), BtnKind::Danger).clicked() {
                    vm.confirm_delete_paths = Some(
                        selected_entries
                            .iter()
                            .map(|e| PathTarget {
                                path: full_path(&base, e),
                                is_dir: e.is_dir,
                            })
                            .collect(),
                    );
                }
                if button(ui, "Limpar seleção", BtnKind::Ghost).clicked() {
                    vm.explorer.selected.clear();
                }
            });
        });
    }

    ui.add_space(6.0);
    if let Some(err) = vm.explorer.error.clone() {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(ph::WARNING)
                        .size(16.0)
                        .color(theme::danger_color(dark)),
                );
                ui.label(RichText::new(format!("Erro: {err}")).color(theme::danger_color(dark)));
                if button(
                    ui,
                    format!("{}  Tentar novamente", ph::ARROW_CLOCKWISE),
                    BtnKind::Secondary,
                )
                .clicked()
                {
                    if let Some(a) = vm.reload_explorer(true) {
                        actions.push(a);
                    }
                }
            });
        });
    }

    let mut indices: Vec<usize> = (0..vm.explorer.entries.len())
        .filter(|&i| {
            let q = vm.explorer.search.trim().to_lowercase();
            q.is_empty() || vm.explorer.entries[i].name.to_lowercase().contains(&q)
        })
        .collect();
    let sort_key = vm.explorer.sort;
    let sort_desc = vm.explorer.sort_desc;
    indices.sort_by(|&a, &b| {
        let ea = &vm.explorer.entries[a];
        let eb = &vm.explorer.entries[b];
        let ord = match sort_key {
            SortKey::Name => ea.name.to_lowercase().cmp(&eb.name.to_lowercase()),
            SortKey::Size => ea.size.cmp(&eb.size),
            SortKey::Date => ea.mod_time.cmp(&eb.mod_time),
            SortKey::Type => {
                let ta = ea.name.rsplit('.').next().unwrap_or("").to_lowercase();
                let tb = eb.name.rsplit('.').next().unwrap_or("").to_lowercase();
                ta.cmp(&tb)
                    .then_with(|| ea.name.to_lowercase().cmp(&eb.name.to_lowercase()))
            }
        };
        let dirs_first = if sort_key == SortKey::Date {
            std::cmp::Ordering::Equal
        } else {
            eb.is_dir.cmp(&ea.is_dir)
        };
        let combined = dirs_first.then(ord);
        if sort_desc {
            combined.reverse()
        } else {
            combined
        }
    });

    if !vm.explorer.loading && vm.explorer.error.is_none() && vm.explorer.entries.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(ph::FOLDER_OPEN)
                    .size(34.0)
                    .color(theme::muted_color(dark)),
            );
            ui.label(RichText::new("Pasta vazia").color(theme::muted_color(dark)));
        });
        return;
    }

    let navigable = category == CloudCategory::MyDrive;
    let grid = vm.explorer.grid;
    let mut clicked_open_folder: Option<String> = None;
    let mut clicked_preview: Option<(String, String)> = None;

    egui::ScrollArea::vertical()
        .id_salt("explorer-entries-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if grid {
                egui::Grid::new("explorer-grid-view")
                    .num_columns(4)
                    .spacing([10.0, 10.0])
                    .show(ui, |ui| {
                        for (pos, &idx) in indices.iter().enumerate() {
                            let entry = vm.explorer.entries[idx].clone();
                            let key = entry_key(&entry);
                            let selected = vm.explorer.selected.contains(&key);
                            let name_short: String = if entry.name.chars().count() > 22 {
                                let mut s: String = entry.name.chars().take(21).collect();
                                s.push('…');
                                s
                            } else {
                                entry.name.clone()
                            };
                            let icon_color = if entry.is_dir {
                                theme::accent()
                            } else {
                                theme::muted_color(dark)
                            };
                            card(ui, |ui| {
                                ui.set_min_width(145.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(entry_icon(&entry))
                                            .size(28.0)
                                            .color(icon_color),
                                    );
                                    let resp = ui.selectable_label(selected, name_short);
                                    if resp.double_clicked() {
                                        if entry.is_dir && navigable {
                                            clicked_open_folder = Some(entry.name.clone());
                                        } else if !entry.is_dir {
                                            clicked_preview = Some((
                                                full_path(&base, &entry),
                                                entry.name.clone(),
                                            ));
                                        }
                                    } else if resp.clicked() {
                                        toggle_selection(vm, &key);
                                    }
                                    ui.label(
                                        RichText::new(format_size(&entry))
                                            .small()
                                            .color(theme::muted_color(dark)),
                                    );
                                });
                            });
                            if (pos + 1) % 4 == 0 {
                                ui.end_row();
                            }
                        }
                    });
            } else {
                for &idx in &indices {
                    let entry = vm.explorer.entries[idx].clone();
                    let key = entry_key(&entry);
                    let selected = vm.explorer.selected.contains(&key);
                    let icon_color = if entry.is_dir {
                        theme::accent()
                    } else {
                        theme::muted_color(dark)
                    };
                    ui.horizontal(|ui| {
                        let mut checked = selected;
                        if ui.checkbox(&mut checked, "").changed() {
                            toggle_selection(vm, &key);
                        }
                        ui.label(
                            RichText::new(entry_icon(&entry))
                                .size(16.0)
                                .color(icon_color),
                        );
                        let name_resp = ui.selectable_label(selected, &entry.name);
                        if name_resp.double_clicked() {
                            if entry.is_dir && navigable {
                                clicked_open_folder = Some(entry.name.clone());
                            } else if !entry.is_dir {
                                clicked_preview =
                                    Some((full_path(&base, &entry), entry.name.clone()));
                            }
                        } else if name_resp.clicked() {
                            toggle_selection(vm, &key);
                        }
                        if entry.is_dir {
                            ui.label(
                                RichText::new("pasta")
                                    .small()
                                    .color(theme::muted_color(dark)),
                            );
                        } else {
                            ui.label(
                                RichText::new(format_size(&entry))
                                    .small()
                                    .color(theme::muted_color(dark)),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(short_date(&entry.mod_time))
                                    .small()
                                    .color(theme::muted_color(dark)),
                            );
                        });
                    });
                    ui.separator();
                }
            }
        });

    if let Some(folder) = clicked_open_folder {
        let mut p = vm.explorer.path.clone();
        p.push(folder);
        if let Some(a) = vm.navigate_explorer(category, p) {
            actions.push(a);
        }
    }
    if let Some((path, name)) = clicked_preview {
        open_preview(vm, actions, &remote_name, path, name);
    }
}

fn provenance_colors(prov: rdrive_core::CacheProvenance, dark: bool) -> (Color32, Color32) {
    use rdrive_core::CacheProvenance as P;
    let (bg_dark, fg_dark, bg_light, fg_light) = match prov {
        P::Hit => (
            Color32::from_rgb(24, 58, 40),
            Color32::from_rgb(120, 220, 155),
            Color32::from_rgb(225, 247, 233),
            Color32::from_rgb(25, 130, 70),
        ),
        P::Stale => (
            Color32::from_rgb(66, 52, 22),
            Color32::from_rgb(245, 200, 110),
            Color32::from_rgb(255, 243, 214),
            Color32::from_rgb(150, 100, 10),
        ),
        P::Mount => (
            Color32::from_rgb(28, 46, 84),
            Color32::from_rgb(140, 185, 255),
            Color32::from_rgb(226, 238, 255),
            Color32::from_rgb(35, 92, 190),
        ),
        P::Miss | P::Bypass => (
            Color32::from_rgb(42, 46, 58),
            Color32::from_rgb(180, 190, 210),
            Color32::from_rgb(236, 240, 248),
            Color32::from_rgb(90, 100, 120),
        ),
    };
    if dark {
        (bg_dark, fg_dark)
    } else {
        (bg_light, fg_light)
    }
}

fn toggle_selection(vm: &mut ViewModel, key: &str) {
    if vm.explorer.selected.contains(key) {
        vm.explorer.selected.remove(key);
    } else {
        vm.explorer.selected.insert(key.to_string());
    }
}

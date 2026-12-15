use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{button, button_enabled, provider_icon, BtnKind};
use eframe::egui::{self, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{format_bytes, ToastKind, UiAction};

fn mode_description(mode: &str) -> &'static str {
    match mode {
        "off" => "sem cache (mais lento, menos disco)",
        "minimal" => "apenas leitura mínima em cache",
        "writes" => "cache de escrita",
        _ => "cache total (recomendado para streaming)",
    }
}

fn mode_short(mode: &str) -> &'static str {
    match mode {
        "off" => "off — sem cache",
        "minimal" => "minimal — mínimo",
        "writes" => "writes — escritas",
        _ => "full — total (recomendado)",
    }
}

pub fn draw(ctx: &egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ctx.style().visuals.dark_mode;

    // ------------------------------------------------------------------
    // Onboarding
    // ------------------------------------------------------------------
    if !vm.settings.onboarding_done {
        let onboarding_icon =
            crate::app_icon_texture(ctx, theme::effective_dark(ctx, vm.settings.theme));
        egui::Window::new("Bem-vindo ao Rdrive")
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(480.0);
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((
                        onboarding_icon.id(),
                        egui::vec2(30.0, 30.0),
                    )));
                    ui.label(
                        RichText::new("Rdrive")
                            .strong()
                            .size(20.0)
                            .color(theme::accent()),
                    );
                });
                ui.add_space(6.0);
                ui.label("Monte as suas nuvens (Google Drive, OneDrive, Dropbox, ...) como pastas/discos locais usando o rclone.");
                ui.add_space(4.0);
                ui.label("• Adicione uma nuvem em «Nova nuvem» e conclua o login no navegador.");
                ui.label("• Monte-a e explore os ficheiros, lixeira e transferências na app.");
                ui.label("• Feche a janela para continuar em segundo plano no tray (atalho Shift+Alt+D).");
                ui.add_space(10.0);
                if button(ui, format!("{}  Começar", ph::PLAY), BtnKind::Primary).clicked() {
                    vm.settings.onboarding_done = true;
                    actions.push(UiAction::SaveSettings {
                        settings: vm.settings.clone(),
                    });
                }
            });
        return;
    }

    // ------------------------------------------------------------------
    // Mount settings
    // ------------------------------------------------------------------
    let mount_modal_mounted = vm
        .mount_modal
        .as_ref()
        .map(|d| vm.remotes.iter().any(|r| r.name == d.remote && r.is_mounted))
        .unwrap_or(false);
    let mut close_mount = false;
    if let Some(draft) = vm.mount_modal.as_mut() {
        let mut open = true;
        let mut open_win = true;
        let mut save = false;
        let mut save_and_mount = false;
        egui::Window::new(format!("Definições de montagem — {}", draft.remote))
            .open(&mut open_win)
            .collapsible(false)
            .resizable(false)
            .default_width(392.0)
            .max_width(420.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                ui.set_max_width(380.0);
                egui::Grid::new("mount-settings-grid")
                    .num_columns(2)
                    .spacing([8.0, 5.0])
                    .show(ui, |ui| {
                        ui.label("Ponto de montagem:");
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.mount_point_text)
                                .hint_text("automático (ex.: R:)")
                                .desired_width(180.0),
                        );
                        ui.end_row();

                        ui.label("Cache VFS:");
                        egui::ComboBox::from_id_salt("mount-vfs-mode")
                            .selected_text(mode_short(&draft.settings.vfs_cache_mode))
                            .width(180.0)
                            .show_ui(ui, |ui| {
                                for mode in ["off", "minimal", "writes", "full"] {
                                    ui.selectable_value(
                                        &mut draft.settings.vfs_cache_mode,
                                        mode.to_string(),
                                        format!("{mode} — {}", mode_description(mode)),
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label("Cache máx. (GB):");
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.size_gb_text)
                                .hint_text("sem limite")
                                .desired_width(90.0),
                        );
                        ui.end_row();

                        ui.label("Pasta de cache:");
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.cache_dir_text)
                                .hint_text("padrão do rclone")
                                .desired_width(180.0),
                        );
                        ui.end_row();

                        ui.label("Banda (MB/s):");
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.bwlimit_text)
                                .hint_text("sem limite")
                                .desired_width(90.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.checkbox(&mut draft.settings.read_only, "Somente leitura");
                ui.checkbox(
                    &mut draft.settings.keep_mounted,
                    "Manter sempre montado (auto-remontar)",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if !mount_modal_mounted
                        && button(
                            ui,
                            format!("{}  Guardar e montar", ph::PLAY),
                            BtnKind::Primary,
                        )
                        .clicked()
                    {
                        save_and_mount = true;
                    }
                    if button(ui, "Guardar", BtnKind::Secondary).clicked() {
                        save = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Ghost).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if save || save_and_mount {
            draft.apply_text_fields();
            let remote = draft.remote.clone();
            let settings = draft.settings.clone();
            actions.push(UiAction::SaveMountSettings {
                remote: remote.clone(),
                settings: settings.clone(),
            });
            if save_and_mount {
                actions.push(UiAction::MountRemote { remote, settings });
            }
            close_mount = true;
        } else if !open {
            close_mount = true;
        }
    }
    if close_mount {
        vm.mount_modal = None;
    }

    // ------------------------------------------------------------------
    // New cloud
    // ------------------------------------------------------------------
    let providers = vm.providers.clone();
    let mut close_new_cloud = false;
    if let Some(draft) = vm.new_cloud.as_mut() {
        let mut open = true;
        let mut open_win = true;
        let mut submit = false;
        egui::Window::new("Nova nuvem")
            .open(&mut open_win)
            .collapsible(false)
            .resizable(false)
            .default_width(404.0)
            .max_width(430.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                ui.set_max_width(400.0);
                let selected = providers.iter().find(|p| p.id == draft.provider).cloned();
                let is_oauth = selected.as_ref().is_some_and(|p| p.oauth);
                let required_options = selected
                    .as_ref()
                    .map(|p| p.options.clone())
                    .unwrap_or_default();
                let busy = draft.busy;

                ui.label(if is_oauth {
                    "Dê um nome ao remote e escolha o provedor. O rclone abre o navegador para autorizar a conta."
                } else {
                    "Dê um nome ao remote, escolha o provedor e preencha os campos obrigatórios."
                });
                ui.add_space(4.0);
                egui::Grid::new("new-cloud-grid")
                    .num_columns(2)
                    .spacing([8.0, 5.0])
                    .show(ui, |ui| {
                        ui.label("Nome:");
                        ui.add_enabled(
                            !busy,
                            egui::TextEdit::singleline(&mut draft.name)
                                .hint_text("ex.: gdrive")
                                .desired_width(220.0),
                        );
                        ui.end_row();

                        ui.label("Procurar provedor:");
                        ui.add_enabled(
                            !busy,
                            egui::TextEdit::singleline(&mut draft.provider_filter)
                                .hint_text("filtrar a lista (opcional)")
                                .desired_width(220.0),
                        );
                        ui.end_row();

                        ui.label("Provedor:");
                        ui.add_enabled_ui(!busy, |ui| {
                            let selected_label = providers
                                .iter()
                                .find(|p| p.id == draft.provider)
                                .map(|p| p.label.clone())
                                .unwrap_or_else(|| draft.provider.clone());
                            egui::ComboBox::from_id_salt("new-cloud-provider")
                                .width(220.0)
                                .height(300.0)
                                .selected_text(selected_label)
                                .show_ui(ui, |ui| {
                                    let filter = draft.provider_filter.trim().to_lowercase();
                                    let matches = |p: &rdrive_core::CloudProvider| {
                                        filter.is_empty()
                                            || p.label.to_lowercase().contains(&filter)
                                            || p.id.to_lowercase().contains(&filter)
                                    };
                                    let oauth_list: Vec<&rdrive_core::CloudProvider> = providers
                                        .iter()
                                        .filter(|p| p.oauth && matches(p))
                                        .collect();
                                    let other_list: Vec<&rdrive_core::CloudProvider> = providers
                                        .iter()
                                        .filter(|p| !p.oauth && matches(p))
                                        .collect();
                                    let m = theme::muted_color(ui.visuals().dark_mode);
                                    let has_oauth = !oauth_list.is_empty();
                                    let has_other = !other_list.is_empty();
                                    if !has_oauth && !has_other {
                                        ui.label("Nenhum provedor corresponde ao filtro.");
                                    }
                                    if has_oauth {
                                        ui.label(
                                            RichText::new("Login no navegador (OAuth)")
                                                .small()
                                                .strong()
                                                .color(m),
                                        );
                                        for p in oauth_list {
                                            let mut pick_icon = false;
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if provider_icon(ui, &p.id, 18.0)
                                                    .interact(egui::Sense::click())
                                                    .clicked()
                                                {
                                                    pick_icon = true;
                                                }
                                                ui.selectable_value(
                                                    &mut draft.provider,
                                                    p.id.clone(),
                                                    &p.label,
                                                );
                                            });
                                            if pick_icon {
                                                draft.provider = p.id.clone();
                                            }
                                        }
                                    }
                                    if has_oauth && has_other {
                                        ui.separator();
                                    }
                                    if has_other {
                                        ui.label(
                                            RichText::new("Outros provedores rclone")
                                                .small()
                                                .strong()
                                                .color(m),
                                        );
                                        for p in other_list {
                                            let mut pick_icon = false;
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if provider_icon(ui, &p.id, 18.0)
                                                    .interact(egui::Sense::click())
                                                    .clicked()
                                                {
                                                    pick_icon = true;
                                                }
                                                ui.selectable_value(
                                                    &mut draft.provider,
                                                    p.id.clone(),
                                                    &p.label,
                                                );
                                            });
                                            if pick_icon {
                                                draft.provider = p.id.clone();
                                            }
                                        }
                                    }
                                });
                        });
                        ui.end_row();
                    });

                if !required_options.is_empty() {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(2.0);
                    ui.label(RichText::new("Campos obrigatórios").strong());
                    for opt in &required_options {
                        draft
                            .option_values
                            .entry(opt.name.clone())
                            .or_insert_with(|| opt.default.clone());
                        let value = draft
                            .option_values
                            .get_mut(&opt.name)
                            .expect("inserted above");
                        ui.horizontal(|ui| {
                            let label = ui.label(
                                RichText::new(opt.label())
                                    .small()
                                    .color(theme::muted_color(ui.visuals().dark_mode)),
                            );
                            if !opt.help.is_empty() {
                                label.on_hover_text(&opt.help);
                            }
                            let edit =
                                egui::TextEdit::singleline(value).desired_width(180.0);
                            ui.add_enabled(
                                !busy,
                                if opt.is_password {
                                    edit.password(true)
                                } else {
                                    edit
                                },
                            );
                        });
                    }
                }

                if is_oauth {
                    ui.add_space(4.0);
                    egui::CollapsingHeader::new("Credenciais OAuth próprias (opcional)")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Para o ecrã de login do Google mostrar «Rdrive» e o ícone da app em vez de «rclone», use um Client ID/Secret do seu próprio projeto Google Cloud (ver docs/GOOGLE_OAUTH.md).")
                                    .small()
                                    .color(theme::muted_color(ui.visuals().dark_mode)),
                            );
                            ui.add_space(4.0);
                            egui::Grid::new("new-cloud-oauth-grid")
                                .num_columns(2)
                                .spacing([8.0, 5.0])
                                .show(ui, |ui| {
                                    ui.label("Client ID:");
                                    ui.add_enabled(
                                        !busy,
                                        egui::TextEdit::singleline(&mut draft.client_id)
                                            .hint_text("ex.: 123456-abc.apps.googleusercontent.com")
                                            .desired_width(210.0),
                                    );
                                    ui.end_row();
                                    ui.label("Client Secret:");
                                    ui.add_enabled(
                                        !busy,
                                        egui::TextEdit::singleline(&mut draft.client_secret)
                                            .hint_text("GOCSPX-...")
                                            .password(true)
                                            .desired_width(210.0),
                                    );
                                    ui.end_row();
                                });
                            ui.label(
                                RichText::new("Deixe em branco para usar o Client ID partilhado do rclone (mostra «rclone» no login).")
                                    .small()
                                    .color(theme::muted_color(ui.visuals().dark_mode)),
                            );
                        });
                }

                let options_ready = required_options.iter().all(|opt| {
                    draft
                        .option_values
                        .get(&opt.name)
                        .is_some_and(|v| !v.trim().is_empty())
                });
                ui.add_space(8.0);
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if is_oauth {
                            "A aguardar autorização no navegador..."
                        } else {
                            "A criar remote..."
                        });
                    });
                    ui.add_space(4.0);
                }
                if !is_oauth && required_options.is_empty() {
                    ui.label(
                        RichText::new("Este provedor não tem campos obrigatórios; serão usados os valores padrão do rclone. Para opções avançadas use `rclone config`.")
                            .small()
                            .color(theme::muted_color(ui.visuals().dark_mode)),
                    );
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    let label = if is_oauth {
                        format!("{}  Autorizar no navegador", ph::GLOBE)
                    } else {
                        format!("{}  Criar remote", ph::PLUS)
                    };
                    if button_enabled(
                        ui,
                        label,
                        BtnKind::Primary,
                        !busy
                            && !draft.name.trim().is_empty()
                            && selected.is_some()
                            && options_ready,
                    )
                    .clicked()
                    {
                        submit = true;
                    }
                    if button_enabled(ui, "Cancelar", BtnKind::Secondary, !busy).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if submit {
            let selected_provider = providers.iter().find(|p| p.id == draft.provider);
            let mut options: Vec<(String, String)> = selected_provider
                .map(|p| {
                    p.options
                        .iter()
                        .map(|o| {
                            (
                                o.name.clone(),
                                draft
                                    .option_values
                                    .get(&o.name)
                                    .cloned()
                                    .unwrap_or_else(|| o.default.clone()),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            if selected_provider.is_some_and(|p| p.oauth) {
                let client_id = draft.client_id.trim();
                if !client_id.is_empty() {
                    options.push(("client_id".to_string(), client_id.to_string()));
                }
                let client_secret = draft.client_secret.trim();
                if !client_secret.is_empty() {
                    options.push(("client_secret".to_string(), client_secret.to_string()));
                }
            }
            draft.busy = true;
            actions.push(UiAction::CreateRemote {
                name: draft.name.trim().to_string(),
                provider: draft.provider.clone(),
                options,
            });
        } else if !open {
            close_new_cloud = true;
        }
    }
    if close_new_cloud {
        vm.new_cloud = None;
    }

    // ------------------------------------------------------------------
    // New folder
    // ------------------------------------------------------------------
    let mut close_folder = false;
    if let Some(name) = vm.new_folder_name.as_mut() {
        let mut open = true;
        let mut open_win = true;
        let mut create = false;
        egui::Window::new("Nova pasta")
            .open(&mut open_win)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Nome da nova pasta:");
                ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text("Nome")
                        .desired_width(260.0),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button_enabled(
                        ui,
                        format!("{}  Criar", ph::FOLDER_PLUS),
                        BtnKind::Primary,
                        !name.trim().is_empty(),
                    )
                    .clicked()
                    {
                        create = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Ghost).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if create {
            if let Some(remote) = vm.explorer.remote.clone() {
                let base = vm.explorer.path_string();
                let path = if base.is_empty() {
                    name.trim().to_string()
                } else {
                    format!("{base}/{}", name.trim())
                };
                actions.push(UiAction::CreateFolder { remote, path });
            }
            close_folder = true;
        } else if !open {
            close_folder = true;
        }
    }
    if close_folder {
        vm.new_folder_name = None;
    }

    // ------------------------------------------------------------------
    // Confirm delete paths
    // ------------------------------------------------------------------
    let mut close_delete = false;
    if let Some(targets) = vm.confirm_delete_paths.clone() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        egui::Window::new("Confirmar eliminação")
            .open(&mut open_win)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Eliminar {} item(ns) da nuvem? Esta ação não pode ser anulada.",
                    targets.len()
                ));
                for t in targets.iter().take(8) {
                    ui.label(RichText::new(format!("• {}", t.path)).small());
                }
                if targets.len() > 8 {
                    ui.label(RichText::new(format!("… e mais {}", targets.len() - 8)).small());
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button(ui, format!("{}  Eliminar", ph::TRASH), BtnKind::Danger).clicked() {
                        confirm = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if confirm {
            if let Some(remote) = vm.explorer.remote.clone() {
                actions.push(UiAction::DeletePaths {
                    remote,
                    targets: targets.clone(),
                });
            }
            vm.explorer.selected.clear();
            close_delete = true;
        } else if !open {
            close_delete = true;
        }
    }
    if close_delete {
        vm.confirm_delete_paths = None;
    }

    // ------------------------------------------------------------------
    // Confirm delete remote
    // ------------------------------------------------------------------
    if let Some(remote) = vm.confirm_delete_remote.clone() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        egui::Window::new("Remover remote")
            .open(&mut open_win)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Remover a configuração do remote '{remote}'? Os dados na nuvem NÃO são apagados."
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button(ui, format!("{}  Remover", ph::TRASH), BtnKind::Danger).clicked() {
                        confirm = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if confirm {
            actions.push(UiAction::DeleteRemote { remote });
            vm.confirm_delete_remote = None;
        } else if !open {
            vm.confirm_delete_remote = None;
        }
    }

    // ------------------------------------------------------------------
    // Confirm empty trash
    // ------------------------------------------------------------------
    if let Some(remote) = vm.confirm_empty_trash.clone() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        egui::Window::new("Esvaziar lixeira")
            .open(&mut open_win)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Esvaziar a lixeira de '{remote}'? Todos os itens na lixeira serão eliminados definitivamente."
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button(ui, format!("{}  Esvaziar", ph::TRASH), BtnKind::Danger).clicked() {
                        confirm = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if confirm {
            actions.push(UiAction::EmptyTrash { remote });
            vm.confirm_empty_trash = None;
        } else if !open {
            vm.confirm_empty_trash = None;
        }
    }

    // ------------------------------------------------------------------
    // Move / copy
    // ------------------------------------------------------------------
    let mut close_move = false;
    if let Some(draft) = vm.move_modal.as_mut() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        egui::Window::new(if draft.is_dir {
            "Mover / Copiar pasta"
        } else {
            "Mover / Copiar ficheiro"
        })
        .open(&mut open_win)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_max_width(440.0);
            ui.label("Origem:");
            ui.label(RichText::new(&draft.source).monospace().small());
            ui.add_space(4.0);
            ui.label("Destino (caminho completo na nuvem):");
            ui.add(
                egui::TextEdit::singleline(&mut draft.destination)
                    .hint_text("ex.: Documentos/backup.zip")
                    .desired_width(380.0),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if button(
                    ui,
                    format!("{}  Copiar", ph::COPY),
                    if draft.move_instead {
                        BtnKind::Secondary
                    } else {
                        BtnKind::Primary
                    },
                )
                .clicked()
                {
                    draft.move_instead = false;
                }
                if button(
                    ui,
                    format!("{}  Mover", ph::ARROW_RIGHT),
                    if draft.move_instead {
                        BtnKind::Primary
                    } else {
                        BtnKind::Secondary
                    },
                )
                .clicked()
                {
                    draft.move_instead = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if button_enabled(
                    ui,
                    format!("{}  Confirmar", ph::CHECK),
                    BtnKind::Primary,
                    !draft.destination.trim().is_empty(),
                )
                .clicked()
                {
                    confirm = true;
                }
                if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                    open = false;
                }
            });
        });
        if !open_win {
            open = false;
        }
        if confirm {
            if let Some(remote) = vm.explorer.remote.clone() {
                actions.push(UiAction::TransferPath {
                    remote,
                    source: draft.source.clone(),
                    destination: draft.destination.trim().trim_start_matches('/').to_string(),
                    is_dir: draft.is_dir,
                    move_instead: draft.move_instead,
                });
            }
            close_move = true;
        } else if !open {
            close_move = true;
        }
    }
    if close_move {
        vm.move_modal = None;
    }

    // ------------------------------------------------------------------
    // Preview
    // ------------------------------------------------------------------
    let mut close_preview = false;
    if let Some(draft) = vm.preview_modal.as_ref() {
        let mut open = true;
        egui::Window::new(format!("Pré-visualizar — {}", draft.name))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([680.0, 480.0])
            .show(ctx, |ui| {
                if draft.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("A carregar pré-visualização...");
                    });
                } else if let Some(err) = &draft.error {
                    ui.label(RichText::new(format!("Erro: {err}")).color(theme::danger_color(dark)));
                } else if let Some(preview) = &draft.result {
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            preview.name,
                            format_bytes(preview.size.max(0) as u64)
                        ))
                        .small(),
                    );
                    if preview.is_text {
                        if let Some(content) = &preview.content {
                            let mut text = content.clone();
                            egui::ScrollArea::both()
                                .auto_shrink([false, false])
                                .max_height(380.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut text)
                                            .interactive(false)
                                            .code_editor()
                                            .desired_width(640.0),
                                    );
                                });
                        }
                    } else {
                        ui.label("Pré-visualização não disponível para ficheiros binários.");
                    }
                }
            });
        if !open {
            close_preview = true;
        }
    }
    if close_preview {
        vm.preview_modal = None;
    }

    // ------------------------------------------------------------------
    // Share link
    // ------------------------------------------------------------------
    let mut close_share = false;
    let mut copy_link: Option<String> = None;
    if let Some(draft) = vm.share_modal.as_ref() {
        let mut open = true;
        egui::Window::new("Link de partilha")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                ui.label(RichText::new(format!("{}:{}", draft.remote, draft.path)).small());
                ui.add_space(4.0);
                if draft.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("A criar link...");
                    });
                } else if let Some(err) = &draft.error {
                    ui.label(RichText::new(format!("Erro: {err}")).color(theme::danger_color(dark)));
                } else if let Some(link) = &draft.link {
                    ui.add(
                        egui::Label::new(RichText::new(link).monospace()).selectable(true),
                    );
                    ui.add_space(4.0);
                    if button(ui, format!("{}  Copiar link", ph::COPY), BtnKind::Primary).clicked()
                    {
                        copy_link = Some(link.clone());
                    }
                }
            });
        if !open {
            close_share = true;
        }
    }
    if let Some(link) = copy_link {
        ctx.copy_text(link);
        vm.toast(ToastKind::Success, "Link copiado para a área de transferência.");
    }
    if close_share {
        vm.share_modal = None;
    }

    // ------------------------------------------------------------------
    // About / storage
    // ------------------------------------------------------------------
    let mut close_about = false;
    if let Some(modal) = vm.about_modal.as_ref() {
        let mut open = true;
        egui::Window::new(format!("Armazenamento — {}", modal.remote))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                if modal.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("A consultar armazenamento...");
                    });
                }
                if let Some(about) = &modal.about {
                    ui.label(format!(
                        "Total: {}",
                        about
                            .total
                            .map(|v| format_bytes(v.max(0) as u64))
                            .unwrap_or_else(|| "—".to_string())
                    ));
                    ui.label(format!(
                        "Usado: {}",
                        about
                            .used
                            .map(|v| format_bytes(v.max(0) as u64))
                            .unwrap_or_else(|| "—".to_string())
                    ));
                    ui.label(format!(
                        "Livre: {}",
                        about
                            .free
                            .map(|v| format_bytes(v.max(0) as u64))
                            .unwrap_or_else(|| "—".to_string())
                    ));
                    if let Some(total) = about.total.filter(|t| *t > 0) {
                        let frac = (about.used.unwrap_or(0).max(0) as f32 / total as f32).clamp(0.0, 1.0);
                        ui.add(egui::ProgressBar::new(frac).show_percentage());
                    }
                    if let Some(prov) = modal.provenance {
                        ui.label(
                            RichText::new(format!("Origem: {}", prov.label()))
                                .small()
                                .color(theme::muted_color(dark)),
                        );
                    }
                }
            });
        if !open {
            close_about = true;
        }
    }
    if close_about {
        vm.about_modal = None;
    }
}

use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{
    button, button_enabled, free_drive_letters, icon_button, provider_fallback_icon,
    provider_icon, provider_icon_texture, BtnKind,
};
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

fn option_label(
    ui: &mut egui::Ui,
    opt: &rdrive_core::ProviderOption,
    size: f32,
    width: f32,
) -> egui::Response {
    let resp = ui.add_sized(
        [width, 18.0],
        egui::Label::new(RichText::new(opt.label()).size(size)).truncate(),
    );
    let tooltip = if opt.help.is_empty() {
        opt.name.clone()
    } else {
        opt.help.clone()
    };
    resp.on_hover_text(tooltip)
}

fn provider_portal_hint(id: &str) -> &'static str {
    match id {
        "drive" | "google photos" => {
            "Cria um OAuth Client ID (Desktop app) no Google Cloud Console."
        }
        "onedrive" | "sharepoint" => {
            "Regista uma aplicação no Microsoft Entra ID (App registrations)."
        }
        "dropbox" => "Cria uma app no Dropbox App Console.",
        "box" => "Cria uma app no Box Developer Console.",
        "pcloud" => "Cria uma app no pCloud App Console.",
        "yandex" => "Cria uma app OAuth no Yandex Developer Console.",
        "hidrive" => "Cria uma app no HiDrive / IONOS Developer Console.",
        "jottacloud" => "Configura as credenciais no Jottacloud WebDAV/API.",
        _ => "Usa o portal de programador do provedor.",
    }
}

pub fn draw(ctx: &egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ctx.style().visuals.dark_mode;
    super::build_redirect::draw_prompt(ctx, vm, actions);

    // ------------------------------------------------------------------
    // Onboarding
    // ------------------------------------------------------------------
    if !vm.settings.onboarding_done {
        let onboarding_icon =
            crate::app_icon_texture(ctx, theme::effective_dark(ctx, vm.settings.theme));
        modal(ctx, "onboarding", "Bem-vindo ao Rdrive", 476.0, None, |ui| {
                ui.set_max_width(476.0);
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
    let is_windows = cfg!(windows) || vm.system.os.eq_ignore_ascii_case("windows");
    let mut close_mount = false;
    if let Some(draft) = vm.mount_modal.as_mut() {
        let mut open = true;
        let mut open_win = true;
        let mut save = false;
        let mut save_and_mount = false;
        let mut remount = false;
        modal(
            ctx,
            "mount-settings",
            format!("Definições de montagem — {}", draft.remote),
            372.0,
            Some(&mut open_win),
            |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                ui.set_max_width(372.0);
                egui::Grid::new("mount-settings-grid")
                    .num_columns(2)
                    .spacing([8.0, 5.0])
                    .show(ui, |ui| {
                        ui.label("Ponto de montagem:");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.mount_point_text)
                                    .hint_text("automático (ex.: R:)")
                                    .desired_width(142.0),
                            );
                            if icon_button(
                                ui,
                                ph::FOLDER_OPEN,
                                "Escolher pasta de montagem...",
                                BtnKind::Secondary,
                            )
                            .clicked()
                            {
                                let mut dialog = rfd::FileDialog::new();
                                let current = draft.mount_point_text.trim();
                                if !current.is_empty()
                                    && std::path::Path::new(current).is_dir()
                                {
                                    dialog = dialog.set_directory(current);
                                }
                                if let Some(folder) = dialog.pick_folder() {
                                    draft.mount_point_text =
                                        folder.to_string_lossy().to_string();
                                }
                            }
                        });
                        ui.end_row();

                        if is_windows {
                            ui.label("Letra da unidade:");
                            ui.horizontal(|ui| {
                                let current = {
                                    let t = draft.mount_point_text.trim();
                                    let bytes = t.as_bytes();
                                    if bytes.len() == 2
                                        && bytes[0].is_ascii_alphabetic()
                                        && bytes[1] == b':'
                                    {
                                        Some(t.to_uppercase())
                                    } else {
                                        None
                                    }
                                };
                                let free = free_drive_letters();
                                let selected_text = current
                                    .clone()
                                    .unwrap_or_else(|| "Automático (livre)".to_string());
                                egui::ComboBox::from_id_salt("mount-drive-letter")
                                    .selected_text(selected_text)
                                    .width(142.0)
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(
                                                current.is_none(),
                                                "Automático (próxima livre)",
                                            )
                                            .clicked()
                                        {
                                            draft.mount_point_text.clear();
                                        }
                                        for letter in &free {
                                            let value = format!("{letter}:");
                                            let selected =
                                                current.as_deref() == Some(value.as_str());
                                            if ui
                                                .selectable_label(
                                                    selected,
                                                    format!("{letter}:  (livre)"),
                                                )
                                                .clicked()
                                            {
                                                draft.mount_point_text = value;
                                            }
                                        }
                                        if let Some(cur) = &current {
                                            let letter = cur.chars().next().unwrap_or('?');
                                            if !free.contains(&letter) {
                                                let _ = ui.selectable_label(
                                                    true,
                                                    format!("{cur}  (atual)"),
                                                );
                                            }
                                        }
                                    });
                            });
                            ui.end_row();

                            ui.label("Nome do volume:");
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.volname_text)
                                    .hint_text("padrão: nome do remote")
                                    .desired_width(180.0),
                            );
                            ui.end_row();
                        }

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
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.cache_dir_text)
                                    .hint_text("padrão do rclone")
                                    .desired_width(142.0),
                            );
                            if icon_button(
                                ui,
                                ph::FOLDER_OPEN,
                                "Escolher pasta de cache...",
                                BtnKind::Secondary,
                            )
                            .clicked()
                            {
                                let mut dialog = rfd::FileDialog::new();
                                let current = draft.cache_dir_text.trim();
                                if !current.is_empty()
                                    && std::path::Path::new(current).is_dir()
                                {
                                    dialog = dialog.set_directory(current);
                                }
                                if let Some(folder) = dialog.pick_folder() {
                                    draft.cache_dir_text =
                                        folder.to_string_lossy().to_string();
                                }
                            }
                        });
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
                if is_windows {
                    ui.add_space(2.0);
                    ui.label(RichText::new("Modo de montagem (Windows)").strong().small());
                    ui.horizontal(|ui| {
                        if button(
                            ui,
                            format!("{}  Unidade de rede", ph::GLOBE),
                            if draft.settings.network_mode {
                                BtnKind::Primary
                            } else {
                                BtnKind::Secondary
                            },
                        )
                        .clicked()
                        {
                            draft.settings.network_mode = true;
                        }
                        if button(
                            ui,
                            format!("{}  Disco local", ph::HARD_DRIVES),
                            if draft.settings.network_mode {
                                BtnKind::Secondary
                            } else {
                                BtnKind::Primary
                            },
                        )
                        .clicked()
                        {
                            draft.settings.network_mode = false;
                        }
                    });
                    ui.label(
                        RichText::new(if draft.settings.network_mode {
                            "Unidade de rede: aparece em «Rede», sem a barra de capacidade falsa (5 GB). Requer letra de unidade (ex.: Z:)."
                        } else {
                            "Disco local: aparece em «Este PC» como disco fixo (WinFsp mostra capacidade fictícia de 5 GB)."
                        })
                        .small()
                        .color(theme::muted_color(dark)),
                    );
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if mount_modal_mounted {
                        if button(
                            ui,
                            format!("{}  Guardar e remontar", ph::PLAY),
                            BtnKind::Primary,
                        )
                        .clicked()
                        {
                            remount = true;
                        }
                    } else if button(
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
        if save || save_and_mount || remount {
            draft.apply_text_fields();
            let remote = draft.remote.clone();
            let settings = draft.settings.clone();
            if save {
                actions.push(UiAction::SaveMountSettings {
                    remote: remote.clone(),
                    settings: settings.clone(),
                });
            }
            if save_and_mount {
                actions.push(UiAction::MountRemote {
                    remote: remote.clone(),
                    settings: settings.clone(),
                });
            }
            if remount {
                actions.push(UiAction::RemountRemote { remote, settings });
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
        modal(ctx, "new-cloud", "Nova nuvem", 404.0, Some(&mut open_win), |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                ui.set_max_width(404.0);
                let selected = providers.iter().find(|p| p.id == draft.provider).cloned();
                let is_oauth = selected.as_ref().is_some_and(|p| p.oauth);
                let all_options = selected
                    .as_ref()
                    .map(|p| p.options.clone())
                    .unwrap_or_default();
                let required_options: Vec<rdrive_core::ProviderOption> = all_options
                    .iter()
                    .filter(|o| o.required)
                    .cloned()
                    .collect();
                let own_creds: Vec<rdrive_core::ProviderOption> = all_options
                    .iter()
                    .filter(|o| {
                        !o.required && (o.name == "client_id" || o.name == "client_secret")
                    })
                    .cloned()
                    .collect();
                let other_options: Vec<rdrive_core::ProviderOption> = all_options
                    .iter()
                    .filter(|o| {
                        !o.required && o.name != "client_id" && o.name != "client_secret"
                    })
                    .cloned()
                    .collect();
                let portal_hint = provider_portal_hint(&draft.provider);
                let provider_available = selected.as_ref().map(|p| p.available).unwrap_or(true);
                let busy = draft.busy;

                ui.label(if is_oauth {
                    "Dê um nome ao remote e escolha o provedor. O rclone abre o navegador para autorizar a conta."
                } else {
                    "Dê um nome ao remote, escolha o provedor e configure os campos necessários."
                });
                ui.add_space(4.0);
                if !provider_available {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Este provedor requer suporte adicional.")
                            .small()
                            .color(theme::warn_color(ui.visuals().dark_mode)),
                    );
                } else if draft.provider == "terabox" {
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("TeraBox (Rust): inicia sessão em terabox.com no browser e usa a extensão em extensions/terabox-cookie (Carregar sem compactação) para copiar o cookie. Podes colar o cookie completo (com ou sem 'Cookie:', várias linhas, JSON ou só o valor ndus): o Rdrive normaliza-o automaticamente e extrai o ndus. O nome do remote é ajustado automaticamente se tiver espaços/caracteres inválidos.")
                            .small()
                            .color(theme::muted_color(ui.visuals().dark_mode)),
                    );
                }

                let mut provider_anchor: Option<egui::Rect> = None;
                let mut just_opened = false;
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

                        ui.label("Provedor:");
                        let selected_label = selected
                            .as_ref()
                            .map(|p| p.label.clone())
                            .unwrap_or_else(|| draft.provider.clone());
                        let btn_resp = provider_dropdown_button(
                            ui,
                            &draft.provider,
                            &selected_label,
                            draft.provider_open,
                            !busy,
                        );
                        provider_anchor = Some(btn_resp.rect);
                        if btn_resp.clicked() && !busy {
                            draft.provider_open = !draft.provider_open;
                            if draft.provider_open {
                                draft.provider_filter.clear();
                                just_opened = true;
                            }
                        }
                        ui.end_row();
                    });

                if draft.provider_open && !busy {
                    if let Some(anchor) = provider_anchor {
                        draw_provider_popup(ui.ctx(), draft, &providers, anchor, just_opened);
                    }
                } else if busy {
                    draft.provider_open = false;
                }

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
                            option_label(ui, opt, 12.5, 112.0);
                            let masked = opt.is_password
                                || opt.name.contains("secret")
                                || opt.name.contains("cookie");
                            let edit = egui::TextEdit::singleline(value)
                                .desired_width(176.0);
                            ui.add_enabled(
                                !busy,
                                if masked { edit.password(true) } else { edit },
                            );
                        });
                    }
                }

                if draft.provider == "terabox" {
                    let cookie_raw = draft
                        .option_values
                        .get("cookie")
                        .cloned()
                        .unwrap_or_default();
                    let name_trim = draft.name.trim().to_string();
                    if !cookie_raw.trim().is_empty() {
                        match rdrive_core::normalize_terabox_cookie(&cookie_raw) {
                            Ok(normalized) => {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  Cookie reconhecido: ndus presente ({} cookie(s)); será normalizado ao guardar.",
                                        ph::CHECK_CIRCLE,
                                        normalized.cookies.len()
                                    ))
                                    .small()
                                    .color(theme::success_color(ui.visuals().dark_mode)),
                                );
                            }
                            Err(e) => {
                                ui.label(
                                    RichText::new(format!("{}  {e}", ph::WARNING))
                                        .small()
                                        .color(theme::warn_color(ui.visuals().dark_mode)),
                                );
                            }
                        }
                    }
                    if !name_trim.is_empty() {
                        if cookie_raw.trim().is_empty()
                            && rdrive_core::looks_like_terabox_cookie(&name_trim)
                        {
                            ui.label(
                                RichText::new("Parece que colaste o cookie no campo Nome; ao criar será movido automaticamente para Cookie.")
                                    .small()
                                    .color(theme::warn_color(ui.visuals().dark_mode)),
                            );
                        } else if !rdrive_core::is_valid_remote_name(&name_trim) {
                            let suggested =
                                rdrive_core::sanitize_remote_name(&name_trim, "terabox");
                            ui.label(
                                RichText::new(format!(
                                    "O nome do remote será ajustado automaticamente para '{}'.",
                                    suggested
                                ))
                                .small()
                                .color(theme::warn_color(ui.visuals().dark_mode)),
                            );
                        }
                    }
                }

                if !own_creds.is_empty() {
                    let is_google_oauth =
                        matches!(draft.provider.as_str(), "drive" | "google photos");
                    let no_client_id = draft
                        .option_values
                        .get("client_id")
                        .is_none_or(|v| v.trim().is_empty());
                    if is_google_oauth && no_client_id {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("O Client ID partilhado do rclone é frequentemente limitado pelo Google (erro 403 rate_limit_exceeded). Recomenda-se criar e usar credenciais próprias abaixo.")
                                .small()
                                .color(theme::warn_color(ui.visuals().dark_mode)),
                        );
                    }
                    ui.add_space(4.0);
                    egui::CollapsingHeader::new("Credenciais próprias da aplicação (opcional)")
                        .default_open(is_google_oauth)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Use as credenciais da sua própria aplicação no provedor para o ecrã de autorização mostrar o nome e o ícone da app em vez de «rclone». {portal_hint} (ver docs/OAUTH_BRANDING.md)"
                                ))
                                .small()
                                .color(theme::muted_color(ui.visuals().dark_mode)),
                            );
                            ui.add_space(4.0);
                            egui::Grid::new("new-cloud-oauth-grid")
                                .num_columns(2)
                                .spacing([8.0, 5.0])
                                .show(ui, |ui| {
                                    for opt in &own_creds {
                                        draft
                                            .option_values
                                            .entry(opt.name.clone())
                                            .or_default();
                                        let value = draft
                                            .option_values
                                            .get_mut(&opt.name)
                                            .expect("inserted above");
                                        option_label(ui, opt, 12.5, 112.0);
                                        let masked = opt.is_password
                                            || opt.name.contains("secret")
                                            || opt.name.contains("token")
                                            || opt.name.contains("cookie");
                                        let edit = egui::TextEdit::singleline(value)
                                            .hint_text(if opt.default.is_empty() {
                                                "opcional".to_string()
                                            } else {
                                                format!("padrão: {}", opt.default)
                                            })
                                            .desired_width(176.0);
                                        ui.add_enabled(
                                            !busy,
                                            if masked { edit.password(true) } else { edit },
                                        );
                                        ui.end_row();
                                    }
                                });
                            ui.label(
                                RichText::new("Deixe em branco para usar as credenciais partilhadas do rclone (mostra «rclone»).")
                                    .small()
                                    .color(theme::muted_color(ui.visuals().dark_mode)),
                            );
                        });
                }

                if !other_options.is_empty() {
                    ui.add_space(4.0);
                    egui::CollapsingHeader::new(format!(
                        "Outras opções ({})",
                        other_options.len()
                    ))
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Opcional — campos em branco usam os valores padrão do rclone.")
                                .small()
                                .color(theme::muted_color(ui.visuals().dark_mode)),
                        );
                        ui.add_space(2.0);
                        egui::ScrollArea::vertical()
                            .id_salt("new-cloud-extra-scroll")
                            .max_height(185.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                egui::Grid::new("new-cloud-extra-grid")
                                    .num_columns(2)
                                    .spacing([8.0, 5.0])
                                    .show(ui, |ui| {
                                        for opt in &other_options {
                                            option_label(ui, opt, 12.0, 118.0);
                                            let value = draft
                                                .option_values
                                                .entry(opt.name.clone())
                                                .or_default();
                                            let hint = if opt.default.is_empty() {
                                                "opcional".to_string()
                                            } else {
                                                format!("padrão: {}", opt.default)
                                            };
                                            let masked = opt.is_password
                                                || opt.name.contains("secret")
                                                || opt.name.contains("cookie");
                                            let edit = egui::TextEdit::singleline(value)
                                                .hint_text(hint)
                                                .desired_width(166.0);
                                            ui.add_enabled(
                                                !busy,
                                                if masked { edit.password(true) } else { edit },
                                            );
                                            ui.end_row();
                                        }
                                    });
                            });
                    });
                }

                let options_ready = required_options.iter().all(|opt| {
                    let filled = draft
                        .option_values
                        .get(&opt.name)
                        .is_some_and(|v| !v.trim().is_empty());
                    filled
                        || (draft.provider == "terabox"
                            && opt.name == "cookie"
                            && rdrive_core::looks_like_terabox_cookie(&draft.name))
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
                        RichText::new("Este provedor não tem campos obrigatórios; para opções avançadas use `rclone config`.")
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
                            && provider_available
                            && options_ready,
                    )
                    .clicked()
                    {
                        submit = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                        open = false;
                    }
                });
            });
        if !open_win {
            open = false;
        }
        if submit {
            if draft.provider == "terabox" {
                let mut name = draft.name.trim().to_string();
                let cookie_val = draft
                    .option_values
                    .get("cookie")
                    .cloned()
                    .unwrap_or_default();
                if cookie_val.trim().is_empty()
                    && rdrive_core::looks_like_terabox_cookie(&name)
                {
                    draft
                        .option_values
                        .insert("cookie".to_string(), name.clone());
                    name = "terabox".to_string();
                }
                if name.is_empty()
                    || !rdrive_core::is_valid_remote_name(&name)
                    || rdrive_core::looks_like_terabox_cookie(&name)
                {
                    name = rdrive_core::sanitize_remote_name(&name, "terabox");
                    if rdrive_core::looks_like_terabox_cookie(&name) {
                        name = "terabox".to_string();
                    }
                }
                draft.name = name;
                if let Some(raw) = draft.option_values.get("cookie").cloned() {
                    if !raw.trim().is_empty() {
                        if let Ok(normalized) = rdrive_core::normalize_terabox_cookie(&raw) {
                            draft
                                .option_values
                                .insert("cookie".to_string(), normalized.header);
                        }
                    }
                }
            }
            let selected_provider = providers.iter().find(|p| p.id == draft.provider);
            let mut options: Vec<(String, String)> = Vec::new();
            if let Some(p) = selected_provider {
                for o in &p.options {
                    if let Some(value) = draft.option_values.get(&o.name) {
                        let value = value.trim();
                        if !value.is_empty() {
                            options.push((o.name.clone(), value.to_string()));
                        }
                    }
                }
            }
            draft.busy = true;
            actions.push(UiAction::CreateRemote {
                name: draft.name.trim().to_string(),
                provider: draft.provider.clone(),
                options,
            });
        } else if !open {
            // Closing the modal (X or Cancelar) while waiting for the browser
            // cancels the ongoing rclone login instead of leaving it running.
            if draft.busy {
                draft.busy = false;
                actions.push(UiAction::CancelAuth);
            }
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
        modal(ctx, "new-folder", "Nova pasta", 300.0, Some(&mut open_win), |ui| {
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
        modal(ctx, "confirm-delete", "Confirmar eliminação", 380.0, Some(&mut open_win), |ui| {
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
        modal(ctx, "delete-remote", "Remover remote", 390.0, Some(&mut open_win), |ui| {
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
    // Update TeraBox cookie
    // ------------------------------------------------------------------
    let mut close_cookie = false;
    if let Some(draft) = vm.terabox_cookie_modal.as_mut() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        modal(
            ctx,
            "terabox-cookie",
            "Atualizar cookie TeraBox",
            440.0,
            Some(&mut open_win),
            |ui| {
                ui.label(format!("Novo cookie de sessão para '{}':", draft.remote));
                ui.label(
                    RichText::new("Inicia sessão em terabox.com, copia o cookie com a extensão em extensions/terabox-cookie e cola aqui. Podes colar o cookie completo ou apenas o valor ndus. Se o remote estiver montado, desmonte e volte a montar depois de guardar.")
                        .small()
                        .color(theme::muted_color(ui.visuals().dark_mode)),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut draft.cookie)
                        .password(true)
                        .hint_text("ndus=... ou cookie completo")
                        .desired_width(410.0),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button_enabled(
                        ui,
                        format!("{}  Guardar cookie", ph::CHECK),
                        BtnKind::Primary,
                        !draft.cookie.trim().is_empty(),
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                        open = false;
                    }
                });
            },
        );
        if !open_win {
            open = false;
        }
        if confirm {
            actions.push(UiAction::UpdateTeraBoxCookie {
                remote: draft.remote.clone(),
                cookie: draft.cookie.clone(),
            });
            close_cookie = true;
        } else if !open {
            close_cookie = true;
        }
    }
    if close_cookie {
        vm.terabox_cookie_modal = None;
    }

    // ------------------------------------------------------------------
    // Speed test modal
    // ------------------------------------------------------------------
    if let Some(draft) = vm.speed_test_modal.as_mut() {
        let remote_type = vm
            .remotes
            .iter()
            .find(|r| r.name == draft.remote)
            .map(|r| r.r#type.clone())
            .unwrap_or_default();
        let limit = rdrive_core::cloud_limit(&remote_type);
        let mut open = true;
        let mut open_win = true;
        modal(
            ctx,
            "speed-test",
            "Teste de ligação e velocidade",
            500.0,
            Some(&mut open_win),
            |ui| {
                ui.label(format!(
                    "Nuvem: {} ({})  ·  limite por ficheiro: {}",
                    draft.remote, limit.label, limit.max_file_label
                ));
                ui.label(
                    RichText::new(
                        "Faz upload/download reais (ficheiro único e vários ficheiros em paralelo), verifica a integridade por SHA-256 e limpa a pasta temporária .rdrive-speedtest no fim. Funciona antes ou depois de montar o disco.",
                    )
                    .small()
                    .color(theme::muted_color(ui.visuals().dark_mode)),
                );
                ui.add_space(4.0);
                egui::Grid::new("speed-test-grid")
                    .num_columns(2)
                    .spacing([8.0, 5.0])
                    .show(ui, |ui| {
                        ui.label("Ficheiro único (MiB):");
                        ui.add_enabled(
                            !draft.loading,
                            egui::TextEdit::singleline(&mut draft.single_mb).desired_width(80.0),
                        );
                        ui.end_row();
                        ui.label("Ficheiros em paralelo:");
                        ui.add_enabled(
                            !draft.loading,
                            egui::TextEdit::singleline(&mut draft.parallel_files)
                                .desired_width(80.0),
                        );
                        ui.end_row();
                        ui.label("Tamanho de cada paralelo (MiB):");
                        ui.add_enabled(
                            !draft.loading,
                            egui::TextEdit::singleline(&mut draft.parallel_file_mb)
                                .desired_width(80.0),
                        );
                        ui.end_row();
                        ui.label("Transferências simultâneas:");
                        ui.add_enabled(
                            !draft.loading,
                            egui::TextEdit::singleline(&mut draft.transfers).desired_width(80.0),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                if draft.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("A medir velocidade real de upload/download...");
                    });
                }
                if let Some(err) = &draft.error {
                    ui.label(
                        RichText::new(format!("{}  {err}", ph::WARNING))
                            .small()
                            .color(theme::danger_color(ui.visuals().dark_mode)),
                    );
                }
                if let Some(report) = &draft.result {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.label(RichText::new("Resultados").strong());
                    let speed = |v: f64| {
                        if v >= 1.0 {
                            format!("{v:.2} MB/s")
                        } else {
                            format!("{:.0} KB/s", v * 1024.0)
                        }
                    };
                    ui.label(format!(
                        "{}  Upload único: {} ({:.2}s)",
                        ph::CLOUD_ARROW_UP,
                        speed(report.single_upload_mb_s),
                        report.single_upload_secs
                    ));
                    ui.label(format!(
                        "{}  Download único: {} ({:.2}s)",
                        ph::CLOUD_ARROW_DOWN,
                        speed(report.single_download_mb_s),
                        report.single_download_secs
                    ));
                    ui.label(format!(
                        "{}  Upload paralelo ({} x {} MiB, {} transf.): {} ({:.2}s)",
                        ph::CLOUD_ARROW_UP,
                        report.parallel_files,
                        report.parallel_file_mb,
                        report.transfers,
                        speed(report.parallel_upload_mb_s),
                        report.parallel_upload_secs
                    ));
                    ui.label(format!(
                        "{}  Download paralelo ({} x {} MiB, {} transf.): {} ({:.2}s)",
                        ph::CLOUD_ARROW_DOWN,
                        report.parallel_files,
                        report.parallel_file_mb,
                        report.transfers,
                        speed(report.parallel_download_mb_s),
                        report.parallel_download_secs
                    ));
                    ui.label(
                        RichText::new(format!(
                            "{} Integridade SHA-256 verificada: {}  ·  Limpeza: {}",
                            ph::CHECK_CIRCLE,
                            if report.integrity_ok { "sim" } else { "não" },
                            if report.cleanup_ok { "ok" } else { "atenção" }
                        ))
                        .small()
                        .color(theme::muted_color(ui.visuals().dark_mode)),
                    );
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button_enabled(
                        ui,
                        if draft.result.is_some() {
                            format!("{}  Repetir teste", ph::PLAY)
                        } else {
                            format!("{}  Iniciar teste", ph::PLAY)
                        },
                        BtnKind::Primary,
                        !draft.loading,
                    )
                    .clicked()
                    {
                        let options = draft.options();
                        draft.loading = true;
                        draft.error = None;
                        draft.result = None;
                        actions.push(UiAction::RunSpeedTest {
                            remote: draft.remote.clone(),
                            options,
                        });
                    }
                    if button(ui, "Fechar", BtnKind::Secondary).clicked() && !draft.loading {
                        open = false;
                    }
                });
            },
        );
        if !open_win && !draft.loading {
            open = false;
        }
        if !open {
            vm.speed_test_modal = None;
        }
    }

    // ------------------------------------------------------------------
    // Cloud limits catalog modal
    // ------------------------------------------------------------------
    if vm.cloud_limits_open {
        let mut open = true;
        let mut open_win = true;
        modal(
            ctx,
            "cloud-limits",
            "Catálogo de limites por ficheiro",
            520.0,
            Some(&mut open_win),
            |ui| {
                ui.label(
                    RichText::new(
                        "Limites seguros usados pelo Rdrive para respeitar cada nuvem. Ficheiros maiores são divididos automaticamente em partes + manifesto nas transferências; a sincronização avisa e não tenta exceder o limite.",
                    )
                    .small()
                    .color(theme::muted_color(ui.visuals().dark_mode)),
                );
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .id_salt("cloud-limits-scroll")
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for info in rdrive_core::cloud_limits_catalog() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&info.label).strong());
                                ui.label(
                                    RichText::new(format!("— {}", info.max_file_label))
                                        .color(theme::accent())
                                        .strong(),
                                );
                            });
                            ui.label(
                                RichText::new(info.notes)
                                    .small()
                                    .color(theme::muted_color(ui.visuals().dark_mode)),
                            );
                            ui.add_space(6.0);
                        }
                    });
                ui.add_space(4.0);
                if button(ui, "Fechar", BtnKind::Secondary).clicked() {
                    open = false;
                }
            },
        );
        if !open_win {
            open = false;
        }
        if !open {
            vm.cloud_limits_open = false;
        }
    }

    // ------------------------------------------------------------------
    // Confirm delete sync pair
    // ------------------------------------------------------------------
    if let Some(pair_id) = vm.confirm_delete_sync.clone() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        let name = vm
            .sync_pairs
            .iter()
            .find(|v| v.pair.id == pair_id)
            .map(|v| v.pair.name.clone())
            .unwrap_or_else(|| pair_id.clone());
        modal(
            ctx,
            "delete-sync",
            "Remover sincronização",
            400.0,
            Some(&mut open_win),
            |ui| {
                ui.label(format!(
                    "Remover a sincronização '{}'? Os ficheiros locais e na nuvem não são apagados, mas deixam de ser sincronizados automaticamente.",
                    name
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
            },
        );
        if !open_win {
            open = false;
        }
        if confirm {
            actions.push(UiAction::DeleteSyncPair { pair_id });
            vm.confirm_delete_sync = None;
        } else if !open {
            vm.confirm_delete_sync = None;
        }
    }

    // ------------------------------------------------------------------
    // Confirm restore sync snapshot
    // ------------------------------------------------------------------
    if let Some((pair_id, snapshot_id)) = vm.confirm_restore_sync.clone() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        modal(
            ctx,
            "restore-sync",
            "Restaurar versão",
            440.0,
            Some(&mut open_win),
            |ui| {
                ui.label(format!(
                    "Restaurar a versão '{}' na pasta local e na pasta da nuvem? As alterações mais recentes continuam preservadas no histórico de objetos/versões.",
                    snapshot_id
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if button(
                        ui,
                        format!("{}  Restaurar", ph::ARROW_CLOCKWISE),
                        BtnKind::Primary,
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                    if button(ui, "Cancelar", BtnKind::Secondary).clicked() {
                        open = false;
                    }
                });
            },
        );
        if !open_win {
            open = false;
        }
        if confirm {
            actions.push(UiAction::RestoreSyncSnapshot {
                pair_id,
                snapshot_id,
            });
            vm.confirm_restore_sync = None;
        } else if !open {
            vm.confirm_restore_sync = None;
        }
    }

    // ------------------------------------------------------------------
    // Confirm empty trash
    // ------------------------------------------------------------------
    if let Some(remote) = vm.confirm_empty_trash.clone() {
        let mut open = true;
        let mut open_win = true;
        let mut confirm = false;
        modal(ctx, "empty-trash", "Esvaziar lixeira", 390.0, Some(&mut open_win), |ui| {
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
        modal(
            ctx,
            "move-copy",
            if draft.is_dir {
                "Mover / Copiar pasta"
            } else {
                "Mover / Copiar ficheiro"
            },
            400.0,
            Some(&mut open_win),
            |ui| {
            ui.set_max_width(400.0);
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
        modal(
            ctx,
            "preview",
            format!("Pré-visualizar — {}", draft.name),
            660.0,
            Some(&mut open),
            |ui| {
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
                                .id_salt("preview-text-scroll")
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
        modal(
            ctx,
            "share-link",
            "Link de partilha",
            430.0,
            Some(&mut open),
            |ui| {
                ui.set_max_width(430.0);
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
    let about_data = vm
        .about_modal
        .as_ref()
        .map(|m| (m.remote.clone(), m.loading, m.about.clone(), m.provenance));
    if let Some((remote, about_loading, about, provenance)) = about_data {
        let mut open = true;
        let storage_view = vm.storage_view.clone();
        let vfs_usage = vm
            .cache
            .vfs
            .remotes
            .iter()
            .find(|r| r.remote == remote)
            .cloned();
        let mut pending_nav: Option<Vec<String>> = None;
        let mut refresh_force = false;

        modal(
            ctx,
            "about-storage",
            format!("Armazenamento — {remote}"),
            530.0,
            Some(&mut open),
            |ui| {
                ui.set_max_width(530.0);
                if about_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("A consultar armazenamento...");
                    });
                }
                if let Some(about) = &about {
                    ui.horizontal_wrapped(|ui| {
                        let fmt = |v: Option<i64>| {
                            v.map(|v| format_bytes(v.max(0) as u64))
                                .unwrap_or_else(|| "—".to_string())
                        };
                        ui.label(RichText::new(format!("Total: {}", fmt(about.total))).strong());
                        ui.label("·");
                        ui.label(RichText::new(format!("Usado: {}", fmt(about.used))).strong());
                        ui.label("·");
                        ui.label(format!("Livre: {}", fmt(about.free)));
                    });
                    if let Some(total) = about.total.filter(|t| *t > 0) {
                        let frac = (about.used.unwrap_or(0).max(0) as f32 / total as f32)
                            .clamp(0.0, 1.0);
                        ui.add(egui::ProgressBar::new(frac).show_percentage());
                    }
                    if let Some(prov) = provenance {
                        ui.label(
                            RichText::new(format!("Origem: {}", prov.label()))
                                .small()
                                .color(theme::muted_color(dark)),
                        );
                    }
                }
                if let Some(u) = &vfs_usage {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(ph::DATABASE)
                                .size(13.0)
                                .color(theme::muted_color(dark)),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Cache local (VFS): {} em {} ficheiro(s)",
                                format_bytes(u.bytes),
                                u.files
                            ))
                            .small()
                            .color(theme::muted_color(dark)),
                        );
                    });
                }

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("O que está a ocupar espaço").strong().size(14.0));
                    if button(
                        ui,
                        format!("{}  Atualizar", ph::ARROW_CLOCKWISE),
                        BtnKind::Secondary,
                    )
                    .clicked()
                    {
                        refresh_force = true;
                    }
                    if storage_view.loading {
                        ui.spinner();
                        ui.label(
                            RichText::new("A calcular tamanhos...")
                                .small()
                                .color(theme::muted_color(dark)),
                        );
                    }
                });
                ui.label(
                    RichText::new("Tamanhos das pastas calculados progressivamente e guardados em cache (10 min); os marcados com «cache» vieram da cache. Clique numa pasta para entrar.")
                        .small()
                        .color(theme::muted_color(dark)),
                );
                ui.add_space(2.0);

                // Breadcrumb
                ui.horizontal_wrapped(|ui| {
                    if button_enabled(
                        ui,
                        format!("{}  Subir", ph::ARROW_UP),
                        BtnKind::Secondary,
                        !storage_view.path.is_empty(),
                    )
                    .clicked()
                    {
                        let mut p = storage_view.path.clone();
                        p.pop();
                        pending_nav = Some(p);
                    }
                    if ui
                        .selectable_label(
                            storage_view.path.is_empty(),
                            format!("{remote}:"),
                        )
                        .clicked()
                    {
                        pending_nav = Some(Vec::new());
                    }
                    for (i, seg) in storage_view.path.iter().enumerate() {
                        ui.label(RichText::new("/").color(theme::muted_color(dark)));
                        let last = i + 1 == storage_view.path.len();
                        if ui.selectable_label(last, seg).clicked() && !last {
                            pending_nav = Some(storage_view.path[..=i].to_vec());
                        }
                    }
                });

                if let Some(err) = &storage_view.error {
                    ui.label(
                        RichText::new(format!("Erro: {err}")).color(theme::danger_color(dark)),
                    );
                }

                let mut items = storage_view.items.clone();
                items.sort_by(|a, b| {
                    b.bytes
                        .unwrap_or(0)
                        .cmp(&a.bytes.unwrap_or(0))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
                let used_bytes = about
                    .as_ref()
                    .and_then(|a| a.used)
                    .filter(|u| *u > 0)
                    .map(|u| u as f64)
                    .unwrap_or_else(|| {
                        items
                            .iter()
                            .filter_map(|i| i.bytes)
                            .map(|b| b as f64)
                            .sum::<f64>()
                            .max(1.0)
                    });

                ui.add_space(2.0);
                if items.is_empty() && !storage_view.loading && storage_view.error.is_none() {
                    ui.label(
                        RichText::new("Sem itens para analisar nesta pasta.")
                            .small()
                            .color(theme::muted_color(dark)),
                    );
                }
                egui::ScrollArea::vertical()
                    .id_salt("storage-breakdown-scroll")
                    .max_height(270.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for item in items {
                            let name_text = truncate_to_width(ui, &item.name, 13.0, 300.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(if item.is_dir {
                                        ph::FOLDER
                                    } else {
                                        ph::FILE
                                    })
                                    .size(15.0)
                                    .color(if item.is_dir {
                                        theme::accent()
                                    } else {
                                        theme::muted_color(dark)
                                    }),
                                );
                                if item.is_dir {
                                    if ui
                                        .selectable_label(false, name_text)
                                        .on_hover_text("Abrir pasta")
                                        .clicked()
                                    {
                                        let mut p = storage_view.path.clone();
                                        p.push(item.name.clone());
                                        pending_nav = Some(p);
                                    }
                                } else {
                                    ui.label(name_text);
                                }
                                if item.from_cache && !item.pending {
                                    ui.label(
                                        RichText::new(format!("{} cache", ph::DATABASE))
                                            .size(10.5)
                                            .color(theme::muted_color(dark)),
                                    )
                                    .on_hover_text("Tamanho obtido da cache de metadados");
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if item.pending {
                                            ui.spinner();
                                            ui.label(
                                                RichText::new("a calcular...")
                                                    .small()
                                                    .color(theme::muted_color(dark)),
                                            );
                                        } else if let Some(bytes) = item.bytes {
                                            let pct = (bytes as f64 / used_bytes * 100.0)
                                                .clamp(0.0, 100.0);
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {:.1}%",
                                                    format_bytes(bytes),
                                                    pct
                                                ))
                                                .small(),
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new("—")
                                                    .small()
                                                    .color(theme::muted_color(dark)),
                                            );
                                        }
                                    },
                                );
                            });
                            if let Some(bytes) = item.bytes {
                                let frac = (bytes as f64 / used_bytes).clamp(0.0, 1.0) as f32;
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .desired_height(6.0)
                                        .desired_width(ui.available_width()),
                                );
                            }
                            ui.add_space(3.0);
                        }
                    });
            },
        );
        if let Some(path) = pending_nav {
            if let Some(action) = vm.navigate_storage(path, false) {
                actions.push(action);
            }
        } else if refresh_force {
            if let Some(action) = vm.navigate_storage(storage_view.path.clone(), true) {
                actions.push(action);
            }
        }
        if !open {
            close_about = true;
        }
    }
    if close_about {
        vm.about_modal = None;
    }
}

// ---------------------------------------------------------------------------
// Custom modal window with animated close button
// ---------------------------------------------------------------------------

fn modal_close_button_clicked(ui: &mut egui::Ui, id: egui::Id) -> bool {
    let size = 26.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let dark = ui.visuals().dark_mode;
        let hovered = response.hovered();
        // X is symmetric under a 90° turn: it visibly spins on hover and
        // spins back smoothly when the pointer leaves.
        let target = if hovered {
            std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        let angle = ui.ctx().animate_value_with_time(id, target, 0.22);
        if (angle - target).abs() > 0.001 {
            ui.ctx().request_repaint();
        }
        let pressed = response.is_pointer_button_down_on();
        let bg = if pressed {
            if dark {
                egui::Color32::from_rgb(48, 58, 82)
            } else {
                egui::Color32::from_rgb(216, 228, 248)
            }
        } else if hovered {
            if dark {
                egui::Color32::from_rgb(50, 55, 68)
            } else {
                egui::Color32::from_rgb(232, 236, 244)
            }
        } else {
            egui::Color32::TRANSPARENT
        };
        let fg = if pressed {
            theme::accent()
        } else if hovered {
            ui.visuals().text_color()
        } else {
            theme::muted_color(dark)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, egui::CornerRadius::same(7), bg);
        let c = rect.center();
        let half = 4.7_f32;
        let (s, co) = angle.sin_cos();
        let rot = |dx: f32, dy: f32| {
            egui::pos2(c.x + dx * co - dy * s, c.y + dx * s + dy * co)
        };
        let stroke = egui::Stroke::new(1.7_f32, fg);
        painter.line_segment([rot(-half, -half), rot(half, half)], stroke);
        painter.line_segment([rot(-half, half), rot(half, -half)], stroke);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub(crate) fn modal(
    ctx: &egui::Context,
    id: &str,
    title: impl Into<String>,
    width: f32,
    mut open: Option<&mut bool>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let title = title.into();
    let style = ctx.style();
    let fill = style.visuals.window_fill;
    let stroke = style.visuals.window_stroke;
    let shadow = style.visuals.window_shadow;
    let screen_center = ctx.screen_rect().center();

    egui::Area::new(egui::Id::new(("rdrive-modal", id)))
        .order(egui::Order::Middle)
        .movable(true)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(screen_center)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fill)
                .stroke(stroke)
                .shadow(shadow)
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).strong().size(15.0));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if open.is_some()
                                    && modal_close_button_clicked(
                                        ui,
                                        egui::Id::new(("rdrive-modal-close", id)),
                                    )
                                {
                                    if let Some(flag) = open.as_deref_mut() {
                                        *flag = false;
                                    }
                                }
                            },
                        );
                    });
                    ui.add_space(1.0);
                    ui.separator();
                    ui.add_space(3.0);
                    add_contents(ui);
                });
        });
}

// ---------------------------------------------------------------------------
// Custom provider dropdown (with embedded search and bounded width)
// ---------------------------------------------------------------------------

const PROVIDER_FIELD_WIDTH: f32 = 220.0;

fn truncate_to_width(ui: &egui::Ui, text: &str, size: f32, max_w: f32) -> String {
    let font = egui::FontId::proportional(size);
    let measure = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_string(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    if measure(text) <= max_w {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate = format!("{}…", chars.iter().collect::<String>());
        if measure(&candidate) <= max_w {
            return candidate;
        }
    }
    "…".to_string()
}

fn provider_dropdown_button(
    ui: &mut egui::Ui,
    provider_id: &str,
    label: &str,
    is_open: bool,
    enabled: bool,
) -> egui::Response {
    let desired = egui::vec2(PROVIDER_FIELD_WIDTH, 30.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired, sense);

    if ui.is_rect_visible(rect) {
        let (bg, stroke, text_color) = if !enabled {
            (
                ui.visuals().extreme_bg_color,
                ui.visuals().widgets.inactive.bg_stroke,
                theme::muted_color(ui.visuals().dark_mode),
            )
        } else if is_open {
            let v = &ui.visuals().widgets.open;
            (v.weak_bg_fill, v.bg_stroke, v.text_color())
        } else {
            let v = ui.style().interact(&response);
            (v.weak_bg_fill, v.bg_stroke, v.text_color())
        };

        let painter = ui.painter();
        painter.rect(
            rect,
            egui::CornerRadius::same(8),
            bg,
            stroke,
            egui::StrokeKind::Inside,
        );

        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 9.0, rect.center().y - 9.0),
            egui::vec2(18.0, 18.0),
        );
        if let Some(tex) = provider_icon_texture(ui.ctx(), provider_id) {
            painter.image(
                tex.id(),
                icon_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else {
            painter.text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                provider_fallback_icon(provider_id),
                egui::FontId::proportional(15.0),
                theme::accent(),
            );
        }

        let caret = if is_open {
            ph::CARET_UP
        } else {
            ph::CARET_DOWN
        };
        painter.text(
            egui::pos2(rect.right() - 9.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            caret,
            egui::FontId::proportional(12.0),
            text_color,
        );

        let text_x = rect.left() + 9.0 + 18.0 + 7.0;
        let max_w = rect.right() - 9.0 - 14.0 - 6.0 - text_x;
        let shown = truncate_to_width(ui, label, 13.0, max_w);
        painter.text(
            egui::pos2(text_x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            shown,
            egui::FontId::proportional(13.0),
            text_color,
        );
    }

    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn provider_option_row(
    ui: &mut egui::Ui,
    provider: &rdrive_core::CloudProvider,
    current: &str,
    max_text_w: f32,
) -> bool {
    let mut picked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if provider_icon(ui, &provider.id, 18.0)
            .interact(egui::Sense::click())
            .clicked()
        {
            picked = true;
        }
        let label = truncate_to_width(ui, &provider.label, 13.0, max_text_w);
        if ui
            .selectable_label(current == provider.id, label)
            .on_hover_text(&provider.label)
            .clicked()
        {
            picked = true;
        }
    });
    picked
}

fn draw_provider_popup(
    ctx: &egui::Context,
    draft: &mut crate::viewmodel::NewCloudDraft,
    providers: &[rdrive_core::CloudProvider],
    anchor: egui::Rect,
    just_opened: bool,
) {
    let width = anchor.width().max(PROVIDER_FIELD_WIDTH);
    let content_width = width - 16.0; // popup frame horizontal margins
    let text_max_w = content_width - 18.0 - 6.0 - 18.0;
    let current = draft.provider.clone();
    let mut chosen: Option<String> = None;

    let area = egui::Area::new(egui::Id::new("rdrive-provider-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(anchor.left(), anchor.bottom() + 4.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(content_width);
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);

                let search = ui.add(
                    egui::TextEdit::singleline(&mut draft.provider_filter)
                        .hint_text("Pesquisar provedor...")
                        .desired_width(f32::INFINITY),
                );
                if just_opened {
                    search.request_focus();
                }
                ui.add_space(2.0);

                let filter = draft.provider_filter.trim().to_lowercase();
                let matches = |p: &rdrive_core::CloudProvider| {
                    filter.is_empty()
                        || p.label.to_lowercase().contains(&filter)
                        || p.id.to_lowercase().contains(&filter)
                };
                let dark = ui.visuals().dark_mode;
                let muted = theme::muted_color(dark);

                egui::ScrollArea::vertical()
                    .id_salt("provider-popup-scroll")
                    .max_height(250.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let oauth: Vec<&rdrive_core::CloudProvider> =
                            providers.iter().filter(|p| p.oauth && matches(p)).collect();
                        let other: Vec<&rdrive_core::CloudProvider> = providers
                            .iter()
                            .filter(|p| !p.oauth && matches(p))
                            .collect();
                        if oauth.is_empty() && other.is_empty() {
                            ui.label(
                                RichText::new("Nenhum provedor encontrado.")
                                    .small()
                                    .color(muted),
                            );
                        }
                        if !oauth.is_empty() {
                            ui.label(
                                RichText::new("Login no navegador (OAuth)")
                                    .small()
                                    .strong()
                                    .color(muted),
                            );
                            for p in oauth {
                                if provider_option_row(ui, p, &current, text_max_w) {
                                    chosen = Some(p.id.clone());
                                }
                            }
                        }
                        if !other.is_empty() {
                            if chosen.is_none() {
                                ui.separator();
                            }
                            ui.label(
                                RichText::new("Outros provedores rclone")
                                    .small()
                                    .strong()
                                    .color(muted),
                            );
                            for p in other {
                                if provider_option_row(ui, p, &current, text_max_w) {
                                    chosen = Some(p.id.clone());
                                }
                            }
                        }
                    });
            });
        });

    let popup_rect = area.response.rect;
    if let Some(id) = chosen {
        draft.provider = id;
        draft.provider_open = false;
        draft.provider_filter.clear();
        return;
    }
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let pointer = ctx.input(|i| i.pointer.interact_pos());
    let clicked_outside = ctx.input(|i| i.pointer.any_click())
        && pointer.is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p));
    if escape || clicked_outside {
        draft.provider_open = false;
        draft.provider_filter.clear();
    }
}

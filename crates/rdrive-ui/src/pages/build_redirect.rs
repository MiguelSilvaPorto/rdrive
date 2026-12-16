//! UI for the "compile locally, edit in the cloud" feature: the pop-up shown
//! when a build is detected inside a mounted drive, and its settings card.

use super::modals::modal;
use crate::theme;
use crate::viewmodel::ViewModel;
use crate::widgets::{button, button_enabled, card, icon_button, BtnKind};
use eframe::egui::{self, RichText};
use egui_phosphor::regular as ph;
use rdrive_core::{project_key, ArtifactKind, UiAction};

fn explanation(kind: ArtifactKind) -> &'static str {
    match kind {
        ArtifactKind::CargoTarget => {
            "Compilar direto na nuvem é muito lento: a pasta 'target' tem milhares de \
             arquivos pequenos, cada um precisa ser enviado/baixado e o limite de requisições \
             do provedor trava tudo. O Rdrive pode manter só o 'target' no seu SSD/HD \
             (via .cargo/config.toml) enquanto o código continua na nuvem — você compila, \
             recompila e testa normalmente."
        }
        ArtifactKind::NodeModules => {
            "Instalar dependências direto na nuvem é muito lento: 'node_modules' tem \
             dezenas de milhares de arquivos pequenos. O Rdrive pode manter só o \
             'node_modules' no seu SSD/HD (por link de pasta) enquanto o código continua na nuvem."
        }
    }
}

fn pick_folder(current: &str) -> Option<String> {
    let mut dialog = rfd::FileDialog::new();
    if std::path::Path::new(current).is_dir() {
        dialog = dialog.set_directory(current);
    }
    dialog.pick_folder().map(|f| f.to_string_lossy().to_string())
}

/// Pop-up for the first queued detection.
pub fn draw_prompt(ctx: &egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    if vm.build_prompts.is_empty() {
        return;
    }
    let dark = ctx.style().visuals.dark_mode;
    let extra = vm.build_prompts.len() - 1;
    let mut dismiss = false;
    let mut never = false;
    let mut apply: Option<(String, ArtifactKind, String)> = None;
    let mut open_win = true;
    {
        let draft = &mut vm.build_prompts[0];
        let kind = draft.prompt.kind;
        modal(
            ctx,
            "build-redirect",
            "Compilação na nuvem detectada",
            460.0,
            Some(&mut open_win),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(ph::WARNING).size(18.0).color(theme::warn_color(dark)));
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "'{}' está rodando dentro de um drive montado.",
                                draft.prompt.trigger
                            ))
                            .strong(),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(4.0);
                ui.add(egui::Label::new(explanation(kind)).wrap());
                ui.add_space(8.0);
                ui.label(RichText::new("Projeto").small().color(theme::muted_color(dark)));
                ui.add(egui::Label::new(RichText::new(&draft.prompt.project_path).monospace()).wrap());
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Guardar {} em (disco local)", kind.dir_name()))
                        .small()
                        .color(theme::muted_color(dark)),
                );
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 40.0).max(120.0);
                    ui.add_sized([w, 24.0], egui::TextEdit::singleline(&mut draft.target_dir));
                    if icon_button(ui, ph::FOLDER_OPEN, "Escolher outra pasta...", BtnKind::Secondary)
                        .clicked()
                    {
                        if let Some(p) = pick_folder(&draft.target_dir) {
                            draft.target_dir = p;
                        }
                    }
                });
                ui.add_space(6.0);
                if extra > 0 {
                    ui.label(
                        RichText::new(format!("Mais {extra} projeto(s) aguardando."))
                            .small()
                            .color(theme::muted_color(dark)),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    let ok = !draft.busy && !draft.target_dir.trim().is_empty();
                    let label = if draft.busy {
                        "Aplicando...".to_string()
                    } else {
                        format!("{}  Compilar no disco local", ph::HARD_DRIVE)
                    };
                    if button_enabled(ui, label, BtnKind::Primary, ok).clicked() {
                        draft.busy = true;
                        apply = Some((
                            draft.prompt.project_path.clone(),
                            kind,
                            draft.target_dir.trim().to_string(),
                        ));
                    }
                    if button(ui, "Agora não", BtnKind::Secondary).clicked() {
                        dismiss = true;
                    }
                    if button(ui, "Nunca para este projeto", BtnKind::Ghost).clicked() {
                        never = true;
                    }
                });
            },
        );
    }
    if !open_win {
        dismiss = true;
    }
    if let Some((project_path, kind, target_dir)) = apply {
        actions.push(UiAction::ApplyBuildRedirect {
            project_path,
            kind,
            target_dir,
        });
    } else if never {
        let d = vm.build_prompts.remove(0);
        vm.settings
            .build_redirect
            .ignored
            .push(project_key(&d.prompt.project_path, d.prompt.kind));
        actions.push(UiAction::SaveSettings {
            settings: vm.settings.clone(),
        });
    } else if dismiss {
        vm.build_prompts.remove(0);
    }
}

/// Settings → "Compilação em nuvem".
pub fn draw_settings_card(ui: &mut egui::Ui, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    let dark = ui.visuals().dark_mode;
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Compilação em nuvem").strong().size(15.0));
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Detecta cargo/npm rodando num drive montado e oferece manter 'target' e \
                     'node_modules' num disco local, deixando só o código na nuvem.",
                )
                .small()
                .color(theme::muted_color(dark)),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut vm.settings.build_redirect.enabled,
                "Avisar quando uma compilação for feita na nuvem",
            )
            .changed()
        {
            actions.push(UiAction::SaveSettings {
                settings: vm.settings.clone(),
            });
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new("Pasta local padrão dos artefatos")
                .small()
                .color(theme::muted_color(dark)),
        );
        let mut text = vm.settings.build_redirect.base_dir.clone().unwrap_or_default();
        let mut changed = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 40.0).max(120.0);
            let edit = ui.add_sized(
                [w, 24.0],
                egui::TextEdit::singleline(&mut text).hint_text("Automático (AppData local do Rdrive)"),
            );
            changed |= edit.lost_focus() && edit.changed();
            if icon_button(ui, ph::FOLDER_OPEN, "Escolher pasta...", BtnKind::Secondary).clicked() {
                if let Some(p) = pick_folder(&text) {
                    text = p;
                    changed = true;
                }
            }
        });
        if changed || text != vm.settings.build_redirect.base_dir.clone().unwrap_or_default() {
            let t = text.trim();
            vm.settings.build_redirect.base_dir = (!t.is_empty()).then(|| t.to_string());
            if changed {
                actions.push(UiAction::SaveSettings {
                    settings: vm.settings.clone(),
                });
            }
        }

        if !vm.settings.build_redirect.redirects.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Projetos redirecionados").small().strong());
            let records = vm.settings.build_redirect.redirects.clone();
            for r in records {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(r.kind.label()).small().color(theme::muted_color(dark)));
                    ui.label(RichText::new(&r.project_path).small().monospace());
                    ui.label(RichText::new(format!("→ {}", r.target_dir)).small().color(theme::muted_color(dark)));
                    if button(ui, "Desfazer", BtnKind::Ghost).clicked() {
                        actions.push(UiAction::RemoveBuildRedirect {
                            project_path: r.project_path.clone(),
                            kind: r.kind,
                        });
                    }
                });
            }
        }
        if !vm.settings.build_redirect.ignored.is_empty()
            && button(ui, "Voltar a perguntar para projetos ignorados", BtnKind::Ghost).clicked()
        {
            vm.settings.build_redirect.ignored.clear();
            actions.push(UiAction::SaveSettings {
                settings: vm.settings.clone(),
            });
        }
    });
}

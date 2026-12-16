//! UI for the "compile locally, edit in the cloud" feature: the pop-up shown
//! when a build is detected inside a mounted drive, and its settings card.

use super::modals::modal;
use crate::theme;
use crate::viewmodel::{BuildPromptDraft, ViewModel};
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
             dezenas de milhares de arquivos pequenos. Opção 1: manter só o 'node_modules' \
             no seu SSD/HD por link de pasta (drives como o WinFsp costumam recusar links). \
             Opção 2 (funciona sempre): trabalhar numa cópia local do projeto, sem \
             node_modules na nuvem; o Rdrive a sincroniza de volta para a nuvem."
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

enum PromptOutcome {
    None,
    Apply,
    LocalCopy,
    Dismiss,
    Never,
}

/// Contents of the pop-up (shared by the native window and the in-app fallback).
fn prompt_contents(ui: &mut egui::Ui, draft: &mut BuildPromptDraft, extra: usize) -> PromptOutcome {
    let dark = ui.visuals().dark_mode;
    let kind = draft.prompt.kind;
    let mut outcome = PromptOutcome::None;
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
        if icon_button(ui, ph::FOLDER_OPEN, "Escolher outra pasta...", BtnKind::Secondary).clicked()
        {
            if let Some(p) = pick_folder(&draft.target_dir) {
                draft.target_dir = p;
            }
        }
    });
    if kind == ArtifactKind::NodeModules {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Ou trabalhe numa cópia local (sincroniza de volta para a nuvem)")
                .small()
                .color(theme::muted_color(dark)),
        );
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 40.0).max(120.0);
            ui.add_sized([w, 24.0], egui::TextEdit::singleline(&mut draft.workspace_dir));
            if icon_button(ui, ph::FOLDER_OPEN, "Escolher pasta da cópia...", BtnKind::Secondary)
                .clicked()
            {
                if let Some(p) = pick_folder(&draft.workspace_dir) {
                    draft.workspace_dir = p;
                }
            }
        });
    }
    ui.add_space(6.0);
    if let Some(err) = &draft.error {
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}  {err}", ph::WARNING)).color(theme::danger_color(dark)),
            )
            .wrap(),
        );
        ui.add_space(6.0);
    }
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
            outcome = PromptOutcome::Apply;
        }
        if kind == ArtifactKind::NodeModules {
            let ok = !draft.busy && !draft.workspace_dir.trim().is_empty();
            if button_enabled(
                ui,
                format!("{}  Criar cópia local", ph::COPY),
                BtnKind::Secondary,
                ok,
            )
            .clicked()
            {
                outcome = PromptOutcome::LocalCopy;
            }
        }
        if button(ui, "Agora não", BtnKind::Secondary).clicked() {
            outcome = PromptOutcome::Dismiss;
        }
        if button(ui, "Nunca para este projeto", BtnKind::Ghost).clicked() {
            outcome = PromptOutcome::Never;
        }
    });
    outcome
}

/// Pop-up for the first queued detection. Shown as its own always-on-top
/// operating-system window, so it is visible even when Rdrive is in the tray.
pub fn draw_prompt(ctx: &egui::Context, vm: &mut ViewModel, actions: &mut Vec<UiAction>) {
    if vm.build_prompts.is_empty() {
        return;
    }
    let extra = vm.build_prompts.len() - 1;
    let mut outcome = PromptOutcome::None;
    let mut closed = false;
    {
        let draft = &mut vm.build_prompts[0];
        let builder = egui::ViewportBuilder::default()
            .with_title("Rdrive — Compilação na nuvem detectada")
            .with_inner_size([500.0, 470.0])
            .with_min_inner_size([420.0, 420.0])
            .with_always_on_top()
            .with_minimize_button(false)
            .with_maximize_button(false);
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("rdrive-build-redirect"),
            builder,
            |ctx, class| {
                if class == egui::ViewportClass::Embedded {
                    // Backend without multi-window support: in-app dialog.
                    let mut open = true;
                    modal(ctx, "build-redirect", "Compilação na nuvem detectada", 460.0, Some(&mut open), |ui| {
                        outcome = prompt_contents(ui, draft, extra);
                    });
                    closed = !open;
                } else {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        outcome = prompt_contents(ui, draft, extra);
                    });
                    closed = ctx.input(|i| i.viewport().close_requested());
                }
            },
        );
    }
    if closed && matches!(outcome, PromptOutcome::None) {
        outcome = PromptOutcome::Dismiss;
    }
    match outcome {
        PromptOutcome::None => {}
        PromptOutcome::Apply => {
            let d = &mut vm.build_prompts[0];
            d.busy = true;
            d.error = None;
            actions.push(UiAction::ApplyBuildRedirect {
                project_path: d.prompt.project_path.clone(),
                kind: d.prompt.kind,
                target_dir: d.target_dir.trim().to_string(),
            });
        }
        PromptOutcome::LocalCopy => {
            let d = &mut vm.build_prompts[0];
            d.busy = true;
            d.error = None;
            actions.push(UiAction::CreateLocalWorkspace {
                project_path: d.prompt.project_path.clone(),
                kind: d.prompt.kind,
                local_dir: d.workspace_dir.trim().to_string(),
            });
        }
        PromptOutcome::Never => {
            let d = vm.build_prompts.remove(0);
            vm.settings
                .build_redirect
                .ignored
                .push(project_key(&d.prompt.project_path, d.prompt.kind));
            actions.push(UiAction::SaveSettings {
                settings: vm.settings.clone(),
            });
        }
        PromptOutcome::Dismiss => {
            vm.build_prompts.remove(0);
        }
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
                    if r.local_copy {
                        // The sync pair lives in the Sincronização page.
                        if button(ui, "Remover da lista", BtnKind::Ghost).clicked() {
                            vm.settings.build_redirect.redirects.retain(|x| x != &r);
                            actions.push(UiAction::SaveSettings {
                                settings: vm.settings.clone(),
                            });
                        }
                    } else if button(ui, "Desfazer", BtnKind::Ghost).clicked() {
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

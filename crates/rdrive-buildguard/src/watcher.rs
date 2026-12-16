use crate::redirect::{is_redirected, suggested_target_dir, suggested_workspace_dir};
use rdrive_core::{
    classify_builder, is_under, project_key, ArtifactKind, BackendEvent, BuildRedirectPrompt,
    BuildRedirectSettings,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tokio::sync::mpsc::UnboundedSender;

/// Walks up from `cwd` (never leaving `mount_root`) looking for the project
/// root: the outermost workspace manifest, otherwise the nearest manifest.
pub fn find_project_root(cwd: &Path, kind: ArtifactKind, mount_root: &str) -> Option<PathBuf> {
    let mut nearest: Option<PathBuf> = None;
    for dir in cwd.ancestors() {
        if !is_under(&dir.to_string_lossy(), mount_root) {
            break;
        }
        let manifest = dir.join(kind.marker_file());
        if !manifest.is_file() {
            continue;
        }
        let is_workspace = std::fs::read_to_string(&manifest)
            .map(|c| c.contains(kind.workspace_hint()))
            .unwrap_or(false);
        if is_workspace {
            return Some(dir.components().collect());
        }
        nearest.get_or_insert_with(|| dir.components().collect());
    }
    nearest
}

/// Polls running processes every few seconds. When a build tool whose working
/// directory is inside a cloud mount is found, a prompt event is emitted once
/// per project (per app session) and a desktop notification is shown.
///
/// `mount_roots` returns the current mount points; `settings` the user's
/// build-redirect settings (both are read on every tick so changes apply live).
pub fn spawn_watcher(
    runtime: &tokio::runtime::Runtime,
    tx: UnboundedSender<BackendEvent>,
    mount_roots: impl Fn() -> Vec<String> + Send + 'static,
    settings: impl Fn() -> BuildRedirectSettings + Send + 'static,
    notify: impl Fn(&str, &str) + Send + 'static,
) {
    runtime.spawn(async move {
        let mut sys = System::new();
        let mut prompted: HashSet<String> = HashSet::new();
        let mut ticker = tokio::time::interval(Duration::from_secs(3));
        loop {
            ticker.tick().await;
            let cfg = settings();
            let roots = mount_roots();
            if !cfg.enabled || roots.is_empty() {
                continue;
            }
            sys.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing()
                    .with_cwd(UpdateKind::OnlyIfNotSet)
                    .with_cmd(UpdateKind::OnlyIfNotSet),
            );
            for process in sys.processes().values() {
                let name = process.name().to_string_lossy().to_string();
                let args: Vec<String> = process
                    .cmd()
                    .iter()
                    .skip(1)
                    .map(|a| a.to_string_lossy().to_string())
                    .collect();
                let Some(kind) = classify_builder(&name, &args) else {
                    continue;
                };
                let Some(cwd) = process.cwd() else { continue };
                let cwd_text = cwd.to_string_lossy().to_string();
                let Some(root) = roots.iter().find(|r| is_under(&cwd_text, r)) else {
                    continue;
                };
                let Some(project) = find_project_root(cwd, kind, root) else {
                    continue;
                };
                let project_text = project.to_string_lossy().to_string();
                let key = project_key(&project_text, kind);
                if prompted.contains(&key)
                    || cfg.ignored.contains(&key)
                    || is_redirected(&project, kind)
                {
                    continue;
                }
                prompted.insert(key);
                let suggested = suggested_target_dir(cfg.base_dir.as_deref(), &project_text, kind);
                notify(
                    "Rdrive: compilação na nuvem detectada",
                    &format!(
                        "'{name}' está rodando dentro de um drive montado. Abra o Rdrive para \
                         mover os artefatos para o disco local."
                    ),
                );
                let _ = tx.send(BackendEvent::BuildRedirectPrompt(BuildRedirectPrompt {
                    project_path: project_text.clone(),
                    kind,
                    trigger: name,
                    suggested_dir: suggested.to_string_lossy().to_string(),
                    workspace_dir: (kind == ArtifactKind::NodeModules).then(|| {
                        suggested_workspace_dir(cfg.base_dir.as_deref(), &project_text)
                            .to_string_lossy()
                            .to_string()
                    }),
                }));
            }
        }
    });
}

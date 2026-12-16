use rdrive_core::{project_slug, ArtifactKind};
use std::path::{Path, PathBuf};

/// Marker written next to the redirected `target-dir` so we can undo it.
const MARKER: &str = "# rdrive-redirect";

/// Default local folder for redirected artifacts.
pub fn default_base_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rdrive")
        .join("build-cache")
}

/// `<base>/<project>-<hash>/<target|node_modules>`.
pub fn suggested_target_dir(base: Option<&str>, project: &str, kind: ArtifactKind) -> PathBuf {
    let base = base
        .filter(|b| !b.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_base_dir);
    base.join(project_slug(project)).join(kind.dir_name())
}

/// `<base>/<project>-<hash>/workspace/<original folder name>`.
pub fn suggested_workspace_dir(base: Option<&str>, project: &str) -> PathBuf {
    let base = base
        .filter(|b| !b.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_base_dir);
    let name = Path::new(project.trim_end_matches(['/', '\\']))
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "projeto".into());
    base.join(project_slug(project)).join("workspace").join(name)
}

/// Copies `src` into `dst` (must be absent or empty), skipping any file or
/// folder whose name is in `skip`. Returns the number of files copied.
pub fn copy_project(src: &Path, dst: &Path, skip: &[&str]) -> Result<u64, String> {
    if !src.is_dir() {
        return Err(format!("Projeto não encontrado: {}", src.display()));
    }
    if dst.exists() && std::fs::read_dir(dst).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(format!("A pasta de destino já existe e não está vazia: {}", dst.display()));
    }
    fn walk(src: &Path, dst: &Path, skip: &[&str], n: &mut u64) -> Result<(), String> {
        std::fs::create_dir_all(dst).map_err(|e| format!("Criar '{}': {e}", dst.display()))?;
        for entry in std::fs::read_dir(src).map_err(|e| format!("Ler '{}': {e}", src.display()))? {
            let entry = entry.map_err(|e| format!("Ler '{}': {e}", src.display()))?;
            let name = entry.file_name();
            if skip.iter().any(|s| name.to_string_lossy() == *s) {
                continue;
            }
            let from = entry.path();
            let to = dst.join(&name);
            let ty = entry.file_type().map_err(|e| format!("'{}': {e}", from.display()))?;
            if ty.is_symlink() {
                continue;
            }
            if ty.is_dir() {
                walk(&from, &to, skip, n)?;
            } else {
                std::fs::copy(&from, &to)
                    .map_err(|e| format!("Copiar '{}': {e}", from.display()))?;
                *n += 1;
            }
        }
        Ok(())
    }
    let mut n = 0;
    walk(src, dst, skip, &mut n)?;
    Ok(n)
}

fn cargo_config_path(project: &Path) -> PathBuf {
    project.join(".cargo").join("config.toml")
}

pub fn is_redirected(project: &Path, kind: ArtifactKind) -> bool {
    match kind {
        ArtifactKind::CargoTarget => std::fs::read_to_string(cargo_config_path(project))
            .map(|c| c.contains(MARKER))
            .unwrap_or(false),
        ArtifactKind::NodeModules => std::fs::symlink_metadata(project.join("node_modules"))
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false),
    }
}

/// Redirects the artifact folder of `project` to `target_dir`.
/// Returns a human-readable success message (pt-BR).
pub fn apply_redirect(project: &Path, kind: ArtifactKind, target_dir: &Path) -> Result<String, String> {
    if !project.is_dir() {
        return Err(format!("Projeto não encontrado: {}", project.display()));
    }
    std::fs::create_dir_all(target_dir)
        .map_err(|e| format!("Não foi possível criar '{}': {e}", target_dir.display()))?;
    match kind {
        ArtifactKind::CargoTarget => apply_cargo(project, target_dir),
        ArtifactKind::NodeModules => apply_node(project, target_dir),
    }
}

pub fn remove_redirect(project: &Path, kind: ArtifactKind) -> Result<String, String> {
    match kind {
        ArtifactKind::CargoTarget => remove_cargo(project),
        ArtifactKind::NodeModules => {
            let link = project.join("node_modules");
            if !is_redirected(project, kind) {
                return Err("node_modules não é um link criado pelo Rdrive.".into());
            }
            remove_link(&link).map_err(|e| format!("Falha ao remover o link: {e}"))?;
            Ok("Link de node_modules removido.".into())
        }
    }
}

// --- Cargo -----------------------------------------------------------------

fn toml_path(p: &Path) -> Result<String, String> {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.contains('"') || s.contains('\n') {
        return Err("Caminho inválido (contém aspas ou quebra de linha).".into());
    }
    Ok(s)
}

/// Pure text edit: sets `build.target-dir` (tagged with [`MARKER`]).
pub(crate) fn set_target_dir(existing: &str, dir: &str) -> Result<String, String> {
    let nl = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let entry = format!("target-dir = \"{dir}\" {MARKER}");
    let mut lines: Vec<String> = existing.lines().map(str::to_string).collect();
    let mut section = String::new();
    let mut build_header: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with('[') {
            section = t.to_string();
            if section == "[build]" {
                build_header = Some(i);
            }
        } else if section == "[build]" && t.starts_with("target-dir") {
            if !t.contains(MARKER) {
                return Err(
                    "O projeto já define build.target-dir em .cargo/config.toml. Remova ou ajuste manualmente.".into(),
                );
            }
            lines[i] = entry;
            return Ok(lines.join(nl) + nl);
        }
    }
    match build_header {
        Some(i) => lines.insert(i + 1, entry),
        None => {
            if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[build]".into());
            lines.push(entry);
        }
    }
    Ok(lines.join(nl) + nl)
}

/// Pure text edit: removes our line; `None` when nothing meaningful is left.
pub(crate) fn clear_target_dir(existing: &str) -> Option<String> {
    let nl = if existing.contains("\r\n") { "\r\n" } else { "\n" };
    let kept: Vec<&str> = existing.lines().filter(|l| !l.contains(MARKER)).collect();
    let meaningful = kept
        .iter()
        .any(|l| !l.trim().is_empty() && l.trim() != "[build]");
    meaningful.then(|| kept.join(nl) + nl)
}

fn apply_cargo(project: &Path, target_dir: &Path) -> Result<String, String> {
    let dir = toml_path(target_dir)?;
    let path = cargo_config_path(project);
    let existed = path.exists();
    let current = if existed {
        std::fs::read_to_string(&path).map_err(|e| format!("Ler {}: {e}", path.display()))?
    } else {
        String::new()
    };
    let updated = set_target_dir(&current, &dir)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Criar {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, updated).map_err(|e| format!("Gravar {}: {e}", path.display()))?;

    // Keep the machine-specific path out of the user's git history.
    let mut note = String::new();
    if !existed {
        let exclude = project.join(".git").join("info").join("exclude");
        if project.join(".git").is_dir() {
            let cur = std::fs::read_to_string(&exclude).unwrap_or_default();
            if !cur.lines().any(|l| l.trim() == ".cargo/config.toml") {
                if let Some(p) = exclude.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
                let _ = std::fs::write(&exclude, format!("{cur}{sep}.cargo/config.toml\n"));
                note = " (ignorado pelo git local)".into();
            }
        }
    }
    let stale = if project.join("target").is_dir() {
        " A pasta 'target' antiga na nuvem não é mais usada: pode apagá-la para liberar espaço."
    } else {
        ""
    };
    Ok(format!(
        "Cargo agora compila em {}{note}. Cancele a compilação atual e rode de novo.{stale}",
        target_dir.display()
    ))
}

fn remove_cargo(project: &Path) -> Result<String, String> {
    let path = cargo_config_path(project);
    let current = std::fs::read_to_string(&path)
        .map_err(|_| "Nenhum redirecionamento do Rdrive encontrado neste projeto.".to_string())?;
    if !current.contains(MARKER) {
        return Err("Nenhum redirecionamento do Rdrive encontrado neste projeto.".into());
    }
    match clear_target_dir(&current) {
        Some(text) => std::fs::write(&path, text).map_err(|e| format!("Gravar {}: {e}", path.display()))?,
        None => {
            std::fs::remove_file(&path).map_err(|e| format!("Remover {}: {e}", path.display()))?;
            let _ = std::fs::remove_dir(project.join(".cargo")); // only if empty
        }
    }
    Ok("Redirecionamento removido: o Cargo volta a usar ./target.".into())
}

// --- Node ------------------------------------------------------------------

fn apply_node(project: &Path, target_dir: &Path) -> Result<String, String> {
    let link = project.join("node_modules");
    match std::fs::symlink_metadata(&link) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err("node_modules já é um link. Remova o redirecionamento atual antes.".into())
        }
        Ok(_) => {
            let empty = std::fs::read_dir(&link).map(|mut d| d.next().is_none()).unwrap_or(false);
            if !empty {
                return Err("Já existe uma pasta node_modules na nuvem. Apague-a (ou mova-a) e tente de novo.".into());
            }
            std::fs::remove_dir(&link).map_err(|e| format!("Remover node_modules vazio: {e}"))?;
        }
        Err(_) => {}
    }
    make_dir_link(&link, target_dir).map_err(|e| {
        format!(
            "O drive montado não aceita links de pasta ({e}) — limitação comum do WinFsp. \
             Alternativa: use a Sincronização do Rdrive para manter uma cópia local do \
             projeto e rode o npm nela."
        )
    })?;
    Ok(format!(
        "node_modules agora aponta para {}. Rode o install de novo.",
        target_dir.display()
    ))
}

#[cfg(windows)]
fn make_dir_link(link: &Path, target: &Path) -> std::io::Result<()> {
    // Junctions need no elevated privileges, unlike symlinks.
    let out = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stdout).trim().to_string()
            + &String::from_utf8_lossy(&out.stderr);
        Err(std::io::Error::other(msg.trim().to_string()))
    }
}

#[cfg(not(windows))]
fn make_dir_link(link: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

fn remove_link(link: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::fs::remove_dir(link)
    }
    #[cfg(not(windows))]
    {
        std::fs::remove_file(link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_project_skips_artifacts() {
        let root = std::env::temp_dir().join(format!("rdrive-cp-{}", std::process::id()));
        let (src, dst) = (root.join("src"), root.join("dst"));
        std::fs::create_dir_all(src.join("node_modules/x")).unwrap();
        std::fs::create_dir_all(src.join("lib")).unwrap();
        std::fs::write(src.join("node_modules/x/i.js"), "x").unwrap();
        std::fs::write(src.join("package.json"), "{}").unwrap();
        std::fs::write(src.join("lib/a.js"), "a").unwrap();
        let n = copy_project(&src, &dst, &["node_modules"]).unwrap();
        assert_eq!(n, 2);
        assert!(dst.join("lib/a.js").is_file());
        assert!(!dst.join("node_modules").exists());
        assert!(copy_project(&src, &dst, &["node_modules"]).is_err()); // dst not empty
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn creates_build_section_when_missing() {
        let out = set_target_dir("", "C:/cache/app/target").unwrap();
        assert_eq!(out, format!("[build]\ntarget-dir = \"C:/cache/app/target\" {MARKER}\n"));
        assert_eq!(clear_target_dir(&out), None);
    }

    #[test]
    fn inserts_into_existing_build_and_preserves_rest() {
        let src = "[alias]\nb = \"build\"\n\n[build]\njobs = 4\n";
        let out = set_target_dir(src, "D:/t").unwrap();
        assert!(out.contains("[build]\ntarget-dir = \"D:/t\""));
        assert!(out.contains("jobs = 4"));
        let restored = clear_target_dir(&out).unwrap();
        assert_eq!(restored, src);
    }

    #[test]
    fn replaces_own_entry_but_refuses_foreign_one() {
        let ours = set_target_dir("", "D:/a").unwrap();
        let again = set_target_dir(&ours, "D:/b").unwrap();
        assert_eq!(again.matches("target-dir").count(), 1);
        assert!(again.contains("D:/b"));
        assert!(set_target_dir("[build]\ntarget-dir = \"x\"\n", "D:/b").is_err());
    }

    #[test]
    fn apply_and_remove_roundtrip_on_disk() {
        let root = std::env::temp_dir().join(format!("rdrive-bg-{}", std::process::id()));
        let project = root.join("proj");
        let local = root.join("local").join("target");
        std::fs::create_dir_all(&project).unwrap();
        let msg = apply_redirect(&project, ArtifactKind::CargoTarget, &local).unwrap();
        assert!(msg.contains("Cargo agora compila"));
        assert!(is_redirected(&project, ArtifactKind::CargoTarget));
        assert!(local.is_dir());
        remove_redirect(&project, ArtifactKind::CargoTarget).unwrap();
        assert!(!is_redirected(&project, ArtifactKind::CargoTarget));
        assert!(!project.join(".cargo").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

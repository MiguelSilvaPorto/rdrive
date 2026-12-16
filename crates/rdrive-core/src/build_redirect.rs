//! Build-artifact redirection: pure types and rules (no I/O).
//!
//! Compiling on a cloud mount is painfully slow (thousands of tiny files in
//! `target/` or `node_modules/`). The guard detects a build running inside a
//! mounted drive and proposes to keep only the *artifacts* on a local disk
//! while the sources stay in the cloud.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    /// Rust: `target/` (redirected via `.cargo/config.toml`).
    CargoTarget,
    /// JavaScript: `node_modules/` (redirected via a directory link).
    NodeModules,
}

impl ArtifactKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::CargoTarget => "Rust (target)",
            Self::NodeModules => "Node.js (node_modules)",
        }
    }

    /// Folder name created inside the local build-cache directory.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::CargoTarget => "target",
            Self::NodeModules => "node_modules",
        }
    }

    /// File that identifies a project root of this kind.
    pub fn marker_file(self) -> &'static str {
        match self {
            Self::CargoTarget => "Cargo.toml",
            Self::NodeModules => "package.json",
        }
    }

    /// Text inside the marker file that identifies a *workspace* root.
    pub fn workspace_hint(self) -> &'static str {
        match self {
            Self::CargoTarget => "[workspace]",
            Self::NodeModules => "\"workspaces\"",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectRecord {
    pub project_path: String,
    pub kind: ArtifactKind,
    pub target_dir: String,
    /// `target_dir` is a synced local copy of the project (not a link).
    #[serde(default)]
    pub local_copy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildRedirectSettings {
    /// Watch mounted drives for builds and show the pop-up.
    pub enabled: bool,
    /// Local folder that hosts redirected artifacts (`None` = OS default).
    pub base_dir: Option<String>,
    /// `project_key`s the user chose "never ask again" for.
    pub ignored: Vec<String>,
    /// Redirections created by Rdrive (for the management list).
    pub redirects: Vec<RedirectRecord>,
}

impl Default for BuildRedirectSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            base_dir: None,
            ignored: Vec::new(),
            redirects: Vec::new(),
        }
    }
}

/// Pop-up request: a build was detected inside a cloud mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRedirectPrompt {
    pub project_path: String,
    pub kind: ArtifactKind,
    /// Process that triggered the detection (e.g. `cargo.exe`).
    pub trigger: String,
    pub suggested_dir: String,
    /// Suggested folder for a synced local working copy (Node projects).
    pub workspace_dir: Option<String>,
}

fn normalize(path: &str) -> String {
    let mut s = path.replace('\\', "/").to_lowercase();
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

/// `path` relative to `root` using `/` separators (`None` if not inside).
pub fn relative_to(path: &str, root: &str) -> Option<String> {
    if !is_under(path, root) {
        return None;
    }
    let p = path.replace('\\', "/");
    let r = root.replace('\\', "/");
    let r = r.trim_end_matches('/');
    Some(p[r.len()..].trim_matches('/').to_string())
}

/// Stable identifier for "this kind of artifact in this project".
pub fn project_key(project_path: &str, kind: ArtifactKind) -> String {
    format!("{}::{}", normalize(project_path), kind.dir_name())
}

/// Whether `path` is `root` or lives inside it (case-insensitive, `/` or `\`).
pub fn is_under(path: &str, root: &str) -> bool {
    let (p, r) = (normalize(path), normalize(root));
    if r.is_empty() {
        return false;
    }
    p == r || p.starts_with(&format!("{r}/")) || (r.ends_with('/') && p.starts_with(&r))
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Folder name unique per project: `<name>-<hash8>`.
pub fn project_slug(project_path: &str) -> String {
    let norm = normalize(project_path);
    let name: String = norm
        .rsplit('/')
        .find(|c| !c.is_empty() && !c.ends_with(':'))
        .unwrap_or("projeto")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{name}-{:08x}", fnv1a(&norm) as u32)
}

/// Decides whether a running process is a build/install tool.
/// `name` is the executable name, `args` its arguments.
pub fn classify_builder(name: &str, args: &[String]) -> Option<ArtifactKind> {
    let lower = name.to_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let has = |words: &[&str]| args.iter().any(|a| words.contains(&a.to_lowercase().as_str()));
    match stem {
        "rustc" => Some(ArtifactKind::CargoTarget),
        "cargo" => {
            if has(&["metadata", "locate-project", "version", "fmt", "--version", "-v", "-V"]) {
                None
            } else {
                Some(ArtifactKind::CargoTarget)
            }
        }
        "npm" | "pnpm" | "yarn" | "bun" => {
            has(&["install", "i", "ci", "add", "update", "up", "upgrade"])
                .then_some(ArtifactKind::NodeModules)
        }
        // `npm.cmd` runs `node …/npm-cli.js install`.
        "node" => {
            let is_pm = args.iter().any(|a| {
                let a = a.to_lowercase();
                a.contains("npm-cli") || a.contains("pnpm") || a.contains("yarn")
            });
            (is_pm && has(&["install", "i", "ci", "add", "update", "up", "upgrade"]))
                .then_some(ArtifactKind::NodeModules)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_handles_separators_case_and_drive_roots() {
        assert!(is_under(r"X:\Projetos\app", "x:"));
        assert!(is_under("X:/a/b", r"X:\"));
        assert!(is_under("/mnt/cloud/p", "/mnt/cloud/"));
        assert!(!is_under("/mnt/cloud2/p", "/mnt/cloud"));
        assert!(!is_under("C:/x", ""));
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative_to(r"Y:\proj\app\", "Y:").as_deref(), Some("proj/app"));
        assert_eq!(relative_to("/mnt/c/a/b", "/mnt/c/").as_deref(), Some("a/b"));
        assert_eq!(relative_to("Y:", "Y:").as_deref(), Some(""));
        assert_eq!(relative_to("Z:/a", "Y:"), None);
    }

    #[test]
    fn slug_is_stable_and_unique_per_path() {
        let a = project_slug(r"X:\Projetos\App Rust");
        assert_eq!(a, project_slug("x:/projetos/app rust/"));
        assert!(a.starts_with("app_rust-"));
        assert_ne!(a, project_slug(r"Y:\Projetos\App Rust"));
    }

    #[test]
    fn classifies_builders() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(classify_builder("cargo.exe", &v(&["build"])), Some(ArtifactKind::CargoTarget));
        assert_eq!(classify_builder("cargo.exe", &v(&["metadata"])), None);
        assert_eq!(classify_builder("npm", &v(&["install"])), Some(ArtifactKind::NodeModules));
        assert_eq!(classify_builder("npm", &v(&["run", "dev"])), None);
        assert_eq!(
            classify_builder("node.exe", &v(&["C:/x/npm-cli.js", "ci"])),
            Some(ArtifactKind::NodeModules)
        );
        assert_eq!(classify_builder("notepad.exe", &[]), None);
    }
}

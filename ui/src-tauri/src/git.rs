//! Git status of your recently used repositories, plus the CI result of the
//! current branch when the GitHub CLI (`gh`) is installed and signed in.
//!
//! Repositories are discovered (two levels deep) under the folders in
//! `%APPDATA%\Island\settings.json` → `git_roots`. Defaults: common project
//! folders that exist on this machine.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

const MAX_REPOS: usize = 6;
const CI_REPOS: usize = 3;

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Repo {
    pub name: String,
    pub path: String,
    pub branch: String,
    /// Changed + untracked files.
    pub changes: u32,
    pub ahead: u32,
    pub behind: u32,
    /// "success" | "failure" | "running" | other `gh` conclusions; None = unknown.
    pub ci: Option<String>,
    pub ci_url: Option<String>,
}

#[derive(Deserialize, Default)]
struct Settings {
    #[serde(default)]
    git_roots: Vec<PathBuf>,
}

fn settings_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Island")
            .join("settings.json"),
    )
}

pub fn roots() -> Vec<PathBuf> {
    let configured = settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .map(|s| s.git_roots)
        .unwrap_or_default();
    if !configured.is_empty() {
        return configured;
    }
    let mut out = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in [
            "source\\repos",
            "code",
            "projects",
            "dev",
            "Documents\\GitHub",
        ] {
            out.push(home.join(sub));
        }
    }
    for drive in 'C'..='H' {
        for sub in ["Coding", "Projects", "Dev", "code", "src"] {
            out.push(PathBuf::from(format!("{drive}:\\{sub}")));
        }
    }
    out.into_iter().filter(|p| p.is_dir()).collect()
}

/// Repos up to two levels below the roots, most recently touched first.
pub fn discover(roots: &[PathBuf]) -> Vec<(PathBuf, SystemTime)> {
    let mut found = Vec::new();
    let visit = |dir: &Path, depth: u32, found: &mut Vec<(PathBuf, SystemTime)>| {
        fn walk(dir: &Path, depth: u32, found: &mut Vec<(PathBuf, SystemTime)>) {
            let git = dir.join(".git");
            if git.exists() {
                let t = std::fs::metadata(git.join("index"))
                    .or_else(|_| std::fs::metadata(&git))
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((dir.to_path_buf(), t));
                return;
            }
            if depth == 0 {
                return;
            }
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for e in rd.flatten() {
                let name = e.file_name();
                let n = name.to_string_lossy();
                if n.starts_with('.') || n == "node_modules" || n == "target" {
                    continue;
                }
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    walk(&e.path(), depth - 1, found);
                }
            }
        }
        walk(dir, depth, found);
    };
    for r in roots {
        visit(r, 2, &mut found);
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.1));
    found.dedup_by(|a, b| a.0 == b.0);
    found
}

fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// Parse `git status --porcelain=v2 --branch`.
pub fn parse_status(out: &str) -> (String, u32, u32, u32) {
    let (mut branch, mut ahead, mut behind, mut changes) = (String::new(), 0, 0, 0);
    for l in out.lines() {
        if let Some(b) = l.strip_prefix("# branch.head ") {
            branch = if b == "(detached)" {
                "detached".into()
            } else {
                b.to_string()
            };
        } else if let Some(ab) = l.strip_prefix("# branch.ab ") {
            for p in ab.split_whitespace() {
                if let Some(a) = p.strip_prefix('+') {
                    ahead = a.parse().unwrap_or(0);
                } else if let Some(b) = p.strip_prefix('-') {
                    behind = b.parse().unwrap_or(0);
                }
            }
        } else if !l.starts_with('#') && !l.is_empty() {
            changes += 1;
        }
    }
    (branch, changes, ahead, behind)
}

fn status(path: &Path) -> Option<Repo> {
    let out = hidden(Command::new("git").arg("-C").arg(path).args([
        "status",
        "--porcelain=v2",
        "--branch",
        "-unormal",
    ]))
    .output()
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let (branch, changes, ahead, behind) = parse_status(&String::from_utf8_lossy(&out.stdout));
    Some(Repo {
        name: path.file_name()?.to_string_lossy().into_owned(),
        path: path.to_string_lossy().into_owned(),
        branch,
        changes,
        ahead,
        behind,
        ..Default::default()
    })
}

#[derive(Deserialize)]
struct Run {
    status: String,
    conclusion: Option<String>,
    url: Option<String>,
}

fn ci(repo: &Repo) -> Option<(String, Option<String>)> {
    let out = hidden(Command::new("gh").current_dir(&repo.path).args([
        "run",
        "list",
        "--branch",
        &repo.branch,
        "--limit",
        "1",
        "--json",
        "status,conclusion,url",
    ]))
    .output()
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let runs: Vec<Run> = serde_json::from_slice(&out.stdout).ok()?;
    let r = runs.into_iter().next()?;
    let state = if r.status != "completed" {
        "running".to_string()
    } else {
        r.conclusion.unwrap_or_else(|| "unknown".into())
    };
    Some((state, r.url))
}

pub fn spawn(app: tauri::AppHandle) {
    use tauri::Emitter;
    std::thread::Builder::new()
        .name("git".into())
        .spawn(move || {
            let gh = hidden(Command::new("gh").arg("--version")).output().is_ok();
            let mut tick = 0u32;
            let mut ci_cache: Vec<(String, (String, Option<String>))> = Vec::new();
            loop {
                let found = discover(&roots());
                let mut repos: Vec<Repo> = found
                    .iter()
                    .take(MAX_REPOS)
                    .filter_map(|(p, _)| status(p))
                    .collect();
                // CI is slower and rate limited: every 2 minutes, top repos only.
                if gh && tick.is_multiple_of(6) {
                    ci_cache = repos
                        .iter()
                        .take(CI_REPOS)
                        .filter_map(|r| ci(r).map(|c| (format!("{}@{}", r.path, r.branch), c)))
                        .collect();
                }
                for r in &mut repos {
                    let key = format!("{}@{}", r.path, r.branch);
                    if let Some((_, (state, url))) = ci_cache.iter().find(|(k, _)| *k == key) {
                        r.ci = Some(state.clone());
                        r.ci_url.clone_from(url);
                    }
                }
                let _ = app.emit("git://repos", &repos);
                tick = tick.wrapping_add(1);
                std::thread::sleep(Duration::from_secs(20));
            }
        })
        .expect("spawn git thread");
}

/// Open a terminal in the repository (Windows Terminal if present).
pub fn open_terminal(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.join(".git").exists() {
        return Err(crate::i18n::tr("kein Git-Repository", "not a Git repository").into());
    }
    let wt = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Microsoft\\WindowsApps\\wt.exe"))
        .filter(|w| w.exists());
    let r = match wt {
        Some(wt) => Command::new(wt)
            .args(["-w", "0", "new-tab", "-d"])
            .arg(p)
            .spawn(),
        None => Command::new("explorer.exe").arg(p).spawn(),
    };
    r.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain() {
        let out = "# branch.oid abc\n# branch.head feat/x\n# branch.upstream origin/feat/x\n# branch.ab +2 -1\n1 .M N... 100644 100644 100644 a b src/main.rs\n? new.txt\n";
        assert_eq!(parse_status(out), ("feat/x".into(), 2, 2, 1));
        assert_eq!(parse_status("# branch.head (detached)\n").0, "detached");
    }

    #[test]
    fn finds_this_repo() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .to_path_buf();
        let parent = here.parent().unwrap().to_path_buf();
        let found = discover(&[parent]);
        assert!(found.iter().any(|(p, _)| p == &here), "{found:?}");
        let r = status(&here).expect("status");
        assert!(!r.branch.is_empty());
    }
}

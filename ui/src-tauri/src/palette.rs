//! Befehlsleiste: find and start apps (Start menu), recent files and files
//! in your main folders. Calculator, units and Island commands are handled
//! in the frontend; currency rates come from the ECB (`fx_rates`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Hit {
    /// "app" | "file" | "recent"
    pub kind: &'static str,
    pub title: String,
    /// Folder (files) or empty.
    pub sub: String,
    /// Path to open.
    pub path: String,
    pub score: i32,
}

struct Index {
    built: Instant,
    apps: Vec<(String, PathBuf)>,
    files: Vec<(String, PathBuf)>,
}

static INDEX: Mutex<Option<Index>> = Mutex::new(None);
const REBUILD: Duration = Duration::from_secs(600);
const MAX_FILES: usize = 20_000;

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from)
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<(String, PathBuf)>, filter: &dyn Fn(&Path) -> bool) {
    if out.len() >= MAX_FILES {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out, filter);
            }
        } else if filter(&p) {
            out.push((name, p));
        }
    }
}

fn build() -> Index {
    let mut apps = Vec::new();
    let is_link = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"))
    };
    for base in [env_path("ProgramData"), env_path("APPDATA")]
        .into_iter()
        .flatten()
    {
        walk(
            &base.join("Microsoft\\Windows\\Start Menu\\Programs"),
            4,
            &mut apps,
            &is_link,
        );
    }
    // "Uninstall xyz" links are noise in a launcher.
    apps.retain(|(n, _)| {
        let l = n.to_lowercase();
        !l.contains("uninstall") && !l.contains("deinstall")
    });
    for (n, _) in &mut apps {
        if let Some(stem) = Path::new(n.as_str()).file_stem() {
            *n = stem.to_string_lossy().into_owned();
        }
    }
    apps.sort_by_key(|a| a.0.to_lowercase());
    apps.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));

    let mut files = Vec::new();
    if let Some(home) = env_path("USERPROFILE") {
        for sub in ["Desktop", "Downloads", "Documents", "Pictures", "Videos"] {
            walk(&home.join(sub), 3, &mut files, &|_| true);
        }
    }
    Index {
        built: Instant::now(),
        apps,
        files,
    }
}

/// Recent documents (Windows "Recent" shortcuts), newest first.
fn recent() -> Vec<(String, PathBuf)> {
    let Some(dir) = env_path("APPDATA").map(|a| a.join("Microsoft\\Windows\\Recent")) else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<_> = rd
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|e| {
            let t = e.metadata().and_then(|m| m.modified()).ok()?;
            let name = e.path().file_stem()?.to_string_lossy().into_owned();
            Some((t, name, e.path()))
        })
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v.into_iter().take(200).map(|(_, n, p)| (n, p)).collect()
}

/// Simple fuzzy score: prefix > word start > substring > subsequence.
pub fn score(name: &str, q: &str) -> Option<i32> {
    let n = name.to_lowercase();
    let q = q.to_lowercase();
    if q.is_empty() {
        return None;
    }
    if n == q {
        return Some(1000);
    }
    if n.starts_with(&q) {
        return Some(800 - n.len() as i32);
    }
    if n.split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(&q))
    {
        return Some(600 - n.len() as i32);
    }
    if n.contains(&q) {
        return Some(400 - n.len() as i32);
    }
    let mut it = n.chars();
    if q.chars().all(|c| it.any(|x| x == c)) {
        return Some(100 - n.len() as i32);
    }
    None
}

pub fn search(q: &str) -> Vec<Hit> {
    let q = q.trim();
    if q.len() < 2 {
        return Vec::new();
    }
    {
        let mut g = INDEX.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_none_or(|i| i.built.elapsed() > REBUILD) {
            *g = Some(build());
        }
    }
    let g = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    let Some(idx) = g.as_ref() else {
        return Vec::new();
    };
    let folder = |p: &Path| {
        p.parent()
            .map(|d| d.display().to_string())
            .unwrap_or_default()
    };
    let mut hits: Vec<Hit> = Vec::new();
    for (n, p) in &idx.apps {
        if let Some(s) = score(n, q) {
            hits.push(Hit {
                kind: "app",
                title: n.clone(),
                sub: String::new(),
                path: p.display().to_string(),
                score: s + 300,
            });
        }
    }
    for (n, p) in recent() {
        if let Some(s) = score(&n, q) {
            hits.push(Hit {
                kind: "recent",
                title: n,
                sub: crate::i18n::tr("Zuletzt geöffnet", "Recently opened").into(),
                path: p.display().to_string(),
                score: s + 150,
            });
        }
    }
    for (n, p) in &idx.files {
        if let Some(s) = score(n, q) {
            hits.push(Hit {
                kind: "file",
                title: n.clone(),
                sub: folder(p),
                path: p.display().to_string(),
                score: s,
            });
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.score));
    hits.dedup_by(|a, b| a.title.eq_ignore_ascii_case(&b.title) && a.kind == b.kind);
    hits.truncate(8);
    hits
}

/// Open an app/file found by `search` (only paths from the index are allowed).
pub fn open(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    let allowed = {
        let g = INDEX.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()
            .is_some_and(|i| i.apps.iter().chain(i.files.iter()).any(|(_, x)| x == p))
    } || recent().iter().any(|(_, x)| x == p);
    if !allowed {
        return Err(crate::i18n::tr("Unbekannter Eintrag", "Unknown entry").into());
    }
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // SAFETY: plain FFI call with valid strings.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(p.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(crate::i18n::tr("Lässt sich nicht öffnen", "Can't be opened").into())
    }
}

/// Show a file in Explorer (selected).
pub fn reveal(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(crate::i18n::tr("Datei nicht gefunden", "File not found").into());
    }
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", p.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Currency rates (ECB, daily, base EUR)

type Rates = Vec<(String, f64)>;
static FX: Mutex<Option<(Instant, Rates)>> = Mutex::new(None);

pub fn fx_rates() -> Result<Vec<(String, f64)>, String> {
    if let Ok(g) = FX.lock() {
        if let Some((t, r)) = g.as_ref() {
            if t.elapsed() < Duration::from_secs(6 * 3600) {
                return Ok(r.clone());
            }
        }
    }
    let xml =
        crate::net::get_text("https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml")?;
    let rates = parse_ecb(&xml);
    if rates.is_empty() {
        return Err(crate::i18n::tr("Wechselkurse nicht lesbar", "Exchange rates unreadable").into());
    }
    if let Ok(mut g) = FX.lock() {
        *g = Some((Instant::now(), rates.clone()));
    }
    Ok(rates)
}

pub fn parse_ecb(xml: &str) -> Vec<(String, f64)> {
    let mut out = vec![("EUR".to_string(), 1.0)];
    for part in xml.split("currency='").skip(1) {
        let cur: String = part.chars().take(3).collect();
        if let Some(r) = part
            .split("rate='")
            .nth(1)
            .and_then(|s| s.split('\'').next())
        {
            if let Ok(v) = r.parse::<f64>() {
                out.push((cur, v));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoring_order() {
        let s = |n| score(n, "code").unwrap_or(-9999);
        assert!(s("Code") > s("Visual Studio Code"));
        assert!(s("Visual Studio Code") > s("Encoder"));
        assert!(score("Godot", "gdt").is_some(), "subsequence");
        assert!(score("Godot", "xyz").is_none());
    }

    #[test]
    fn parses_ecb() {
        let xml = "<Cube><Cube time='2026-11-25'><Cube currency='USD' rate='1.0812'/><Cube currency='CHF' rate='0.9301'/></Cube></Cube>";
        let r = parse_ecb(xml);
        assert_eq!(r[0], ("EUR".into(), 1.0));
        assert_eq!(r[1], ("USD".into(), 1.0812));
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn finds_some_start_menu_app() {
        // Every Windows install has at least a few Start menu shortcuts.
        let idx = build();
        assert!(!idx.apps.is_empty());
    }

    #[test]
    fn open_refuses_unknown_paths() {
        assert!(open("C:\\Windows\\System32\\cmd.exe").is_err());
    }
}

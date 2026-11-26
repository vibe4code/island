//! Datei-Regal: drop files onto the island to park them, then copy them all
//! to the clipboard (paste anywhere), move them to a common folder, or show
//! them in Explorer. Only references are stored – files stay where they are
//! until you move them.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;

const MAX: usize = 50;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub is_dir: bool,
}

static LIST: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn file() -> Option<PathBuf> {
    crate::settings::data_file("regal.json")
}

fn save(l: &[PathBuf]) {
    if let (Some(p), Ok(s)) = (file(), serde_json::to_string(l)) {
        let _ = std::fs::write(p, s);
    }
}

pub fn load() {
    if let Ok(mut l) = LIST.lock() {
        *l = file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    }
}

pub fn items() -> Vec<Item> {
    let l = LIST.lock().map(|l| l.clone()).unwrap_or_default();
    l.iter()
        .filter_map(|p| {
            let md = std::fs::metadata(p).ok()?;
            Some(Item {
                path: p.display().to_string(),
                name: p.file_name()?.to_string_lossy().into_owned(),
                bytes: if md.is_dir() { 0 } else { md.len() },
                is_dir: md.is_dir(),
            })
        })
        .collect()
}

pub fn add(paths: Vec<String>) -> Vec<Item> {
    if let Ok(mut l) = LIST.lock() {
        for p in paths.into_iter().map(PathBuf::from) {
            if p.exists() && !l.contains(&p) {
                l.push(p);
            }
        }
        let len = l.len();
        if len > MAX {
            l.drain(..len - MAX);
        }
        save(&l);
    }
    items()
}

pub fn remove(path: Option<&str>) -> Vec<Item> {
    if let Ok(mut l) = LIST.lock() {
        match path {
            Some(p) => l.retain(|x| x != Path::new(p)),
            None => l.clear(),
        }
        save(&l);
    }
    items()
}

/// All parked files as a file list on the clipboard.
pub fn copy_all() -> Result<usize, String> {
    let l: Vec<PathBuf> = LIST.lock().map(|l| l.clone()).unwrap_or_default();
    let existing: Vec<PathBuf> = l.into_iter().filter(|p| p.exists()).collect();
    if existing.is_empty() {
        return Err(crate::i18n::tr("Das Regal ist leer", "The shelf is empty").into());
    }
    crate::recorder::copy_files_to_clipboard(&existing)?;
    Ok(existing.len())
}

fn target_dir(name: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    Some(match name {
        "desktop" => home.join("Desktop"),
        "downloads" => home.join("Downloads"),
        "documents" => home.join("Documents"),
        _ => return None,
    })
}

/// Free name in `dir`: "a.txt", "a (2).txt", …
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..1000)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(p)
}

/// Move all parked files into Desktop / Downloads / Documents. Never
/// overwrites: name clashes get " (2)". Across drives: copy, then remove
/// the original only after the copy succeeded.
pub fn move_all(target: &str) -> Result<String, String> {
    let dir = target_dir(target).ok_or(crate::i18n::tr("Unbekanntes Ziel", "Unknown target"))?;
    let l: Vec<PathBuf> = LIST.lock().map(|l| l.clone()).unwrap_or_default();
    let mut moved = Vec::new();
    let mut failed = 0;
    for src in l.iter().filter(|p| p.is_file()) {
        let Some(name) = src.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if src.parent() == Some(dir.as_path()) {
            continue;
        }
        let dst = free_name(&dir, &name);
        let ok = std::fs::rename(src, &dst).is_ok()
            || (std::fs::copy(src, &dst).is_ok() && std::fs::remove_file(src).is_ok());
        if ok {
            moved.push(dst);
        } else {
            failed += 1;
        }
    }
    if let Ok(mut lst) = LIST.lock() {
        // The moved files stay on the shelf under their new path.
        lst.retain(|p| p.exists());
        for m in &moved {
            if !lst.contains(m) {
                lst.push(m.clone());
            }
        }
        save(&lst);
    }
    Ok(if failed == 0 {
        crate::trf!("{} Datei(en) verschoben", "{} file(s) moved", moved.len())
    } else {
        crate::trf!("{} verschoben, {failed} nicht möglich", "{} moved, {failed} failed", moved.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_names() {
        let dir = std::env::temp_dir().join(format!("island-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(free_name(&dir, "a.txt"), dir.join("a (2).txt"));
        assert_eq!(free_name(&dir, "b.txt"), dir.join("b.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_target_rejected() {
        assert!(move_all("C:\\Windows").is_err());
    }
}

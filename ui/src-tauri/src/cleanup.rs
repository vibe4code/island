//! Aufräum-Assistent: what takes space – recycle bin, temp folder, old
//! downloads, big files. Nothing is deleted permanently: files go to the
//! recycle bin (undo possible), and emptying the bin shows Windows' own
//! confirmation dialog. Every action is a click by the user.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;

#[derive(Serialize, Clone, Debug, Default)]
pub struct BigFile {
    pub path: String,
    pub name: String,
    pub bytes: u64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Report {
    pub bin_bytes: u64,
    pub bin_items: u64,
    pub temp_bytes: u64,
    pub temp_files: u64,
    /// Downloads older than 30 days.
    pub old_dl_bytes: u64,
    pub old_dl_files: u64,
    pub big: Vec<BigFile>,
}

const OLD_DOWNLOAD: Duration = Duration::from_secs(30 * 86400);
const OLD_TEMP: Duration = Duration::from_secs(2 * 86400);
const BIG: u64 = 1024 * 1024 * 1024;

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

fn older_than(md: &std::fs::Metadata, age: Duration) -> bool {
    md.modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|d| d > age)
}

/// Files (recursively, bounded) matching `pred`, as (path, size).
fn files(
    dir: &Path,
    depth: u32,
    pred: &dyn Fn(&std::fs::Metadata) -> bool,
    out: &mut Vec<(PathBuf, u64)>,
) {
    if out.len() > 50_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            if depth > 0 && !md.file_type().is_symlink() {
                files(&e.path(), depth - 1, pred, out);
            }
        } else if pred(&md) {
            out.push((e.path(), md.len()));
        }
    }
}

fn temp_dir() -> PathBuf {
    std::env::temp_dir()
}

pub fn scan() -> Report {
    let mut r = Report::default();
    // Recycle bin.
    {
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: valid struct with its size set; None = all drives.
        if unsafe { SHQueryRecycleBinW(None, &mut info) }.is_ok() {
            r.bin_bytes = info.i64Size as u64;
            r.bin_items = info.i64NumItems as u64;
        }
    }
    let mut t = Vec::new();
    files(&temp_dir(), 6, &|m| older_than(m, OLD_TEMP), &mut t);
    r.temp_files = t.len() as u64;
    r.temp_bytes = t.iter().map(|x| x.1).sum();

    if let Some(h) = home() {
        let mut d = Vec::new();
        files(
            &h.join("Downloads"),
            3,
            &|m| older_than(m, OLD_DOWNLOAD),
            &mut d,
        );
        r.old_dl_files = d.len() as u64;
        r.old_dl_bytes = d.iter().map(|x| x.1).sum();

        let mut big = Vec::new();
        for sub in ["Downloads", "Desktop", "Documents", "Videos", "Pictures"] {
            files(&h.join(sub), 5, &|m| m.len() >= BIG, &mut big);
        }
        big.sort_by_key(|b| std::cmp::Reverse(b.1));
        r.big = big
            .into_iter()
            .take(8)
            .map(|(p, b)| BigFile {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: p.display().to_string(),
                bytes: b,
            })
            .collect();
    }
    r
}

/// Move files to the recycle bin (undoable). Returns how many were moved.
fn to_recycle_bin(paths: &[PathBuf]) -> Result<usize, String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFILEOPSTRUCTW,
    };
    if paths.is_empty() {
        return Ok(0);
    }
    // Double-NUL-terminated list.
    let mut list: Vec<u16> = Vec::new();
    for p in paths {
        list.extend(p.as_os_str().to_string_lossy().encode_utf16());
        list.push(0);
    }
    list.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(list.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    // SAFETY: list is valid and double-NUL-terminated for the call.
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 {
        return Err(crate::trf!(
            "Verschieben in den Papierkorb fehlgeschlagen (Code {r})",
            "Moving to the recycle bin failed (code {r})"
        ));
    }
    Ok(paths.len())
}

/// "temp" (old temp files) | "downloads" (older than 30 days) | a file path
/// from the last scan's big-file list.
pub fn clean(what: &str) -> Result<String, String> {
    match what {
        "temp" => {
            let mut t = Vec::new();
            files(&temp_dir(), 6, &|m| older_than(m, OLD_TEMP), &mut t);
            let bytes: u64 = t.iter().map(|x| x.1).sum();
            // Locked files are simply skipped by the shell.
            let n = to_recycle_bin(&t.into_iter().map(|x| x.0).collect::<Vec<_>>())?;
            Ok(crate::trf!(
                "{n} Temp-Dateien ({}) in den Papierkorb",
                "{n} temp files ({}) moved to the recycle bin",
                human(bytes)
            ))
        }
        "downloads" => {
            let h = home().ok_or(crate::i18n::tr("kein Benutzerordner", "no user folder"))?;
            let mut d = Vec::new();
            files(
                &h.join("Downloads"),
                3,
                &|m| older_than(m, OLD_DOWNLOAD),
                &mut d,
            );
            let bytes: u64 = d.iter().map(|x| x.1).sum();
            let n = to_recycle_bin(&d.into_iter().map(|x| x.0).collect::<Vec<_>>())?;
            Ok(crate::trf!(
                "{n} alte Downloads ({}) in den Papierkorb",
                "{n} old downloads ({}) moved to the recycle bin",
                human(bytes)
            ))
        }
        path => {
            let p = PathBuf::from(path);
            let h = home().ok_or(crate::i18n::tr("kein Benutzerordner", "no user folder"))?;
            let md = std::fs::metadata(&p).map_err(|_| {
                crate::i18n::tr("Datei nicht gefunden", "File not found").to_string()
            })?;
            // Only big files inside the user's own folders.
            if !p.starts_with(&h) || md.len() < BIG || md.is_dir() {
                return Err(crate::i18n::tr(
                    "Diese Datei kann hier nicht entfernt werden",
                    "This file can't be removed here",
                )
                .into());
            }
            to_recycle_bin(std::slice::from_ref(&p))?;
            Ok(crate::trf!(
                "{} in den Papierkorb",
                "{} moved to the recycle bin",
                p.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ))
        }
    }
}

/// Empty the recycle bin – Windows asks for confirmation itself.
pub fn empty_bin() -> Result<(), String> {
    use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOSOUND};
    // SAFETY: plain FFI; without SHERB_NOCONFIRMATION Windows shows its dialog.
    unsafe { SHEmptyRecycleBinW(None, None, SHERB_NOSOUND) }.map_err(|e| e.to_string())
}

pub fn human(b: u64) -> String {
    human_in(b, crate::i18n::en())
}

fn human_in(b: u64, en: bool) -> String {
    let gb = b as f64 / 1024f64.powi(3);
    if gb >= 1.0 {
        let s = format!("{gb:.1} GB");
        if en {
            s
        } else {
            s.replace('.', ",")
        }
    } else {
        format!("{:.0} MB", b as f64 / 1024f64.powi(2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_runs_and_refuses_foreign_paths() {
        let r = scan();
        assert!(r.big.len() <= 8);
        assert!(clean("C:\\Windows\\notepad.exe").is_err());
        assert!(clean("nicht/da").is_err());
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human_in(1536 * 1024 * 1024, false), "1,5 GB");
        assert_eq!(human_in(1536 * 1024 * 1024, true), "1.5 GB");
        assert_eq!(human_in(10 * 1024 * 1024, false), "10 MB");
    }
}

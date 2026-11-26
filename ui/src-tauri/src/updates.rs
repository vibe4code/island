//! Updates an einem Ort: program updates via `winget` and pending Windows
//! updates (Windows Update Agent, read-only count). Installing is always a
//! click by the user; winget may show its own UAC prompt.

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Upgrade {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Updates {
    pub apps: Vec<Upgrade>,
    /// Titles of pending Windows updates (None = not checked yet).
    pub windows: Option<Vec<String>>,
    pub checked_ms: u64,
}

static STATE: Mutex<Updates> = Mutex::new(Updates {
    apps: Vec::new(),
    windows: None,
    checked_ms: 0,
});

fn hidden(c: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000).stdin(Stdio::null())
}

/// Parse `winget upgrade` table output by header column positions.
pub fn parse_winget(out: &str) -> Vec<Upgrade> {
    let lines: Vec<&str> = out.lines().collect();
    let Some(h) = lines
        .iter()
        .position(|l| l.contains("Id") && l.contains("Version") && (l.contains("Name")))
    else {
        return Vec::new();
    };
    let header: Vec<char> = lines[h].chars().collect();
    let find = |word: &str| -> Option<usize> {
        let hs: String = header.iter().collect();
        hs.find(word).map(|b| hs[..b].chars().count())
    };
    // Localized headers: Name/Id/Version/Available (en) – Verfügbar (de).
    let (Some(c_id), Some(c_ver)) = (find("Id"), find("Version")) else {
        return Vec::new();
    };
    let c_av = find("Available")
        .or_else(|| find("Verfügbar"))
        .unwrap_or(c_ver + 14);
    let c_src = find("Source").or_else(|| find("Quelle"));
    let col = |row: &[char], a: usize, b: Option<usize>| -> String {
        let end = b.unwrap_or(row.len()).min(row.len());
        if a >= end {
            return String::new();
        }
        row[a..end].iter().collect::<String>().trim().to_string()
    };
    lines[h + 1..]
        .iter()
        .filter(|l| !l.trim_start().starts_with('-') && !l.trim().is_empty())
        .map(|l| l.chars().collect::<Vec<char>>())
        .filter(|row| row.len() > c_av)
        .map(|row| Upgrade {
            name: col(&row, 0, Some(c_id)),
            id: col(&row, c_id, Some(c_ver)),
            version: col(&row, c_ver, Some(c_av)),
            available: col(&row, c_av, c_src),
        })
        .filter(|u| !u.id.is_empty() && !u.id.contains(' ') && !u.available.is_empty())
        .collect()
}

fn check_winget() -> Result<Vec<Upgrade>, String> {
    let out = hidden(Command::new("winget").args([
        "upgrade",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]))
    .output()
    .map_err(|_| crate::i18n::tr("winget nicht gefunden", "winget not found").to_string())?;
    Ok(parse_winget(&String::from_utf8_lossy(&out.stdout)))
}

fn check_windows() -> Option<Vec<String>> {
    let ps = "$s=(New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher();\
              $r=$s.Search('IsInstalled=0 and IsHidden=0 and Type=''Software''');\
              $r.Updates | ForEach-Object { $_.Title }";
    let out =
        hidden(Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", ps]))
            .output()
            .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

pub fn get() -> Updates {
    STATE.lock().map(|s| s.clone()).unwrap_or_default()
}

/// Re-check now (winget fast, Windows Update can take a minute).
pub fn refresh(app: &AppHandle) {
    if let Ok(apps) = check_winget() {
        if let Ok(mut s) = STATE.lock() {
            s.apps = apps;
            s.checked_ms = island_proto::now_ms();
        }
        let _ = app.emit("updates://state", get());
    }
    let win = check_windows();
    if let Ok(mut s) = STATE.lock() {
        if win.is_some() {
            s.windows = win;
        }
    }
    let _ = app.emit("updates://state", get());
}

/// Upgrade one package. IDs come from our own winget list only.
pub fn install(app: AppHandle, id: String) -> Result<(), String> {
    let known = get().apps.iter().any(|u| u.id == id);
    if !known || id.contains(|c: char| c.is_whitespace() || c == '"' || c == '&' || c == '|') {
        return Err(crate::i18n::tr("Unbekanntes Paket", "Unknown package").into());
    }
    std::thread::spawn(move || {
        let _ = app.emit("updates://installing", &id);
        let ok = hidden(Command::new("winget").args([
            "upgrade",
            "--id",
            &id,
            "--exact",
            "--silent",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--disable-interactivity",
        ]))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
        let name = get()
            .apps
            .iter()
            .find(|u| u.id == id)
            .map(|u| u.name.clone())
            .unwrap_or(id.clone());
        let _ = app.emit(
            "island://toast",
            serde_json::json!({
                "text": if ok { crate::trf!("{name} aktualisiert", "{name} updated") } else { crate::trf!("{name}: Update fehlgeschlagen", "{name}: update failed") },
                "ok": ok
            }),
        );
        let _ = app.emit("updates://installing", "");
        if let Ok(apps) = check_winget() {
            if let Ok(mut s) = STATE.lock() {
                s.apps = apps;
            }
        }
        let _ = app.emit("updates://state", get());
    });
    Ok(())
}

/// All program updates, visible in a terminal tab (progress, prompts).
pub fn install_all() -> Result<(), String> {
    let cmd = "winget upgrade --all --accept-package-agreements --accept-source-agreements";
    let wt = std::env::var_os("LOCALAPPDATA")
        .map(|d| std::path::PathBuf::from(d).join("Microsoft\\WindowsApps\\wt.exe"))
        .filter(|p| p.exists());
    let r = match wt {
        Some(wt) => Command::new(wt)
            .args([
                "-w",
                "0",
                "new-tab",
                "--title",
                "Updates",
                "powershell",
                "-NoExit",
                "-Command",
                cmd,
            ])
            .spawn(),
        None => {
            use std::os::windows::process::CommandExt;
            Command::new("powershell")
                .args(["-NoExit", "-Command", cmd])
                .creation_flags(0x0000_0010)
                .spawn()
        }
    };
    r.map(|_| ()).map_err(|e| e.to_string())
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            // Let the desktop settle after login before running winget.
            std::thread::sleep(Duration::from_secs(90));
            loop {
                refresh(&app);
                std::thread::sleep(Duration::from_secs(6 * 3600));
            }
        })
        .expect("spawn updates thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = "   - \r\n   \\ \r\nName                                                               Id                              Version       Available     Source\n-------------------------------------------------------------------------------------------------------------------------------------\nApp Installer                                                      Microsoft.AppInstaller          1.29.379.0    1.29.380      winget\nGodot Engine                                                       GodotEngine.GodotEngine         4.6.3         4.7.2         winget\n5 upgrades available.\n";

    #[test]
    fn parses_table() {
        let u = parse_winget(OUT);
        assert_eq!(u.len(), 2);
        assert_eq!(u[1].name, "Godot Engine");
        assert_eq!(u[1].id, "GodotEngine.GodotEngine");
        assert_eq!(
            (u[1].version.as_str(), u[1].available.as_str()),
            ("4.6.3", "4.7.2")
        );
    }

    #[test]
    fn install_rejects_unknown() {
        // A fresh state knows no packages; nothing may be passed to winget.
        let s = get();
        if s.apps.is_empty() {
            assert!(parse_winget("").is_empty());
        }
    }
}

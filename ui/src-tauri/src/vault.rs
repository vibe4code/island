//! "Key in Bitwarden eintragen": calls the Zentrale's tested script
//! `werkzeuge\tresor\zugang-speichern.ps1` – nothing talks to Bitwarden here.
//!
//! Security rules (binding):
//! - The secret never appears on a command line. It is passed only as the
//!   environment variable `ZENTRALE_WERT` of the one child process.
//! - It is never logged, stored, put on the clipboard or kept in history;
//!   our copy of the string is overwritten right after the call.
//! - Token files are never touched here; the script reads them itself.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Default)]
struct Settings {
    #[serde(default)]
    zentrale_tresor: Option<PathBuf>,
}

/// Folder with the scripts: `%APPDATA%\Island\settings.json` →
/// `"zentrale_tresor": "…"`, else `<zentrale>\werkzeuge\tresor`.
/// `None` when neither is set (the Tresor is then hidden).
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("Island").join("settings.json"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .and_then(|s| s.zentrale_tresor)
        .or_else(|| Some(crate::zentrale::root()?.join("werkzeuge").join("tresor")))
}

pub fn available() -> bool {
    dir().is_some_and(|d| d.join("zugang-speichern.ps1").is_file())
}

/// Project names from `projekte.csv` (column `name`, separator `;`).
pub fn projects() -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(dir().ok_or(crate::i18n::tr("Tresor nicht eingerichtet", "Vault not set up"))?.join("projekte.csv"))
        .map_err(|_| crate::i18n::tr("projekte.csv nicht gefunden", "projekte.csv not found").to_string())?;
    parse_projects(&text)
}

pub fn parse_projects(text: &str) -> Result<Vec<String>, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header: Vec<&str> = lines
        .next()
        .ok_or(crate::i18n::tr("projekte.csv ist leer", "projekte.csv is empty"))?
        .trim_start_matches('\u{feff}')
        .split(';')
        .map(str::trim)
        .collect();
    let col = header
        .iter()
        .position(|h| h.eq_ignore_ascii_case("name"))
        .ok_or(crate::i18n::tr("Spalte 'name' fehlt in projekte.csv", "Column 'name' is missing in projekte.csv"))?;
    Ok(lines
        .filter_map(|l| l.split(';').nth(col).map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect())
}

/// `PREFIX__NAME`: upper case letters, digits and `_`, exactly one `__`
/// separating a non-empty prefix from a non-empty name.
pub fn valid_key(k: &str) -> bool {
    let Some((prefix, name)) = k.split_once("__") else {
        return false;
    };
    let part_ok = |p: &str| {
        !p.is_empty()
            && !p.starts_with('_')
            && !p.ends_with('_')
            && !p.contains("__")
            && p.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    };
    k.len() <= 128 && part_ok(prefix) && part_ok(name)
}

fn powershell(script: &str) -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(dir().ok_or(crate::i18n::tr("Tresor nicht eingerichtet", "Vault not set up"))?.join(script))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    Ok(c)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct KeyName {
    pub project: String,
    pub key: String,
}

/// Names only (`geheimnis.ps1 list` → "projekt<TAB>KEY" lines). Never values.
pub fn list() -> Result<Vec<KeyName>, String> {
    let out = powershell("geheimnis.ps1")?
        .arg("list")
        .output()
        .map_err(|e| crate::trf!("PowerShell startet nicht: {e}", "PowerShell won't start: {e}"))?;
    if !out.status.success() {
        return Err(exit_message(out.status.code().unwrap_or(-1)));
    }
    Ok(parse_list(&String::from_utf8_lossy(&out.stdout)))
}

pub fn parse_list(text: &str) -> Vec<KeyName> {
    text.lines()
        .filter_map(|l| {
            let (p, k) = l.trim().split_once('\t')?;
            Some(KeyName {
                project: p.trim().to_string(),
                key: k.trim().to_string(),
            })
        })
        .collect()
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Saved {
    Created,
    Updated,
}

/// Store a secret. `value` is wiped before this function returns.
pub fn save(key: &str, mut value: String, project: &str) -> Result<Saved, String> {
    let result = (|| {
        if !valid_key(key) {
            return Err(crate::i18n::tr(
                "Der Key-Name ist ungültig: GROSS mit Präfix und doppeltem Unterstrich, z. B. FAL__API_KEY.",
                "The key name is invalid: UPPERCASE with a prefix and a double underscore, e.g. FAL__API_KEY.",
            )
            .to_string());
        }
        if value.is_empty() {
            return Err(crate::i18n::tr("Der Wert ist leer.", "The value is empty.").into());
        }
        if !projects()?.iter().any(|p| p == project) {
            return Err(crate::trf!(
                "Das Projekt '{project}' gibt es in projekte.csv nicht.",
                "The project '{project}' doesn't exist in projekte.csv."
            ));
        }
        // Only this child gets the variable; our own environment stays clean.
        let out = powershell("zugang-speichern.ps1")?
            .args(["-Key", key, "-Projekt", project])
            .env("ZENTRALE_WERT", &value)
            .output()
            .map_err(|e| crate::trf!("PowerShell startet nicht: {e}", "PowerShell won't start: {e}"))?;
        match (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim(),
        ) {
            (Some(0), "ANGELEGT") => Ok(Saved::Created),
            (Some(0), "GEAENDERT") => Ok(Saved::Updated),
            (Some(0), _) => {
                Err(crate::i18n::tr(
                    "Gespeichert, aber die Rückmeldung des Skripts war unerwartet.",
                    "Saved, but the script's response was unexpected.",
                )
                .into())
            }
            (code, _) => Err(exit_message(code.unwrap_or(-1))),
        }
    })();
    wipe(&mut value);
    result
}

/// Overwrite the secret's bytes before the allocation is freed.
fn wipe(s: &mut String) {
    // SAFETY: writing zero bytes keeps the string valid UTF-8.
    unsafe {
        for b in s.as_bytes_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    s.clear();
}

pub fn exit_message(code: i32) -> String {
    exit_message_in(code, crate::i18n::en())
}

fn exit_message_in(code: i32, en: bool) -> String {
    let (de, en_text) = match code {
        2 => (
            "Die Einrichtung fehlt: Token, bws oder Projekt-ID sind noch nicht eingerichtet.",
            "Setup is missing: token, bws or project ID aren't set up yet.",
        ),
        3 => (
            "Der Tresor ließ sich nicht lesen – Netz oder Token prüfen.",
            "Couldn't read the vault – check the network or token.",
        ),
        4 => (
            "Das Speichern im Tresor ist fehlgeschlagen.",
            "Saving to the vault failed.",
        ),
        5 => (
            "Gespeichert, aber die Kontrolle ist fehlgeschlagen: Der Wert im Tresor stimmt nicht.",
            "Saved, but the check failed: the value in the vault doesn't match.",
        ),
        6 => (
            "Ungültige Eingabe: Key oder Wert fehlen.",
            "Invalid input: key or value missing.",
        ),
        _ => (
            "Unerwarteter Fehler beim Aufruf des Tresor-Skripts.",
            "Unexpected error while calling the vault script.",
        ),
    };
    if en { en_text } else { de }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_format() {
        for ok in [
            "FAL__API_KEY",
            "STRIPE__LESE_KEY",
            "VPS123__ROOT",
            "A__B",
        ] {
            assert!(valid_key(ok), "{ok}");
        }
        for bad in [
            "fal__api_key",
            "FAL_API_KEY",
            "__KEY",
            "FAL__",
            "FAL___KEY",
            "FAL__API__KEY",
            "FAL__API KEY",
            "FAL-__KEY",
            "_FAL__KEY",
        ] {
            assert!(!valid_key(bad), "{bad}");
        }
    }

    #[test]
    fn parses_csv_and_list() {
        let csv = "\u{feff}name;id;inhalt\nserver-infra;1;x\nbusiness;2;y\n\nkunden;3;z\n";
        assert_eq!(
            parse_projects(csv).unwrap(),
            ["server-infra", "business", "kunden"]
        );
        let l = parse_list("business\tSTRIPE__LESE_KEY\r\nkunden\tMUSTER__TOKEN\n\n");
        assert_eq!(l.len(), 2);
        assert_eq!(
            l[0],
            KeyName {
                project: "business".into(),
                key: "STRIPE__LESE_KEY".into()
            }
        );
    }

    #[test]
    fn invalid_input_never_starts_the_script() {
        // Bad key: rejected before any process is spawned; value is wiped.
        let r = save("kein key", "geheim".into(), "business").unwrap_err();
        assert!(r.contains("ungültig") || r.contains("invalid"), "{r}");
        let r = save("FAL__API_KEY", String::new(), "business").unwrap_err();
        assert!(r.contains("leer") || r.contains("empty"), "{r}");
    }

    #[test]
    fn wipe_zeroes() {
        let mut s = String::from("sk-123");
        wipe(&mut s);
        assert!(s.is_empty());
    }

    #[test]
    fn all_exit_codes_are_german_sentences() {
        for c in [2, 3, 4, 5, 6, 99] {
            for en in [false, true] {
                let m = exit_message_in(c, en);
                assert!(m.ends_with('.'), "{m}");
            }
        }
    }
}

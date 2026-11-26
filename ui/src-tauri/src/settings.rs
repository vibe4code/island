//! User settings in `%APPDATA%\Island\settings.json`.
//!
//! The file is shared with older modules that read single keys themselves
//! (`git_roots`, `zentrale`, `zentrale_tresor`), so it is handled as a JSON
//! object: unknown keys are preserved, missing keys fall back to defaults.

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{json, Map, Value};

pub fn path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Island")
            .join("settings.json"),
    )
}

/// Defaults for every setting the UI knows about.
pub fn defaults() -> Value {
    json!({
        // UI language: "auto" (like Windows), "de" or "en"
        "sprache": "auto",
        // Start with Windows (HKCU Run entry, see autostart.rs)
        "autostart": true,
        // Energy
        "strompreis_cent": 35.0,
        "grundlast_watt": 60.0,
        // Day-to-day
        "kalender_ics": "",
        "wetter_ort": "",
        "pausen_augen": true,
        "pausen_aufstehen": true,
        "pausen_trinken": false,
        // Games
        "spiel_fokus": true,
        "spiel_energieplan": false,
        // Hotkeys
        "hotkey_palette": "Alt+Space",
        "hotkey_claude": "Ctrl+Alt+C",
        "hotkey_replay": "Ctrl+Alt+R",
        // Instant replay
        "replay_aktiv": false,
        "replay_sekunden": 30,
        // Screenshots/videos also saved as files (Bilder/VideosIsland)
        "aufnahmen_speichern": true,
        // Browser assistant
        "hotkey_browser": "Ctrl+Alt+B",
        // Own data for filling in forms (never passwords, bank or IDs)
        "profil_name": "",
        "profil_email": "",
        "profil_telefon": "",
        "profil_strasse": "",
        "profil_plz": "",
        "profil_ort": "",
        "profil_land": "Deutschland",
        "profil_firma_zentrale": true,
        // Quick Share: visible to Android phones in the same Wi-Fi
        "quickshare_aktiv": true,
        "quickshare_name": "",
        // Claude in der Insel darf ohne Rückfrage handeln (--dangerously-skip-permissions)
        "claude_volle_rechte": false,
    })
}

static LOCK: Mutex<()> = Mutex::new(());

fn read_raw() -> Map<String, Value> {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// Defaults overlaid with the stored values.
pub fn all() -> Value {
    let _g = LOCK.lock();
    let mut v = defaults();
    if let Some(m) = v.as_object_mut() {
        for (k, val) in read_raw() {
            m.insert(k, val);
        }
    }
    v
}

pub fn get(key: &str) -> Value {
    all().get(key).cloned().unwrap_or(Value::Null)
}

pub fn get_f64(key: &str) -> f64 {
    get(key).as_f64().unwrap_or(0.0)
}

pub fn get_bool(key: &str) -> bool {
    get(key).as_bool().unwrap_or(false)
}

pub fn get_str(key: &str) -> String {
    get(key).as_str().unwrap_or("").to_string()
}

/// Store one value. Only known keys (see [`defaults`]) and values of the same
/// JSON type are accepted, so the UI can't write arbitrary data.
pub fn set(key: &str, value: Value) -> Result<(), String> {
    let def = defaults();
    let Some(d) = def.get(key) else {
        return Err(crate::trf!("Unbekannte Einstellung: {key}", "Unknown setting: {key}"));
    };
    let same_type = matches!(
        (d, &value),
        (Value::Bool(_), Value::Bool(_))
            | (Value::Number(_), Value::Number(_))
            | (Value::String(_), Value::String(_))
    );
    if !same_type {
        return Err(crate::trf!("Falscher Typ für {key}", "Wrong type for {key}"));
    }
    if let Value::String(s) = &value {
        if s.len() > 2000 {
            return Err(crate::i18n::tr("Wert zu lang", "Value too long").into());
        }
    }
    let _g = LOCK.lock();
    let mut raw = read_raw();
    raw.insert(key.to_string(), value);
    let p = path().ok_or_else(|| crate::i18n::tr("kein APPDATA", "no APPDATA"))?;
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(&Value::Object(raw)).map_err(|e| e.to_string())?;
    std::fs::write(p, text).map_err(|e| e.to_string())
}

/// `%APPDATA%\Island\<name>` for module data files.
pub fn data_file(name: &str) -> Option<PathBuf> {
    let p = path()?.with_file_name(name);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_and_wrong_types() {
        assert!(set("gibt_es_nicht", json!(1)).is_err());
        assert!(set("strompreis_cent", json!("teuer")).is_err());
        assert!(set("pausen_augen", json!(1)).is_err());
    }

    #[test]
    fn defaults_are_complete() {
        let d = defaults();
        for k in ["strompreis_cent", "hotkey_palette", "replay_sekunden"] {
            assert!(d.get(k).is_some(), "{k}");
        }
    }
}

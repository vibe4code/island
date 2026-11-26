//! Spielmodus: while a game runs, optionally switch Windows to the
//! "Höchstleistung" power plan and switch back to your previous plan
//! afterwards (setting `spiel_energieplan`, off by default). Focus mode
//! (holding back notifications) is handled in the UI.

use std::process::{Command, Stdio};
use std::sync::Mutex;

static PREVIOUS: Mutex<Option<String>> = Mutex::new(None);

fn powercfg(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = Command::new("powercfg")
        .args(args)
        .stdin(Stdio::null())
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(crate::i18n::tr("powercfg fehlgeschlagen", "powercfg failed").into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// GUID from `powercfg /getactivescheme` output.
pub fn parse_guid(out: &str) -> Option<String> {
    out.split_whitespace()
        .find(|w| w.len() == 36 && w.chars().filter(|c| *c == '-').count() == 4)
        .map(str::to_string)
}

/// High performance on (remembering the current plan) or back to it.
pub fn set(on: bool) -> Result<(), String> {
    if !crate::settings::get_bool("spiel_energieplan") {
        return Ok(());
    }
    let mut prev = PREVIOUS.lock().map_err(|e| e.to_string())?;
    if on {
        if prev.is_none() {
            *prev = parse_guid(&powercfg(&["/getactivescheme"])?);
        }
        powercfg(&["/setactive", "SCHEME_MIN"])?;
    } else if let Some(g) = prev.take() {
        powercfg(&["/setactive", &g])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_active_scheme() {
        let out = "Energieschema-GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Ausbalanciert)";
        assert_eq!(
            parse_guid(out).as_deref(),
            Some("381b4222-f694-41f0-9685-ff5bb260df2e")
        );
        assert_eq!(parse_guid("nichts"), None);
    }
}

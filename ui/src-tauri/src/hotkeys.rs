//! Global hotkeys (Befehlsleiste, Text an Claude, Sofort-Wiederholung).
//!
//! A dedicated thread registers them with `RegisterHotKey` and pumps its
//! message queue; each press is forwarded as `hotkey://<name>`. Changing a
//! hotkey in the settings re-registers everything via a thread message.

use std::sync::atomic::{AtomicU32, Ordering};

use tauri::{AppHandle, Emitter};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY,
};

/// (settings key, event name)
pub const HOTKEYS: &[(&str, &str)] = &[
    ("hotkey_palette", "palette"),
    ("hotkey_claude", "claude"),
    ("hotkey_replay", "replay"),
    ("hotkey_browser", "browser"),
];

const WM_RELOAD: u32 = WM_APP + 1;
static THREAD: AtomicU32 = AtomicU32::new(0);

/// "Ctrl+Alt+C" → (modifiers, virtual key). Case-insensitive, German aliases ok.
pub fn parse(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "strg" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" | "umschalt" => mods |= MOD_SHIFT,
            "win" | "super" => mods |= MOD_WIN,
            "" => return None,
            k => {
                if key.is_some() {
                    return None;
                }
                key = Some(vk(k)?);
            }
        }
    }
    // A bare key without modifier would swallow normal typing.
    if mods.0 == 0 {
        return None;
    }
    Some((mods, key?))
}

fn vk(k: &str) -> Option<u32> {
    let named = match k {
        "space" | "leertaste" => 0x20,
        "enter" | "eingabe" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "insert" | "einfg" => 0x2D,
        "home" | "pos1" => 0x24,
        "end" | "ende" => 0x23,
        "pause" => 0x13,
        "print" | "druck" => 0x2C,
        _ => 0,
    };
    if named != 0 {
        return Some(named);
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    let c = k.chars().next()?;
    if k.chars().count() == 1 && c.is_ascii_alphanumeric() {
        return Some(c.to_ascii_uppercase() as u32);
    }
    None
}

fn register_all() -> Vec<String> {
    let mut failed = Vec::new();
    for (i, (key, _)) in HOTKEYS.iter().enumerate() {
        let id = i as i32 + 1;
        // SAFETY: thread-bound hotkeys (no window); unregister is harmless.
        unsafe {
            let _ = UnregisterHotKey(None, id);
        }
        let text = crate::settings::get_str(key);
        if text.trim().is_empty() {
            continue;
        }
        match parse(&text) {
            Some((mods, vk)) => {
                // SAFETY: plain FFI call.
                if unsafe { RegisterHotKey(None, id, mods | MOD_NOREPEAT, vk) }.is_err() {
                    failed.push(text);
                }
            }
            None => failed.push(text),
        }
    }
    failed
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || {
            // SAFETY: thread id of the current thread.
            THREAD.store(
                unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
                Ordering::SeqCst,
            );
            let report = |app: &AppHandle, failed: Vec<String>| {
                if !failed.is_empty() {
                    tracing::warn!("Tastenkürzel belegt oder ungültig: {failed:?}");
                    let _ = app.emit(
                        "island://toast",
                        serde_json::json!({
                            "text": crate::trf!("Tastenkürzel nicht verfügbar: {}", "Shortcut unavailable: {}", failed.join(", ")),
                            "ok": false
                        }),
                    );
                }
            };
            report(&app, register_all());
            let mut msg = MSG::default();
            // SAFETY: standard message loop for this thread's queue.
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                match msg.message {
                    WM_HOTKEY => {
                        let i = msg.wParam.0.saturating_sub(1);
                        if let Some((_, name)) = HOTKEYS.get(i) {
                            if *name == "claude" {
                                // Grab the selection right away, before focus moves.
                                let app = app.clone();
                                std::thread::spawn(
                                    move || match crate::claudetext::grab_selection() {
                                        Ok(t) => {
                                            let _ = app.emit("claude://text", t);
                                        }
                                        Err(e) => {
                                            let _ = app.emit(
                                                "island://toast",
                                                serde_json::json!({ "text": e, "ok": false }),
                                            );
                                        }
                                    },
                                );
                            } else if *name == "browser" {
                                // Read the tab now, while the browser is still in front.
                                let tab = crate::browser::active_tab();
                                let _ = app.emit("browser://open", tab);
                            } else if *name == "replay" {
                                crate::replay::save(&app);
                            } else {
                                let _ = app.emit(&format!("hotkey://{name}"), ());
                            }
                        }
                    }
                    WM_RELOAD => report(&app, register_all()),
                    _ => {}
                }
            }
        })
        .expect("spawn hotkey thread");
}

/// Re-read the hotkeys after a settings change.
pub fn reload() {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        // SAFETY: posting to our own hotkey thread.
        unsafe {
            let _ = PostThreadMessageW(t, WM_RELOAD, Default::default(), Default::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hotkeys() {
        assert_eq!(parse("Alt+Space"), Some((MOD_ALT, 0x20)));
        assert_eq!(
            parse("ctrl+alt+c"),
            Some((MOD_CONTROL | MOD_ALT, b'C' as u32))
        );
        assert_eq!(
            parse("Strg+Umschalt+F5"),
            Some((MOD_CONTROL | MOD_SHIFT, 0x74))
        );
        assert_eq!(parse("Win+1"), Some((MOD_WIN, b'1' as u32)));
    }

    #[test]
    fn rejects_bad_hotkeys() {
        assert_eq!(parse("C"), None, "no modifier");
        assert_eq!(parse("Ctrl+"), None);
        assert_eq!(parse("Ctrl+A+B"), None);
        assert_eq!(parse("Ctrl+ä"), None);
    }
}

//! Markierten Text an Claude: a hotkey copies the current selection (Ctrl+C
//! is sent to the active app); the island offers Erklären / Übersetzen /
//! Umformulieren / Zusammenfassen / eigene Frage and sends it into the
//! Claude chat (see claudechat.rs).

use std::time::{Duration, Instant};

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn held(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: plain FFI query.
    (unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000) != 0
}

/// Copy the selection of the foreground app and return it.
pub fn grab_selection() -> Result<String, String> {
    // Wait until the hotkey's modifiers are released, or Ctrl+C would
    // arrive as Ctrl+Alt+C.
    let t = Instant::now();
    while [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|k| held(*k))
    {
        if t.elapsed() > Duration::from_secs(2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    // SAFETY: plain FFI query.
    let before = unsafe { GetClipboardSequenceNumber() };
    let inputs = [
        key(VK_CONTROL, false),
        key(VK_C, false),
        key(VK_C, true),
        key(VK_CONTROL, true),
    ];
    // SAFETY: valid INPUT array.
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    let t = Instant::now();
    // SAFETY: plain FFI query.
    while unsafe { GetClipboardSequenceNumber() } == before {
        if t.elapsed() > Duration::from_millis(800) {
            return Err(crate::i18n::tr("Nichts markiert", "Nothing selected").into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(40));
    let text = arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .map_err(|_| {
            crate::i18n::tr("Die Auswahl ist kein Text", "The selection isn't text").to_string()
        })?;
    if text.trim().is_empty() {
        return Err(crate::i18n::tr("Nichts markiert", "Nothing selected").into());
    }
    Ok(text.chars().take(30_000).collect())
}

pub fn instruction(action: &str, custom: &str, has_text: bool) -> String {
    instruction_in(action, custom, has_text, crate::i18n::en())
}

fn instruction_in(action: &str, custom: &str, has_text: bool, en: bool) -> String {
    if en {
        return match action {
            "erklaeren" => "Explain the following text briefly and clearly in English.".into(),
            "uebersetzen" => "Translate the following text. If it is English, into German, otherwise into English. Output only the translation.".into(),
            "umformulieren" => "Rewrite the following text to be clearer and more fluent, same language and same tone. Output only the new text.".into(),
            "zusammenfassen" => "Summarize the following text in a few bullet points in English.".into(),
            "korrigieren" => "Correct the spelling and grammar of the following text. Output only the corrected text.".into(),
            _ if !has_text => custom.trim().to_string(),
            _ => format!("{}\n\nRefer to the following text.", custom.trim()),
        };
    }
    match action {
        "erklaeren" => "Erkläre den folgenden Text kurz und verständlich auf Deutsch.".into(),
        "uebersetzen" => "Übersetze den folgenden Text. Ist er Deutsch, ins Englische, sonst ins Deutsche. Gib nur die Übersetzung aus.".into(),
        "umformulieren" => "Formuliere den folgenden Text klarer und flüssiger, gleiche Sprache und gleicher Ton. Gib nur den neuen Text aus.".into(),
        "zusammenfassen" => "Fasse den folgenden Text in wenigen Stichpunkten auf Deutsch zusammen.".into(),
        "korrigieren" => "Korrigiere Rechtschreibung und Grammatik des folgenden Textes. Gib nur den korrigierten Text aus.".into(),
        _ if !has_text => custom.trim().to_string(),
        _ => format!("{}\n\nBeziehe dich auf den folgenden Text.", custom.trim()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions() {
        assert!(instruction_in("uebersetzen", "", true, false).contains("Übersetze"));
        assert!(instruction_in("uebersetzen", "", true, true).contains("into German"));
        assert!(
            instruction_in("frage", "Was heißt das?", true, false).starts_with("Was heißt das?")
        );
        assert!(
            instruction_in("frage", "What?", true, true).ends_with("Refer to the following text.")
        );
        assert_eq!(instruction("frage", " Wie spät? ", false), "Wie spät?");
    }
}

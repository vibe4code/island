//! UI language: German or English.
//!
//! Setting `sprache`: `"auto"` (default: German if Windows itself is German,
//! otherwise English), `"de"` or `"en"`. Texts are written inline as pairs:
//!
//! ```ignore
//! let label = tr("Beenden", "Quit");                    // &'static str
//! let msg = trf!("{n} Dateien empfangen", "{n} files received"); // String
//! ```

use std::sync::atomic::{AtomicU8, Ordering};

/// 0 = not resolved yet, 1 = German, 2 = English.
static LANG: AtomicU8 = AtomicU8::new(0);

/// Windows display language is German.
fn system_is_german() -> bool {
    // LANGID: low 10 bits are the primary language, 0x07 = German.
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    id & 0x3ff == 0x07
}

fn resolve() -> u8 {
    match crate::settings::get_str("sprache").as_str() {
        "de" => 1,
        "en" => 2,
        _ if system_is_german() => 1,
        _ => 2,
    }
}

/// Re-read the setting (after the user changed it).
pub fn reload() {
    LANG.store(resolve(), Ordering::Relaxed);
}

/// The island speaks English.
pub fn en() -> bool {
    let mut v = LANG.load(Ordering::Relaxed);
    if v == 0 {
        v = resolve();
        LANG.store(v, Ordering::Relaxed);
    }
    v == 2
}

/// `"de"` or `"en"`, as the UI uses it.
pub fn code() -> &'static str {
    if en() {
        "en"
    } else {
        "de"
    }
}

/// Pick the text for the current language.
pub fn tr(de: &'static str, en: &'static str) -> &'static str {
    pick(self::en(), de, en)
}

fn pick<'a>(english: bool, de: &'a str, en: &'a str) -> &'a str {
    if english {
        en
    } else {
        de
    }
}

/// Like [`tr`], but both texts are `format!` strings (inline captures work).
#[macro_export]
macro_rules! trf {
    ($de:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::en() {
            format!($en $(, $arg)*)
        } else {
            format!($de $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    // Pure checks only: the global language is shared with tests running in parallel.
    #[test]
    fn picks_language() {
        assert_eq!(super::pick(true, "Ja", "Yes"), "Yes");
        assert_eq!(super::pick(false, "Ja", "Yes"), "Ja");
        let n = 3;
        let s = trf!("{n} Dateien", "{n} files");
        assert!(s == "3 Dateien" || s == "3 files");
        let s = trf!("{} Dateien", "{} files", n);
        assert!(s == "3 Dateien" || s == "3 files");
    }
}

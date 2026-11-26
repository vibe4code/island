//! Start with Windows: a value in HKCU\...\CurrentVersion\Run (no admin needed).
//!
//! Setting `autostart` (bool). [`apply`] runs at startup and whenever the
//! setting changes, so the entry always points at the exe that is running.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ,
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("Island");

/// Write or remove the Run entry according to the setting.
pub fn apply() -> Result<(), String> {
    let on = crate::settings::get_bool("autostart");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Debug builds load the UI from the Vite dev server, so they can't start alone.
    if on && cfg!(debug_assertions) {
        return Ok(());
    }
    set(on.then(|| format!("\"{}\"", exe.display())))
}

fn set(command: Option<String>) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, KEY_SET_VALUE, &mut key)
            .ok()
            .map_err(|e| e.to_string())?;
        let res = match command {
            Some(cmd) => {
                let wide: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
                let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
                RegSetValueExW(key, NAME, None, REG_SZ, Some(bytes)).ok()
            }
            None => {
                let r = RegDeleteValueW(key, NAME);
                if r == ERROR_FILE_NOT_FOUND { Ok(()) } else { r.ok() }
            }
        };
        let _ = RegCloseKey(key);
        res.map_err(|e| e.to_string())
    }
}

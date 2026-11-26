//! Start with Windows: a logon task in the Task Scheduler (no admin needed).
//!
//! Setting `autostart` (bool). [`apply`] runs at startup and whenever the
//! setting changes, so the task always points at the exe that is running.
//!
//! A plain `HKCU\...\Run` entry was tried first, but Windows skipped it at
//! sign-in on some systems; the scheduled task starts reliably. Older Run
//! entries are removed.

use std::os::windows::process::CommandExt;
use std::process::Command;

use crate::i18n::tr;

use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
};

const TASK: &str = "Island";
const NO_WINDOW: u32 = 0x0800_0000;

/// Create or remove the logon task according to the setting.
pub fn apply() -> Result<(), String> {
    remove_run_entry();
    let on = crate::settings::get_bool("autostart");
    // Debug builds load the UI from the Vite dev server, so they can't start alone.
    if on && cfg!(debug_assertions) {
        return Ok(());
    }
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        create(&exe.display().to_string())
    } else {
        delete()
    }
}

fn schtasks(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("schtasks.exe")
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())
}

fn create(exe: &str) -> Result<(), String> {
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(d), Ok(u)) => format!("{d}\\{u}"),
        (_, Ok(u)) => u,
        _ => return Err(tr("Benutzername unbekannt", "Unknown user name").into()),
    };
    let xml = task_xml(&esc(&user), &esc(exe));
    let file = std::env::temp_dir().join("island-autostart.xml");
    // schtasks expects UTF-16 with BOM for this encoding declaration.
    let bytes: Vec<u8> = [0xFEFFu16]
        .into_iter()
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let out = schtasks(&["/Create", "/TN", TASK, "/XML", &file.display().to_string(), "/F"]);
    let _ = std::fs::remove_file(&file);
    let out = out?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn delete() -> Result<(), String> {
    let exists = schtasks(&["/Query", "/TN", TASK])?.status.success();
    if exists {
        let out = schtasks(&["/Delete", "/TN", TASK, "/F"])?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
    }
    Ok(())
}

/// Logon trigger for this user, no time limit, runs on battery too.
fn task_xml(user: &str, exe: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Island</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT3S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>
"#
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Remove the Run entry older versions wrote.
fn remove_run_entry() {
    const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, KEY_SET_VALUE, &mut key).is_ok() {
            let _ = RegDeleteValueW(key, w!("Island"));
            let _ = RegCloseKey(key);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn xml_escapes_path() {
        let x = super::task_xml("PC\\me", &super::esc(r"C:\A & B\island-ui.exe"));
        assert!(x.contains(r"<Command>C:\A &amp; B\island-ui.exe</Command>"));
        assert!(x.contains("<UserId>PC\\me</UserId>"));
    }
}

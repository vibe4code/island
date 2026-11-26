//! SSH in the island: running `ssh.exe` sessions (click → bring their terminal
//! to the front) and hosts from `~/.ssh/config` (click → open a new session).
//!
//! Runs in the UI process on purpose: it needs the user's own processes,
//! home directory and desktop – none of which the SYSTEM service should touch.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::{AppHandle, Emitter};

const POLL: Duration = Duration::from_secs(3);
const CLIENTS: &[&str] = &["ssh.exe", "ssh"];

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Session {
    pub pid: u32,
    /// `user@host` as typed, or the config alias.
    pub target: String,
    /// Seconds since the session started.
    pub age_s: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct SshState {
    pub active: Vec<Session>,
    /// Hosts from ~/.ssh/config (no wildcards), for one-click connect.
    pub hosts: Vec<String>,
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("ssh".into())
        .spawn(move || {
            let Ok(mut sys) = System::new() else {
                tracing::warn!("Prozessliste nicht lesbar – keine SSH-Anzeige");
                return;
            };
            loop {
                // Tiny payload every few seconds; also keeps session ages fresh.
                let _ = app.emit("ssh://state", collect(&mut sys));
                std::thread::sleep(POLL);
            }
        })
        .expect("spawn ssh thread");
}

pub fn collect(sys: &mut System) -> SshState {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet),
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut active: Vec<Session> = sys
        .processes()
        .iter()
        .filter(|(_, p)| {
            CLIENTS
                .iter()
                .any(|c| p.name().eq_ignore_ascii_case(std::ffi::OsStr::new(c)))
        })
        .filter_map(|(pid, p)| {
            let args: Vec<String> = p
                .cmd()
                .iter()
                .skip(1)
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            Some(Session {
                pid: pid.as_u32(),
                target: destination(&args)?,
                age_s: now.saturating_sub(p.start_time()),
            })
        })
        .collect();
    active.sort_by_key(|s| s.age_s);

    let hosts = home()
        .map(|h| h.join(".ssh").join("config"))
        .map(|p| config_hosts(&p))
        .unwrap_or_default();
    SshState { active, hosts }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// Options of OpenSSH's `ssh` that take a value (`ssh -p 22 host`).
const WITH_VALUE: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// The destination argument of an `ssh` command line, if any.
pub fn destination(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            return args.get(i + 1).cloned();
        }
        if let Some(flags) = a.strip_prefix('-') {
            // Combined flags like `-vp 22`: a value-taking flag consumes the
            // rest of this arg, or the next arg if it is last.
            for (n, c) in flags.char_indices() {
                if WITH_VALUE.contains(c) {
                    if n + c.len_utf8() == flags.len() {
                        i += 1; // value is the next argument
                    }
                    break;
                }
            }
            i += 1;
            continue;
        }
        return Some(a.strip_prefix("ssh://").unwrap_or(a).to_string());
    }
    None
}

/// `Host` aliases from an ssh config (wildcard patterns skipped).
pub fn config_hosts(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_config_hosts(&text)
}

pub fn parse_config_hosts(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.lines()
        .map(str::trim)
        .filter_map(|l| {
            let (key, rest) = l.split_once(|c: char| c.is_whitespace() || c == '=')?;
            key.eq_ignore_ascii_case("host").then_some(rest)
        })
        .flat_map(|rest| rest.split_whitespace())
        .filter(|h| !h.contains(['*', '?', '!']) && valid_host(h))
        .filter(|h| seen.insert(h.to_string()))
        .map(str::to_string)
        .collect()
}

/// Accept only plain host names / aliases, so nothing can be smuggled into
/// the command line as an extra ssh option.
pub fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && !h.starts_with('-')
        && h.len() <= 255
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-@:[]".contains(c))
}

/// Open a new terminal running `ssh <host>` (Windows Terminal if present).
pub fn open(host: &str) -> Result<(), String> {
    if !valid_host(host) {
        return Err(crate::trf!("ungültiger Host: {host}", "invalid host: {host}"));
    }
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

    let wt = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Microsoft\\WindowsApps\\wt.exe"))
        .filter(|p| p.exists());
    let result = match wt {
        Some(wt) => Command::new(wt)
            .args(["-w", "0", "new-tab", "--title", host, "ssh", host])
            .spawn(),
        None => Command::new("ssh")
            .arg(host)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn(),
    };
    result.map(|_| ()).map_err(|e| e.to_string())
}

/// Bring the terminal window hosting an ssh process to the front.
/// Walks up the parent chain (ssh → shell → terminal) until a process owns
/// a visible top-level window. Windows Terminal is focused as a whole;
/// it offers no API to select a specific tab.
pub fn focus(pid: u32) -> Result<(), String> {
    let mut sys = System::new().map_err(|e| e.to_string())?;
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let windows = top_level_windows();
    let mut cur = Some(Pid::from_u32(pid));
    for _ in 0..8 {
        let Some(p) = cur else { break };
        if let Some(&(_, hwnd)) = windows.iter().find(|(wp, _)| *wp == p.as_u32()) {
            activate(hwnd);
            return Ok(());
        }
        cur = sys.process(p).and_then(|pr| pr.parent());
    }
    Err(crate::i18n::tr("kein Terminalfenster zu dieser Sitzung gefunden", "no terminal window found for this session").into())
}

fn top_level_windows() -> Vec<(u32, isize)> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Vec passed below, alive for the whole call.
        let out = unsafe { &mut *(lp.0 as *mut Vec<(u32, isize)>) };
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindow(hwnd, GW_OWNER).is_err() {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                out.push((pid, hwnd.0 as isize));
            }
        }
        true.into()
    }

    let mut out: Vec<(u32, isize)> = Vec::new();
    // SAFETY: callback only touches `out` through the pointer we pass.
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

fn activate(raw: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    let hwnd = HWND(raw as *mut core::ffi::c_void);
    // SAFETY: hwnd came from EnumWindows moments ago; calls tolerate stale handles.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // Allowed: the user just clicked our window, so we own the last input.
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn finds_destination() {
        assert_eq!(destination(&a("pi@raspi")).as_deref(), Some("pi@raspi"));
        assert_eq!(
            destination(&a("-p 2222 -i key.pem root@srv uptime")).as_deref(),
            Some("root@srv")
        );
        assert_eq!(destination(&a("-vp 22 host")).as_deref(), Some("host"));
        assert_eq!(destination(&a("-p2222 host")).as_deref(), Some("host"));
        assert_eq!(
            destination(&a("-N -L 8080:localhost:80 gw")).as_deref(),
            Some("gw")
        );
        assert_eq!(
            destination(&a("ssh://me@box:22")).as_deref(),
            Some("me@box:22")
        );
        assert_eq!(destination(&a("-V")), None);
    }

    #[test]
    fn parses_config() {
        let cfg = "Host *\n  ForwardAgent no\nHost nas nas2\n  HostName 10.0.0.5\nhost=pi\nHost !bad *.corp\nHost nas\nHost -oProxyCommand=evil\n";
        assert_eq!(parse_config_hosts(cfg), ["nas", "nas2", "pi"]);
    }

    #[test]
    fn rejects_option_injection() {
        assert!(!valid_host("-oProxyCommand=calc"));
        assert!(!valid_host("a b"));
        assert!(!valid_host("host;calc"));
        assert!(valid_host("me@server-1.example.com"));
    }
}

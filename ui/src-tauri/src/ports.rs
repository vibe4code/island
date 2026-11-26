//! "Wer belegt welchen Port?" – listening TCP sockets with their process,
//! and a way to end that process.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::{Pid, ProcessesToUpdate, System};
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Listener {
    pub port: u16,
    pub pid: u32,
    pub process: String,
    /// "alle" for 0.0.0.0 / ::, otherwise the bound address.
    pub address: String,
    /// Only reachable from this machine (127.0.0.1 / ::1).
    pub local_only: bool,
    /// Set when the port answers HTTP – then it can be opened in the browser.
    pub web: Option<String>,
}

fn table(family: u16) -> Vec<u8> {
    let mut size = 0u32;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        // SAFETY: buffer sized by the previous call (two-call pattern).
        let r = unsafe {
            GetExtendedTcpTable(
                Some(if buf.is_empty() {
                    std::ptr::null_mut()
                } else {
                    buf.as_mut_ptr() as *mut _
                }),
                &mut size,
                false,
                family as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if r == NO_ERROR.0 {
            return buf;
        }
        if r != ERROR_INSUFFICIENT_BUFFER.0 {
            return Vec::new();
        }
        buf = vec![0u8; size as usize + 256];
    }
    Vec::new()
}

/// All listening TCP ports, one entry per (port, process).
pub fn list() -> Vec<Listener> {
    let mut found: BTreeMap<(u16, u32), Listener> = BTreeMap::new();
    let mut add = |port: u16, pid: u32, address: String, local_only: bool| {
        found
            .entry((port, pid))
            .and_modify(|l| {
                // Prefer the "widest" binding for display.
                if !local_only && l.local_only {
                    l.local_only = false;
                    l.address.clone_from(&address);
                }
            })
            .or_insert(Listener {
                port,
                pid,
                process: String::new(),
                address,
                local_only,
                web: None,
            });
    };

    let v4 = table(AF_INET.0);
    if v4.len() >= 4 {
        // SAFETY: GetExtendedTcpTable filled a MIB_TCPTABLE_OWNER_PID.
        let t = unsafe { &*(v4.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
        let rows = unsafe { std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize) };
        for r in rows {
            let port = u16::from_be((r.dwLocalPort & 0xFFFF) as u16);
            let ip = std::net::Ipv4Addr::from(u32::from_be(r.dwLocalAddr));
            let (address, local) = if ip.is_unspecified() {
                (crate::i18n::tr("alle", "all").to_string(), false)
            } else {
                (ip.to_string(), ip.is_loopback())
            };
            add(port, r.dwOwningPid, address, local);
        }
    }
    let v6 = table(AF_INET6.0);
    if v6.len() >= 4 {
        // SAFETY: GetExtendedTcpTable filled a MIB_TCP6TABLE_OWNER_PID.
        let t = unsafe { &*(v6.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID) };
        let rows = unsafe { std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize) };
        for r in rows {
            let port = u16::from_be((r.dwLocalPort & 0xFFFF) as u16);
            let ip = std::net::Ipv6Addr::from(r.ucLocalAddr);
            let (address, local) = if ip.is_unspecified() {
                (crate::i18n::tr("alle", "all").to_string(), false)
            } else {
                (format!("[{ip}]"), ip.is_loopback())
            };
            add(port, r.dwOwningPid, address, local);
        }
    }

    let mut sys = System::new().ok();
    if let Some(s) = sys.as_mut() {
        s.refresh_processes(ProcessesToUpdate::All, true);
    }
    let list: Vec<Listener> = found
        .into_values()
        .map(|mut l| {
            l.process = match l.pid {
                0 => crate::i18n::tr("Leerlauf", "Idle").into(),
                4 => "System".into(),
                pid => sys
                    .as_ref()
                    .and_then(|s| s.process(Pid::from_u32(pid)))
                    .map(|p| p.name().to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("PID {pid}")),
            };
            l
        })
        .collect();
    probe_all(list)
}

/// Databases, brokers and Windows' own ports never speak HTTP – don't poke them.
const NO_PROBE: &[u16] = &[
    135, 139, 445, 1433, 2181, 3306, 5432, 5672, 6379, 9092, 11211, 27017,
];
const CACHE_FOR: Duration = Duration::from_secs(60);

type Cache = Mutex<HashMap<(u16, u32), (Instant, Option<String>)>>;
fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Cache::default)
}

/// Check (in parallel, cached for a minute) which ports answer HTTP.
fn probe_all(mut list: Vec<Listener>) -> Vec<Listener> {
    let me = std::process::id();
    std::thread::scope(|scope| {
        for l in list
            .iter_mut()
            .filter(|l| l.pid > 4 && l.pid != me && !NO_PROBE.contains(&l.port))
        {
            let key = (l.port, l.pid);
            let cached = cache().lock().ok().and_then(|c| {
                c.get(&key)
                    .filter(|(t, _)| t.elapsed() < CACHE_FOR)
                    .map(|(_, u)| u.clone())
            });
            if let Some(url) = cached {
                l.web = url;
                continue;
            }
            scope.spawn(move || {
                l.web = probe(&l.address, l.port);
                if let Ok(mut c) = cache().lock() {
                    c.insert(key, (Instant::now(), l.web.clone()));
                }
            });
        }
    });
    list
}

/// Targets to try for a listener's bound address, plus the URL to show.
fn targets(address: &str, port: u16) -> (Vec<SocketAddr>, String) {
    let local = |ip: IpAddr| SocketAddr::new(ip, port);
    match address {
        "alle" | "all" => (
            vec![
                local(Ipv4Addr::LOCALHOST.into()),
                local(Ipv6Addr::LOCALHOST.into()),
            ],
            format!("http://localhost:{port}/"),
        ),
        a => {
            let ip: Option<IpAddr> = a.trim_matches(['[', ']']).parse().ok();
            match ip {
                Some(ip) if ip.is_loopback() => {
                    (vec![local(ip)], format!("http://localhost:{port}/"))
                }
                Some(IpAddr::V6(v6)) => (vec![local(v6.into())], format!("http://[{v6}]:{port}/")),
                Some(ip) => (vec![local(ip)], format!("http://{ip}:{port}/")),
                None => (vec![], String::new()),
            }
        }
    }
}

/// One harmless `GET /` – a web server answers with "HTTP/".
fn probe(address: &str, port: u16) -> Option<String> {
    let (addrs, url) = targets(address, port);
    for a in addrs {
        let Ok(mut s) = TcpStream::connect_timeout(&a, Duration::from_millis(250)) else {
            continue;
        };
        s.set_read_timeout(Some(Duration::from_millis(500))).ok();
        s.set_write_timeout(Some(Duration::from_millis(250))).ok();
        let req = format!(
            "GET / HTTP/1.0
Host: localhost:{port}
User-Agent: Island

"
        );
        if s.write_all(req.as_bytes()).is_err() {
            continue;
        }
        let mut buf = [0u8; 5];
        if s.read_exact(&mut buf).is_ok() && &buf == b"HTTP/" {
            return Some(url);
        }
        return None;
    }
    None
}

/// Open a URL that `probe` produced (http, local or bound address only).
pub fn open(url: &str) -> Result<(), String> {
    let ok = url.starts_with("http://")
        && url.ends_with('/')
        && url.len() < 80
        && url["http://".len()..url.len() - 1]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:[]-".contains(c));
    if !ok {
        return Err(crate::i18n::tr("Ungültige Adresse", "Invalid address").into());
    }
    std::process::Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// End the process behind a port. System processes are refused.
pub fn kill(pid: u32) -> Result<String, String> {
    if pid <= 4 || pid == std::process::id() {
        return Err(crate::i18n::tr("Dieser Prozess kann nicht beendet werden", "This process can't be closed").into());
    }
    let mut sys = System::new().map_err(|e| e.to_string())?;
    sys.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true);
    let p = sys
        .process(Pid::from_u32(pid))
        .ok_or(crate::i18n::tr("Prozess nicht mehr vorhanden", "Process no longer exists"))?;
    let name = p.name().to_string_lossy().into_owned();
    if p.kill() {
        Ok(name)
    } else {
        Err(crate::trf!("{name} lässt sich nicht beenden (Rechte?)", "{name} can't be closed (permissions?)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_own_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let found = list();
        let me = found
            .iter()
            .find(|x| x.port == port)
            .expect("own port listed");
        assert_eq!(me.pid, std::process::id());
        assert!(me.local_only);
        assert!(
            me.process.to_lowercase().contains("island"),
            "{}",
            me.process
        );
    }

    #[test]
    fn detects_http_server() {
        use std::net::TcpListener;
        // A tiny "web server" that answers once.
        let web = TcpListener::bind("127.0.0.1:0").unwrap();
        let wport = web.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = web.accept() {
                let mut b = [0u8; 256];
                let _ = c.read(&mut b);
                let _ = c.write_all(
                    b"HTTP/1.0 200 OK

hi",
                );
            }
        });
        // A non-HTTP service that answers with its own banner.
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let oport = other.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut c, _)) = other.accept() {
                let _ = c.write_all(
                    b"-ERR unknown command
",
                );
            }
        });
        assert_eq!(
            probe("127.0.0.1", wport),
            Some(format!("http://localhost:{wport}/"))
        );
        assert_eq!(probe("127.0.0.1", oport), None);
    }

    #[test]
    fn open_rejects_foreign_urls() {
        assert!(open("https://evil.example/").is_err());
        assert!(open("http://localhost:1420/?x=1").is_err());
        assert!(open("file:///C:/Windows").is_err());
    }

    #[test]
    fn refuses_system() {
        assert!(kill(4).is_err());
        assert!(kill(std::process::id()).is_err());
    }
}

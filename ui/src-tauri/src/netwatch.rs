//! Internet-Wächter: latency to two well-known servers every 15 s, alert
//! when the connection drops (and when it's back), VPN detection, plus
//! public IP and a speedtest on demand.

use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct NetState {
    pub online: bool,
    /// Round trip of a TCP connect in ms.
    pub latency_ms: Option<u32>,
    /// Names of active VPN adapters.
    pub vpn: Vec<String>,
    pub public_ip: Option<String>,
    pub speed_mbit: Option<f64>,
    pub offline_since_ms: Option<u64>,
}

static STATE: Mutex<Option<NetState>> = Mutex::new(None);

pub fn get() -> NetState {
    STATE
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or_default()
}

fn update(f: impl FnOnce(&mut NetState)) -> NetState {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(NetState::default);
    f(s);
    s.clone()
}

fn probe() -> Option<u32> {
    let targets: [SocketAddr; 2] = [([1, 1, 1, 1], 443).into(), ([8, 8, 8, 8], 443).into()];
    targets.iter().find_map(|a| {
        let t = Instant::now();
        TcpStream::connect_timeout(a, Duration::from_secs(3))
            .ok()
            .map(|_| t.elapsed().as_millis() as u32)
    })
}

/// Active adapters that look like VPNs (WireGuard, Tailscale, OpenVPN …).
fn vpn_adapters() -> Vec<String> {
    use sysinfo::Networks;
    const HINTS: &[&str] = &[
        "wireguard",
        "tailscale",
        "openvpn",
        "tap-",
        "wintun",
        "vpn",
        "zerotier",
        "nordlynx",
        "proton",
    ];
    let Ok(n) = Networks::new_with_refreshed_list() else {
        return Vec::new();
    };
    n.iter()
        .filter(|(name, d)| {
            let l = name.to_string_lossy().to_lowercase();
            HINTS.iter().any(|h| l.contains(h)) && d.total_received() + d.total_transmitted() > 0
        })
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect()
}

pub fn public_ip() -> Result<String, String> {
    let ip = crate::net::get_text("https://api.ipify.org")?
        .trim()
        .to_string();
    if ip.parse::<std::net::IpAddr>().is_err() {
        return Err(crate::i18n::tr("Antwort unlesbar", "Unreadable response").into());
    }
    update(|s| s.public_ip = Some(ip.clone()));
    Ok(ip)
}

pub fn speedtest() -> Result<f64, String> {
    let mbit = crate::net::speedtest(25_000_000)?;
    update(|s| s.speed_mbit = Some(mbit));
    Ok(mbit)
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("netwatch".into())
        .spawn(move || {
            let mut fails = 0;
            let mut was_online = true;
            loop {
                let lat = probe();
                fails = if lat.is_some() { 0 } else { fails + 1 };
                // Two misses in a row = offline (one can be a hiccup).
                let online = fails < 2;
                let vpn = vpn_adapters();
                let since = get().offline_since_ms;
                let s = update(|s| {
                    s.online = online;
                    s.latency_ms = lat;
                    s.vpn = vpn;
                    s.offline_since_ms = if online { None } else { since.or(Some(island_proto::now_ms())) };
                });
                if was_online && !online {
                    let _ = app.emit(
                        "island://alert",
                        serde_json::json!({
                            "id": format!("net-down-{}", island_proto::now_ms()),
                            "severity": "warning",
                            "title": crate::i18n::tr("Internet weg", "Internet down"),
                            "detail": crate::i18n::tr("Keine Verbindung zu 1.1.1.1 und 8.8.8.8", "No connection to 1.1.1.1 and 8.8.8.8"),
                            "ts_ms": island_proto::now_ms(),
                        }),
                    );
                } else if !was_online && online {
                    let mins = since.map(|t| (island_proto::now_ms() - t) / 60_000).unwrap_or(0);
                    let _ = app.emit(
                        "island://toast",
                        serde_json::json!({ "text": crate::trf!("Internet wieder da (nach {mins} min)", "Internet back (after {mins} min)"), "ok": true }),
                    );
                }
                was_online = online;
                let _ = app.emit("net://state", &s);
                std::thread::sleep(Duration::from_secs(15));
            }
        })
        .expect("spawn netwatch thread");
}

//! „Ans Handy schicken“ ohne Cloud: Island serves one file or text on your
//! local network under a random, single-purpose link for 10 minutes and
//! shows it as a QR code. Scan with the phone camera (same Wi-Fi) → open or
//! download. Nothing leaves your network.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

const LIFETIME: Duration = Duration::from_secs(600);

#[derive(Clone)]
enum Payload {
    Text(String),
    File(PathBuf),
}

struct Share {
    token: String,
    payload: Payload,
    until: Instant,
}

static CURRENT: Mutex<Option<Share>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize)]
pub struct Offer {
    pub url: String,
    pub qr_svg: String,
    pub expires_s: u64,
}

/// LAN address of this PC (no packet is sent; the OS picks the route).
pub(crate) fn lan_ip() -> Option<std::net::IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

pub(crate) fn token() -> String {
    // 128 bits from the OS RNG via random UUID-like bytes.
    let mut b = [0u8; 16];
    getrandom(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn getrandom(buf: &mut [u8]) {
    use windows::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    // SAFETY: valid buffer; system RNG.
    unsafe {
        let _ = BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    }
}

pub(crate) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn respond(mut s: TcpStream) {
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut line = String::new();
    if BufReader::new(&s).read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let share = CURRENT.lock().ok().and_then(|g| {
        g.as_ref()
            .filter(|sh| {
                sh.until > Instant::now() && path.trim_start_matches('/').starts_with(&sh.token)
            })
            .map(|sh| sh.payload.clone())
    });
    let mut send = |status: &str, ctype: &str, extra: &str, body: &[u8]| {
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n{extra}Cache-Control: no-store\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = s.write_all(head.as_bytes());
        let _ = s.write_all(body);
    };
    match share {
        None => send(
            "404 Not Found",
            "text/plain; charset=utf-8",
            "",
            crate::i18n::tr("Link abgelaufen", "Link expired").as_bytes(),
        ),
        Some(Payload::Text(t)) => {
            let body = format!(
                "<!doctype html><html lang={}><meta charset=utf-8><meta name=viewport content='width=device-width'>\
                 <title>Island</title><body style='font:18px system-ui;padding:20px;background:#000;color:#fff'>\
                 <pre id=t style='white-space:pre-wrap;word-break:break-word'>{}</pre>\
                 <button onclick=\"navigator.clipboard.writeText(document.getElementById('t').innerText)\" \
                 style='font:inherit;padding:10px 18px;border-radius:20px;border:0'>{}</button></body>",
                crate::i18n::code(),
                html_escape(&t),
                crate::i18n::tr("Kopieren", "Copy")
            );
            send("200 OK", "text/html; charset=utf-8", "", body.as_bytes());
        }
        Some(Payload::File(p)) => {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let ascii: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_graphic() || c == ' ' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            match std::fs::File::open(&p) {
                Ok(mut f) => {
                    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\n\
                         Content-Disposition: attachment; filename=\"{}\"; filename*=UTF-8''{}\r\nConnection: close\r\n\r\n",
                        ascii.replace('"', ""),
                        crate::net::enc(&name).replace('+', "%20")
                    );
                    if s.write_all(head.as_bytes()).is_ok() {
                        let mut buf = vec![0u8; 64 * 1024];
                        while let Ok(n) = f.read(&mut buf) {
                            if n == 0 || s.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                    }
                }
                Err(_) => send(
                    "404 Not Found",
                    "text/plain",
                    "",
                    crate::i18n::tr("Datei nicht mehr vorhanden", "File no longer exists").as_bytes(),
                ),
            }
        }
    }
}

fn start(payload: Payload, label: &str) -> Result<Offer, String> {
    let ip = lan_ip().ok_or(crate::i18n::tr("Kein Netzwerk gefunden", "No network found"))?;
    let listener = TcpListener::bind((ip, 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let tok = token();
    let url = format!(
        "http://{ip}:{port}/{tok}/{}",
        crate::net::enc(label).replace('+', "%20")
    );
    let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut g) = CURRENT.lock() {
        *g = Some(Share {
            token: tok,
            payload,
            until: Instant::now() + LIFETIME,
        });
    }
    listener.set_nonblocking(true).ok();
    std::thread::spawn(move || {
        let end = Instant::now() + LIFETIME;
        while Instant::now() < end && GENERATION.load(Ordering::SeqCst) == gen {
            match listener.accept() {
                Ok((s, _)) => {
                    s.set_nonblocking(false).ok();
                    std::thread::spawn(move || respond(s));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    });
    Ok(Offer {
        qr_svg: crate::qr::svg(&url)?,
        url,
        expires_s: LIFETIME.as_secs(),
    })
}

pub fn share_text(text: String) -> Result<Offer, String> {
    if text.trim().is_empty() || text.len() > 200_000 {
        return Err(crate::i18n::tr("Text leer oder zu lang", "Text empty or too long").into());
    }
    start(Payload::Text(text), "text")
}

pub fn share_file(path: String) -> Result<Offer, String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(crate::i18n::tr("Datei nicht gefunden", "File not found").into());
    }
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    start(Payload::File(p), &name)
}

pub fn stop() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut g) = CURRENT.lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens a LAN port (Windows Firewall may ask once) – run explicitly:
    /// cargo test -p island-ui -- --ignored serves_text
    #[test]
    #[ignore]
    fn serves_text_once_with_token_only() {
        let Ok(offer) = share_text("Hallo <Handy>".into()) else {
            return;
        }; // no network in CI
        let url = offer.url.trim_start_matches("http://");
        let (host, path) = url.split_once('/').unwrap();
        let get = |p: &str| {
            let mut s = TcpStream::connect(host).unwrap();
            write!(s, "GET /{p} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let ok = get(path);
        assert!(ok.starts_with("HTTP/1.1 200"));
        assert!(ok.contains("Hallo &lt;Handy&gt;"), "escaped");
        assert!(get("wrongtoken").starts_with("HTTP/1.1 404"));
        stop();
        assert!(offer.qr_svg.contains("<svg"));
    }

    #[test]
    fn tokens_are_random() {
        assert_ne!(token(), token());
        assert_eq!(token().len(), 32);
    }
}

//! Vom Handy empfangen – like AirDrop / Quick Share, but without cloud or
//! app: the island shows a QR code, the phone (same Wi-Fi) opens a small
//! upload page and sends photos, files or text straight to this PC.
//!
//! - Files land in `Downloads\Island` (never overwriting: "foto (2).jpg").
//! - Text goes to the clipboard.
//! - The link contains a random 128-bit token and works for 15 minutes or
//!   until you stop it. Only reachable on your local network.
//! - Uploads are raw streaming POSTs (one per file), so big videos don't
//!   need to fit into memory.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

const LIFETIME: Duration = Duration::from_secs(15 * 60);
const MAX_FILE: u64 = 8 * 1024 * 1024 * 1024;
const MAX_TEXT: u64 = 1024 * 1024;

static TOKEN: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize)]
pub struct Offer {
    pub url: String,
    pub qr_svg: String,
    pub expires_s: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Received {
    pub kind: &'static str,
    pub name: String,
    pub path: Option<String>,
    pub bytes: u64,
    pub ts_ms: u64,
}

pub(crate) fn target_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("USERPROFILE")?)
        .join("Downloads")
        .join("Island");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

/// Safe file name from what the phone sends (no paths, no reserved chars).
pub fn safe_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut n: String = base
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    n = n.trim().trim_matches('.').to_string();
    let stem = n.split('.').next().unwrap_or("").to_ascii_uppercase();
    const RESERVED: &[&str] = &["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "LPT1", "LPT2"];
    if n.is_empty() || RESERVED.contains(&stem.as_str()) {
        n = format!("datei-{}", island_proto::now_ms());
    }
    n.chars().take(150).collect()
}

pub(crate) fn free_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..10_000)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(p)
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                // Work on bytes: a multi-byte char after % must not panic.
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
                if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const PAGE_DE: &str = r#"<!doctype html><html lang=de><meta charset=utf-8>
<meta name=viewport content="width=device-width,initial-scale=1">
<title>An Island senden</title>
<style>
body{margin:0;background:#000;color:#fff;font:17px -apple-system,system-ui,sans-serif;padding:22px}
h1{font-size:22px;margin:4px 0 4px}p{color:#999;margin:0 0 22px;font-size:14px}
.btn{display:block;width:100%;box-sizing:border-box;padding:16px;border:0;border-radius:16px;
background:#fff;color:#000;font:600 17px system-ui;text-align:center;margin-bottom:12px}
.sec{background:#1c1c1e;color:#fff}
textarea{width:100%;box-sizing:border-box;min-height:110px;border-radius:14px;border:1px solid #333;
background:#111;color:#fff;font:16px system-ui;padding:12px;margin:18px 0 10px}
.row{display:flex;justify-content:space-between;font-size:14px;padding:9px 2px;border-bottom:1px solid #222}
.ok{color:#34c759}.err{color:#ff453a}
</style>
<h1>An deinen PC senden</h1><p>Dateien landen in Downloads\Island, Text in der Zwischenablage.</p>
<label class=btn>Fotos &amp; Dateien wählen<input id=f type=file multiple hidden></label>
<textarea id=t placeholder="Text oder Link …"></textarea>
<button class="btn sec" id=s>Text senden</button>
<div id=log></div>
<script>
const base=location.pathname.replace(/\/$/,'');
const log=(n,c,t)=>{const d=document.createElement('div');d.className='row';d.innerHTML='<span></span><span></span>';
d.children[0].textContent=n;d.children[1].textContent=t;d.children[1].className=c;document.getElementById('log').prepend(d);return d.children[1]};
document.getElementById('f').onchange=async e=>{for(const file of e.target.files){
 const st=log(file.name,'', '0 %');
 await new Promise(res=>{const x=new XMLHttpRequest();x.open('POST',base+'/upload?name='+encodeURIComponent(file.name));
  x.upload.onprogress=p=>{if(p.lengthComputable)st.textContent=Math.round(p.loaded/p.total*100)+' %'};
  x.onload=()=>{st.textContent=x.status==200?'✓':'Fehler';st.className=x.status==200?'ok':'err';res()};
  x.onerror=()=>{st.textContent='Fehler';st.className='err';res()};x.send(file)});}
 e.target.value=''};
document.getElementById('s').onclick=async()=>{const v=document.getElementById('t').value;if(!v.trim())return;
 const r=await fetch(base+'/text',{method:'POST',body:v});const st=log('Text',r.ok?'ok':'err',r.ok?'✓':'Fehler');
 if(r.ok)document.getElementById('t').value=''};
</script></html>"#;

const PAGE_EN: &str = r#"<!doctype html><html lang=en><meta charset=utf-8>
<meta name=viewport content="width=device-width,initial-scale=1">
<title>Send to Island</title>
<style>
body{margin:0;background:#000;color:#fff;font:17px -apple-system,system-ui,sans-serif;padding:22px}
h1{font-size:22px;margin:4px 0 4px}p{color:#999;margin:0 0 22px;font-size:14px}
.btn{display:block;width:100%;box-sizing:border-box;padding:16px;border:0;border-radius:16px;
background:#fff;color:#000;font:600 17px system-ui;text-align:center;margin-bottom:12px}
.sec{background:#1c1c1e;color:#fff}
textarea{width:100%;box-sizing:border-box;min-height:110px;border-radius:14px;border:1px solid #333;
background:#111;color:#fff;font:16px system-ui;padding:12px;margin:18px 0 10px}
.row{display:flex;justify-content:space-between;font-size:14px;padding:9px 2px;border-bottom:1px solid #222}
.ok{color:#34c759}.err{color:#ff453a}
</style>
<h1>Send to your PC</h1><p>Files land in Downloads\Island, text on the clipboard.</p>
<label class=btn>Choose photos &amp; files<input id=f type=file multiple hidden></label>
<textarea id=t placeholder="Text or link …"></textarea>
<button class="btn sec" id=s>Send text</button>
<div id=log></div>
<script>
const base=location.pathname.replace(/\/$/,'');
const log=(n,c,t)=>{const d=document.createElement('div');d.className='row';d.innerHTML='<span></span><span></span>';
d.children[0].textContent=n;d.children[1].textContent=t;d.children[1].className=c;document.getElementById('log').prepend(d);return d.children[1]};
document.getElementById('f').onchange=async e=>{for(const file of e.target.files){
 const st=log(file.name,'', '0 %');
 await new Promise(res=>{const x=new XMLHttpRequest();x.open('POST',base+'/upload?name='+encodeURIComponent(file.name));
  x.upload.onprogress=p=>{if(p.lengthComputable)st.textContent=Math.round(p.loaded/p.total*100)+' %'};
  x.onload=()=>{st.textContent=x.status==200?'✓':'Error';st.className=x.status==200?'ok':'err';res()};
  x.onerror=()=>{st.textContent='Error';st.className='err';res()};x.send(file)});}
 e.target.value=''};
document.getElementById('s').onclick=async()=>{const v=document.getElementById('t').value;if(!v.trim())return;
 const r=await fetch(base+'/text',{method:'POST',body:v});const st=log('Text',r.ok?'ok':'err',r.ok?'✓':'Error');
 if(r.ok)document.getElementById('t').value=''};
</script></html>"#;

/// The upload page in the island's language.
fn page() -> &'static str {
    crate::i18n::tr(PAGE_DE, PAGE_EN)
}

fn reply(s: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
}

fn handle(mut s: TcpStream, app: &AppHandle) {
    s.set_read_timeout(Some(Duration::from_secs(30))).ok();
    let Ok(read_half) = s.try_clone() else { return };
    let mut r = BufReader::new(read_half);
    let mut line = String::new();
    if r.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut len: u64 = 0;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }

    let valid = TOKEN.lock().ok().and_then(|t| {
        t.as_ref()
            .filter(|(_, until)| *until > Instant::now())
            .map(|(tok, _)| tok.clone())
    });
    let Some(tok) = valid else {
        return reply(
            &mut s,
            "404 Not Found",
            "text/plain; charset=utf-8",
            crate::i18n::tr("Link abgelaufen", "Link expired").as_bytes(),
        );
    };
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let rest = path.trim_start_matches('/');
    let Some(sub) = rest.strip_prefix(tok.as_str()) else {
        return reply(&mut s, "404 Not Found", "text/plain", b"");
    };

    match (method.as_str(), sub) {
        ("GET", "" | "/") => reply(
            &mut s,
            "200 OK",
            "text/html; charset=utf-8",
            page().as_bytes(),
        ),
        ("POST", "/text") => {
            if len == 0 || len > MAX_TEXT {
                return reply(&mut s, "413 Payload Too Large", "text/plain", b"");
            }
            let mut buf = vec![0u8; len as usize];
            if r.read_exact(&mut buf).is_err() {
                return;
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            let _ = crate::snip::copy_text(&text);
            let _ = app.emit(
                "share://received",
                Received {
                    kind: "text",
                    name: text.chars().take(80).collect(),
                    path: None,
                    bytes: len,
                    ts_ms: island_proto::now_ms(),
                },
            );
            let _ = app.emit(
                "island://toast",
                serde_json::json!({ "text": crate::i18n::tr("Text vom Handy in der Zwischenablage", "Text from phone on the clipboard"), "ok": true }),
            );
            reply(&mut s, "200 OK", "text/plain", b"ok");
        }
        ("POST", "/upload") => {
            if len == 0 || len > MAX_FILE {
                return reply(&mut s, "413 Payload Too Large", "text/plain", b"");
            }
            let name = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("name="))
                .map(url_decode)
                .map(|n| safe_name(&n))
                .unwrap_or_else(|| safe_name(""));
            let Some(dir) = target_dir() else {
                return reply(&mut s, "500 Internal Server Error", "text/plain", b"");
            };
            let dest = free_path(&dir, &name);
            let partial = dest.with_extension(format!(
                "{}.teil",
                dest.extension()
                    .map(|e| e.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
            let ok = (|| -> std::io::Result<()> {
                let mut f = std::fs::File::create(&partial)?;
                let copied = std::io::copy(&mut (&mut r).take(len), &mut f)?;
                if copied != len {
                    return Err(std::io::Error::other("abgebrochen"));
                }
                f.sync_all()?;
                drop(f);
                std::fs::rename(&partial, &dest)
            })();
            if ok.is_err() {
                let _ = std::fs::remove_file(&partial);
                return reply(&mut s, "500 Internal Server Error", "text/plain", b"");
            }
            let shown = dest
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let _ = app.emit(
                "share://received",
                Received {
                    kind: "file",
                    name: shown.clone(),
                    path: Some(dest.display().to_string()),
                    bytes: len,
                    ts_ms: island_proto::now_ms(),
                },
            );
            let _ = app.emit(
                "island://toast",
                serde_json::json!({ "text": crate::trf!("Vom Handy: {shown}", "From phone: {shown}"), "ok": true }),
            );
            reply(&mut s, "200 OK", "text/plain", b"ok");
        }
        _ => reply(&mut s, "404 Not Found", "text/plain", b""),
    }
}

pub fn start(app: AppHandle) -> Result<Offer, String> {
    let ip = crate::share::lan_ip().ok_or(crate::i18n::tr("Kein Netzwerk gefunden", "No network found"))?;
    let listener = TcpListener::bind((ip, 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let tok = crate::share::token();
    let url = format!("http://{ip}:{port}/{tok}");
    if let Ok(mut t) = TOKEN.lock() {
        *t = Some((tok, Instant::now() + LIFETIME));
    }
    let gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    listener.set_nonblocking(true).ok();
    std::thread::spawn(move || {
        let end = Instant::now() + LIFETIME;
        while Instant::now() < end && GENERATION.load(Ordering::SeqCst) == gen {
            match listener.accept() {
                Ok((s, _)) => {
                    s.set_nonblocking(false).ok();
                    let app = app.clone();
                    std::thread::spawn(move || handle(s, &app));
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

pub fn stop() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut t) = TOKEN.lock() {
        *t = None;
    }
}

/// Open Downloads\Island in Explorer.
pub fn open_folder() -> Result<(), String> {
    let d = target_dir().ok_or(crate::i18n::tr("Ordner nicht verfügbar", "Folder not available"))?;
    std::process::Command::new("explorer.exe")
        .arg(d)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe() {
        assert_eq!(safe_name("../../Windows/system32/evil.dll"), "evil.dll");
        assert_eq!(safe_name("C:\\x\\foto:1?.jpg"), "foto_1_.jpg");
        assert!(safe_name("CON.txt").starts_with("datei-"));
        assert!(safe_name("").starts_with("datei-"));
        assert_eq!(safe_name("IMG_2041.HEIC"), "IMG_2041.HEIC");
    }

    #[test]
    fn decodes_urls() {
        assert_eq!(url_decode("Foto%20vom%20Strand.jpg"), "Foto vom Strand.jpg");
        assert_eq!(url_decode("%C3%BCber.txt"), "über.txt");
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(url_decode("%ü"), "%ü");
    }

    #[test]
    fn free_paths() {
        let dir = std::env::temp_dir().join(format!("island-recv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.jpg"), "x").unwrap();
        assert_eq!(free_path(&dir, "a.jpg"), dir.join("a (2).jpg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

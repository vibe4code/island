//! Quick Share receiver: Android phones in the same Wi-Fi see this PC in
//! their Quick Share sheet (like a Chromebook or a Windows PC with Google's
//! app) and can send photos, videos, files, links and text.
//!
//! A Windows-native rewrite of the receiving half of rquickshare / NearDrop:
//! - `discovery`: Windows DNS-SD (`DnsServiceRegister`) + a passive Bluetooth
//!   LE watcher that re-announces when a phone nearby opens its share sheet.
//! - `crypto`: UKEY2 + SecureMessage in pure Rust.
//! - here: TCP server, one thread per connection, the frame state machine,
//!   and the island's accept/decline prompt (nothing is received without a
//!   click; unanswered requests are declined after a minute).
//!
//! Files land in `Downloads\Island` (written as `*.teil`, renamed when
//! complete, never overwriting). Text and links go to the clipboard.

pub mod crypto;
pub mod discovery;
mod proto;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use prost::Message;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::i18n::tr;
use crate::settings;
use proto::*;

/// Largest single frame we accept (Android sends ≤ 512 KiB chunks).
const MAX_FRAME: usize = 5 * 1024 * 1024;
/// Largest BYTES payload (protocol messages, text).
const MAX_BYTES_PAYLOAD: i64 = 1024 * 1024;
const CONSENT_TIMEOUT: Duration = Duration::from_secs(60);
const KEEPALIVE: Duration = Duration::from_secs(10);
/// No frame at all for this long → give up.
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);

// ---- Service lifecycle -------------------------------------------------------

struct Service {
    stop: Arc<AtomicBool>,
    port: u16,
    /// Wakes the announcer (BLE nudge or shutdown).
    nudge: mpsc::Sender<()>,
}

static SERVICE: Mutex<Option<Service>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// Open consent prompts: transfer id → that connection's event queue.
static PENDING: Mutex<Vec<(u64, mpsc::Sender<Ev>)>> = Mutex::new(Vec::new());

/// Name shown on the phone: the setting, else the Windows device name.
pub fn device_name() -> String {
    let n = settings::get_str("quickshare_name");
    let n = n.trim();
    if !n.is_empty() {
        return n.chars().take(40).collect();
    }
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Island".into())
}

/// Start or stop according to the setting (also after name changes).
pub fn apply(app: &AppHandle) {
    stop();
    if settings::get_bool("quickshare_aktiv") {
        if let Err(e) = start(app.clone()) {
            tracing::warn!("Quick Share nicht gestartet: {e}");
        }
    }
}

pub fn stop() {
    if let Some(s) = SERVICE.lock().ok().and_then(|mut g| g.take()) {
        s.stop.store(true, Ordering::SeqCst);
        let _ = s.nudge.send(());
        // Unblock accept().
        let _ = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, s.port).into(),
            Duration::from_millis(300),
        );
    }
}

fn lan_ipv4() -> Option<Ipv4Addr> {
    match crate::share::lan_ip()? {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

fn start(app: AppHandle) -> Result<(), String> {
    let host: Arc<dyn Host> = Arc::new(AppHost(app));
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let (nudge, nudges) = mpsc::channel::<()>();

    // Announcer: owns the mDNS registration and the BLE watcher; re-registers
    // on a BLE nudge (max every 15 s) and when the LAN address changes.
    {
        let stop = stop.clone();
        let nudge_ble = nudge.clone();
        std::thread::Builder::new()
            .name("quickshare-mdns".into())
            .spawn(move || {
                let endpoint: [u8; 4] = {
                    const ALNUM: &[u8] =
                        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
                    let r = crypto::random(4);
                    [0, 1, 2, 3].map(|i| ALNUM[r[i] as usize % ALNUM.len()])
                };
                let name = crypto::mdns_name(&endpoint);
                let txt = URL_SAFE_NO_PAD.encode(crypto::endpoint_info(&device_name()));
                let register = |ip| match discovery::Registration::new(&name, port, ip, &txt) {
                    Ok(r) => Some(r),
                    Err(e) => {
                        tracing::warn!("Quick Share: {e}");
                        None
                    }
                };
                let mut ip = lan_ipv4();
                let mut reg = ip.and_then(register);
                let _ble = discovery::watch_ble(move || {
                    let _ = nudge_ble.send(());
                });
                let mut last = Instant::now();
                loop {
                    let woke = nudges.recv_timeout(Duration::from_secs(30));
                    if stop.load(Ordering::SeqCst)
                        || matches!(woke, Err(mpsc::RecvTimeoutError::Disconnected))
                    {
                        break;
                    }
                    let now_ip = lan_ipv4();
                    let changed = now_ip != ip;
                    let nudged = woke.is_ok() && last.elapsed() > Duration::from_secs(15);
                    if changed || nudged || (reg.is_none() && now_ip.is_some()) {
                        drop(reg.take());
                        ip = now_ip;
                        reg = ip.and_then(register);
                        last = Instant::now();
                    }
                }
                drop(reg);
            })
            .map_err(|e| e.to_string())?;
    }

    // Acceptor.
    {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("quickshare-accept".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(s) = conn else { continue };
                    let host = host.clone();
                    let _ = std::thread::Builder::new()
                        .name("quickshare-conn".into())
                        .spawn(move || {
                            let peer = s.peer_addr().ok();
                            if let Err(e) = Conn::run(host, s) {
                                tracing::info!("Quick Share {peer:?}: {e}");
                            }
                        });
                }
            })
            .map_err(|e| e.to_string())?;
    }

    if let Ok(mut g) = SERVICE.lock() {
        *g = Some(Service { stop, port, nudge });
    }
    tracing::info!("Quick Share sichtbar als „{}“ (Port {port})", device_name());
    Ok(())
}

/// The user's answer from the island.
pub fn answer(id: u64, accept: bool) -> Result<(), String> {
    let tx = PENDING
        .lock()
        .map_err(|e| e.to_string())?
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, tx)| tx.clone())
        .ok_or(tr(
            "Anfrage ist nicht mehr offen",
            "Request is no longer open",
        ))?;
    tx.send(Ev::Decision(accept))
        .map_err(|_| tr("Verbindung schon beendet", "Connection already closed").into())
}

fn forget(id: u64) {
    if let Ok(mut p) = PENDING.lock() {
        p.retain(|(i, _)| *i != id);
    }
}

// ---- Host (the island, or a test double) ----------------------------------

/// Everything a connection does outside the socket.
pub trait Host: Send + Sync + 'static {
    fn emit(&self, event: &str, payload: serde_json::Value);
    fn copy_text(&self, text: &str) -> Result<(), String>;
    /// A received photo/video: offer „An Claude“.
    fn media(&self, path: &Path, kind: &'static str, from: &str);
    /// Where files go.
    fn dir(&self) -> Option<PathBuf>;
}

struct AppHost(AppHandle);

impl Host for AppHost {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.0.emit(event, payload);
    }
    fn copy_text(&self, text: &str) -> Result<(), String> {
        crate::snip::copy_text(text)
    }
    fn media(&self, path: &Path, kind: &'static str, from: &str) {
        crate::captures::received_media(&self.0, path, kind, from);
    }
    fn dir(&self) -> Option<PathBuf> {
        crate::receive::target_dir()
    }
}

// ---- UI payloads -------------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct IncomingFile {
    pub name: String,
    pub size: u64,
    /// "image" | "video" | "audio" | "app" | "file"
    pub kind: &'static str,
}

#[derive(Serialize, Clone, Debug)]
pub struct Request {
    pub id: u64,
    pub device: String,
    pub pin: String,
    pub files: Vec<IncomingFile>,
    /// Title of a text/link share (the content arrives after accepting).
    pub text: Option<String>,
    pub total: u64,
}

#[derive(Serialize, Clone)]
struct Progress {
    id: u64,
    done: u64,
    total: u64,
}

#[derive(Serialize, Clone)]
struct Done {
    id: u64,
    ok: bool,
    text: String,
}

// ---- Connection --------------------------------------------------------------

enum Ev {
    Frame(Vec<u8>),
    Closed(String),
    Decision(bool),
}

#[derive(PartialEq, Debug)]
enum Stage {
    ConnRequest,
    ClientInit,
    ClientFinish,
    ConnResponse,
    /// Encrypted from here on.
    Secure,
}

struct Incoming {
    name: String,
    dest: PathBuf,
    partial: PathBuf,
    file: Option<std::fs::File>,
    size: i64,
    got: i64,
    kind: &'static str,
}

struct Conn {
    app: Arc<dyn Host>,
    w: TcpStream,
    id: u64,
    stage: Stage,
    device: String,
    ukey: Option<crypto::Ukey2Server>,
    keys: Option<crypto::Keys>,
    send_seq: i32,
    recv_seq: i32,
    buffers: HashMap<i64, Vec<u8>>,
    files: HashMap<i64, Incoming>,
    /// (payload id, is link) of an announced text share.
    text: Option<(i64, bool)>,
    asked: Option<Instant>,
    accepted: bool,
    total: u64,
    received: u64,
    last_progress: Instant,
    finished: Vec<PathBuf>,
    /// A photo/video was handed to the island (it shows its own prompt).
    media_shown: bool,
}

fn file_kind(t: Option<i32>, name: &str) -> &'static str {
    match t {
        Some(1) => "image",
        Some(2) => "video",
        Some(3) => "app",
        Some(4) => "audio",
        _ => {
            let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            match ext.as_str() {
                "jpg" | "jpeg" | "png" | "webp" | "heic" | "gif" | "bmp" => "image",
                "mp4" | "mov" | "mkv" | "webm" | "3gp" => "video",
                _ => "file",
            }
        }
    }
}

/// Read one length-prefixed frame.
fn read_frame(r: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(std::io::Error::other("Frame zu groß"));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

impl Conn {
    fn run(app: Arc<dyn Host>, s: TcpStream) -> Result<(), String> {
        s.set_nodelay(true).ok();
        let (tx, rx) = mpsc::channel();
        {
            let mut r = s.try_clone().map_err(|e| e.to_string())?;
            let tx = tx.clone();
            std::thread::Builder::new()
                .name("quickshare-read".into())
                .spawn(move || loop {
                    match read_frame(&mut r) {
                        Ok(f) => {
                            if tx.send(Ev::Frame(f)).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Ev::Closed(e.to_string()));
                            break;
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        let mut c = Conn {
            app,
            w: s,
            id: NEXT_ID.fetch_add(1, Ordering::SeqCst),
            stage: Stage::ConnRequest,
            device: tr("Handy", "Phone").into(),
            ukey: None,
            keys: None,
            send_seq: 0,
            recv_seq: 0,
            buffers: HashMap::new(),
            files: HashMap::new(),
            text: None,
            asked: None,
            accepted: false,
            total: 0,
            received: 0,
            last_progress: Instant::now(),
            finished: Vec::new(),
            media_shown: false,
        };
        let result = c.event_loop(&tx, &rx);
        let _ = c.w.shutdown(std::net::Shutdown::Both);
        forget(c.id);
        match result {
            Ok(Some(text)) => {
                c.done(true, &text);
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(e) => {
                c.cleanup();
                if c.asked.is_some() {
                    c.done(false, &e);
                }
                Err(e)
            }
        }
    }

    /// Ok(Some(text)) = finished transfer, Ok(None) = closed quietly.
    fn event_loop(
        &mut self,
        tx: &mpsc::Sender<Ev>,
        rx: &mpsc::Receiver<Ev>,
    ) -> Result<Option<String>, String> {
        let mut last_frame = Instant::now();
        let mut last_keepalive = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Ev::Frame(f)) => {
                    last_frame = Instant::now();
                    if let Some(out) = self.on_frame(&f, tx)? {
                        return Ok(Some(out));
                    }
                }
                Ok(Ev::Closed(e)) => {
                    return if self.accepted || self.asked.is_some() {
                        Err(tr("Verbindung abgebrochen", "Connection lost").into())
                    } else {
                        tracing::debug!("Quick Share: {e}");
                        Ok(None)
                    };
                }
                Ok(Ev::Decision(yes)) => {
                    if self.asked.is_none() || self.accepted {
                        continue;
                    }
                    forget(self.id);
                    if yes {
                        self.accept()?;
                    } else {
                        self.respond(response_status::REJECT)?;
                        self.disconnect();
                        self.asked = None;
                        return Ok(None);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            }
            if let Some(t) = self.asked {
                if !self.accepted && t.elapsed() > CONSENT_TIMEOUT {
                    forget(self.id);
                    let _ = self.respond(response_status::TIMED_OUT);
                    self.disconnect();
                    return Err(tr("Nicht rechtzeitig angenommen", "Not accepted in time").into());
                }
            }
            if self.keys.is_some() && last_keepalive.elapsed() >= KEEPALIVE {
                last_keepalive = Instant::now();
                self.send_offline(V1Frame {
                    r#type: Some(frame_type::KEEP_ALIVE),
                    keep_alive: Some(KeepAliveFrame { ack: Some(false) }),
                    ..Default::default()
                })?;
            }
            if last_frame.elapsed() > IDLE_TIMEOUT {
                return Err(tr("Zeitüberschreitung", "Timed out").into());
            }
        }
    }

    fn on_frame(&mut self, f: &[u8], tx: &mpsc::Sender<Ev>) -> Result<Option<String>, String> {
        match self.stage {
            Stage::ConnRequest => {
                let frame = OfflineFrame::decode(f).map_err(|e| e.to_string())?;
                let req = frame
                    .v1
                    .filter(|v| v.r#type == Some(frame_type::CONNECTION_REQUEST))
                    .and_then(|v| v.connection_request)
                    .ok_or(tr("keine Verbindungsanfrage", "no connection request"))?;
                if let Some((name, _)) = req
                    .endpoint_info
                    .as_deref()
                    .and_then(crypto::parse_endpoint_info)
                {
                    if !name.trim().is_empty() {
                        self.device = name.chars().filter(|c| !c.is_control()).take(40).collect();
                    }
                }
                self.stage = Stage::ClientInit;
            }
            Stage::ClientInit => match crypto::Ukey2Server::new(f) {
                Ok((server, init)) => {
                    self.ukey = Some(server);
                    self.write_raw(&init)?;
                    self.stage = Stage::ClientFinish;
                }
                Err(crypto::Ukey2Error::Alert(kind, why)) => {
                    let _ = self.write_raw(&crypto::alert(kind));
                    return Err(format!("UKEY2: {why}"));
                }
                Err(crypto::Ukey2Error::Fatal(e)) => return Err(e),
            },
            Stage::ClientFinish => {
                let server = self.ukey.take().ok_or(tr("UKEY2 fehlt", "UKEY2 missing"))?;
                let keys = server.finish(f).map_err(|e| format!("UKEY2: {e:?}"))?;
                self.keys = Some(keys);
                self.stage = Stage::ConnResponse;
            }
            Stage::ConnResponse => {
                let frame = OfflineFrame::decode(f).map_err(|e| e.to_string())?;
                let v1 = frame
                    .v1
                    .filter(|v| v.r#type == Some(frame_type::CONNECTION_RESPONSE))
                    .ok_or(tr("keine Verbindungsantwort", "no connection response"))?;
                if v1.connection_response.and_then(|r| r.response) == Some(2) {
                    return Err(tr(
                        "Handy hat die Verbindung abgelehnt",
                        "Phone declined the connection",
                    )
                    .into());
                }
                let resp = offline(V1Frame {
                    r#type: Some(frame_type::CONNECTION_RESPONSE),
                    connection_response: Some(ConnectionResponseFrame {
                        status: Some(0),
                        response: Some(1),
                        os_info: Some(OsInfo { r#type: Some(3) }),
                    }),
                    ..Default::default()
                });
                self.write_raw(&resp.encode_to_vec())?;
                self.stage = Stage::Secure;
                self.send_share(ShareV1Frame {
                    r#type: Some(share_type::PAIRED_KEY_ENCRYPTION),
                    paired_key_encryption: Some(PairedKeyEncryptionFrame {
                        signed_data: Some(crypto::random(72)),
                        secret_id_hash: Some(crypto::random(6)),
                    }),
                    ..Default::default()
                })?;
            }
            Stage::Secure => return self.on_secure(f, tx),
        }
        Ok(None)
    }

    fn on_secure(&mut self, f: &[u8], tx: &mpsc::Sender<Ev>) -> Result<Option<String>, String> {
        let keys = self.keys.as_ref().ok_or(tr("keine Schlüssel", "no keys"))?;
        let (seq, payload) = crypto::open(&keys.decrypt, &keys.recv_hmac, f)?;
        self.recv_seq += 1;
        if seq != self.recv_seq {
            return Err(crate::trf!(
                "Reihenfolge falsch ({seq} statt {})",
                "Wrong order ({seq} instead of {})",
                self.recv_seq
            ));
        }
        let frame = OfflineFrame::decode(payload.as_slice()).map_err(|e| e.to_string())?;
        let Some(v1) = frame.v1 else { return Ok(None) };
        match v1.r#type {
            Some(frame_type::KEEP_ALIVE) => {
                self.send_offline(V1Frame {
                    r#type: Some(frame_type::KEEP_ALIVE),
                    keep_alive: Some(KeepAliveFrame { ack: Some(true) }),
                    ..Default::default()
                })?;
            }
            Some(frame_type::DISCONNECTION) => {
                return if self.accepted && self.files.is_empty() && self.text.is_none() {
                    Ok(Some(self.summary()))
                } else {
                    Err(tr("Vom Handy beendet", "Ended by the phone").into())
                };
            }
            Some(frame_type::PAYLOAD_TRANSFER) => {
                let t = v1
                    .payload_transfer
                    .ok_or(tr("Payload fehlt", "Payload missing"))?;
                let (Some(h), Some(chunk)) = (t.payload_header, t.payload_chunk) else {
                    return Ok(None); // control messages
                };
                let pid = h.id.unwrap_or(0);
                let last = chunk.flags.unwrap_or(0) & 1 == 1;
                let body = chunk.body.unwrap_or_default();
                let offset = chunk.offset.unwrap_or(0);
                match h.r#type {
                    Some(payload_type::BYTES) => {
                        if h.total_size.unwrap_or(0) > MAX_BYTES_PAYLOAD {
                            return Err(tr("Nachricht zu groß", "Message too large").into());
                        }
                        let buf = self.buffers.entry(pid).or_default();
                        if offset != buf.len() as i64
                            || buf.len() + body.len() > MAX_BYTES_PAYLOAD as usize
                        {
                            return Err(tr("Nachricht beschädigt", "Message corrupted").into());
                        }
                        buf.extend_from_slice(&body);
                        if last {
                            let data = self.buffers.remove(&pid).unwrap_or_default();
                            return self.on_bytes(pid, data, tx);
                        }
                    }
                    Some(payload_type::FILE) => {
                        return self.on_file_chunk(pid, offset, &body, last)
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(None)
    }

    fn on_bytes(
        &mut self,
        pid: i64,
        data: Vec<u8>,
        tx: &mpsc::Sender<Ev>,
    ) -> Result<Option<String>, String> {
        if let Some((tid, link)) = self.text {
            if tid == pid && self.accepted {
                let text = String::from_utf8_lossy(&data)
                    .trim_end_matches(char::is_control)
                    .to_string();
                self.app.copy_text(&text)?;
                self.emit(
                    "share://received",
                    crate::receive::Received {
                        kind: "text",
                        name: text.chars().take(80).collect(),
                        path: None,
                        bytes: data.len() as u64,
                        ts_ms: island_proto::now_ms(),
                    },
                );
                self.text = None;
                self.disconnect();
                let what = if link { "Link" } else { "Text" };
                return Ok(Some(crate::trf!(
                    "{what} von {} in der Zwischenablage",
                    "{what} from {} copied to the clipboard",
                    self.device
                )));
            }
        }
        let frame = ShareFrame::decode(data.as_slice()).map_err(|e| e.to_string())?;
        let Some(v1) = frame.v1 else { return Ok(None) };
        match v1.r#type {
            Some(share_type::PAIRED_KEY_ENCRYPTION) => {
                self.send_share(ShareV1Frame {
                    r#type: Some(share_type::PAIRED_KEY_RESULT),
                    paired_key_result: Some(PairedKeyResultFrame { status: Some(3) }),
                    ..Default::default()
                })?;
            }
            Some(share_type::INTRODUCTION) => {
                let intro = v1
                    .introduction
                    .ok_or(tr("Vorstellung fehlt", "Introduction missing"))?;
                self.on_introduction(intro, tx)?;
            }
            Some(share_type::CANCEL) => {
                return Err(tr("Vom Handy abgebrochen", "Cancelled by the phone").into())
            }
            _ => {}
        }
        Ok(None)
    }

    fn on_introduction(
        &mut self,
        intro: IntroductionFrame,
        tx: &mpsc::Sender<Ev>,
    ) -> Result<(), String> {
        let pin = self
            .keys
            .as_ref()
            .map(|k| k.pin.clone())
            .unwrap_or_default();
        let mut req = Request {
            id: self.id,
            device: self.device.clone(),
            pin,
            files: Vec::new(),
            text: None,
            total: 0,
        };
        if !intro.file_metadata.is_empty() {
            for m in &intro.file_metadata {
                let size = m.size.unwrap_or(0);
                if size < 0 {
                    return Err(tr("ungültige Größe", "invalid size").into());
                }
                let name = crate::receive::safe_name(m.name.as_deref().unwrap_or(""));
                let kind = file_kind(m.r#type, &name);
                req.files.push(IncomingFile {
                    name: name.clone(),
                    size: size as u64,
                    kind,
                });
                req.total += size as u64;
                self.files.insert(
                    m.payload_id.unwrap_or(0),
                    Incoming {
                        dest: PathBuf::new(),
                        partial: PathBuf::new(),
                        name,
                        file: None,
                        size,
                        got: 0,
                        kind,
                    },
                );
            }
        } else if let Some(t) = intro.text_metadata.first() {
            let link = t.r#type == Some(text_type::URL);
            self.text = Some((t.payload_id.unwrap_or(0), link));
            let title = t.text_title.clone().unwrap_or_default();
            req.text = Some(if title.trim().is_empty() {
                if link {
                    "Link".into()
                } else {
                    "Text".into()
                }
            } else {
                title.chars().take(120).collect()
            });
        } else {
            // Wi-Fi passwords and anything else: not supported.
            self.respond(response_status::UNSUPPORTED_ATTACHMENT_TYPE)?;
            self.disconnect();
            return Err(tr(
                "Diese Art von Inhalt wird nicht unterstützt",
                "This kind of content isn't supported",
            )
            .into());
        }
        self.total = req.total;
        if let Ok(mut p) = PENDING.lock() {
            p.push((self.id, tx.clone()));
        }
        self.asked = Some(Instant::now());
        self.emit("quickshare://request", req);
        Ok(())
    }

    fn accept(&mut self) -> Result<(), String> {
        let dir = self
            .app
            .dir()
            .ok_or(tr("Downloads-Ordner fehlt", "Downloads folder missing"))?;
        for f in self.files.values_mut() {
            f.dest = crate::receive::free_path(&dir, &f.name);
            let ext = f
                .dest
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            f.partial = f.dest.with_extension(format!("{ext}.teil"));
            f.file = Some(std::fs::File::create(&f.partial).map_err(|e| e.to_string())?);
        }
        self.respond(response_status::ACCEPT)?;
        self.accepted = true;
        self.emit("quickshare://accepted", self.id);
        Ok(())
    }

    fn on_file_chunk(
        &mut self,
        pid: i64,
        offset: i64,
        body: &[u8],
        last: bool,
    ) -> Result<Option<String>, String> {
        if !self.accepted {
            return Err(tr("Datei ohne Zustimmung", "File without consent").into());
        }
        let f = self
            .files
            .get_mut(&pid)
            .ok_or(tr("unbekannte Datei", "unknown file"))?;
        if offset != f.got || f.got + body.len() as i64 > f.size {
            return Err(tr("Datei beschädigt", "File corrupted").into());
        }
        if !body.is_empty() {
            f.file
                .as_mut()
                .ok_or(tr("Datei nicht offen", "File not open"))?
                .write_all(body)
                .map_err(|e| e.to_string())?;
            f.got += body.len() as i64;
            self.received += body.len() as u64;
            if self.last_progress.elapsed() > Duration::from_millis(250) {
                self.last_progress = Instant::now();
                self.emit(
                    "quickshare://progress",
                    Progress {
                        id: self.id,
                        done: self.received,
                        total: self.total,
                    },
                );
            }
        }
        if last {
            let mut f = self
                .files
                .remove(&pid)
                .ok_or(tr("unbekannte Datei", "unknown file"))?;
            if f.got != f.size {
                return Err(tr("Datei unvollständig", "File incomplete").into());
            }
            if let Some(file) = f.file.take() {
                file.sync_all().map_err(|e| e.to_string())?;
            }
            std::fs::rename(&f.partial, &f.dest).map_err(|e| e.to_string())?;
            let shown = f
                .dest
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.emit(
                "share://received",
                crate::receive::Received {
                    kind: "file",
                    name: shown,
                    path: Some(f.dest.display().to_string()),
                    bytes: f.size as u64,
                    ts_ms: island_proto::now_ms(),
                },
            );
            if f.kind == "image" || f.kind == "video" {
                self.app.media(&f.dest, f.kind, &self.device);
                self.media_shown = true;
            }
            self.finished.push(f.dest);
            if self.files.is_empty() {
                self.disconnect();
                return Ok(Some(self.summary()));
            }
        }
        Ok(None)
    }

    fn summary(&self) -> String {
        match self.finished.len() {
            0 => crate::trf!("Von {} empfangen", "Received from {}", self.device),
            1 => crate::trf!(
                "{} von {}",
                "{} from {}",
                self.finished[0]
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                self.device
            ),
            n => crate::trf!("{n} Dateien von {}", "{n} files from {}", self.device),
        }
    }

    /// Remove half-written files.
    fn cleanup(&mut self) {
        for f in self.files.values_mut() {
            f.file.take();
            if !f.partial.as_os_str().is_empty() {
                let _ = std::fs::remove_file(&f.partial);
            }
        }
        self.files.clear();
    }

    fn emit<T: Serialize>(&self, event: &str, payload: T) {
        self.app
            .emit(event, serde_json::to_value(payload).unwrap_or_default());
    }

    fn done(&self, ok: bool, text: &str) {
        self.emit(
            "quickshare://done",
            Done {
                id: self.id,
                ok,
                text: text.into(),
            },
        );
        // One photo/video: the island shows „Von Pixel · An Claude“ instead.
        if !(ok && self.media_shown && self.finished.len() == 1) {
            self.emit(
                "island://toast",
                serde_json::json!({ "text": text, "ok": ok }),
            );
        }
    }

    // ---- sending ----

    fn write_raw(&mut self, data: &[u8]) -> Result<(), String> {
        let mut out = Vec::with_capacity(data.len() + 4);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        self.w.write_all(&out).map_err(|e| e.to_string())
    }

    fn send_offline(&mut self, v1: V1Frame) -> Result<(), String> {
        let keys = self.keys.as_ref().ok_or(tr("keine Schlüssel", "no keys"))?;
        self.send_seq += 1;
        let sealed = crypto::seal(
            &keys.encrypt,
            &keys.send_hmac,
            self.send_seq,
            &offline(v1).encode_to_vec(),
        );
        self.write_raw(&sealed)
    }

    /// A sharing frame as a BYTES payload: one data chunk + an empty last chunk.
    fn send_share(&mut self, v1: ShareV1Frame) -> Result<(), String> {
        let data = share(v1).encode_to_vec();
        let id = i64::from_le_bytes(crypto::random(8).try_into().expect("8 bytes")).abs();
        let header = PayloadHeader {
            id: Some(id),
            r#type: Some(payload_type::BYTES),
            total_size: Some(data.len() as i64),
            is_sensitive: Some(false),
        };
        let len = data.len() as i64;
        for (offset, flags, body) in [(0, 0, data), (len, 1, Vec::new())] {
            self.send_offline(V1Frame {
                r#type: Some(frame_type::PAYLOAD_TRANSFER),
                payload_transfer: Some(PayloadTransferFrame {
                    packet_type: Some(1),
                    payload_header: Some(header.clone()),
                    payload_chunk: Some(PayloadChunk {
                        flags: Some(flags),
                        offset: Some(offset),
                        body: Some(body),
                    }),
                }),
                ..Default::default()
            })?;
        }
        Ok(())
    }

    fn respond(&mut self, status: i32) -> Result<(), String> {
        self.send_share(ShareV1Frame {
            r#type: Some(share_type::RESPONSE),
            connection_response: Some(ShareResponseFrame {
                status: Some(status),
            }),
            ..Default::default()
        })
    }

    fn disconnect(&mut self) {
        let _ = self.send_offline(V1Frame {
            r#type: Some(frame_type::DISCONNECTION),
            disconnection: Some(DisconnectionFrame {}),
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- End to end: a fake Android phone against a real Conn ----------------

    use p256::SecretKey;
    use rand_core::OsRng;
    use sha2::{Digest, Sha512};

    #[derive(Default)]
    struct TestHost {
        events: Mutex<Vec<(String, serde_json::Value)>>,
        clip: Mutex<Option<String>>,
        media: Mutex<Vec<PathBuf>>,
        dir: PathBuf,
    }

    impl Host for TestHost {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.into(), payload));
        }
        fn copy_text(&self, text: &str) -> Result<(), String> {
            *self.clip.lock().unwrap() = Some(text.into());
            Ok(())
        }
        fn media(&self, path: &Path, _kind: &'static str, _from: &str) {
            self.media.lock().unwrap().push(path.into());
        }
        fn dir(&self) -> Option<PathBuf> {
            std::fs::create_dir_all(&self.dir).ok()?;
            Some(self.dir.clone())
        }
    }

    impl TestHost {
        fn wait(&self, event: &str) -> serde_json::Value {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some((_, v)) = self.events.lock().unwrap().iter().find(|(e, _)| e == event) {
                    return v.clone();
                }
                assert!(Instant::now() < until, "kein {event}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    struct Phone {
        s: TcpStream,
        /// Server-POV keys: the phone encrypts with `decrypt`, reads with `encrypt`.
        k: crypto::Keys,
        seq: i32,
        rseq: i32,
        pin: String,
    }

    impl Phone {
        fn raw(&mut self, data: &[u8]) {
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(data);
            self.s.write_all(&out).unwrap();
        }

        fn connect(port: u16) -> Phone {
            let s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut p = Phone {
                s,
                k: crypto::derive(&[1; 32], b"", b""),
                seq: 0,
                rseq: 0,
                pin: String::new(),
            };
            p.raw(
                &offline(V1Frame {
                    r#type: Some(frame_type::CONNECTION_REQUEST),
                    connection_request: Some(ConnectionRequestFrame {
                        endpoint_id: Some("ABCD".into()),
                        endpoint_name: None,
                        endpoint_info: Some(vec![
                            2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, b'P', b'i', b'x',
                            b'e', b'l', b' ', b'9',
                        ]),
                    }),
                    ..Default::default()
                })
                .encode_to_vec(),
            );
            let secret = SecretKey::random(&mut OsRng);
            let finish = Ukey2Message {
                message_type: Some(ukey_type::CLIENT_FINISH),
                message_data: Some(
                    Ukey2ClientFinished {
                        public_key: Some(
                            crypto::generic_public_key(&secret.public_key()).encode_to_vec(),
                        ),
                    }
                    .encode_to_vec(),
                ),
            }
            .encode_to_vec();
            let init = Ukey2Message {
                message_type: Some(ukey_type::CLIENT_INIT),
                message_data: Some(
                    Ukey2ClientInit {
                        version: Some(1),
                        random: Some(crypto::random(32)),
                        cipher_commitments: vec![CipherCommitment {
                            handshake_cipher: Some(P256_SHA512),
                            commitment: Some(Sha512::digest(&finish).to_vec()),
                        }],
                        next_protocol: Some("AES_256_CBC-HMAC_SHA256".into()),
                    }
                    .encode_to_vec(),
                ),
            }
            .encode_to_vec();
            p.raw(&init);
            let server_init = read_frame(&mut p.s).unwrap();
            let si = Ukey2ServerInit::decode(
                Ukey2Message::decode(server_init.as_slice())
                    .unwrap()
                    .message_data
                    .unwrap()
                    .as_slice(),
            )
            .unwrap();
            let spk = crypto::parse_public_key(&si.public_key.unwrap()).unwrap();
            let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), spk.as_affine());
            p.k = crypto::derive(shared.raw_secret_bytes(), &init, &server_init);
            p.pin = p.k.pin.clone();
            p.raw(&finish);
            p.raw(
                &offline(V1Frame {
                    r#type: Some(frame_type::CONNECTION_RESPONSE),
                    connection_response: Some(ConnectionResponseFrame {
                        status: Some(0),
                        response: Some(1),
                        os_info: None,
                    }),
                    ..Default::default()
                })
                .encode_to_vec(),
            );
            // The PC's plaintext connection response.
            let resp = OfflineFrame::decode(read_frame(&mut p.s).unwrap().as_slice()).unwrap();
            assert_eq!(
                resp.v1.unwrap().r#type,
                Some(frame_type::CONNECTION_RESPONSE)
            );
            p
        }

        fn send(&mut self, v1: V1Frame) {
            self.seq += 1;
            let sealed = crypto::seal(
                &self.k.decrypt,
                &self.k.recv_hmac,
                self.seq,
                &offline(v1).encode_to_vec(),
            );
            self.raw(&sealed);
        }

        fn payload(
            &mut self,
            id: i64,
            kind: i32,
            total: i64,
            offset: i64,
            last: bool,
            body: &[u8],
        ) {
            self.send(V1Frame {
                r#type: Some(frame_type::PAYLOAD_TRANSFER),
                payload_transfer: Some(PayloadTransferFrame {
                    packet_type: Some(1),
                    payload_header: Some(PayloadHeader {
                        id: Some(id),
                        r#type: Some(kind),
                        total_size: Some(total),
                        is_sensitive: None,
                    }),
                    payload_chunk: Some(PayloadChunk {
                        flags: Some(last as i32),
                        offset: Some(offset),
                        body: Some(body.to_vec()),
                    }),
                }),
                ..Default::default()
            });
        }

        fn send_share(&mut self, v1: ShareV1Frame) {
            let data = share(v1).encode_to_vec();
            let n = data.len() as i64;
            self.payload(99, payload_type::BYTES, n, 0, false, &data);
            self.payload(99, payload_type::BYTES, n, n, true, &[]);
        }

        /// Next frame from the PC that isn't a keep-alive.
        fn recv(&mut self) -> V1Frame {
            loop {
                let raw = read_frame(&mut self.s).unwrap();
                let (seq, data) = crypto::open(&self.k.encrypt, &self.k.send_hmac, &raw).unwrap();
                self.rseq += 1;
                assert_eq!(seq, self.rseq);
                let v1 = OfflineFrame::decode(data.as_slice()).unwrap().v1.unwrap();
                if v1.r#type != Some(frame_type::KEEP_ALIVE) {
                    return v1;
                }
            }
        }

        fn recv_share(&mut self) -> ShareV1Frame {
            let mut buf = Vec::new();
            loop {
                let v1 = self.recv();
                let t = v1.payload_transfer.expect("payload");
                let c = t.payload_chunk.unwrap();
                buf.extend(c.body.unwrap_or_default());
                if c.flags == Some(1) {
                    return ShareFrame::decode(buf.as_slice()).unwrap().v1.unwrap();
                }
            }
        }

        /// Paired-key dance, then the introduction.
        fn introduce(&mut self, intro: IntroductionFrame) {
            assert_eq!(
                self.recv_share().r#type,
                Some(share_type::PAIRED_KEY_ENCRYPTION)
            );
            self.send_share(ShareV1Frame {
                r#type: Some(share_type::PAIRED_KEY_ENCRYPTION),
                paired_key_encryption: Some(PairedKeyEncryptionFrame {
                    signed_data: Some(vec![1; 72]),
                    secret_id_hash: Some(vec![2; 6]),
                }),
                ..Default::default()
            });
            assert_eq!(
                self.recv_share().r#type,
                Some(share_type::PAIRED_KEY_RESULT)
            );
            self.send_share(ShareV1Frame {
                r#type: Some(share_type::PAIRED_KEY_RESULT),
                paired_key_result: Some(PairedKeyResultFrame { status: Some(3) }),
                ..Default::default()
            });
            self.send_share(ShareV1Frame {
                r#type: Some(share_type::INTRODUCTION),
                introduction: Some(intro),
                ..Default::default()
            });
        }
    }

    /// A PC side on a random port; returns (port, host, server thread).
    fn pc(
        tag: &str,
    ) -> (
        u16,
        Arc<TestHost>,
        std::thread::JoinHandle<Result<(), String>>,
    ) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let host = Arc::new(TestHost {
            dir: std::env::temp_dir().join(format!("island-qs-{tag}-{}", island_proto::now_ms())),
            ..Default::default()
        });
        let h: Arc<dyn Host> = host.clone();
        let t = std::thread::spawn(move || Conn::run(h, l.accept().unwrap().0));
        (port, host, t)
    }

    #[test]
    fn e2e_file_accepted() {
        let (port, host, server) = pc("file");
        let mut phone = Phone::connect(port);
        let photo: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        phone.introduce(IntroductionFrame {
            file_metadata: vec![FileMetadata {
                name: Some("../../Windows/Foto 1.jpg".into()),
                r#type: Some(1),
                payload_id: Some(42),
                size: Some(photo.len() as i64),
                mime_type: Some("image/jpeg".into()),
                id: Some(1),
            }],
            ..Default::default()
        });
        let req = host.wait("quickshare://request");
        assert_eq!(req["device"], "Pixel 9");
        assert_eq!(req["pin"], phone.pin.as_str());
        assert_eq!(req["files"][0]["name"], "Foto 1.jpg", "no path parts");
        assert_eq!(req["files"][0]["kind"], "image");
        answer(req["id"].as_u64().unwrap(), true).unwrap();
        let resp = phone.recv_share();
        assert_eq!(
            resp.connection_response.unwrap().status,
            Some(response_status::ACCEPT)
        );
        let (a, b) = photo.split_at(400_000);
        phone.payload(42, payload_type::FILE, photo.len() as i64, 0, false, a);
        phone.payload(
            42,
            payload_type::FILE,
            photo.len() as i64,
            a.len() as i64,
            false,
            b,
        );
        phone.payload(
            42,
            payload_type::FILE,
            photo.len() as i64,
            photo.len() as i64,
            true,
            &[],
        );
        assert_eq!(phone.recv().r#type, Some(frame_type::DISCONNECTION));
        server.join().unwrap().unwrap();
        let got = std::fs::read(host.dir.join("Foto 1.jpg")).unwrap();
        assert_eq!(got, photo);
        assert!(!host.dir.join("Foto 1.jpg.teil").exists());
        assert_eq!(host.media.lock().unwrap().len(), 1);
        let done = host.wait("quickshare://done");
        assert_eq!(done["ok"], true);
        // German or English, depending on the UI language.
        assert!(
            done["text"] == "Foto 1.jpg von Pixel 9" || done["text"] == "Foto 1.jpg from Pixel 9",
            "{}",
            done["text"]
        );
        let _ = std::fs::remove_dir_all(&host.dir);
    }

    #[test]
    fn e2e_declined_writes_nothing() {
        let (port, host, server) = pc("reject");
        let mut phone = Phone::connect(port);
        phone.introduce(IntroductionFrame {
            file_metadata: vec![FileMetadata {
                name: Some("a.pdf".into()),
                payload_id: Some(5),
                size: Some(10),
                ..Default::default()
            }],
            ..Default::default()
        });
        let req = host.wait("quickshare://request");
        answer(req["id"].as_u64().unwrap(), false).unwrap();
        let resp = phone.recv_share();
        assert_eq!(
            resp.connection_response.unwrap().status,
            Some(response_status::REJECT)
        );
        assert_eq!(phone.recv().r#type, Some(frame_type::DISCONNECTION));
        server.join().unwrap().unwrap();
        assert!(!host.dir.join("a.pdf").exists());
        assert!(!host.dir.join("a.pdf.teil").exists());
        // Sending file data without consent is refused.
        assert!(answer(req["id"].as_u64().unwrap(), true).is_err());
    }

    #[test]
    fn e2e_link_to_clipboard() {
        let (port, host, server) = pc("text");
        let mut phone = Phone::connect(port);
        phone.introduce(IntroductionFrame {
            text_metadata: vec![TextMetadata {
                text_title: Some("example.com".into()),
                r#type: Some(text_type::URL),
                payload_id: Some(7),
                size: Some(19),
            }],
            ..Default::default()
        });
        let req = host.wait("quickshare://request");
        assert_eq!(req["text"], "example.com");
        assert_eq!(req["files"].as_array().unwrap().len(), 0);
        answer(req["id"].as_u64().unwrap(), true).unwrap();
        assert_eq!(
            phone.recv_share().connection_response.unwrap().status,
            Some(response_status::ACCEPT)
        );
        phone.payload(7, payload_type::BYTES, 19, 0, false, b"https://example.com");
        phone.payload(7, payload_type::BYTES, 19, 19, true, &[]);
        assert_eq!(phone.recv().r#type, Some(frame_type::DISCONNECTION));
        server.join().unwrap().unwrap();
        assert_eq!(
            host.clip.lock().unwrap().as_deref(),
            Some("https://example.com")
        );
        // German or English, depending on the UI language.
        let text = host.wait("quickshare://done")["text"].clone();
        assert!(
            text == "Link von Pixel 9 in der Zwischenablage"
                || text == "Link from Pixel 9 copied to the clipboard",
            "{text}"
        );
    }

    #[test]
    fn e2e_tampered_frame_is_dropped() {
        let (port, _host, server) = pc("tamper");
        let mut phone = Phone::connect(port);
        assert_eq!(
            phone.recv_share().r#type,
            Some(share_type::PAIRED_KEY_ENCRYPTION)
        );
        phone.seq += 1;
        let mut sealed = crypto::seal(&phone.k.decrypt, &phone.k.recv_hmac, phone.seq, b"x");
        let n = sealed.len();
        sealed[n - 3] ^= 0x40;
        phone.raw(&sealed);
        assert!(server.join().unwrap().is_err());
    }

    #[test]
    fn kinds() {
        assert_eq!(file_kind(Some(1), "x"), "image");
        assert_eq!(file_kind(None, "VID_1.MP4"), "video");
        assert_eq!(file_kind(Some(0), "a.pdf"), "file");
    }

    #[test]
    fn frames_are_length_prefixed() {
        let mut data = 3u32.to_be_bytes().to_vec();
        data.extend_from_slice(b"abc");
        assert_eq!(read_frame(&mut data.as_slice()).unwrap(), b"abc");
        let huge = (MAX_FRAME as u32 + 1).to_be_bytes();
        assert!(read_frame(&mut huge.as_slice()).is_err());
    }
}

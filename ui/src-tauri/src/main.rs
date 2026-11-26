// No console window (closing it would kill the island); panics go to crash.log.
#![windows_subsystem = "windows"]

#[macro_use]
mod i18n;
mod audio;
mod autostart;
mod browser;
mod calendar;
mod capture;
mod captures;
mod claudechat;
mod claudetext;
mod cleanup;
mod cliphist;
mod core_client;
mod devices;
mod dock;
mod drivers;
mod energy;
mod frames;
mod gamemode;
mod git;
mod hotkeys;
mod keepawake;
mod killpick;
mod media;
mod net;
mod netwatch;
mod ocr;
mod overlay;
mod palette;
mod ports;
mod qr;
mod quickshare;
mod receive;
mod recorder;
mod reminders;
mod replay;
mod settings;
mod share;
mod shelf;
mod snip;
mod ssh;
mod updates;
mod vault;
mod weather;
mod wellbeing;
mod zentrale;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use island_proto::ClientMessage;
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use tokio::sync::mpsc;

struct CoreTx(mpsc::UnboundedSender<ClientMessage>);

/// Frontend reports the island's target rectangle (CSS px, window-relative)
/// so the hover thread knows where the window must accept the mouse.
#[tauri::command]
fn set_island_rect(state: State<Arc<overlay::Overlay>>, x: f64, y: f64, w: f64, h: f64) {
    state.set_rect(x, y, w, h);
}

/// Frontend shows details → ask core for faster sampling.
#[tauri::command]
fn set_active(tx: State<CoreTx>, active: bool) {
    let _ = tx.0.send(ClientMessage::SetActive { active });
}

/// Pointer moved while pressed on the island → it follows the mouse.
#[tauri::command]
fn begin_drag(state: State<Arc<overlay::Overlay>>) {
    state.begin_drag();
}

#[tauri::command]
fn get_dock(state: State<Arc<overlay::Overlay>>) -> overlay::DockState {
    state.dock_state()
}

#[tauri::command]
fn ssh_focus(pid: u32) -> Result<(), String> {
    ssh::focus(pid)
}

#[tauri::command]
fn ssh_open(host: String) -> Result<(), String> {
    ssh::open(&host)
}

/// "Bildschirm": capture the island's monitor into the clipboard.
#[tauri::command]
/// One monitor: captured right away, returns "W×H".
/// Several monitors: opens the monitor picker and returns `None`
/// (the result then arrives as a toast event).
async fn capture_screen(app: AppHandle, window: WebviewWindow) -> Result<Option<String>, String> {
    let monitors = xcap::Monitor::all().map(|m| m.len()).unwrap_or(1);
    if monitors > 1 {
        return tauri::async_runtime::spawn_blocking(move || {
            app.state::<snip::Snip>()
                .start(&app, snip::Purpose::Monitor)
        })
        .await
        .map_err(|e| e.to_string())?
        .map(|_| None);
    }
    tauri::async_runtime::spawn_blocking(move || capture::full_screen_to_clipboard(&window))
        .await
        .map_err(|e| e.to_string())?
        .map(|(w, h)| Some(format!("{w}×{h}")))
}

#[derive(Default)]
struct RecState(Mutex<Option<recorder::Recording>>);

#[derive(Serialize, Clone)]
struct Toast {
    text: String,
    ok: bool,
}

#[derive(Serialize, Clone)]
struct RecStatus {
    active: bool,
}

fn toast(app: &AppHandle, text: impl Into<String>, ok: bool) {
    let _ = app.emit(
        "island://toast",
        Toast {
            text: text.into(),
            ok,
        },
    );
}

fn mon_of(window: &WebviewWindow) -> Result<usize, String> {
    window
        .label()
        .strip_prefix("snip-")
        .and_then(|i| i.parse().ok())
        .ok_or_else(|| i18n::tr("kein Auswahlfenster", "no selection window").into())
}

/// "Ausschnitt" / "Video": freeze the screens and open the selection overlay.
#[tauri::command]
async fn snip_start(app: AppHandle, purpose: snip::Purpose) -> Result<(), String> {
    if app
        .state::<RecState>()
        .0
        .lock()
        .map(|r| r.is_some())
        .unwrap_or(false)
    {
        return Err(i18n::tr("Es läuft bereits eine Aufnahme", "A recording is already running").into());
    }
    tauri::async_runtime::spawn_blocking(move || app.state::<snip::Snip>().start(&app, purpose))
        .await
        .map_err(|e| e.to_string())?
}

/// Overlay asks for its monitor's frame metadata and window list.
#[tauri::command]
fn snip_info(window: WebviewWindow, snip: State<snip::Snip>) -> Result<snip::Info, String> {
    let mon = mon_of(&window)?;
    // Overlays must never show up in a capture themselves.
    capture::exclude_from_capture(&window);
    let _ = window.show();
    let _ = window.set_focus();
    snip.info(mon)
}

#[tauri::command]
fn snip_cancel(app: AppHandle, snip: State<snip::Snip>) {
    snip.cancel(&app);
}

/// Overlay reports the selection (physical px, relative to its monitor).
#[tauri::command]
async fn snip_finish(
    app: AppHandle,
    window: WebviewWindow,
    rect: snip::Rect,
    lasso: Option<Vec<(f64, f64)>>,
) -> Result<(), String> {
    let mon = mon_of(&window)?;
    let a = app.clone();
    let done = tauri::async_runtime::spawn_blocking(move || {
        a.state::<snip::Snip>().finish(&a, mon, rect, lasso)
    })
    .await
    .map_err(|e| e.to_string())?;
    match done {
        Ok(snip::Finished::Qr(text)) => {
            let is_url = text.starts_with("http://") || text.starts_with("https://");
            let short: String = text.chars().take(60).collect();
            toast(&app, trf!("QR kopiert · {short}", "QR copied · {short}"), true);
            let _ = app.emit(
                "qr://read",
                serde_json::json!({ "text": text, "url": is_url }),
            );
            Ok(())
        }
        Ok(snip::Finished::Color(hex)) => {
            toast(&app, trf!("Farbe kopiert · {hex}", "Color copied · {hex}"), true);
            Ok(())
        }
        Ok(snip::Finished::Text { lines, chars }) => {
            let what = if lines == 1 {
                trf!("{chars} Zeichen", "{chars} characters")
            } else {
                trf!("{lines} Zeilen", "{lines} lines")
            };
            toast(&app, trf!("Text kopiert · {what}", "Text copied · {what}"), true);
            Ok(())
        }
        Ok(snip::Finished::Copied { width, height }) => {
            toast(&app, trf!("Ausschnitt kopiert · {width}×{height}", "Snip copied · {width}×{height}"), true);
            Ok(())
        }
        Ok(snip::Finished::Record(region)) => start_recording(&app, region),
        Err(e) => {
            toast(&app, e.clone(), false);
            Err(e)
        }
    }
}

fn start_recording(app: &AppHandle, region: snip::Rect) -> Result<(), String> {
    let rec = recorder::start(region).inspect_err(|e| toast(app, e.clone(), false))?;
    let r = rec.region;
    if let Ok(mut s) = app.state::<RecState>().0.lock() {
        *s = Some(rec);
    }
    // Thin frame around (not inside) the recorded area.
    const PAD: i32 = 4;
    if let Ok(frame) =
        WebviewWindowBuilder::new(app, "recframe", WebviewUrl::App("index.html".into()))
            .title(i18n::tr("Island Aufnahme", "Island recording"))
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .shadow(false)
            .focused(false)
            .visible(false)
            .build()
    {
        capture::exclude_from_capture(&frame);
        let _ = frame.set_ignore_cursor_events(true);
        let _ = frame.set_position(PhysicalPosition::new(r.x - PAD, r.y - PAD));
        let _ = frame.set_size(PhysicalSize::new(
            (r.w + 2 * PAD) as u32,
            (r.h + 2 * PAD) as u32,
        ));
        let _ = frame.show();
    }
    let _ = app.emit("island://recording", RecStatus { active: true });
    Ok(())
}

/// Stop button in the island: finish the MP4 and put it on the clipboard.
#[tauri::command]
async fn record_stop(app: AppHandle) -> Result<(), String> {
    let rec = app
        .state::<RecState>()
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .take()
        .ok_or(i18n::tr("keine Aufnahme aktiv", "no recording active"))?;
    if let Some(f) = app.get_webview_window("recframe") {
        let _ = f.close();
    }
    let _ = app.emit("island://recording", RecStatus { active: false });
    let done = tauri::async_runtime::spawn_blocking(move || rec.stop())
        .await
        .map_err(|e| e.to_string())?;
    match done.and_then(|d| recorder::copy_file_to_clipboard(&d.path).map(|_| d)) {
        Ok(d) => {
            let s = d.duration.as_secs();
            toast(
                &app,
                trf!("Video kopiert · {}:{:02}", "Video copied · {}:{:02}", s / 60, s % 60),
                true,
            );
            tracing::info!("Video gespeichert: {}", d.path.display());
            captures::saved_video(&app, &d.path);
            Ok(())
        }
        Err(e) => {
            toast(&app, e.clone(), false);
            Err(e)
        }
    }
}

// ---- Dev: ports, git -------------------------------------------------------

#[tauri::command]
async fn ports_list() -> Vec<ports::Listener> {
    tauri::async_runtime::spawn_blocking(ports::list)
        .await
        .unwrap_or_default()
}

#[tauri::command]
fn port_kill(app: AppHandle, pid: u32) -> Result<(), String> {
    let name = ports::kill(pid).inspect_err(|e| toast(&app, e.clone(), false))?;
    toast(&app, trf!("{name} beendet", "{name} closed"), true);
    Ok(())
}

#[tauri::command]
fn port_open(url: String) -> Result<(), String> {
    ports::open(&url)
}

#[tauri::command]
fn git_open(path: String) -> Result<(), String> {
    git::open_terminal(&path)
}

// ---- Clipboard history ------------------------------------------------------

#[tauri::command]
fn clip_items(h: State<Arc<cliphist::History>>) -> Vec<cliphist::Item> {
    h.items()
}

#[tauri::command]
fn clip_copy(app: AppHandle, h: State<Arc<cliphist::History>>, id: u64) -> Result<(), String> {
    h.copy(id)?;
    toast(&app, i18n::tr("In die Zwischenablage gelegt", "Copied to clipboard"), true);
    let _ = app.emit("clip://items", h.items());
    Ok(())
}

#[tauri::command]
fn clip_text(h: State<Arc<cliphist::History>>, id: u64) -> Option<String> {
    h.text(id)
}

#[tauri::command]
fn clip_delete(app: AppHandle, h: State<Arc<cliphist::History>>, id: Option<u64>) {
    match id {
        Some(id) => h.delete(id),
        None => h.clear(),
    }
    let _ = app.emit("clip://items", h.items());
}

// ---- Media & audio ----------------------------------------------------------

#[tauri::command]
async fn media_control(action: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || media::control(&action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn audio_set_output(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || audio::set_output(&id))
        .await
        .map_err(|e| e.to_string())??;
    if let Ok(s) = audio::state() {
        let _ = app.emit("audio://state", &s);
    }
    Ok(())
}

#[tauri::command]
async fn mic_toggle(app: AppHandle) -> Result<bool, String> {
    let muted = tauri::async_runtime::spawn_blocking(audio::toggle_mic)
        .await
        .map_err(|e| e.to_string())??;
    if let Ok(s) = audio::state() {
        let _ = app.emit("audio://state", &s);
    }
    Ok(muted)
}

// ---- Tresor (Bitwarden via Zentrale) -----------------------------------------

#[derive(Serialize)]
struct VaultInfo {
    available: bool,
    projects: Vec<String>,
}

#[tauri::command]
fn vault_info() -> VaultInfo {
    VaultInfo {
        available: vault::available(),
        projects: vault::projects().unwrap_or_default(),
    }
}

/// Names only – never values.
#[tauri::command]
async fn vault_list() -> Result<Vec<vault::KeyName>, String> {
    tauri::async_runtime::spawn_blocking(vault::list)
        .await
        .map_err(|e| e.to_string())?
}

/// The value is handed to the script as env var of that one child process and
/// wiped afterwards; it is never logged. Also dropped from Island's clipboard
/// history in case it was copied from somewhere.
#[tauri::command]
async fn vault_save(
    h: State<'_, Arc<cliphist::History>>,
    key: String,
    value: String,
    project: String,
) -> Result<vault::Saved, String> {
    h.forget_text(&value);
    tauri::async_runtime::spawn_blocking(move || vault::save(&key, value, &project))
        .await
        .map_err(|_| i18n::tr("Unerwarteter Fehler beim Speichern.", "Unexpected error while saving.").to_string())?
}

// ---- Keyboard input ---------------------------------------------------------

/// The island never takes focus – except while a text field is in use
/// (search, Tresor). Returns focus behaviour to normal afterwards.
#[tauri::command]
fn set_input_focus(window: WebviewWindow, on: bool) {
    let _ = window.set_focusable(on);
    if on {
        let _ = window.set_focus();
    }
}

/// Foreground window's process, so the island can show the FPS of the game
/// you are actually playing.
fn spawn_foreground(app: AppHandle) {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    std::thread::Builder::new()
        .name("foreground".into())
        .spawn(move || {
            let mut last = 0u32;
            loop {
                let mut pid = 0u32;
                // SAFETY: plain FFI queries.
                unsafe {
                    GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
                }
                if pid != last && pid != std::process::id() {
                    last = pid;
                    let _ = app.emit("fg://pid", pid);
                }
                std::thread::sleep(std::time::Duration::from_millis(700));
            }
        })
        .expect("spawn foreground thread");
}

// ---- Zentrale ---------------------------------------------------------------

#[tauri::command]
async fn zentrale_status() -> zentrale::Status {
    tauri::async_runtime::spawn_blocking(zentrale::status)
        .await
        .unwrap_or_default()
}

/// Schnell-Eingabe: new card on the Zentrale board.
#[tauri::command]
async fn zentrale_eingabe(text: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || zentrale::eingabe(&text))
        .await
        .map_err(|e| e.to_string())?
}

/// "An Claude übergeben": start Claude Code in the Zentrale with the findings.
#[tauri::command]
fn zentrale_claude(
    app: AppHandle,
    befunde: Vec<zentrale::Befund>,
    zeitpunkt: String,
) -> Result<(), String> {
    let n = befunde.len();
    zentrale::hand_to_claude(befunde, zeitpunkt).inspect_err(|e| toast(&app, e.clone(), false))?;
    toast(
        &app,
        if n == 1 {
            i18n::tr("An Claude übergeben", "Handed to Claude").to_string()
        } else {
            trf!("{n} Warnungen an Claude übergeben", "{n} warnings handed to Claude")
        },
        true,
    );
    Ok(())
}

/// "Neu prüfen": run the read-only security check now.
#[tauri::command]
fn zentrale_check(app: AppHandle) -> Result<(), String> {
    zentrale::run_check(app.clone()).inspect_err(|e| toast(&app, e.clone(), false))
}

#[tauri::command]
fn zentrale_open() -> Result<(), String> {
    zentrale::open_leitstand()
}

// ---- Settings ---------------------------------------------------------------

#[tauri::command]
fn settings_get() -> serde_json::Value {
    settings::all()
}

#[tauri::command]
fn settings_set(app: AppHandle, key: String, value: serde_json::Value) -> Result<(), String> {
    settings::set(&key, value)?;
    if key.starts_with("hotkey_") {
        hotkeys::reload();
    }
    if key == "replay_aktiv" {
        replay::apply(&app);
    }
    if key == "quickshare_aktiv" || key == "quickshare_name" {
        quickshare::apply(&app);
    }
    if key == "autostart" {
        autostart::apply()?;
    }
    if key == "sprache" {
        i18n::reload();
        let _ = app.emit("island://lang", i18n::code());
    }
    let _ = app.emit("settings://changed", settings::all());
    Ok(())
}

/// UI language actually in use ("de"/"en"), with "auto" resolved.
#[tauri::command]
fn ui_lang() -> &'static str {
    i18n::code()
}

// ---- Wach bleiben, Text, QR ------------------------------------------------------

// ---- Treiber ----------------------------------------------------------------------

#[tauri::command]
fn drivers_get() -> Option<drivers::Drivers> {
    drivers::get()
}

#[tauri::command]
fn drivers_scan(app: AppHandle) {
    drivers::scan(app);
}

#[tauri::command]
fn drivers_install(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    drivers::install(app, ids)
}

#[tauri::command]
fn drivers_vendor(vendor: String) -> Result<(), String> {
    drivers::open_vendor(&vendor)
}

// ---- Browser-Assistent --------------------------------------------------------------

#[tauri::command]
fn browser_tab() -> Option<browser::Tab> {
    browser::active_tab()
}

#[tauri::command]
fn browser_run(
    app: AppHandle,
    action: String,
    custom: String,
    url: Option<String>,
    follow_up: bool,
) -> Result<(), String> {
    browser::run(app, action, custom, url, follow_up)
}

#[tauri::command]
fn browser_stop() {
    browser::stop();
}

// ---- Aufnahmen auswerten --------------------------------------------------------

#[tauri::command]
fn capture_analyze(app: AppHandle, path: String) -> Result<(), String> {
    captures::analyze(app, path)
}

#[tauri::command]
fn capture_ask(app: AppHandle, question: String) -> Result<(), String> {
    captures::ask(app, question)
}

#[tauri::command]
async fn capture_apply(
    path: String,
    action: String,
    data: captures::Analysis,
) -> Result<serde_json::Value, String> {
    let (text, new_path) =
        tauri::async_runtime::spawn_blocking(move || captures::apply(&path, &action, &data))
            .await
            .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "text": text, "path": new_path }))
}

/// Quick Share: accept or decline an incoming transfer.
#[tauri::command]
fn quickshare_answer(id: u64, accept: bool) -> Result<(), String> {
    quickshare::answer(id, accept)
}

/// Quick Share: the name phones see.
#[tauri::command]
fn quickshare_name() -> String {
    quickshare::device_name()
}

/// Sofort-Wiederholung: save the last seconds (same as the hotkey).
#[tauri::command]
fn replay_save(app: AppHandle) {
    replay::save(&app);
}

#[tauri::command]
fn awake_get() -> keepawake::Mode {
    keepawake::get()
}

#[tauri::command]
fn awake_set(app: AppHandle, mode: keepawake::Mode) {
    keepawake::set(mode.clone());
    let _ = app.emit("awake://mode", &mode);
}

/// Put text on the clipboard (text tools, QR results …).
#[tauri::command]
fn clip_set_text(text: String) -> Result<(), String> {
    snip::copy_text(&text)
}

#[tauri::command]
fn qr_svg(text: String) -> Result<String, String> {
    qr::svg(&text)
}

/// Processes that are worth waiting for ("Wach bleiben bis … fertig"):
/// the busiest user processes by CPU.
#[tauri::command]
async fn busy_processes() -> Vec<(u32, String)> {
    tauri::async_runtime::spawn_blocking(|| {
        use sysinfo::{ProcessesToUpdate, System};
        let Ok(mut sys) = System::new() else {
            return Vec::new();
        };
        sys.refresh_processes(ProcessesToUpdate::All, true);
        std::thread::sleep(std::time::Duration::from_millis(400));
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let me = std::process::id();
        let mut v: Vec<_> = sys
            .processes()
            .iter()
            .filter(|(p, _)| p.as_u32() > 4 && p.as_u32() != me)
            .map(|(p, pr)| {
                (
                    pr.cpu_usage(),
                    p.as_u32(),
                    pr.name().to_string_lossy().into_owned(),
                )
            })
            .filter(|(c, _, n)| *c > 1.0 && !n.eq_ignore_ascii_case("svchost.exe"))
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v.into_iter().take(8).map(|(_, p, n)| (p, n)).collect()
    })
    .await
    .unwrap_or_default()
}

// ---- App beenden, Wohlbefinden, Strom -----------------------------------------

#[tauri::command]
fn kill_pick(app: AppHandle) -> Result<(), String> {
    killpick::start(app)
}

#[tauri::command]
fn kill_process(app: AppHandle, pid: u32) -> Result<(), String> {
    let name = ports::kill(pid).inspect_err(|e| toast(&app, e.clone(), false))?;
    toast(&app, trf!("{name} beendet", "{name} closed"), true);
    Ok(())
}

#[tauri::command]
fn screen_time() -> wellbeing::ScreenTime {
    wellbeing::screen_time()
}

#[tauri::command]
fn energy_report() -> energy::Report {
    energy::report()
}

// ---- Befehlsleiste ---------------------------------------------------------------

#[tauri::command]
async fn palette_search(q: String) -> Vec<palette::Hit> {
    tauri::async_runtime::spawn_blocking(move || palette::search(&q))
        .await
        .unwrap_or_default()
}

#[tauri::command]
fn palette_open(path: String) -> Result<(), String> {
    palette::open(&path)
}

#[tauri::command]
fn file_reveal(path: String) -> Result<(), String> {
    palette::reveal(&path)
}

#[tauri::command]
async fn fx_rates() -> Result<Vec<(String, f64)>, String> {
    tauri::async_runtime::spawn_blocking(palette::fx_rates)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn web_search(q: String) -> Result<(), String> {
    net::open_url(&format!(
        "https://www.google.com/search?q={}",
        net::enc(q.trim())
    ))
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    net::open_url(&url)
}

/// Only these Windows settings pages may be opened from the UI.
#[tauri::command]
fn open_ms_settings(page: String) -> Result<(), String> {
    const OK: &[&str] = &[
        "windowsupdate",
        "bluetooth",
        "powersleep",
        "storagesense",
        "network-status",
        "sound",
    ];
    if !OK.contains(&page.as_str()) {
        return Err(i18n::tr("Unbekannte Einstellungsseite", "Unknown settings page").into());
    }
    std::process::Command::new("explorer.exe")
        .arg(format!("ms-settings:{page}"))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---- Alltag: Erinnerungen, Notiz, Termine, Wetter --------------------------------

#[tauri::command]
fn reminders_list() -> Vec<reminders::Reminder> {
    reminders::list()
}

#[tauri::command]
fn reminder_add(app: AppHandle, text: String) -> Result<String, String> {
    let r = reminders::add(&text)?;
    let _ = app.emit("reminders://list", reminders::list());
    Ok(trf!(
        "Erinnerung {} · {}",
        "Reminder {} · {}",
        reminders::when(r.due_ms),
        r.text
    ))
}

#[tauri::command]
fn reminder_remove(app: AppHandle, id: u64) {
    reminders::remove(id);
    let _ = app.emit("reminders://list", reminders::list());
}

#[tauri::command]
fn note_get() -> String {
    reminders::note_get()
}

#[tauri::command]
fn note_set(text: String) -> Result<(), String> {
    reminders::note_set(&text)
}

#[tauri::command]
fn calendar_events() -> Vec<calendar::Event> {
    calendar::upcoming()
}

#[tauri::command]
fn weather_get() -> Option<weather::Weather> {
    weather::current()
}

// ---- PC: Updates, Aufräumen, Internet, Geräte -------------------------------------

#[tauri::command]
fn updates_get() -> updates::Updates {
    updates::get()
}

#[tauri::command]
fn updates_refresh(app: AppHandle) {
    std::thread::spawn(move || updates::refresh(&app));
}

#[tauri::command]
fn update_install(app: AppHandle, id: String) -> Result<(), String> {
    updates::install(app, id)
}

#[tauri::command]
fn updates_all() -> Result<(), String> {
    updates::install_all()
}

#[tauri::command]
async fn cleanup_scan() -> cleanup::Report {
    tauri::async_runtime::spawn_blocking(cleanup::scan)
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn cleanup_clean(app: AppHandle, what: String) -> Result<(), String> {
    let r = tauri::async_runtime::spawn_blocking(move || cleanup::clean(&what))
        .await
        .map_err(|e| e.to_string())?;
    match r {
        Ok(msg) => {
            toast(&app, msg, true);
            Ok(())
        }
        Err(e) => {
            toast(&app, e.clone(), false);
            Err(e)
        }
    }
}

#[tauri::command]
fn bin_empty() -> Result<(), String> {
    cleanup::empty_bin()
}

#[tauri::command]
fn net_get() -> netwatch::NetState {
    netwatch::get()
}

#[tauri::command]
async fn net_ip() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(netwatch::public_ip)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn net_speed() -> Result<f64, String> {
    tauri::async_runtime::spawn_blocking(netwatch::speedtest)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn devices_get() -> Vec<devices::Device> {
    devices::get()
}

// ---- Datei-Regal, ans Handy, Claude ------------------------------------------------

#[tauri::command]
fn shelf_list() -> Vec<shelf::Item> {
    shelf::items()
}

#[tauri::command]
fn shelf_add(paths: Vec<String>) -> Vec<shelf::Item> {
    shelf::add(paths)
}

#[tauri::command]
fn shelf_remove(path: Option<String>) -> Vec<shelf::Item> {
    shelf::remove(path.as_deref())
}

#[tauri::command]
fn shelf_copy(app: AppHandle) -> Result<(), String> {
    let n = shelf::copy_all().inspect_err(|e| toast(&app, e.clone(), false))?;
    toast(
        &app,
        trf!(
            "{n} Datei(en) in der Zwischenablage – mit Strg+V einfügen",
            "{n} file(s) on the clipboard – paste with Ctrl+V"
        ),
        true,
    );
    Ok(())
}

#[tauri::command]
fn shelf_move(app: AppHandle, target: String) -> Result<Vec<shelf::Item>, String> {
    let msg = shelf::move_all(&target).inspect_err(|e| toast(&app, e.clone(), false))?;
    toast(&app, msg, true);
    Ok(shelf::items())
}

#[tauri::command]
async fn share_text(text: String) -> Result<share::Offer, String> {
    tauri::async_runtime::spawn_blocking(move || share::share_text(text))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn share_file(path: String) -> Result<share::Offer, String> {
    tauri::async_runtime::spawn_blocking(move || share::share_file(path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn share_stop() {
    share::stop();
}

/// Claude chat: send a message (optionally an action on grabbed text).
#[tauri::command]
fn claudechat_send(
    app: AppHandle,
    text: String,
    quote: Option<String>,
    action: Option<String>,
) -> Result<(), String> {
    let msg = match quote.filter(|q| !q.trim().is_empty()) {
        Some(q) => format!(
            "{}

---
{q}",
            claudetext::instruction(action.as_deref().unwrap_or("frage"), &text, true)
        ),
        None => text,
    };
    claudechat::send(&app, &msg)
}

#[tauri::command]
fn claudechat_stop() -> Result<(), String> {
    claudechat::interrupt()
}

#[tauri::command]
fn claudechat_reset() {
    claudechat::reset();
}

// ---- Vom Handy empfangen, Spielmodus ---------------------------------------------

#[tauri::command]
async fn receive_start(app: AppHandle) -> Result<receive::Offer, String> {
    tauri::async_runtime::spawn_blocking(move || receive::start(app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn receive_stop() {
    receive::stop();
}

#[tauri::command]
fn receive_open() -> Result<(), String> {
    receive::open_folder()
}

#[tauri::command]
async fn game_power(on: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || gamemode::set(on))
        .await
        .map_err(|e| e.to_string())?
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ISLAND_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    // Panics land in %APPDATA%\Island\crash.log (no window = no stderr).
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(p) = settings::data_file("crash.log") {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
            {
                let thread = std::thread::current();
                let _ = writeln!(
                    f,
                    "{} [{}] {info}\n{}\n",
                    chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                    thread.name().unwrap_or("?"),
                    std::backtrace::Backtrace::force_capture()
                );
            }
        }
        default_hook(info);
    }));

    let (tx, rx) = mpsc::unbounded_channel();

    tauri::Builder::default()
        .manage(CoreTx(tx))
        .manage(snip::Snip::default())
        .manage(RecState::default())
        .register_uri_scheme_protocol("snip", |ctx, req| {
            snip::protocol(ctx.app_handle(), req.uri().path())
        })
        .invoke_handler(tauri::generate_handler![
            ui_lang,
            set_island_rect,
            set_active,
            begin_drag,
            get_dock,
            ssh_focus,
            ssh_open,
            capture_screen,
            snip_start,
            snip_info,
            snip_cancel,
            snip_finish,
            record_stop,
            ports_list,
            port_kill,
            port_open,
            git_open,
            clip_items,
            clip_copy,
            clip_delete,
            clip_text,
            media_control,
            audio_set_output,
            mic_toggle,
            vault_info,
            vault_list,
            vault_save,
            set_input_focus,
            zentrale_status,
            zentrale_eingabe,
            zentrale_open,
            zentrale_claude,
            zentrale_check,
            settings_get,
            settings_set,
            awake_get,
            replay_save,
            quickshare_answer,
            quickshare_name,
            capture_analyze,
            capture_ask,
            capture_apply,
            browser_tab,
            drivers_get,
            drivers_scan,
            drivers_install,
            drivers_vendor,
            browser_run,
            browser_stop,
            awake_set,
            clip_set_text,
            qr_svg,
            busy_processes,
            kill_pick,
            kill_process,
            screen_time,
            energy_report,
            palette_search,
            palette_open,
            file_reveal,
            fx_rates,
            web_search,
            open_url,
            open_ms_settings,
            reminders_list,
            reminder_add,
            reminder_remove,
            note_get,
            note_set,
            calendar_events,
            weather_get,
            updates_get,
            updates_refresh,
            update_install,
            updates_all,
            cleanup_scan,
            cleanup_clean,
            bin_empty,
            net_get,
            net_ip,
            net_speed,
            devices_get,
            shelf_list,
            shelf_add,
            shelf_remove,
            shelf_copy,
            shelf_move,
            share_text,
            share_file,
            share_stop,
            claudechat_send,
            claudechat_stop,
            claudechat_reset,
            receive_start,
            receive_stop,
            receive_open,
            game_power
        ])
        .setup(move |app| {
            let win = app
                .get_webview_window("island")
                .expect("window 'island' in tauri.conf.json");
            capture::exclude_island(&win);
            let overlay = Arc::new(overlay::Overlay::new(win.clone()));
            overlay.place()?;
            overlay.clone().spawn_threads();
            app.manage(overlay.clone());

            core_client::spawn(app.handle().clone(), rx);
            ssh::spawn(app.handle().clone());
            git::spawn(app.handle().clone());
            media::spawn(app.handle().clone());
            audio::spawn(app.handle().clone());
            spawn_foreground(app.handle().clone());
            zentrale::spawn(app.handle().clone());
            hotkeys::spawn(app.handle().clone());
            keepawake::spawn(app.handle().clone());
            replay::apply(app.handle());
            quickshare::apply(app.handle());
            std::thread::spawn(|| {
                if let Err(e) = autostart::apply() {
                    eprintln!("autostart: {e}");
                }
            });
            wellbeing::spawn(app.handle().clone());
            reminders::spawn(app.handle().clone());
            calendar::spawn(app.handle().clone());
            weather::spawn(app.handle().clone());
            updates::spawn(app.handle().clone());
            netwatch::spawn(app.handle().clone());
            devices::spawn(app.handle().clone());
            shelf::load();
            let history = Arc::new(cliphist::History::default());
            cliphist::spawn(app.handle().clone(), history.clone());
            app.manage(history);

            let toggle = MenuItem::with_id(app, "toggle", i18n::tr("Insel ausblenden", "Hide island"), true, None::<&str>)?;
            let reset = MenuItem::with_id(app, "reset", i18n::tr("Zurück nach oben", "Back to top"), true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", i18n::tr("Beenden", "Quit"), true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle, &reset, &quit])?;
            let tray_overlay = overlay.clone();
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("app icon"))
                .tooltip("Island")
                .menu(&menu)
                .on_menu_event(move |app, ev| match ev.id().as_ref() {
                    "toggle" => {
                        let hidden = !tray_overlay.user_hidden.load(Ordering::Relaxed);
                        tray_overlay.user_hidden.store(hidden, Ordering::Relaxed);
                        tray_overlay.refresh_visibility();
                        let _ = toggle.set_text(if hidden {
                            i18n::tr("Insel einblenden", "Show island")
                        } else {
                            i18n::tr("Insel ausblenden", "Hide island")
                        });
                    }
                    "reset" => tray_overlay.reset_dock(),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Island konnte nicht starten");
}

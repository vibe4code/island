use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use island_collectors::{MetricsSource, MockSource, SystemSource};
use island_proto::{
    RawSensor, SensorStatus, ServerMessage, Snapshot, INTERVAL_ACTIVE_MS, INTERVAL_IDLE_MS,
};
use island_rules::Event;
use tokio::sync::{broadcast, watch};

/// How often the rules file is checked for changes.
const RULES_POLL: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Shared {
    latest: Option<Snapshot>,
    raw: Vec<RawSensor>,
    /// Alerts currently active, so late-joining clients see them too.
    active_alerts: Vec<island_proto::Alert>,
}

/// Owns the sampling thread and fans results out to all pipe clients.
pub struct Engine {
    tx: broadcast::Sender<ServerMessage>,
    shared: Arc<Mutex<Shared>>,
    active_clients: Arc<AtomicUsize>,
    backend: &'static str,
}

impl Engine {
    pub fn start(mock: bool, rules_path: PathBuf, shutdown: watch::Receiver<bool>) -> Self {
        let (tx, _) = broadcast::channel(64);
        let shared = Arc::new(Mutex::new(Shared::default()));
        let active_clients = Arc::new(AtomicUsize::new(0));
        let backend = if mock { "mock" } else { "system" };

        let (t_tx, t_shared, t_active) = (tx.clone(), shared.clone(), active_clients.clone());
        std::thread::Builder::new()
            .name("sampler".into())
            .spawn(move || {
                // Created on this thread: some backends hold thread-affine handles.
                let mut source: Box<dyn MetricsSource> = if mock {
                    Box::new(MockSource::new())
                } else {
                    match SystemSource::new() {
                        Ok(s) => Box::new(s),
                        Err(e) => {
                            tracing::error!("Cannot read system data: {e}");
                            return;
                        }
                    }
                };
                let mut rules = Rules::load(rules_path);
                sampler_loop(
                    source.as_mut(),
                    &mut rules,
                    &t_tx,
                    &t_shared,
                    &t_active,
                    &shutdown,
                );
                tracing::info!("Sampler stopped");
            })
            .expect("spawn sampler thread");

        Self {
            tx,
            shared,
            active_clients,
            backend,
        }
    }

    pub fn backend(&self) -> &'static str {
        self.backend
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerMessage> {
        self.tx.subscribe()
    }

    /// Latest snapshot plus currently active alerts, for a new client.
    pub fn initial_messages(&self) -> Vec<ServerMessage> {
        let Ok(s) = self.shared.lock() else {
            return Vec::new();
        };
        s.latest
            .clone()
            .map(ServerMessage::Snapshot)
            .into_iter()
            .chain(s.active_alerts.iter().cloned().map(ServerMessage::Alert))
            .collect()
    }

    /// Message from `island notify` → shown by every connected island.
    pub fn notify(
        &self,
        title: String,
        detail: String,
        severity: island_proto::Severity,
        source: Option<String>,
    ) {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let ts = island_proto::now_ms();
        let title: String = title.chars().take(200).collect();
        let detail: String = detail.chars().take(500).collect();
        tracing::info!("Meldung von {}: {title}", source.as_deref().unwrap_or("?"));
        let _ = self.tx.send(ServerMessage::Alert(island_proto::Alert {
            id: format!("notify-{ts}-{}", SEQ.fetch_add(1, Ordering::Relaxed)),
            severity,
            title,
            detail,
            ts_ms: ts,
            source,
        }));
    }

    pub fn sensors(&self) -> ServerMessage {
        let s = self.shared.lock().ok();
        ServerMessage::Sensors {
            status: s
                .as_ref()
                .and_then(|s| s.latest.as_ref())
                .map(|l| l.sensor_status)
                .unwrap_or(SensorStatus::Unavailable),
            sensors: s.map(|s| s.raw.clone()).unwrap_or_default(),
        }
    }

    pub fn set_client_active(&self, active: bool) {
        if active {
            self.active_clients.fetch_add(1, Ordering::Relaxed);
        } else {
            self.active_clients.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// Rules engine + hot reload of the TOML file.
struct Rules {
    path: PathBuf,
    engine: island_rules::Engine,
    mtime: Option<SystemTime>,
    last_check: Instant,
}

impl Rules {
    fn load(path: PathBuf) -> Self {
        if !path.exists() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            match std::fs::write(&path, island_rules::default_rules(crate::system_is_german())) {
                Ok(()) => tracing::info!("Default rules created: {}", path.display()),
                Err(e) => {
                    tracing::warn!("Rules file not writable ({e}) – using default rules")
                }
            }
        }
        let mut me = Self {
            engine: island_rules::Engine::new(Vec::new()),
            mtime: None,
            last_check: Instant::now(),
            path,
        };
        let rules = read_rules(&me.path).unwrap_or_else(|| {
            island_rules::parse(island_rules::default_rules(crate::system_is_german()))
                .map(|(r, _)| r)
                .unwrap_or_default()
        });
        tracing::info!("{} rules active", rules.len());
        me.engine = island_rules::Engine::new(rules);
        me.mtime = mtime(&me.path);
        me
    }

    /// Reload when the file changed. Returns clear-events for removed rules.
    fn poll(&mut self) -> Vec<Event> {
        if self.last_check.elapsed() < RULES_POLL {
            return Vec::new();
        }
        self.last_check = Instant::now();
        let m = mtime(&self.path);
        if m == self.mtime {
            return Vec::new();
        }
        self.mtime = m;
        match read_rules(&self.path) {
            Some(rules) => {
                tracing::info!("Regeln neu geladen: {} aktiv", rules.len());
                self.engine.replace_rules(rules)
            }
            None => Vec::new(), // keep the old rules on errors
        }
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn read_rules(path: &Path) -> Option<Vec<island_rules::Rule>> {
    let text = std::fs::read_to_string(path).ok()?;
    match island_rules::parse(&text) {
        Ok((rules, errors)) => {
            for e in errors {
                tracing::warn!("{}: {e}", path.display());
            }
            Some(rules)
        }
        Err(e) => {
            tracing::error!("{} is not valid TOML: {e}", path.display());
            None
        }
    }
}

fn sampler_loop(
    source: &mut dyn MetricsSource,
    rules: &mut Rules,
    tx: &broadcast::Sender<ServerMessage>,
    shared: &Mutex<Shared>,
    active: &AtomicUsize,
    shutdown: &watch::Receiver<bool>,
) {
    loop {
        let started = Instant::now();
        let snap = source.sample();

        let mut events = rules.poll();
        events.extend(rules.engine.evaluate(&snap));
        let source_alerts = source.take_alerts();

        if let Ok(mut s) = shared.lock() {
            s.latest = Some(snap.clone());
            s.raw = source.raw_sensors();
            for ev in &events {
                match ev {
                    Event::Fire(a) => s.active_alerts.push(a.clone()),
                    Event::Clear(id) => s.active_alerts.retain(|a| &a.id != id),
                }
            }
        }

        // No receivers is fine (no client connected).
        let _ = tx.send(ServerMessage::Snapshot(snap));
        for ev in events {
            match ev {
                Event::Fire(a) => {
                    tracing::info!("Alert {:?}: {} – {}", a.severity, a.title, a.detail);
                    let _ = tx.send(ServerMessage::Alert(a));
                }
                Event::Clear(id) => {
                    tracing::info!("Alert erledigt: {id}");
                    let _ = tx.send(ServerMessage::AlertCleared { id });
                }
            }
        }
        for a in source_alerts {
            let _ = tx.send(ServerMessage::Alert(a));
        }

        let cost = started.elapsed();
        if cost > Duration::from_millis(300) {
            tracing::debug!("Sample dauerte {cost:?}");
        }

        // Sleep in small steps: react quickly to shutdown and to a client
        // switching to detail view (adaptive sampling).
        let was_active = active.load(Ordering::Relaxed) > 0;
        let interval = if was_active {
            INTERVAL_ACTIVE_MS
        } else {
            INTERVAL_IDLE_MS
        };
        let deadline = started + Duration::from_millis(interval);
        while Instant::now() < deadline {
            if *shutdown.borrow() {
                return;
            }
            if !was_active && active.load(Ordering::Relaxed) > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if *shutdown.borrow() {
            return;
        }
    }
}

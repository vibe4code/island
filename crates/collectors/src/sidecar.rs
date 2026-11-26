//! Client for `island-sensors.exe` (LibreHardwareMonitor sidecar).
//!
//! The sidecar is started as a child process and polled synchronously:
//! we write `sample\n`, it answers with one JSON line. A reader thread moves
//! stdout lines into a channel so a hanging sidecar can never block the
//! sampler longer than [`SAMPLE_TIMEOUT`]. On failure the process is killed
//! and restarted with exponential backoff.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use island_proto::{RawSensor, SensorStatus};
use serde::Deserialize;

const EXE_NAME: &str = "island-sensors.exe";
/// LHM's first `Open()` can take a few seconds (driver, SMART, GPU libs).
const START_TIMEOUT: Duration = Duration::from_secs(20);
const SAMPLE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    Ready { version: String, admin: bool },
    Sample { sensors: Vec<RawSensor> },
}

struct Process {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    admin: bool,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"quit\n");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(crate) struct Sidecar {
    path: Option<PathBuf>,
    proc: Option<Process>,
    /// Start runs on its own thread: LHM's first Open() takes seconds and
    /// must not stall the Windows counters meanwhile.
    starting: Option<Receiver<Result<Process, String>>>,
    next_try: Instant,
    backoff: Duration,
}

impl Sidecar {
    pub(crate) fn new() -> Self {
        let path = find_exe();
        match &path {
            Some(p) => tracing::info!("Sensor-Sidecar: {}", p.display()),
            None => tracing::warn!(
                "{EXE_NAME} not found – Windows counters only (no temperatures). \
                 Set the path via ISLAND_SENSORS or place it next to island-core.exe."
            ),
        }
        Self {
            path,
            proc: None,
            starting: None,
            next_try: Instant::now(),
            backoff: Duration::from_secs(5),
        }
    }

    /// One sample. Never blocks longer than the sample timeout.
    pub(crate) fn sample(&mut self) -> (SensorStatus, Vec<RawSensor>) {
        if self.proc.is_none() {
            self.poll_start();
        }
        let Some(p) = self.proc.as_mut() else {
            return (SensorStatus::Unavailable, Vec::new());
        };
        match request_sample(p) {
            Ok(sensors) => {
                self.backoff = Duration::from_secs(5);
                let status = if p.admin {
                    SensorStatus::Full
                } else {
                    SensorStatus::Limited
                };
                (status, sensors)
            }
            Err(e) => {
                tracing::warn!("Sensor-Sidecar: {e} – Neustart in {:?}", self.backoff);
                self.fail();
                (SensorStatus::Unavailable, Vec::new())
            }
        }
    }

    fn fail(&mut self) {
        self.proc = None;
        self.next_try = Instant::now() + self.backoff;
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
    }

    /// Kick off a background start when due; adopt the process once ready.
    fn poll_start(&mut self) {
        if let Some(rx) = &self.starting {
            match rx.try_recv() {
                Ok(Ok(p)) => {
                    if !p.admin {
                        tracing::warn!(
                            "Sensor sidecar without admin rights: no CPU temperatures, fan \
                             and SSD values. Install as a service for all sensors."
                        );
                    }
                    self.starting = None;
                    self.proc = Some(p);
                }
                Ok(Err(e)) => {
                    tracing::warn!("Sensor sidecar does not start: {e}");
                    self.starting = None;
                    self.fail();
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.starting = None;
                    self.fail();
                }
            }
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        if Instant::now() < self.next_try {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("sidecar-start".into())
            .spawn(move || {
                let _ = tx.send(spawn(&path));
            });
        match spawned {
            Ok(_) => self.starting = Some(rx),
            Err(_) => self.fail(),
        }
    }
}

fn spawn(path: &Path) -> Result<Process, String> {
    let mut cmd = Command::new(path);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    if let Some(stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                tracing::debug!("island-sensors: {line}");
            }
        });
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("sidecar-reader".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = rx.recv_timeout(left).map_err(|_| "no ready message")?;
        if let Ok(Line::Ready { version, admin }) = serde_json::from_str(&line) {
            tracing::info!("Sensor-Sidecar bereit (LHM {version}, admin={admin})");
            return Ok(Process {
                child,
                stdin,
                lines: rx,
                admin,
            });
        }
    }
}

fn request_sample(p: &mut Process) -> Result<Vec<RawSensor>, String> {
    p.stdin
        .write_all(b"sample\n")
        .and_then(|_| p.stdin.flush())
        .map_err(|e| format!("write: {e}"))?;
    let deadline = Instant::now() + SAMPLE_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match p.lines.recv_timeout(left) {
            Ok(line) => {
                if let Ok(Line::Sample { sensors }) = serde_json::from_str(&line) {
                    return Ok(sensors);
                }
            }
            Err(RecvTimeoutError::Timeout) => return Err("timeout".into()),
            Err(RecvTimeoutError::Disconnected) => return Err("process exited".into()),
        }
    }
}

/// `ISLAND_SENSORS` env → next to the running exe → dev build output.
fn find_exe() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ISLAND_SENSORS").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let beside = exe_dir.join(EXE_NAME);
    if beside.is_file() {
        return Some(beside);
    }
    // Development: <repo>/target/{debug,release}/ → <repo>/sensors/…
    for dir in exe_dir.ancestors().take(4) {
        for cfg in ["Release", "Debug"] {
            let p = dir
                .join("sensors/IslandSensors/bin")
                .join(cfg)
                .join("net8.0-windows");
            for candidate in [p.join("win-x64").join(EXE_NAME), p.join(EXE_NAME)] {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

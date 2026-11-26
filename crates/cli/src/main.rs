//! `island` – debug CLI. Talks to island-core over the named pipe.

use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use island_proto::{decode, encode, ClientMessage, ServerMessage, Severity, Snapshot};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Parser)]
#[command(name = "island", version, about = "Island debug CLI")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check the connection and show the current state (default)
    Status,
    /// Show live values continuously
    Watch,
    /// List all raw sensors of the sensor helper
    Sensors {
        /// Only entries containing this text (e.g. "temp", "gpu")
        filter: Option<String>,
    },
    /// Show a message in the island (for scripts and Claude Code hooks)
    Notify {
        /// Heading
        title: String,
        /// Detail line
        #[arg(short, long, default_value = "")]
        detail: String,
        #[arg(short, long, value_enum, default_value_t = Level::Info)]
        level: Level,
        /// Origin, e.g. "claude" or "build"
        #[arg(short, long)]
        source: Option<String>,
    },
    /// Run a command, then report success/failure with duration in the island
    ///
    /// Example: island run -- cargo build --release
    Run {
        /// Display name instead of the command
        #[arg(short, long)]
        name: Option<String>,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Print raw protocol messages (JSON)
    Dump {
        /// Number of messages, 0 = endless
        #[arg(short, long, default_value_t = 5)]
        count: usize,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Level {
    Info,
    Warning,
    Critical,
}

impl From<Level> for Severity {
    fn from(l: Level) -> Self {
        match l {
            Level::Info => Severity::Info,
            Level::Warning => Severity::Warning,
            Level::Critical => Severity::Critical,
        }
    }
}

/// Fire-and-forget message to the core. Never fails the caller's script:
/// if Island isn't running, it just prints a note.
async fn send_notify(msg: ClientMessage) {
    match island_proto::open_pipe() {
        Ok(pipe) => {
            let (_r, mut w) = tokio::io::split(pipe);
            let _ = w.write_all(&encode(&msg)).await;
            let _ = w.flush().await;
            // Give the core a moment to read before the pipe closes.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(e) => eprintln!("{}", t(&format!("island: Insel nicht erreichbar ({e})"), &format!("island: island not reachable ({e})"))),
    }
}

/// Windows display language is German (LANGID primary language 0x07).
fn system_is_german() -> bool {
    #[cfg(windows)]
    {
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        id & 0x3ff == 0x07
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Pick the German or English text by the Windows display language.
fn t<T: ToString + ?Sized>(de: &T, en: &T) -> String {
    if system_is_german() {
        de.to_string()
    } else {
        en.to_string()
    }
}

fn fmt_duration(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{:.1} s", d.as_secs_f32())
    } else {
        format!("{}:{:02} min", s / 60, s % 60)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Some(Cmd::Notify {
            title,
            detail,
            level,
            source,
        }) => {
            send_notify(ClientMessage::Notify {
                title,
                detail,
                severity: level.into(),
                source,
            })
            .await;
            return Ok(());
        }
        Some(Cmd::Run { name, command }) => {
            let label = name.unwrap_or_else(|| command.join(" "));
            let start = std::time::Instant::now();
            let status = std::process::Command::new(&command[0])
                .args(&command[1..])
                .status();
            let took = fmt_duration(start.elapsed());
            let (title, detail, severity, code) = match status {
                Ok(s) if s.success() => (
                    format!("✓ {label}"),
                    t(&format!("fertig nach {took}"), &format!("done after {took}")),
                    Severity::Info,
                    0,
                ),
                Ok(s) => {
                    let c = s.code().unwrap_or(1);
                    (
                        format!("✗ {label}"),
                        t(&format!("Exit-Code {c} nach {took}"), &format!("exit code {c} after {took}")),
                        Severity::Warning,
                        c,
                    )
                }
                Err(e) => (
                    format!("✗ {label}"),
                    t(&format!("startet nicht: {e}"), &format!("does not start: {e}")),
                    Severity::Warning,
                    127,
                ),
            };
            send_notify(ClientMessage::Notify {
                title,
                detail,
                severity,
                source: Some("build".into()),
            })
            .await;
            std::process::exit(code);
        }
        _ => {}
    }
    let pipe = island_proto::open_pipe()
        .with_context(|| {
            t(
                "island-core nicht erreichbar – läuft der Dienst? (`island-core console`)",
                "island-core not reachable – is the service running? (`island-core console`)",
            )
        })?;
    let (reader, mut writer) = tokio::io::split(pipe);
    let mut lines = BufReader::new(reader).lines();

    match cli.cmd.unwrap_or(Cmd::Status) {
        Cmd::Notify { .. } | Cmd::Run { .. } => unreachable!("handled above"),
        Cmd::Status => {
            let mut snap = None;
            while let Some(l) = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                .await
                .context("Timeout")??
            {
                match decode::<ServerMessage>(&l)? {
                    ServerMessage::Hello {
                        protocol,
                        version,
                        backend,
                    } => println!(
                        "island-core {version} · {} v{protocol} · Backend: {backend}",
                        t("Protokoll", "protocol")
                    ),
                    ServerMessage::Snapshot(s) => {
                        snap = Some(s);
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(s) = snap {
                print_snapshot(&s);
            }
        }
        Cmd::Sensors { filter } => {
            writer
                .write_all(&encode(&ClientMessage::GetSensors))
                .await?;
            while let Some(l) = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                .await
                .context("Timeout")??
            {
                if let ServerMessage::Sensors { status, sensors } = decode::<ServerMessage>(&l)? {
                    println!(
                        "{}: {status:?} ({} {})",
                        t("Sensor-Status", "Sensor status"),
                        sensors.len(),
                        t("Werte", "values")
                    );
                    let f = filter.as_deref().map(str::to_lowercase);
                    let mut last_hw = String::new();
                    for s in sensors.iter().filter(|s| {
                        f.as_ref().is_none_or(|f| {
                            format!("{} {} {}", s.hw, s.name, s.kind)
                                .to_lowercase()
                                .contains(f)
                        })
                    }) {
                        if s.hw != last_hw {
                            println!("\n{} [{}]", s.hw, s.hw_type);
                            last_hw.clone_from(&s.hw);
                        }
                        println!("  {:<12} {:<34} {:>10.1}", s.kind, s.name, s.value);
                    }
                    break;
                }
            }
        }
        Cmd::Watch => {
            writer
                .write_all(&encode(&ClientMessage::SetActive { active: true }))
                .await?;
            while let Some(l) = lines.next_line().await? {
                match decode::<ServerMessage>(&l)? {
                    ServerMessage::Snapshot(s) => {
                        print!("\x1b[2J\x1b[H");
                        print_snapshot(&s);
                    }
                    ServerMessage::Alert(a) => {
                        println!("\n⚠ {:?}: {} – {}", a.severity, a.title, a.detail)
                    }
                    _ => {}
                }
            }
        }
        Cmd::Dump { count } => {
            let mut n = 0;
            while let Some(l) = lines.next_line().await? {
                let v: serde_json::Value = serde_json::from_str(&l)?;
                println!("{}", serde_json::to_string_pretty(&v)?);
                n += 1;
                if count != 0 && n >= count {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn gb(b: u64) -> f64 {
    b as f64 / 1024f64.powi(3)
}

fn rate(b: u64) -> String {
    let b = b as f64;
    if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", b / 1024.0 / 1024.0)
    } else {
        format!("{:.0} KB/s", b / 1024.0)
    }
}

fn print_snapshot(s: &Snapshot) {
    let c = &s.cpu;
    println!(
        "\nCPU   {:>5.1} %  {} MHz  {}",
        c.usage_pct, c.freq_mhz, c.name
    );
    let opt =
        |v: Option<f32>, unit: &str| v.map(|v| format!("  {v:.0} {unit}")).unwrap_or_default();
    println!(
        "     {}{}{}",
        opt(c.temp_c, "°C"),
        opt(c.power_w, "W"),
        opt(c.perf_limit_pct, "% Limit")
    );
    if let Some(p) = &c.top_process {
        println!("      Top: {} ({:.1} %)", p.name, p.value);
    }
    for g in &s.gpus {
        print!("GPU   {:>5.1} %  {}", g.usage_pct, g.name);
        if let (Some(u), Some(t)) = (g.vram_used_bytes, g.vram_total_bytes) {
            print!("  VRAM {:.1}/{:.1} GB", gb(u), gb(t));
        }
        println!();
        println!(
            "     {}{}{}{}",
            opt(g.temp_c, "°C"),
            opt(g.hotspot_c, "°C Hotspot"),
            opt(g.power_w, "W"),
            opt(g.fan_rpm, "rpm")
        );
        if let Some(p) = &g.top_process {
            println!("      Top: {} ({:.0} %)", p.name, p.value);
        }
    }
    if s.gpus.is_empty() {
        println!("GPU   ({})", t("keine Daten", "no data"));
    }
    let m = &s.memory;
    println!(
        "RAM   {:.1} / {:.1} GB ({:.0} %)",
        gb(m.used_bytes),
        gb(m.total_bytes),
        m.used_bytes as f64 / m.total_bytes.max(1) as f64 * 100.0
    );
    if let Some(p) = &m.top_process {
        println!("      Top: {} ({:.1} GB)", p.name, gb(p.value as u64));
    }
    println!(
        "{}  ↓ {}  ↑ {}",
        t("NETZ", "NET "),
        rate(s.network.rx_bytes_per_sec),
        rate(s.network.tx_bytes_per_sec)
    );
    for d in &s.drives {
        println!(
            "DISK  {}{}{}",
            d.name,
            opt(d.temp_c, "°C"),
            opt(d.life_pct, &t("% Leben", "% life"))
        );
    }
    for v in &s.volumes {
        println!(
            "VOL   {} {:.0} / {:.0} GB {}",
            v.mount,
            gb(v.free_bytes),
            gb(v.total_bytes),
            t("frei", "free")
        );
    }
    for f in &s.fans {
        println!("FAN   {} {:.0} rpm", f.name, f.rpm);
    }
    if let Some(b) = &s.battery {
        println!(
            "{} {}{}",
            t("AKKU", "BATT"),
            opt(b.charge_pct, "%"),
            opt(b.health_pct, &t("% Kapazität", "% capacity"))
        );
    }
    println!("{}: {:?}", t("Sensoren", "Sensors"), s.sensor_status);
}

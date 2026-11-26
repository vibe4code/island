//! Akkustand von Bluetooth-Geräten (Headset, Maus, Controller). Windows
//! keeps it as the PnP property {104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2;
//! a hidden PowerShell call reads it every 5 minutes (only names + percent).

use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub percent: u8,
}

static DEVICES: Mutex<Vec<Device>> = Mutex::new(Vec::new());

pub fn get() -> Vec<Device> {
    DEVICES.lock().map(|d| d.clone()).unwrap_or_default()
}

const PS: &str = r#"$k='{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2';
Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object { $_.InstanceId -like 'BTH*' } |
ForEach-Object { $p = Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName $k -ErrorAction SilentlyContinue;
 if ($p -and $p.Data -ne $null) { [pscustomobject]@{ name = $_.FriendlyName; percent = [int]$p.Data } } } |
Sort-Object name -Unique | ConvertTo-Json -Compress"#;

pub fn parse(json: &str) -> Vec<Device> {
    let t = json.trim();
    if t.is_empty() {
        return Vec::new();
    }
    // ConvertTo-Json returns a single object for one result.
    serde_json::from_str::<Vec<Device>>(t)
        .or_else(|_| serde_json::from_str::<Device>(t).map(|d| vec![d]))
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.percent <= 100 && !d.name.is_empty())
        .map(|mut d| {
            d.name = clean_name(&d.name);
            d
        })
        .collect()
}

/// "Jabra Evolve 75 Hands-Free AG" → "Jabra Evolve 75".
pub fn clean_name(n: &str) -> String {
    let mut s = n.trim().to_string();
    for suffix in [
        " Hands-Free AG",
        " Hands-Free",
        " Stereo",
        " Avrcp Transport",
        " LE",
    ] {
        if let Some(x) = s.strip_suffix(suffix) {
            s = x.trim().to_string();
        }
    }
    s
}

fn read() -> Vec<Device> {
    use std::os::windows::process::CommandExt;
    let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", PS])
        .stdin(Stdio::null())
        .creation_flags(0x0800_0000)
        .output()
    else {
        return Vec::new();
    };
    parse(&String::from_utf8_lossy(&out.stdout))
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("devices".into())
        .spawn(move || {
            let mut warned: Vec<String> = Vec::new();
            loop {
                let d = read();
                for dev in d.iter().filter(|d| d.percent <= 15) {
                    if !warned.contains(&dev.name) {
                        warned.push(dev.name.clone());
                        let _ = app.emit(
                            "island://alert",
                            serde_json::json!({
                                "id": format!("bat-{}-{}", dev.name, island_proto::now_ms()),
                                "severity": "info",
                                "title": format!("{} · {} %", dev.name, dev.percent),
                                "detail": crate::i18n::tr("Akku fast leer – bald aufladen", "Battery low – charge soon"),
                                "ts_ms": island_proto::now_ms(),
                            }),
                        );
                    }
                }
                warned.retain(|n| d.iter().any(|x| &x.name == n && x.percent <= 20));
                if let Ok(mut g) = DEVICES.lock() {
                    *g = d;
                }
                let _ = app.emit("devices://battery", get());
                std::thread::sleep(Duration::from_secs(300));
            }
        })
        .expect("spawn devices thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_one_or_many() {
        assert_eq!(parse(r#"{"name":"Arctis 7","percent":64}"#).len(), 1);
        assert_eq!(
            parse(r#"[{"name":"A","percent":5},{"name":"B","percent":90}]"#).len(),
            2
        );
        assert!(parse("").is_empty());
        assert!(parse(r#"{"name":"X","percent":250}"#).is_empty());
        assert_eq!(
            clean_name("Jabra Evolve 75 Hands-Free AG"),
            "Jabra Evolve 75"
        );
    }
}

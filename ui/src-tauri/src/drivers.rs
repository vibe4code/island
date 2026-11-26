//! Treiber: what a "driver booster" promises, but only from trustworthy
//! sources.
//!
//! - **Driver updates offered by Windows Update** (usually hidden under
//!   "Optionale Updates"). They come from the device makers via Microsoft
//!   and are installed with Windows' own installer – needs admin, so a UAC
//!   prompt appears.
//! - **Graphics driver**: version and age, plus a button for the vendor's
//!   own app/page (AMD Adrenalin, NVIDIA app, Intel). That is where newer
//!   game drivers come from; third-party driver sites are avoided on purpose.
//! - **Very old drivers** (> 3 years, not from Microsoft) as information
//!   only – old does not mean broken.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    pub version: String,
    pub date: String,
    pub vendor: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DriverUpdate {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub klass: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub size: i64,
    /// Date of the driver installed for this device ("" = not found).
    #[serde(default)]
    pub installed: String,
    #[serde(default)]
    pub installed_version: String,
}

impl DriverUpdate {
    /// Windows Update sometimes offers drivers older than the vendor's
    /// installed one (e.g. graphics). Installing those would downgrade.
    pub fn is_older(&self) -> bool {
        !self.installed.is_empty() && !self.date.is_empty() && self.date < self.installed
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct OldDriver {
    pub name: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub version: String,
    pub date: String,
    #[serde(default)]
    pub klass: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Drivers {
    #[serde(default, deserialize_with = "list")]
    pub gpu: Vec<Gpu>,
    /// `None`: Windows Update could not be asked.
    #[serde(default, deserialize_with = "opt_list")]
    pub updates: Option<Vec<DriverUpdate>>,
    #[serde(default, deserialize_with = "list")]
    pub old: Vec<OldDriver>,
    #[serde(default)]
    pub checked_ms: i64,
}

// PowerShell's ConvertTo-Json turns 1-element arrays into objects.
fn list<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::Null => vec![],
        serde_json::Value::Array(a) => a
            .into_iter()
            .filter_map(|x| serde_json::from_value(x).ok())
            .collect(),
        o => serde_json::from_value(o)
            .map(|x| vec![x])
            .unwrap_or_default(),
    })
}
fn opt_list<'de, D, T>(d: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(None);
    }
    list(v).map(Some).map_err(serde::de::Error::custom)
}

const SCAN: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$ErrorActionPreference = 'SilentlyContinue'
$o = [ordered]@{}
$o.gpu = @(Get-CimInstance Win32_VideoController | Where-Object { $_.DriverVersion } | ForEach-Object {
  [ordered]@{ name = $_.Name; version = $_.DriverVersion; date = if ($_.DriverDate) { $_.DriverDate.ToString('yyyy-MM-dd') } else { '' }; vendor = "$($_.AdapterCompatibility)" } })
$all = @(Get-CimInstance Win32_PnPSignedDriver)
try {
  $s = (New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher()
  $r = $s.Search("IsInstalled=0 and IsHidden=0 and Type='Driver'")
  $o.updates = @($r.Updates | ForEach-Object {
    $hw = "$($_.DriverHardwareID)"
    $cur = if ($hw) { $all | Where-Object { $_.HardWareID -eq $hw } | Sort-Object DriverDate -Descending | Select-Object -First 1 }
    [ordered]@{ id = $_.Identity.UpdateID; title = $_.Title; klass = "$($_.DriverClass)"; date = if ($_.DriverVerDate) { ([datetime]$_.DriverVerDate).ToString('yyyy-MM-dd') } else { '' }; size = [int64]$_.MaxDownloadSize;
      installed = if ($cur -and $cur.DriverDate) { $cur.DriverDate.ToString('yyyy-MM-dd') } else { '' }; installed_version = "$($cur.DriverVersion)" } })
} catch { $o.updates = $null }
$cut = (Get-Date).AddYears(-3)
$skip = @('SYSTEM','VOLUME','LEGACYDRIVER','PRINTQUEUE','SOFTWAREDEVICE','VOLUMESNAPSHOT','COMPUTER','PROCESSOR')
$o.old = @($all | Where-Object {
    $_.DriverDate -and $_.DriverDate -lt $cut -and $_.DeviceName -and $_.DriverProviderName -and
    $_.DriverProviderName -notmatch 'Microsoft' -and $skip -notcontains "$($_.DeviceClass)".ToUpper() } |
  Sort-Object DriverDate | Select-Object -First 12 | ForEach-Object {
    [ordered]@{ name = $_.DeviceName; provider = $_.DriverProviderName; version = $_.DriverVersion; date = $_.DriverDate.ToString('yyyy-MM-dd'); klass = "$($_.DeviceClass)" } })
$o | ConvertTo-Json -Depth 4 -Compress
"#;

static STATE: Mutex<Option<Drivers>> = Mutex::new(None);
static SCANNING: Mutex<bool> = Mutex::new(false);

fn powershell() -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new("powershell");
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
    ])
    .creation_flags(0x0800_0000);
    c
}

pub fn parse(json: &str) -> Result<Drivers, String> {
    serde_json::from_str(json.trim())
        .map_err(|e| crate::trf!("Treiberliste unlesbar: {e}", "Driver list unreadable: {e}"))
}

pub fn get() -> Option<Drivers> {
    STATE.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Scan in the background (Windows Update takes a while). Emits `drivers://state`.
pub fn scan(app: AppHandle) {
    {
        let mut s = SCANNING.lock().unwrap_or_else(|p| p.into_inner());
        if *s {
            return;
        }
        *s = true;
    }
    let _ = app.emit("drivers://scanning", true);
    std::thread::spawn(move || {
        let result = powershell()
            .arg(SCAN)
            .output()
            .map_err(|e| e.to_string())
            .and_then(|o| parse(&String::from_utf8_lossy(&o.stdout)));
        *SCANNING.lock().unwrap_or_else(|p| p.into_inner()) = false;
        match result {
            Ok(mut d) => {
                d.checked_ms = chrono::Local::now().timestamp_millis();
                *STATE.lock().unwrap_or_else(|p| p.into_inner()) = Some(d.clone());
                let _ = app.emit("drivers://state", d);
            }
            Err(e) => {
                tracing::warn!("Treiber: {e}");
                let _ = app.emit("drivers://scanning", false);
                let _ = app.emit(
                    "island://toast",
                    serde_json::json!({ "text": e, "ok": false }),
                );
            }
        }
    });
}

fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && [8, 4, 4, 4, 12]
            .iter()
            .zip(&parts)
            .all(|(n, p)| p.len() == *n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// PowerShell for the elevated install of exactly these update IDs.
pub fn install_script(ids: &[String], result: &std::path::Path) -> String {
    let list = ids
        .iter()
        .map(|i| format!("'{i}'"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"$ErrorActionPreference = 'Stop'
$ids = @({list})
try {{
  $s = New-Object -ComObject Microsoft.Update.Session
  $r = $s.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver'")
  $c = New-Object -ComObject Microsoft.Update.UpdateColl
  foreach ($u in $r.Updates) {{ if ($ids -contains $u.Identity.UpdateID -and $u.EulaAccepted) {{ [void]$c.Add($u) }} }}
  if ($c.Count -eq 0) {{ 'keine' | Out-File -Encoding utf8 '{res}'; exit }}
  $d = $s.CreateUpdateDownloader(); $d.Updates = $c; [void]$d.Download()
  $i = $s.CreateUpdateInstaller(); $i.Updates = $c; $x = $i.Install()
  "$($x.ResultCode) $($x.RebootRequired) $($c.Count)" | Out-File -Encoding utf8 '{res}'
}} catch {{ "fehler $($_.Exception.Message)" | Out-File -Encoding utf8 '{res}' }}
"#,
        res = result.display()
    )
}

/// Text for the island from the installer's result line.
pub fn result_text(line: &str) -> (bool, String) {
    result_text_in(line, crate::i18n::en())
}

fn result_text_in(line: &str, en: bool) -> (bool, String) {
    let t = |de: &str, e: &str| if en { e.to_string() } else { de.to_string() };
    let l = line.trim().trim_start_matches('\u{feff}');
    if l == "keine" {
        return (
            false,
            t(
                "Diese Updates sind nicht mehr verfügbar – neu prüfen",
                "These updates are no longer available – check again",
            ),
        );
    }
    if let Some(e) = l.strip_prefix("fehler") {
        return (
            false,
            if en {
                format!("Installation failed:{e}")
            } else {
                format!("Installation fehlgeschlagen:{e}")
            },
        );
    }
    let p: Vec<&str> = l.split_whitespace().collect();
    // OperationResultCode: 2 = succeeded, 3 = succeeded with errors.
    match (p.first().copied(), p.get(1).copied()) {
        (Some("2"), Some("True")) | (Some("3"), Some("True")) => (
            true,
            t(
                "Treiber installiert · Neustart nötig",
                "Driver installed · restart required",
            ),
        ),
        (Some("2"), _) => (true, t("Treiber installiert", "Driver installed")),
        (Some("3"), _) => (true, t("Teilweise installiert", "Partially installed")),
        _ => (
            false,
            t("Installation fehlgeschlagen", "Installation failed"),
        ),
    }
}

/// Install the chosen Windows Update drivers (UAC prompt). Emits a toast and
/// re-scans afterwards.
pub fn install(app: AppHandle, ids: Vec<String>) -> Result<(), String> {
    if ids.is_empty() {
        return Err(crate::i18n::tr("Nichts ausgewählt", "Nothing selected").into());
    }
    // Only IDs from our own last scan.
    let known = get().and_then(|d| d.updates).unwrap_or_default();
    for i in &ids {
        let u = known
            .iter()
            .find(|u| &u.id == i)
            .filter(|_| is_guid(i))
            .ok_or(crate::i18n::tr("Unbekanntes Update", "Unknown update"))?;
        if u.is_older() {
            return Err(crate::trf!(
                "{} ist älter als der installierte Treiber",
                "{} is older than the installed driver",
                u.title
            ));
        }
    }
    let dir = std::env::temp_dir().join("Island").join("treiber");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let script = dir.join("installieren.ps1");
    let result = dir.join("ergebnis.txt");
    let _ = std::fs::remove_file(&result);
    // UTF-8 with BOM so Windows PowerShell 5 reads it correctly.
    let mut body = vec![0xEF, 0xBB, 0xBF];
    body.extend_from_slice(install_script(&ids, &result).as_bytes());
    std::fs::write(&script, body).map_err(|e| e.to_string())?;
    let _ = app.emit("drivers://installing", true);
    std::thread::spawn(move || {
        let elevate = format!(
            "try {{ Start-Process powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','{}' ; 'ok' }} catch {{ 'abgelehnt' }}",
            script.display()
        );
        let out = powershell().arg(elevate).output();
        let declined = out
            .as_ref()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("abgelehnt"))
            .unwrap_or(true);
        let (ok, text) = if declined {
            (
                false,
                crate::i18n::tr(
                    "Installation abgebrochen (keine Admin-Freigabe)",
                    "Installation cancelled (no admin approval)",
                )
                .to_string(),
            )
        } else {
            result_text(&std::fs::read_to_string(&result).unwrap_or_default())
        };
        let _ = std::fs::remove_file(&script);
        let _ = app.emit("drivers://installing", false);
        let _ = app.emit(
            "island://toast",
            serde_json::json!({ "text": text, "ok": ok }),
        );
        scan(app);
    });
    Ok(())
}

/// Vendor app if installed, else the vendor's driver page.
pub fn open_vendor(vendor: &str) -> Result<(), String> {
    let v = vendor.to_lowercase();
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let (apps, page): (Vec<PathBuf>, &str) = if v.contains("amd") || v.contains("advanced micro") {
        (
            vec![pf.join(r"AMD\CNext\CNext\RadeonSoftware.exe")],
            crate::i18n::tr(
                "https://www.amd.com/de/support/download/drivers.html",
                "https://www.amd.com/en/support/download/drivers.html",
            ),
        )
    } else if v.contains("nvidia") {
        (
            vec![pf.join(r"NVIDIA Corporation\NVIDIA app\CEF\NVIDIA app.exe")],
            crate::i18n::tr(
                "https://www.nvidia.com/de-de/drivers/",
                "https://www.nvidia.com/en-us/drivers/",
            ),
        )
    } else if v.contains("intel") {
        (
            vec![],
            crate::i18n::tr(
                "https://www.intel.de/content/www/de/de/support/detect.html",
                "https://www.intel.com/content/www/us/en/support/detect.html",
            ),
        )
    } else {
        return Err(crate::i18n::tr("Unbekannter Hersteller", "Unknown vendor").into());
    };
    if let Some(app) = apps.iter().find(|p| p.is_file()) {
        return Command::new(app)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    crate::net::open_url(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_powershell_json() {
        // Single objects instead of arrays, as ConvertTo-Json produces them.
        let j = r#"{"gpu":{"name":"AMD Radeon RX 7900 GRE","version":"32.0.21030.2001","date":"2025-09-25","vendor":"Advanced Micro Devices, Inc."},
                    "updates":[],"old":{"name":"USB Hub","provider":"Acme","version":"1.0","date":"2019-01-02","klass":"USB"}}"#;
        let d = parse(j).unwrap();
        assert_eq!(d.gpu.len(), 1);
        assert_eq!(d.updates.as_ref().map(Vec::len), Some(0));
        assert_eq!(d.old[0].name, "USB Hub");
        let d = parse(r#"{"gpu":[],"updates":null,"old":[]}"#).unwrap();
        assert!(d.updates.is_none());
    }

    #[test]
    fn guids() {
        assert!(is_guid("9a0f2c1e-1b2c-4d5e-8f90-1234567890ab"));
        assert!(!is_guid("9a0f2c1e-1b2c-4d5e-8f90-1234567890ab'; rm"));
        assert!(!is_guid(""));
    }

    #[test]
    fn install_script_only_contains_ids() {
        let s = install_script(
            &["9a0f2c1e-1b2c-4d5e-8f90-1234567890ab".into()],
            std::path::Path::new(r"C:\t\e.txt"),
        );
        assert!(s.contains("$ids = @('9a0f2c1e-1b2c-4d5e-8f90-1234567890ab')"));
        assert!(
            s.contains("EulaAccepted"),
            "never accepts licences on the user's behalf"
        );
    }

    #[test]
    fn result_lines() {
        assert_eq!(
            result_text_in("\u{feff}2 False 1", false),
            (true, "Treiber installiert".into())
        );
        assert!(result_text_in("2 True 2", false).1.contains("Neustart"));
        assert!(result_text_in("2 True 2", true).1.contains("restart"));
        assert!(!result_text_in("4 False 1", false).0);
        assert!(!result_text_in("keine", true).0);
        assert!(result_text_in("fehler Zugriff verweigert", false)
            .1
            .contains("Zugriff"));
    }

    #[test]
    fn rejects_unknown_ids() {
        // Nothing scanned yet → every id is unknown.
        assert!(install_is_known(&["9a0f2c1e-1b2c-4d5e-8f90-1234567890ab".into()]).is_err());
    }

    fn install_is_known(ids: &[String]) -> Result<(), String> {
        let known: Vec<String> = get()
            .and_then(|d| d.updates)
            .unwrap_or_default()
            .into_iter()
            .map(|u| u.id)
            .collect();
        if ids.iter().all(|i| is_guid(i) && known.contains(i)) {
            Ok(())
        } else {
            Err("Unbekanntes Update".into())
        }
    }

    /// Real scan of this PC. Manual: `cargo test -p island-ui drivers_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn drivers_live_scan() {
        let out = powershell().arg(SCAN).output().unwrap();
        let d = parse(&String::from_utf8_lossy(&out.stdout)).unwrap();
        println!("GPU {:?}", d.gpu);
        for u in d.updates.iter().flatten() {
            println!(
                "UPDATE {} | {} | installiert {} {} | älter: {}",
                u.title,
                u.date,
                u.installed,
                u.installed_version,
                u.is_older()
            );
        }
        println!(
            "ALT {}",
            d.old
                .iter()
                .map(|o| format!("{} ({}, {})", o.name, o.provider, o.date))
                .collect::<Vec<_>>()
                .join(" | ")
        );
        assert!(!d.gpu.is_empty());
    }
}

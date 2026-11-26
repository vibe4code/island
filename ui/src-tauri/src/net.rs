//! Small HTTPS helper (ureq). Requests carry a generic user agent and never
//! any personal data beyond what a feature needs (e.g. the weather place).

use std::time::Duration;

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .into()
}

pub fn get_text(url: &str) -> Result<String, String> {
    let mut resp = agent(Duration::from_secs(12))
        .get(url)
        .header("User-Agent", "Island/0.1")
        .call()
        .map_err(|e| crate::trf!("Netzwerkfehler: {e}", "Network error: {e}"))?;
    resp.body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| crate::trf!("Antwort unlesbar: {e}", "Unreadable response: {e}"))
}

pub fn get_json(url: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str(&get_text(url)?).map_err(|e| crate::trf!("Antwort unlesbar: {e}", "Unreadable response: {e}"))
}

/// Download test: Mbit/s for up to `bytes` from Cloudflare's speed endpoint.
pub fn speedtest(bytes: u64) -> Result<f64, String> {
    use std::io::Read;
    let url = format!("https://speed.cloudflare.com/__down?bytes={bytes}");
    let start = std::time::Instant::now();
    let mut resp = agent(Duration::from_secs(40))
        .get(&url)
        .header("User-Agent", "Island/0.1")
        .call()
        .map_err(|e| crate::trf!("Speedtest fehlgeschlagen: {e}", "Speed test failed: {e}"))?;
    let mut reader = resp.body_mut().with_config().limit(bytes + 1024).reader();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        total += n as u64;
    }
    let secs = start.elapsed().as_secs_f64().max(0.001);
    Ok(total as f64 * 8.0 / secs / 1_000_000.0)
}

/// URL-encode a query component.
pub fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Open a web URL in the default browser (http/https only).
pub fn open_url(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 2048 {
        return Err(crate::i18n::tr("Ungültige Adresse", "Invalid address").into());
    }
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // SAFETY: plain FFI call with valid strings.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(crate::i18n::tr("Browser startet nicht", "Browser won't start").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes() {
        assert_eq!(enc("a b&c=ü"), "a+b%26c%3D%C3%BC");
    }

    #[test]
    fn open_url_rejects_non_web() {
        assert!(open_url("file:///C:/").is_err());
        assert!(open_url("javascript:alert(1)").is_err());
    }
}

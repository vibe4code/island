//! Wetter mit Regenwarnung (Open-Meteo, no API key). The place comes from the
//! settings (`wetter_ort`, e.g. "Berlin"); it is geocoded once and cached.
//! Every 15 minutes: current conditions + precipitation of the next hour in
//! 15-minute steps → "In ~15 min Regen" when it's dry now.

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Weather {
    pub place: String,
    pub temp_c: f64,
    pub code: i64,
    pub text: String,
    pub icon: String,
    pub wind_kmh: f64,
    /// Minutes until rain starts (within the next hour), if any.
    pub rain_in_min: Option<i64>,
    pub today_min: f64,
    pub today_max: f64,
}

static CURRENT: Mutex<Option<Weather>> = Mutex::new(None);
static GEO: Mutex<Option<(String, f64, f64, String)>> = Mutex::new(None);

pub fn current() -> Option<Weather> {
    CURRENT.lock().ok().and_then(|w| w.clone())
}

/// WMO weather code → text in the island's language + emoji-free icon key.
pub fn describe(code: i64) -> (&'static str, &'static str) {
    describe_in(code, crate::i18n::en())
}

fn describe_in(code: i64, en: bool) -> (&'static str, &'static str) {
    let (de, en_text, icon) = match code {
        0 => ("Klar", "Clear", "sun"),
        1 | 2 => ("Leicht bewölkt", "Partly cloudy", "partly"),
        3 => ("Bewölkt", "Cloudy", "cloud"),
        45 | 48 => ("Nebel", "Fog", "fog"),
        51..=57 => ("Niesel", "Drizzle", "drizzle"),
        61..=67 | 80..=82 => ("Regen", "Rain", "rain"),
        71..=77 | 85 | 86 => ("Schnee", "Snow", "snow"),
        95..=99 => ("Gewitter", "Thunderstorm", "storm"),
        _ => ("—", "—", "cloud"),
    };
    (if en { en_text } else { de }, icon)
}

fn geocode(place: &str) -> Result<(f64, f64, String), String> {
    if let Ok(g) = GEO.lock() {
        if let Some((p, lat, lon, name)) = g.as_ref() {
            if p == place {
                return Ok((*lat, *lon, name.clone()));
            }
        }
    }
    let v = crate::net::get_json(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language={}&format=json",
        crate::net::enc(place),
        crate::i18n::code()
    ))?;
    let r = v["results"].get(0).ok_or(crate::i18n::tr("Ort nicht gefunden", "Place not found"))?;
    let (lat, lon) = (
        r["latitude"].as_f64().unwrap_or(0.0),
        r["longitude"].as_f64().unwrap_or(0.0),
    );
    let name = r["name"].as_str().unwrap_or(place).to_string();
    if let Ok(mut g) = GEO.lock() {
        *g = Some((place.to_string(), lat, lon, name.clone()));
    }
    Ok((lat, lon, name))
}

/// Minutes until precipitation ≥ 0.1 mm starts, from 15-minute values
/// (first value = now). None if it's already raining or stays dry.
pub fn rain_start(precip_15: &[f64]) -> Option<i64> {
    let wet = |x: &f64| *x >= 0.1;
    if precip_15.first().is_none_or(wet) {
        return None;
    }
    precip_15.iter().position(wet).map(|i| i as i64 * 15)
}

fn fetch() -> Result<Option<Weather>, String> {
    let place = crate::settings::get_str("wetter_ort");
    if place.trim().is_empty() {
        return Ok(None);
    }
    let (lat, lon, name) = geocode(place.trim())?;
    let v: Value = crate::net::get_json(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.3}&longitude={lon:.3}\
         &current=temperature_2m,weather_code,wind_speed_10m\
         &minutely_15=precipitation&forecast_minutely_15=5\
         &daily=temperature_2m_min,temperature_2m_max&forecast_days=1&timezone=auto"
    ))?;
    let code = v["current"]["weather_code"].as_i64().unwrap_or(-1);
    let (text, icon) = describe(code);
    let precip: Vec<f64> = v["minutely_15"]["precipitation"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    Ok(Some(Weather {
        place: name,
        temp_c: v["current"]["temperature_2m"].as_f64().unwrap_or(0.0),
        code,
        text: text.into(),
        icon: icon.into(),
        wind_kmh: v["current"]["wind_speed_10m"].as_f64().unwrap_or(0.0),
        rain_in_min: rain_start(&precip),
        today_min: v["daily"]["temperature_2m_min"][0].as_f64().unwrap_or(0.0),
        today_max: v["daily"]["temperature_2m_max"][0].as_f64().unwrap_or(0.0),
    }))
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("weather".into())
        .spawn(move || {
            let mut warned_for: Option<i64> = None;
            let mut last_place = String::new();
            let mut last = std::time::Instant::now() - Duration::from_secs(3600);
            loop {
                let place = crate::settings::get_str("wetter_ort");
                if last.elapsed() > Duration::from_secs(900) || place != last_place {
                    last = std::time::Instant::now();
                    last_place = place;
                    match fetch() {
                        Ok(w) => {
                            if let Some(m) = w.as_ref().and_then(|w| w.rain_in_min) {
                                // One warning per approaching rain front.
                                let key = island_proto::now_ms() as i64 / 3_600_000;
                                if warned_for != Some(key) {
                                    warned_for = Some(key);
                                    let _ = app.emit(
                                        "island://alert",
                                        serde_json::json!({
                                            "id": format!("rain-{key}"),
                                            "severity": "info",
                                            "title": crate::trf!("In ~{m} min Regen", "Rain in ~{m} min"),
                                            "detail": w.as_ref().map(|w| w.place.clone()).unwrap_or_default(),
                                            "ts_ms": island_proto::now_ms(),
                                        }),
                                    );
                                }
                            }
                            if let Ok(mut c) = CURRENT.lock() {
                                *c = w;
                            }
                            let _ = app.emit("weather://now", current());
                        }
                        Err(e) => tracing::warn!("Wetter: {e}"),
                    }
                }
                std::thread::sleep(Duration::from_secs(30));
            }
        })
        .expect("spawn weather thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_detection() {
        assert_eq!(rain_start(&[0.0, 0.0, 0.4, 1.0]), Some(30));
        assert_eq!(rain_start(&[0.5, 0.0]), None, "already raining");
        assert_eq!(rain_start(&[0.0, 0.0, 0.0]), None);
        assert_eq!(rain_start(&[]), None);
    }

    #[test]
    fn codes() {
        assert_eq!(describe_in(0, false).0, "Klar");
        assert_eq!(describe_in(63, false).0, "Regen");
        assert_eq!(describe_in(95, false).0, "Gewitter");
        assert_eq!(describe_in(95, true), ("Thunderstorm", "storm"));
    }
}

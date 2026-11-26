//! Nächster Termin from an iCal/ICS link (e.g. Google Calendar „Geheime
//! Adresse im iCal-Format“, Outlook „Kalender veröffentlichen“). Set it in
//! the settings as `kalender_ics`. Shows the next events, warns 5 minutes
//! before with a join button for Teams / Zoom / Meet links.
//!
//! Supported: single events and simple DAILY/WEEKLY recurrences
//! (`RRULE` with BYDAY, UNTIL, COUNT). Exceptions (EXDATE) are ignored.

use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Event {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
    pub location: String,
    pub join_url: Option<String>,
    pub all_day: bool,
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

pub fn upcoming() -> Vec<Event> {
    EVENTS.lock().map(|e| e.clone()).unwrap_or_default()
}

/// Unfold continuation lines (RFC 5545 §3.1).
fn unfold(ics: &str) -> String {
    ics.replace("\r\n ", "")
        .replace("\r\n\t", "")
        .replace("\n ", "")
        .replace("\n\t", "")
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ")
        .replace("\\N", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

/// Parse a DTSTART/DTEND value with its parameters.
fn parse_dt(params: &str, value: &str) -> Option<(DateTime<Local>, bool)> {
    let v = value.trim();
    if params.contains("VALUE=DATE") || (v.len() == 8 && !v.contains('T')) {
        let d = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((
            Local
                .from_local_datetime(&d.and_hms_opt(0, 0, 0)?)
                .single()?,
            true,
        ));
    }
    if let Some(u) = v.strip_suffix('Z') {
        let n = NaiveDateTime::parse_from_str(u, "%Y%m%dT%H%M%S").ok()?;
        return Some((Utc.from_utc_datetime(&n).with_timezone(&Local), false));
    }
    // TZID=… or floating: treated as local time (fine for one's own calendar).
    let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    Some((Local.from_local_datetime(&n).earliest()?, false))
}

fn join_link(text: &str) -> Option<String> {
    const HOSTS: &[&str] = &[
        "teams.microsoft.com",
        "zoom.us/j",
        "meet.google.com",
        "teams.live.com",
    ];
    for word in text.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"') {
        if word.starts_with("https://") && HOSTS.iter().any(|h| word.contains(h)) {
            return Some(word.trim_end_matches(['.', ',', ')']).to_string());
        }
    }
    None
}

fn weekday(code: &str) -> Option<Weekday> {
    Some(match code.get(code.len().saturating_sub(2)..)? {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// Events starting in [from, to), sorted.
pub fn parse_ics(ics: &str, from: DateTime<Local>, to: DateTime<Local>) -> Vec<Event> {
    let text = unfold(ics);
    let mut out = Vec::new();
    for block in text.split("BEGIN:VEVENT").skip(1) {
        let block = block.split("END:VEVENT").next().unwrap_or("");
        let mut start = None;
        let mut end = None;
        let mut title = String::new();
        let mut location = String::new();
        let mut desc = String::new();
        let mut url = String::new();
        let mut rrule = String::new();
        for line in block.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (name, params) = key.split_once(';').unwrap_or((key, ""));
            match name {
                "DTSTART" => start = parse_dt(params, value),
                "DTEND" => end = parse_dt(params, value),
                "SUMMARY" => title = unescape(value),
                "LOCATION" => location = unescape(value),
                "DESCRIPTION" => desc = unescape(value),
                "URL" => url = value.to_string(),
                "RRULE" => rrule = value.to_string(),
                _ => {}
            }
        }
        let Some((s, all_day)) = start else { continue };
        let dur = end
            .map(|(e, _)| e - s)
            .unwrap_or_else(|| chrono::Duration::hours(if all_day { 24 } else { 1 }));
        let join = join_link(&format!("{location} {url} {desc}"));
        let mk = |st: DateTime<Local>| Event {
            start_ms: st.timestamp_millis(),
            end_ms: (st + dur).timestamp_millis(),
            title: if title.is_empty() {
                "(ohne Titel)".into()
            } else {
                title.clone()
            },
            location: location.clone(),
            join_url: join.clone(),
            all_day,
        };

        if rrule.is_empty() {
            if s + dur > from && s < to {
                out.push(mk(s));
            }
            continue;
        }
        // Simple recurrence expansion.
        let mut freq = "";
        let mut interval = 1i64;
        let mut until: Option<DateTime<Local>> = None;
        let mut count: Option<u32> = None;
        let mut days: Vec<Weekday> = Vec::new();
        for part in rrule.split(';') {
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            match k {
                "FREQ" => {
                    freq = if v == "DAILY" {
                        "d"
                    } else if v == "WEEKLY" {
                        "w"
                    } else {
                        ""
                    }
                }
                "INTERVAL" => interval = v.parse().unwrap_or(1).max(1),
                "UNTIL" => until = parse_dt("", v).map(|x| x.0),
                "COUNT" => count = v.parse().ok(),
                "BYDAY" => days = v.split(',').filter_map(weekday).collect(),
                _ => {}
            }
        }
        if freq.is_empty() {
            if s + dur > from && s < to {
                out.push(mk(s));
            }
            continue;
        }
        if freq == "w" && days.is_empty() {
            days.push(s.weekday());
        }
        let mut n = 0u32;
        let mut day = s;
        // Walk day by day (bounded) – simple and correct for DAILY/WEEKLY.
        for _ in 0..(366 * 3) {
            if day >= to || until.is_some_and(|u| day > u) || count.is_some_and(|c| n >= c) {
                break;
            }
            let weeks = (day.date_naive() - s.date_naive()).num_days().div_euclid(7);
            let hit = match freq {
                "d" => (day.date_naive() - s.date_naive()).num_days() % interval == 0,
                _ => weeks % interval == 0 && days.contains(&day.weekday()),
            };
            if hit {
                n += 1;
                if day + dur > from {
                    out.push(mk(day));
                }
            }
            day += chrono::Duration::days(1);
        }
    }
    out.sort_by_key(|e| e.start_ms);
    out
}

fn refresh() -> Result<Vec<Event>, String> {
    let url = crate::settings::get_str("kalender_ics");
    if url.trim().is_empty() {
        return Ok(Vec::new());
    }
    // webcal:// is plain https for fetching.
    let url = url.trim().replacen("webcal://", "https://", 1);
    if !url.starts_with("https://") {
        return Err(crate::i18n::tr(
            "Kalender-Link muss mit https:// oder webcal:// beginnen",
            "Calendar link must start with https:// or webcal://",
        )
        .into());
    }
    let ics = crate::net::get_text(&url)?;
    let now = Local::now();
    let mut ev = parse_ics(&ics, now, now + chrono::Duration::days(2));
    ev.truncate(10);
    Ok(ev)
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("calendar".into())
        .spawn(move || {
            let mut warned: Vec<i64> = Vec::new();
            let mut last_fetch: Option<std::time::Instant> = None;
            let mut last_url = String::new();
            loop {
                let url = crate::settings::get_str("kalender_ics");
                if last_fetch.is_none_or(|t| t.elapsed() > Duration::from_secs(600)) || url != last_url {
                    last_url = url;
                    last_fetch = Some(std::time::Instant::now());
                    match refresh() {
                        Ok(ev) => {
                            if let Ok(mut e) = EVENTS.lock() {
                                *e = ev;
                            }
                        }
                        Err(e) => tracing::warn!("Kalender: {e}"),
                    }
                    let _ = app.emit("calendar://events", upcoming());
                }
                // 5 minutes before: alert with join link.
                let now = Local::now().timestamp_millis();
                for e in upcoming().iter().filter(|e| !e.all_day) {
                    let lead = e.start_ms - now;
                    if (0..=5 * 60_000).contains(&lead) && !warned.contains(&e.start_ms) {
                        warned.push(e.start_ms);
                        let _ = app.emit(
                            "island://alert",
                            serde_json::json!({
                                "id": format!("cal-{}", e.start_ms),
                                "severity": "warning",
                                "title": e.title,
                                "detail": format!("In {} min{}", (lead / 60_000).max(1),
                                    if e.location.is_empty() { String::new() } else { format!(" · {}", e.location) }),
                                "ts_ms": island_proto::now_ms(),
                                "action_url": e.join_url,
                            }),
                        );
                    }
                }
                warned.retain(|s| *s > now - 3_600_000);
                std::thread::sleep(Duration::from_secs(20));
            }
        })
        .expect("spawn calendar thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICS: &str = "BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\nDTSTART:20261126T090000Z\r\nDTEND:20261126T093000Z\r\nSUMMARY:Standup\r\nDESCRIPTION:Beitreten: https://teams.microsoft.com/l/meetup-join/abc\r\n def\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=Europe/Berlin:20261126T140000\r\nDTEND;TZID=Europe/Berlin:20261126T150000\r\nSUMMARY:Kunde Muster\\, Abnahme\r\nLOCATION:Büro\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261127\r\nSUMMARY:Feiertag\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART;TZID=Europe/Berlin:20261102T100000\r\nDTEND;TZID=Europe/Berlin:20261102T103000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TH\r\nSUMMARY:Jour fixe\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nDTSTART:20250101T100000Z\r\nSUMMARY:Alt\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";

    #[test]
    fn parses_events() {
        let from = Local.with_ymd_and_hms(2026, 11, 26, 0, 0, 0).unwrap();
        let to = from + chrono::Duration::days(2);
        let ev = parse_ics(ICS, from, to);
        let titles: Vec<&str> = ev.iter().map(|e| e.title.as_str()).collect();
        assert!(titles.contains(&"Standup"));
        assert!(titles.contains(&"Kunde Muster, Abnahme"));
        assert!(titles.contains(&"Feiertag"));
        assert!(titles.contains(&"Jour fixe"), "weekly Thursday 26.11.");
        assert!(!titles.contains(&"Alt"));
        let stand = ev.iter().find(|e| e.title == "Standup").unwrap();
        assert_eq!(
            stand.join_url.as_deref(),
            Some("https://teams.microsoft.com/l/meetup-join/abcdef")
        );
        assert!(ev.iter().find(|e| e.title == "Feiertag").unwrap().all_day);
        assert!(ev.windows(2).all(|w| w[0].start_ms <= w[1].start_ms));
    }
}

//! Erinnerungen ("in 20 min Pizza raus", "um 14:30 Anruf", "morgen 9 Uhr
//! Steuer") and a small persistent note.

use std::sync::Mutex;
use std::time::Duration;

use chrono::{Datelike, Local, NaiveTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Reminder {
    pub id: u64,
    pub due_ms: i64,
    pub text: String,
}

static LIST: Mutex<Vec<Reminder>> = Mutex::new(Vec::new());

fn file() -> Option<std::path::PathBuf> {
    crate::settings::data_file("reminders.json")
}

fn save(list: &[Reminder]) {
    if let (Some(p), Ok(s)) = (file(), serde_json::to_string(list)) {
        let _ = std::fs::write(p, s);
    }
}

pub fn list() -> Vec<Reminder> {
    LIST.lock().map(|l| l.clone()).unwrap_or_default()
}

/// Parse a reminder (German, or simple English). `now` is local time in ms.
/// Returns (due time ms, remaining text).
pub fn parse(input: &str, now: chrono::DateTime<Local>) -> Option<(i64, String)> {
    let s = input.trim();
    let words: Vec<&str> = s.split_whitespace().collect();
    let lw: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let rest = |from: usize| {
        let t = words[from.min(words.len())..].join(" ");
        t.trim_start_matches(|c: char| c == ':' || c == '-' || c == ',' || c.is_whitespace())
            .to_string()
    };
    let word = |i: usize| lw.get(i).map(String::as_str);

    // "in 20 min X", "in 2 std X", "in 1,5 h X", "in 30 sek X", "in 2 hours X"
    if word(0) == Some("in") && lw.len() >= 3 {
        let n: f64 = lw[1].replace(',', ".").parse().ok()?;
        let unit = lw[2].trim_end_matches('.');
        let secs = match unit {
            "s" | "sek" | "sekunde" | "sekunden" | "sec" | "secs" | "second" | "seconds" => n,
            "m" | "min" | "minute" | "minuten" | "mins" | "minutes" => n * 60.0,
            "h" | "std" | "stunde" | "stunden" | "hr" | "hrs" | "hour" | "hours" => n * 3600.0,
            "t" | "tag" | "tage" | "tagen" | "d" | "day" | "days" => n * 86400.0,
            _ => return None,
        };
        if secs <= 0.0 {
            return None;
        }
        let text = rest(3);
        return Some((now.timestamp_millis() + (secs * 1000.0) as i64, text));
    }

    // "[morgen|tomorrow] [um|at] 14:30 [uhr] X" / "[morgen] [um] 9 uhr X" / "at 2:30 pm X"
    let mut i = 0;
    let mut tomorrow = false;
    if matches!(word(i), Some("morgen" | "tomorrow")) {
        tomorrow = true;
        i += 1;
    }
    // "am 02.12.[2026] [um 9 Uhr] X" – without a time: 9:00.
    let mut on_date = None;
    if word(0) == Some("am") {
        let d = parse_date(lw.get(1)?, now.date_naive())?;
        on_date = Some(d);
        i = 2;
    }
    if matches!(word(i), Some("um" | "at")) {
        i += 1;
    }
    if let Some(date) = on_date {
        let (h, m) = match clock(&lw, i) {
            Some((h, m, used)) => {
                i += used;
                (h, m)
            }
            None => (9, 0),
        };
        let due = Local
            .from_local_datetime(&date.and_time(NaiveTime::from_hms_opt(h, m, 0)?))
            .single()?;
        return (due > now).then(|| (due.timestamp_millis(), rest(i)));
    }
    let (h, m, used) = clock(&lw, i)?;
    i += used;
    let time = NaiveTime::from_hms_opt(h, m, 0)?;
    let mut date = now.date_naive();
    if tomorrow {
        date = date.succ_opt()?;
    }
    let mut due = Local.from_local_datetime(&date.and_time(time)).single()?;
    if !tomorrow && due <= now {
        // "um 9 Uhr" when it's already 10 → tomorrow.
        due = Local
            .from_local_datetime(&date.succ_opt()?.and_time(time))
            .single()?;
    }
    Some((due.timestamp_millis(), rest(i)))
}

/// A time of day at word `i`: "14:30", "9 uhr", "14:30 uhr", "9am", "2:30pm",
/// "2:30 pm". Returns (hour, minute, words used). A bare number is no time.
fn clock(lw: &[String], i: usize) -> Option<(u32, u32, usize)> {
    let tok = lw.get(i)?.trim_end_matches('.');
    let next = lw.get(i + 1).map(|w| w.trim_end_matches('.'));
    // Suffix glued on ("9am") or as the next word ("9 am").
    let (num, mut half, mut used) = if let Some(n) = tok.strip_suffix("am") {
        (n, Some(false), 1)
    } else if let Some(n) = tok.strip_suffix("pm") {
        (n, Some(true), 1)
    } else {
        (tok, None, 1)
    };
    if num.is_empty() {
        return None;
    }
    let (h, m) = match num.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (num.parse::<u32>().ok()?, 0),
    };
    // A separate "am"/"pm" word. "am" is also German ("um 14:30 am Bahnhof"),
    // so it only counts for a 12-hour value, and after "9:30" only in English.
    if half.is_none() && (1..=12).contains(&h) {
        match next {
            Some("pm") => (half, used) = (Some(true), 2),
            Some("am") if crate::i18n::en() || !num.contains(':') => (half, used) = (Some(false), 2),
            _ => {}
        }
    }
    let h = match half {
        Some(pm) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            (h % 12) + if pm { 12 } else { 0 }
        }
        None => {
            if next == Some("uhr") {
                used = 2;
            } else if !num.contains(':') {
                return None;
            }
            h
        }
    };
    Some((h, m, used))
}

/// "02.12.", "2.12.2026", "02.12.26" – a date without year means the next one.
fn parse_date(tok: &str, today: chrono::NaiveDate) -> Option<chrono::NaiveDate> {
    use chrono::Datelike;
    let parts: Vec<&str> = tok.trim_end_matches('.').split('.').collect();
    let d: u32 = parts.first()?.parse().ok()?;
    let m: u32 = parts.get(1)?.parse().ok()?;
    match parts.get(2).filter(|y| !y.is_empty()) {
        Some(y) => {
            let y: i32 = y.parse().ok()?;
            chrono::NaiveDate::from_ymd_opt(if y < 100 { 2000 + y } else { y }, m, d)
        }
        None => {
            let this = chrono::NaiveDate::from_ymd_opt(today.year(), m, d)?;
            if this >= today {
                Some(this)
            } else {
                chrono::NaiveDate::from_ymd_opt(today.year() + 1, m, d)
            }
        }
    }
}

pub fn add(input: &str) -> Result<Reminder, String> {
    let (due_ms, text) = parse(input, Local::now()).ok_or(crate::i18n::tr(
        "Nicht verstanden. Beispiele: „in 20 min Pizza“, „um 14:30 Anruf“, „morgen 9 Uhr Steuer“",
        "Not understood. Examples: “in 20 min pizza”, “at 2:30 pm call”, “tomorrow 9am taxes”",
    ))?;
    let r = Reminder {
        id: island_proto::now_ms(),
        due_ms,
        text: if text.is_empty() {
            crate::i18n::tr("Erinnerung", "Reminder").into()
        } else {
            text.chars().take(200).collect()
        },
    };
    let mut l = LIST.lock().map_err(|e| e.to_string())?;
    l.push(r.clone());
    l.sort_by_key(|r| r.due_ms);
    save(&l);
    Ok(r)
}

pub fn remove(id: u64) {
    if let Ok(mut l) = LIST.lock() {
        l.retain(|r| r.id != id);
        save(&l);
    }
}

/// "14:30" today, "morgen 09:00" / "tomorrow 09:00", or "26.11. 09:00" / "Nov 26 09:00".
pub fn when(due_ms: i64) -> String {
    let Some(t) = Local.timestamp_millis_opt(due_ms).single() else {
        return String::new();
    };
    let today = Local::now().date_naive();
    let hm = format!("{:02}:{:02}", t.hour(), t.minute());
    if t.date_naive() == today {
        hm
    } else if Some(t.date_naive()) == today.succ_opt() {
        crate::trf!("morgen {hm}", "tomorrow {hm}")
    } else {
        if crate::i18n::en() {
            format!("{} {hm}", t.format("%b %-d"))
        } else {
            format!("{:02}.{:02}. {hm}", t.day(), t.month())
        }
    }
}

// ---------------------------------------------------------------------------
// Note

pub fn note_get() -> String {
    crate::settings::data_file("notiz.txt")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default()
}

pub fn note_set(text: &str) -> Result<(), String> {
    if text.len() > 100_000 {
        return Err(crate::i18n::tr("Notiz zu lang", "Note too long").into());
    }
    let p = crate::settings::data_file("notiz.txt").ok_or(crate::i18n::tr("kein APPDATA", "no APPDATA"))?;
    std::fs::write(p, text).map_err(|e| e.to_string())
}

pub fn spawn(app: AppHandle) {
    if let Ok(mut l) = LIST.lock() {
        *l = file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    }
    std::thread::Builder::new()
        .name("reminders".into())
        .spawn(move || loop {
            let now = Local::now().timestamp_millis();
            let due: Vec<Reminder> = LIST
                .lock()
                .map(|l| l.iter().filter(|r| r.due_ms <= now).cloned().collect())
                .unwrap_or_default();
            for r in &due {
                let _ = app.emit(
                    "island://alert",
                    serde_json::json!({
                        "id": format!("reminder-{}", r.id),
                        "severity": "warning",
                        "title": r.text,
                        "detail": crate::trf!("Erinnerung · {}", "Reminder · {}", when(r.due_ms)),
                        "ts_ms": island_proto::now_ms(),
                    }),
                );
                remove(r.id);
            }
            if !due.is_empty() {
                let _ = app.emit("reminders://list", list());
            }
            std::thread::sleep(Duration::from_secs(5));
        })
        .expect("spawn reminders thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> chrono::DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 26, h, m, 0).unwrap()
    }

    #[test]
    fn relative() {
        let now = at(10, 0);
        let (due, text) = parse("in 20 min Pizza raus", now).unwrap();
        assert_eq!(due - now.timestamp_millis(), 20 * 60 * 1000);
        assert_eq!(text, "Pizza raus");
        let (due, _) = parse("in 1,5 std Meeting", now).unwrap();
        assert_eq!(due - now.timestamp_millis(), 90 * 60 * 1000);
        assert!(parse("in viel zeit x", now).is_none());
    }

    #[test]
    fn absolute() {
        let now = at(10, 0);
        let (due, text) = parse("um 14:30 Anruf Mama", now).unwrap();
        assert_eq!(due, at(14, 30).timestamp_millis());
        assert_eq!(text, "Anruf Mama");
        // Past time today → tomorrow.
        let (due, _) = parse("um 9 Uhr Sport", now).unwrap();
        assert_eq!(
            due,
            Local
                .with_ymd_and_hms(2026, 11, 27, 9, 0, 0)
                .unwrap()
                .timestamp_millis()
        );
        let (due, text) = parse("morgen 8:15 Steuer", now).unwrap();
        assert_eq!(
            due,
            Local
                .with_ymd_and_hms(2026, 11, 27, 8, 15, 0)
                .unwrap()
                .timestamp_millis()
        );
        assert_eq!(text, "Steuer");
        assert!(parse("Pizza", now).is_none());
        assert!(parse("um 25:00 x", now).is_none());
    }

    #[test]
    fn dates() {
        let now = at(10, 0); // 26.11.2026
        let ms = |y, mo, d, h, mi| {
            Local
                .with_ymd_and_hms(y, mo, d, h, mi, 0)
                .unwrap()
                .timestamp_millis()
        };
        let (due, text) = parse("am 02.12. Rechnung bezahlen", now).unwrap();
        assert_eq!(
            (due, text.as_str()),
            (ms(2026, 12, 2, 9, 0), "Rechnung bezahlen")
        );
        let (due, text) = parse("am 2.12.2026 um 14:30 Zahnarzt", now).unwrap();
        assert_eq!((due, text.as_str()), (ms(2026, 12, 2, 14, 30), "Zahnarzt"));
        // German "am" after a time is not "a.m."
        let (due, text) = parse("am 05.12.2026 um 14:30 am Schalter abholen", now).unwrap();
        assert_eq!((due, text.as_str()), (ms(2026, 12, 5, 14, 30), "am Schalter abholen"));
        let (due, text) = parse("am 2.12.2026 um 15:00 am Bahnhof", now).unwrap();
        assert_eq!((due, text.as_str()), (ms(2026, 12, 2, 15, 0), "am Bahnhof"));
        let (due, _) = parse("am 05.01. 8 Uhr Steuer", now).unwrap();
        assert_eq!(due, ms(2027, 1, 5, 8, 0), "past day this year → next year");
        assert!(
            parse("am 01.11.2026 alt", now).is_none(),
            "explicit past date"
        );
        assert!(parse("am 31.02. x", now).is_none());
    }

    #[test]
    fn english() {
        let now = at(10, 0);
        let ms = |d, h, mi| {
            Local
                .with_ymd_and_hms(2026, 11, d, h, mi, 0)
                .unwrap()
                .timestamp_millis()
        };
        let (due, text) = parse("in 20 min pizza", now).unwrap();
        assert_eq!((due - now.timestamp_millis(), text.as_str()), (20 * 60 * 1000, "pizza"));
        let (due, _) = parse("in 2 hours meeting", now).unwrap();
        assert_eq!(due - now.timestamp_millis(), 2 * 3600 * 1000);
        let (due, _) = parse("in 30 seconds tea", now).unwrap();
        assert_eq!(due - now.timestamp_millis(), 30 * 1000);
        let (due, text) = parse("at 14:30 call mom", now).unwrap();
        assert_eq!((due, text.as_str()), (ms(26, 14, 30), "call mom"));
        let (due, text) = parse("at 2:30 pm call", now).unwrap();
        assert_eq!((due, text.as_str()), (ms(26, 14, 30), "call"));
        let (due, _) = parse("at 2:30pm call", now).unwrap();
        assert_eq!(due, ms(26, 14, 30));
        let (due, text) = parse("tomorrow 9am taxes", now).unwrap();
        assert_eq!((due, text.as_str()), (ms(27, 9, 0), "taxes"));
        let (due, _) = parse("tomorrow at 9 am taxes", now).unwrap();
        assert_eq!(due, ms(27, 9, 0));
        // 9 am already passed today → tomorrow; 12 am is midnight.
        assert_eq!(parse("at 9am gym", now).unwrap().0, ms(27, 9, 0));
        assert_eq!(parse("at 12am x", now).unwrap().0, ms(27, 0, 0));
        assert_eq!(parse("at 12pm lunch", now).unwrap().0, ms(26, 12, 0));
        assert!(parse("at 13pm x", now).is_none());
        assert!(parse("at 9 x", now).is_none());
        assert!(parse("in lots of time x", now).is_none());
    }
}

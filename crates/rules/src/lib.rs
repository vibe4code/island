//! Rules engine: turns snapshots into alerts.
//!
//! A rule watches one metric (optionally further conditions), fires after the
//! condition held for `for`, and clears only once the value crossed `clear`
//! (hysteresis), so values hovering around a threshold don't flicker.
//!
//! Metrics that exist several times (GPUs, drives, volumes) are evaluated
//! per entity: "C: is almost full" and "D: is almost full" are separate alerts.
//!
//! ```toml
//! [[rule]]
//! id = "gpu_hot"
//! when = "gpu.temp_c > 85"
//! for = "30s"
//! clear = 80
//! severity = "warning"
//! title = "GPU {value} °C"
//! message = "{entity} wird heiß"
//! ```

mod metrics;

use std::collections::HashMap;

use island_proto::{Alert, Severity, Snapshot};
use serde::Deserialize;

pub use metrics::{metrics, Metric, METRIC_KEYS};

/// Shipped defaults; written to disk on first start so users can edit them.
pub const DEFAULT_RULES: &str = include_str!("default_rules.toml");

/// English twin of [`DEFAULT_RULES`]: same ids and thresholds, English texts.
pub const DEFAULT_RULES_EN: &str = include_str!("default_rules.en.toml");

/// Default rules in German or English.
pub fn default_rules(german: bool) -> &'static str {
    if german {
        DEFAULT_RULES
    } else {
        DEFAULT_RULES_EN
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Gt,
    Ge,
    Lt,
    Le,
}

impl Op {
    fn test(self, a: f64, b: f64) -> bool {
        match self {
            Op::Gt => a > b,
            Op::Ge => a >= b,
            Op::Lt => a < b,
            Op::Le => a <= b,
        }
    }
    fn is_upper(self) -> bool {
        matches!(self, Op::Gt | Op::Ge)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Cond {
    key: String,
    op: Op,
    value: f64,
}

#[derive(Deserialize)]
struct RuleFile {
    #[serde(default)]
    rule: Vec<RuleDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDef {
    id: String,
    when: String,
    #[serde(default, rename = "for")]
    for_: Option<String>,
    clear: Option<f64>,
    severity: Severity,
    title: String,
    #[serde(default)]
    message: String,
    #[serde(default = "yes")]
    enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub id: String,
    /// First condition decides the entity; others must hold too.
    conds: Vec<Cond>,
    for_ms: u64,
    clear: f64,
    severity: Severity,
    title: String,
    message: String,
}

#[derive(Default, Debug)]
struct State {
    /// Since when the condition holds (not yet fired).
    pending_since: Option<u64>,
    active: bool,
}

/// What the engine wants the core to broadcast.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Fire(Alert),
    Clear(String),
}

pub struct Engine {
    rules: Vec<Rule>,
    state: HashMap<String, State>,
}

impl Engine {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self {
            rules,
            state: HashMap::new(),
        }
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Replace the rule set (hot reload). Active alerts of rules that no
    /// longer exist are cleared.
    pub fn replace_rules(&mut self, rules: Vec<Rule>) -> Vec<Event> {
        let ids: Vec<&str> = rules.iter().map(|r| r.id.as_str()).collect();
        let mut events = Vec::new();
        self.state.retain(|key, st| {
            let rule_id = key.split('|').next().unwrap_or_default();
            let keep = ids.contains(&rule_id);
            if !keep && st.active {
                events.push(Event::Clear(key.clone()));
            }
            keep
        });
        self.rules = rules;
        events
    }

    pub fn evaluate(&mut self, snap: &Snapshot) -> Vec<Event> {
        let now = snap.ts_ms;
        let values = metrics(snap);
        let mut events = Vec::new();
        let mut seen = Vec::new();

        for rule in &self.rules {
            let first = &rule.conds[0];
            for m in values.iter().filter(|m| m.key == first.key) {
                let key = alert_id(&rule.id, m.entity.as_deref());
                seen.push(key.clone());
                let st = self.state.entry(key.clone()).or_default();

                let holds = rule.conds.iter().all(|c| {
                    lookup(&values, &c.key, m.entity.as_deref())
                        .is_some_and(|v| c.op.test(v, c.value))
                });

                if st.active {
                    let cleared = if first.op.is_upper() {
                        m.value < rule.clear
                    } else {
                        m.value > rule.clear
                    };
                    if cleared {
                        st.active = false;
                        st.pending_since = None;
                        events.push(Event::Clear(key));
                    }
                    continue;
                }

                if !holds {
                    st.pending_since = None;
                    continue;
                }
                let since = *st.pending_since.get_or_insert(now);
                if now.saturating_sub(since) >= rule.for_ms {
                    st.active = true;
                    st.pending_since = None;
                    events.push(Event::Fire(Alert {
                        id: key,
                        severity: rule.severity,
                        title: fill(&rule.title, m),
                        detail: fill(&rule.message, m),
                        ts_ms: now,
                        source: None,
                    }));
                }
            }
        }

        // Entity vanished (drive unplugged, sensor gone): clear its alert.
        self.state.retain(|key, st| {
            let keep = seen.contains(key);
            if !keep && st.active {
                events.push(Event::Clear(key.clone()));
            }
            keep
        });
        events
    }
}

fn alert_id(rule: &str, entity: Option<&str>) -> String {
    match entity {
        Some(e) => format!("{rule}|{e}"),
        None => rule.to_string(),
    }
}

/// Same entity first; fall back to a global metric of that key.
fn lookup(values: &[Metric], key: &str, entity: Option<&str>) -> Option<f64> {
    values
        .iter()
        .find(|m| m.key == key && m.entity.as_deref() == entity)
        .or_else(|| values.iter().find(|m| m.key == key && m.entity.is_none()))
        .or_else(|| values.iter().find(|m| m.key == key))
        .map(|m| m.value)
}

fn fill(tpl: &str, m: &Metric) -> String {
    let value = if m.value.abs() >= 10.0 {
        format!("{:.0}", m.value)
    } else {
        format!("{:.1}", m.value).replace('.', ",")
    };
    tpl.replace("{value}", &value)
        .replace("{entity}", m.entity.as_deref().unwrap_or(""))
}

#[derive(Debug, PartialEq)]
pub struct RuleError {
    pub rule: String,
    pub message: String,
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rule '{}': {}", self.rule, self.message)
    }
}

/// Parse a rules file. Invalid rules are reported but don't stop the others.
pub fn parse(text: &str) -> Result<(Vec<Rule>, Vec<RuleError>), String> {
    let file: RuleFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut rules = Vec::new();
    let mut errors = Vec::new();
    for def in file.rule.into_iter().filter(|d| d.enabled) {
        let id = def.id.clone();
        match build(def) {
            Ok(r) => {
                if rules.iter().any(|x: &Rule| x.id == r.id) {
                    errors.push(RuleError {
                        rule: id,
                        message: "duplicate id".into(),
                    });
                } else {
                    rules.push(r);
                }
            }
            Err(message) => errors.push(RuleError { rule: id, message }),
        }
    }
    Ok((rules, errors))
}

fn build(def: RuleDef) -> Result<Rule, String> {
    if def.id.contains('|') {
        return Err("'|' is not allowed in the id".into());
    }
    let conds = def
        .when
        .split(" and ")
        .map(parse_cond)
        .collect::<Result<Vec<_>, _>>()?;
    if conds.is_empty() {
        return Err("'when' is empty".into());
    }
    let first = &conds[0];
    let clear = def.clear.unwrap_or(first.value);
    let sane = if first.op.is_upper() {
        clear <= first.value
    } else {
        clear >= first.value
    };
    if !sane {
        return Err(format!(
            "'clear' ({clear}) must be on the other side of the threshold ({})",
            first.value
        ));
    }
    Ok(Rule {
        id: def.id,
        for_ms: def
            .for_
            .as_deref()
            .map(parse_duration)
            .transpose()?
            .unwrap_or(0),
        clear,
        severity: def.severity,
        title: def.title,
        message: def.message,
        conds,
    })
}

fn parse_cond(s: &str) -> Result<Cond, String> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let [key, op, value] = parts[..] else {
        return Err(format!("condition '{s}' – expected: <metric> <op> <number>"));
    };
    if !METRIC_KEYS.contains(&key) {
        return Err(format!(
            "unknown metric '{key}' (available: {})",
            METRIC_KEYS.join(", ")
        ));
    }
    let op = match op {
        ">" => Op::Gt,
        ">=" => Op::Ge,
        "<" => Op::Lt,
        "<=" => Op::Le,
        _ => return Err(format!("unknown operator '{op}' (>, >=, <, <=)")),
    };
    let value = value
        .parse()
        .map_err(|_| format!("'{value}' is not a number"))?;
    Ok(Cond {
        key: key.to_string(),
        op,
        value,
    })
}

/// "500ms", "30s", "2m", "1h"
fn parse_duration(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (num, mult) = if let Some(n) = s.strip_suffix("ms") {
        (n, 1)
    } else if let Some(n) = s.strip_suffix('s') {
        (n, 1000)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 60_000)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 3_600_000)
    } else {
        return Err(format!("duration '{s}' – expected e.g. 30s, 2m"));
    };
    num.trim()
        .parse::<u64>()
        .map(|n| n * mult)
        .map_err(|_| format!("duration '{s}' is invalid"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_proto::{GpuStats, VolumeStats};

    fn snap(ts: u64, gpu_temp: f32) -> Snapshot {
        Snapshot {
            ts_ms: ts,
            gpus: vec![GpuStats {
                name: "GPU A".into(),
                temp_c: Some(gpu_temp),
                vram_total_bytes: Some(1),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn engine(toml: &str) -> Engine {
        let (rules, errors) = parse(toml).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        Engine::new(rules)
    }

    const GPU_HOT: &str = r#"
        [[rule]]
        id = "gpu_hot"
        when = "gpu.temp_c > 85"
        for = "10s"
        clear = 80
        severity = "warning"
        title = "GPU {value} °C"
        message = "{entity} wird heiß"
    "#;

    #[test]
    fn fires_after_duration_once() {
        let mut e = engine(GPU_HOT);
        assert!(e.evaluate(&snap(0, 90.0)).is_empty());
        assert!(e.evaluate(&snap(5_000, 90.0)).is_empty());
        let ev = e.evaluate(&snap(10_000, 91.0));
        assert_eq!(ev.len(), 1);
        let Event::Fire(a) = &ev[0] else { panic!() };
        assert_eq!(a.id, "gpu_hot|GPU A");
        assert_eq!(a.title, "GPU 91 °C");
        assert_eq!(a.detail, "GPU A wird heiß");
        // No re-fire while active.
        assert!(e.evaluate(&snap(30_000, 95.0)).is_empty());
    }

    #[test]
    fn interruption_resets_timer() {
        let mut e = engine(GPU_HOT);
        e.evaluate(&snap(0, 90.0));
        e.evaluate(&snap(5_000, 84.0));
        assert!(e.evaluate(&snap(12_000, 90.0)).is_empty());
        assert_eq!(e.evaluate(&snap(22_000, 90.0)).len(), 1);
    }

    #[test]
    fn hysteresis_clear() {
        let mut e = engine(GPU_HOT);
        e.evaluate(&snap(0, 90.0));
        e.evaluate(&snap(10_000, 90.0));
        // Between clear (80) and threshold (85): stays active.
        assert!(e.evaluate(&snap(11_000, 83.0)).is_empty());
        let ev = e.evaluate(&snap(12_000, 79.0));
        assert_eq!(ev, vec![Event::Clear("gpu_hot|GPU A".into())]);
        // Can fire again later.
        e.evaluate(&snap(20_000, 90.0));
        assert_eq!(e.evaluate(&snap(30_000, 90.0)).len(), 1);
    }

    #[test]
    fn per_entity_lower_bound() {
        let mut e = engine(
            r#"
            [[rule]]
            id = "disk_full"
            when = "volume.free_pct < 10"
            clear = 12
            severity = "warning"
            title = "{entity} fast voll"
        "#,
        );
        let vol = |m: &str, free| VolumeStats {
            mount: m.into(),
            free_bytes: free,
            total_bytes: 100,
            ..Default::default()
        };
        let s = Snapshot {
            ts_ms: 0,
            volumes: vec![vol("C:", 5), vol("D:", 50)],
            ..Default::default()
        };
        let ev = e.evaluate(&s);
        assert_eq!(ev.len(), 1);
        let Event::Fire(a) = &ev[0] else { panic!() };
        assert_eq!(a.title, "C: fast voll");
        // Volume disappears → alert cleared.
        let s2 = Snapshot {
            ts_ms: 1,
            volumes: vec![vol("D:", 50)],
            ..Default::default()
        };
        assert_eq!(e.evaluate(&s2), vec![Event::Clear("disk_full|C:".into())]);
    }

    #[test]
    fn missing_metric_never_fires() {
        let mut e = engine(GPU_HOT);
        let s = Snapshot {
            ts_ms: 0,
            ..Default::default()
        };
        assert!(e.evaluate(&s).is_empty());
    }

    #[test]
    fn reports_bad_rules() {
        let (rules, errors) = parse(
            r#"
            [[rule]]
            id = "a"
            when = "gpu.nope > 1"
            severity = "info"
            title = "x"
            [[rule]]
            id = "b"
            when = "gpu.temp_c > 80"
            clear = 90
            severity = "info"
            title = "x"
            [[rule]]
            id = "c"
            when = "cpu.usage_pct > 90"
            for = "abc"
            severity = "info"
            title = "x"
            [[rule]]
            id = "ok"
            when = "cpu.usage_pct >= 99 and cpu.temp_c > 90"
            for = "2m"
            severity = "critical"
            title = "x"
        "#,
        )
        .unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].for_ms, 120_000);
        assert_eq!(
            errors.iter().map(|e| e.rule.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn defaults_are_valid() {
        let (rules, errors) = parse(DEFAULT_RULES).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(rules.len() >= 8);
    }

    #[test]
    fn english_defaults_match_german() {
        let (de, de_err) = parse(DEFAULT_RULES).unwrap();
        let (en, en_err) = parse(DEFAULT_RULES_EN).unwrap();
        assert!(de_err.is_empty() && en_err.is_empty(), "{de_err:?} {en_err:?}");
        let ids = |r: &[Rule]| r.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&de), ids(&en));
        for (d, e) in de.iter().zip(&en) {
            assert_eq!((d.for_ms, d.clear, d.severity), (e.for_ms, e.clear, e.severity));
        }
        assert_eq!(default_rules(true), DEFAULT_RULES);
        assert_eq!(default_rules(false), DEFAULT_RULES_EN);
    }

    #[test]
    fn hot_reload_clears_removed() {
        let mut e = engine(GPU_HOT);
        e.evaluate(&snap(0, 90.0));
        e.evaluate(&snap(10_000, 90.0));
        let ev = e.replace_rules(Vec::new());
        assert_eq!(ev, vec![Event::Clear("gpu_hot|GPU A".into())]);
    }
}

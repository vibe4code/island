//! Claude in der Insel: one long-running Claude Code session (like the CLI),
//! driven through `--input-format/--output-format stream-json`.
//!
//! - Messages can be sent at any time, also while Claude is still working;
//!   the CLI queues them and handles them in order.
//! - Text, thinking and tool steps stream into the island as events.
//! - "Volle Rechte" (setting `claude_volle_rechte`) starts the session with
//!   `--dangerously-skip-permissions`: Claude may run commands, edit files and
//!   operate the PC without asking. Without it, anything that needs a
//!   permission is refused automatically (print mode can't ask), so Claude
//!   can read and answer but not change anything.
//! - Working directory is the user's home folder. "Neu" ends the session.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

struct Session {
    child: Child,
    stdin: ChildStdin,
    gen: u64,
    full: bool,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
/// Session id of the last run, to continue after a restart (rights toggled).
static LAST_ID: Mutex<Option<String>> = Mutex::new(None);
static GEN: AtomicU64 = AtomicU64::new(1);

const SYSTEM: &str =
    "Du läufst in „Island“, einer kleinen Insel oben auf dem Windows-Desktop des Nutzers. \
Antworte auf Deutsch, knapp und ohne Markdown-Tabellen (die Insel ist klein). \
Rückfragen stellst du als normalen Text, der Nutzer antwortet in der Insel.";

const SYSTEM_EN: &str =
    "You are running in \"Island\", a small island at the top of the user's Windows desktop. \
Answer in English, briefly and without Markdown tables (the island is small). \
Ask follow-up questions as plain text; the user answers in the island.";

fn emit(app: &AppHandle, v: Value) {
    let _ = app.emit("claudechat://event", v);
}

/// One line for a tool call: "PowerShell · Count files", "Read · C:\x.txt".
pub fn tool_label(name: &str, input: &Value) -> String {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let detail = match name {
        "Bash" | "PowerShell" => {
            let d = s("description");
            if d.is_empty() {
                s("command")
            } else {
                d
            }
        }
        "Read" | "Write" | "Edit" | "NotebookEdit" => s("file_path"),
        "WebFetch" => s("url"),
        "WebSearch" => s("query"),
        "Glob" | "Grep" => s("pattern"),
        "Task" | "Agent" => s("description"),
        _ => "",
    };
    let short = name.rsplit("__").next().unwrap_or(name);
    let detail: String = detail
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(90)
        .collect();
    if detail.is_empty() {
        short.to_string()
    } else {
        format!("{short} · {detail}")
    }
}

/// Turn one stream-json line into island events.
pub fn translate(v: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => {
            out.push(json!({ "t": "init", "model": v["model"], "mode": v["permissionMode"] }));
        }
        Some("stream_event") => {
            let e = &v["event"];
            // Only the main agent's stream (subagents have a parent id).
            if !v["parent_tool_use_id"].is_null() {
                return out;
            }
            match e["type"].as_str() {
                Some("message_start") => out.push(json!({ "t": "busy" })),
                Some("content_block_delta") => match e["delta"]["type"].as_str() {
                    Some("text_delta") => out.push(json!({ "t": "text", "d": e["delta"]["text"] })),
                    Some("thinking_delta") => {
                        let d = e["delta"]["thinking"].as_str().unwrap_or("");
                        out.push(json!({ "t": "think", "d": d }));
                    }
                    _ => {}
                },
                Some("content_block_start") if e["content_block"]["type"] == "thinking" => {
                    out.push(json!({ "t": "think", "d": "" }));
                }
                _ => {}
            }
        }
        Some("assistant") => {
            if let Some(blocks) = v["message"]["content"].as_array() {
                for b in blocks {
                    if b["type"] == "tool_use" {
                        let name = b["name"].as_str().unwrap_or("Tool");
                        out.push(json!({
                            "t": "tool",
                            "id": b["id"],
                            "label": tool_label(name, &b["input"]),
                            "sub": !v["parent_tool_use_id"].is_null(),
                        }));
                    }
                }
            }
        }
        Some("user") => {
            if let Some(blocks) = v["message"]["content"].as_array() {
                for b in blocks {
                    if b["type"] == "tool_result" {
                        out.push(json!({
                            "t": "tool_done",
                            "id": b["tool_use_id"],
                            "error": b["is_error"].as_bool().unwrap_or(false),
                        }));
                    }
                }
            }
        }
        Some("result") => {
            out.push(json!({
                "t": "done",
                "ok": v["subtype"] == "success" && !v["is_error"].as_bool().unwrap_or(false),
                "text": if v["subtype"] == "success" { Value::Null } else { v["subtype"].clone() },
                "cost": v["total_cost_usd"],
                "session": v["session_id"],
            }));
        }
        _ => {}
    }
    out
}

fn spawn(app: &AppHandle, full: bool) -> Result<Session, String> {
    use std::os::windows::process::CommandExt;
    let exe = crate::zentrale::claude_exe().ok_or(crate::i18n::tr(
        "Claude Code (claude.exe) ist nicht installiert",
        "Claude Code (claude.exe) isn't installed",
    ))?;
    let home = std::env::var_os("USERPROFILE")
        .ok_or(crate::i18n::tr("kein Benutzerordner", "no user folder"))?;
    let mut cmd = Command::new(exe);
    cmd.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--append-system-prompt",
        crate::i18n::tr(SYSTEM, SYSTEM_EN),
    ]);
    if full {
        cmd.arg("--dangerously-skip-permissions");
    }
    if let Some(id) = LAST_ID.lock().ok().and_then(|g| g.clone()) {
        cmd.args(["--resume", &id]);
    }
    let mut child = cmd
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| crate::trf!("Claude startet nicht: {e}", "Claude won't start: {e}"))?;
    let stdin = child
        .stdin
        .take()
        .ok_or(crate::i18n::tr("kein stdin", "no stdin"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or(crate::i18n::tr("kein stdout", "no stdout"))?;
    let stderr = child.stderr.take();
    let gen = GEN.fetch_add(1, Ordering::SeqCst);
    let app2 = app.clone();
    std::thread::Builder::new()
        .name("claudechat".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v["type"] == "result" {
                    if let (Some(id), Ok(mut g)) = (v["session_id"].as_str(), LAST_ID.lock()) {
                        *g = Some(id.to_string());
                    }
                }
                for ev in translate(&v) {
                    emit(&app2, ev);
                }
            }
            // Only report the end of the current session (not one we replaced).
            let current = SESSION
                .lock()
                .map(|g| g.as_ref().is_some_and(|s| s.gen == gen))
                .unwrap_or(false);
            if current {
                let err = stderr
                    .map(|e| {
                        BufReader::new(e)
                            .lines()
                            .map_while(Result::ok)
                            .filter(|l| !l.trim().is_empty())
                            .last()
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                if let Ok(mut g) = SESSION.lock() {
                    *g = None;
                }
                emit(&app2, json!({ "t": "exit", "text": err }));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Session {
        child,
        stdin,
        gen,
        full,
    })
}

fn write_line(s: &mut Session, v: &Value) -> Result<(), String> {
    let mut line = v.to_string();
    line.push('\n');
    s.stdin
        .write_all(line.as_bytes())
        .and_then(|_| s.stdin.flush())
        .map_err(|e| crate::trf!("Claude hört nicht zu: {e}", "Claude isn't listening: {e}"))
}

/// Send a message; starts (or restarts, if the rights changed) the session.
pub fn send(app: &AppHandle, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(crate::i18n::tr("Leere Nachricht", "Empty message").into());
    }
    let full = crate::settings::get_bool("claude_volle_rechte");
    let mut g = SESSION.lock().map_err(|e| e.to_string())?;
    if g.as_ref().is_some_and(|s| s.full != full) {
        if let Some(mut old) = g.take() {
            let _ = old.child.kill();
        }
    }
    if g.is_none() {
        *g = Some(spawn(app, full)?);
    }
    let s = g
        .as_mut()
        .ok_or(crate::i18n::tr("keine Sitzung", "no session"))?;
    write_line(
        s,
        &json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
        }),
    )
}

/// Stop the current turn (like Esc in the CLI); the session stays.
pub fn interrupt() -> Result<(), String> {
    let mut g = SESSION.lock().map_err(|e| e.to_string())?;
    let Some(s) = g.as_mut() else { return Ok(()) };
    let id = format!("island-{}", GEN.fetch_add(1, Ordering::SeqCst));
    write_line(
        s,
        &json!({ "type": "control_request", "request_id": id, "request": { "subtype": "interrupt" } }),
    )
}

/// End the session; the next message starts a fresh conversation.
pub fn reset() {
    if let Ok(mut g) = SESSION.lock() {
        if let Some(mut s) = g.take() {
            let _ = s.child.kill();
        }
    }
    if let Ok(mut g) = LAST_ID.lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(
            tool_label(
                "PowerShell",
                &json!({"command": "dir", "description": "List files"})
            ),
            "PowerShell · List files"
        );
        assert_eq!(
            tool_label("Read", &json!({"file_path": "C:\\a.txt"})),
            "Read · C:\\a.txt"
        );
        assert_eq!(tool_label("mcp__x__navigate", &json!({})), "navigate");
        assert_eq!(
            tool_label("Bash", &json!({"command": "echo 1\necho 2"})),
            "Bash · echo 1"
        );
    }

    #[test]
    fn translates_stream() {
        let ev = |s: &str| translate(&serde_json::from_str(s).unwrap());
        assert_eq!(
            ev(
                r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}}"#
            ),
            vec![json!({"t":"text","d":"Hi"})]
        );
        assert!(ev(r#"{"type":"stream_event","parent_tool_use_id":"t1","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"x"}}}"#).is_empty());
        let tool = ev(
            r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"u1","name":"Read","input":{"file_path":"a"}}]}}"#,
        );
        assert_eq!(tool[0]["label"], "Read · a");
        let done = ev(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"u1","is_error":true}]}}"#,
        );
        assert_eq!(done[0], json!({"t":"tool_done","id":"u1","error":true}));
        let r = ev(
            r#"{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.1,"session_id":"s"}"#,
        );
        assert_eq!(r[0]["ok"], true);
        let r = ev(
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"session_id":"s"}"#,
        );
        assert_eq!(r[0]["ok"], false);
    }
}

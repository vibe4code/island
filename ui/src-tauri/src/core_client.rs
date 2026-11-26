//! Connection to island-core over the named pipe. Reconnects forever;
//! forwards every server message to the frontend as `core://message`
//! and the connection state as `core://status`.

use std::time::Duration;

use island_proto::{decode, encode, ClientMessage, ServerMessage, PROTOCOL_VERSION};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use tokio::sync::mpsc;

pub fn spawn(app: AppHandle, mut rx: mpsc::UnboundedReceiver<ClientMessage>) {
    tauri::async_runtime::spawn(async move {
        // Remember the last requested state so it survives reconnects.
        let mut active = false;
        let mut was_connected = None;
        loop {
            match island_proto::open_pipe() {
                Ok(pipe) => {
                    tracing::info!("Mit island-core verbunden");
                    let _ = app.emit("core://status", true);
                    was_connected = Some(true);
                    let (reader, mut writer) = tokio::io::split(pipe);
                    if active {
                        let _ = writer
                            .write_all(&encode(&ClientMessage::SetActive { active }))
                            .await;
                    }
                    let mut lines = BufReader::new(reader).lines();
                    loop {
                        tokio::select! {
                            line = lines.next_line() => {
                                let Ok(Some(line)) = line else { break };
                                match decode::<ServerMessage>(&line) {
                                    Ok(msg) => {
                                        if let ServerMessage::Snapshot(snap) = &msg {
                                            crate::energy::record(snap);
                                        }
                                        if let ServerMessage::Hello { protocol, .. } = &msg {
                                            if *protocol != PROTOCOL_VERSION {
                                                tracing::warn!(
                                                    "Protokoll v{protocol} vom Dienst, erwartet v{PROTOCOL_VERSION}"
                                                );
                                            }
                                        }
                                        let _ = app.emit("core://message", msg);
                                    }
                                    Err(e) => tracing::warn!("Unbekannte Nachricht: {e}"),
                                }
                            }
                            cmd = rx.recv() => {
                                let Some(cmd) = cmd else { return };
                                if let ClientMessage::SetActive { active: a } = cmd {
                                    active = a;
                                }
                                if writer.write_all(&encode(&cmd)).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    tracing::info!("Verbindung zu island-core verloren");
                }
                Err(_) => {
                    if was_connected != Some(false) {
                        tracing::info!("island-core nicht erreichbar – versuche weiter");
                    }
                }
            }
            if was_connected != Some(false) {
                let _ = app.emit("core://status", false);
                was_connected = Some(false);
            }
            // Wait before retrying, but keep tracking state changes meanwhile.
            let retry = tokio::time::sleep(Duration::from_secs(1));
            tokio::pin!(retry);
            loop {
                tokio::select! {
                    _ = &mut retry => break,
                    cmd = rx.recv() => match cmd {
                        Some(ClientMessage::SetActive { active: a }) => active = a,
                        Some(_) => {}
                        None => return,
                    },
                }
            }
        }
    });
}

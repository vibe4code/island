//! Named-pipe server. One task per client; every client gets `Hello`, the
//! latest snapshot right away, then all live messages.

use std::sync::Arc;

use anyhow::Context;
use island_proto::{decode, encode, ClientMessage, ServerMessage, PIPE_NAME, PROTOCOL_VERSION};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{broadcast, watch};

use crate::engine::Engine;

pub async fn serve(engine: Arc<Engine>, mut shutdown: watch::Receiver<bool>) -> anyhow::Result<()> {
    let security = security::PipeSecurity::new()?;
    // `first_pipe_instance` fails if someone else already owns the name
    // (prevents pipe squatting by another process).
    let mut server = security
        .create(PIPE_NAME, true)
        .context("Pipe in use – is island-core already running?")?;
    loop {
        tokio::select! {
            res = server.connect() => {
                res?;
                let connected = server;
                // Create the next instance before handing off, so there is no gap.
                server = security.create(PIPE_NAME, false)?;
                let engine = engine.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle_client(connected, engine).await {
                        tracing::debug!("Client getrennt: {e}");
                    }
                });
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() { break; }
            }
        }
    }
    Ok(())
}

async fn handle_client(pipe: NamedPipeServer, engine: Arc<Engine>) -> anyhow::Result<()> {
    tracing::info!("Client verbunden");
    let (reader, mut writer) = tokio::io::split(pipe);
    let mut rx = engine.subscribe();

    writer
        .write_all(&encode(&ServerMessage::Hello {
            protocol: PROTOCOL_VERSION,
            version: env!("CARGO_PKG_VERSION").into(),
            backend: engine.backend().into(),
        }))
        .await?;
    for msg in engine.initial_messages() {
        writer.write_all(&encode(&msg)).await?;
    }

    let mut lines = BufReader::new(reader).lines();
    let mut active = false;
    let result: anyhow::Result<()> = async {
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Ok(m) => writer.write_all(&encode(&m)).await?,
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tracing::debug!("Client hinkt {n} Nachrichten hinterher");
                    }
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
                line = lines.next_line() => match line? {
                    None => return Ok(()),
                    Some(l) => match decode::<ClientMessage>(&l) {
                        Ok(ClientMessage::SetActive { active: a }) => {
                            if a != active {
                                active = a;
                                engine.set_client_active(a);
                            }
                        }
                        Ok(ClientMessage::GetSensors) => {
                            writer.write_all(&encode(&engine.sensors())).await?;
                        }
                        Ok(ClientMessage::Notify { title, detail, severity, source }) => {
                            engine.notify(title, detail, severity, source);
                        }
                        Err(e) => tracing::warn!("Invalid client message: {e}"),
                    },
                },
            }
        }
    }
    .await;

    if active {
        engine.set_client_active(false);
    }
    tracing::info!("Client getrennt");
    result
}

mod security {
    use std::ffi::c_void;

    use tokio::net::windows::named_pipe::ServerOptions;
    use windows::core::w;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

    use super::*;

    /// Pipe ACL:
    /// - SYSTEM, Administrators, owner: full access
    /// - interactive users: read + write data only (0x12008B = FILE_GENERIC_READ |
    ///   FILE_WRITE_DATA) — deliberately *without* FILE_CREATE_PIPE_INSTANCE,
    ///   so a user process cannot add rogue instances of our pipe.
    /// - no network access (remote clients are rejected anyway).
    const SDDL: windows::core::PCWSTR =
        w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12008B;;;IU)");

    pub struct PipeSecurity {
        sd: PSECURITY_DESCRIPTOR,
    }

    // SAFETY: the descriptor is immutable after creation and freed once in Drop.
    unsafe impl Send for PipeSecurity {}
    unsafe impl Sync for PipeSecurity {}

    impl PipeSecurity {
        pub fn new() -> anyhow::Result<Self> {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            // SAFETY: valid SDDL literal and out-pointer.
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    SDDL,
                    SDDL_REVISION_1,
                    &mut sd,
                    None,
                )?;
            }
            Ok(Self { sd })
        }

        pub fn create(&self, name: &str, first: bool) -> std::io::Result<NamedPipeServer> {
            let mut sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.sd.0,
                bInheritHandle: false.into(),
            };
            // SAFETY: `sa` and the descriptor outlive the call; Windows copies the ACL.
            unsafe {
                ServerOptions::new()
                    .first_pipe_instance(first)
                    .reject_remote_clients(true)
                    .create_with_security_attributes_raw(
                        name,
                        &mut sa as *mut SECURITY_ATTRIBUTES as *mut c_void,
                    )
            }
        }
    }

    impl Drop for PipeSecurity {
        fn drop(&mut self) {
            // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.sd.0)));
            }
        }
    }
}

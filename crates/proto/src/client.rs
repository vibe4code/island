//! Opening the core's pipe from a client.
//!
//! `tokio`'s `ClientOptions` asks for `GENERIC_WRITE`, which includes
//! `FILE_APPEND_DATA` = `FILE_CREATE_PIPE_INSTANCE`. Our pipe ACL deliberately
//! denies that right to normal users (so no user process can add rogue
//! instances of the pipe), therefore we open it with exactly the rights we
//! need: read + write data.

use std::os::windows::io::RawHandle;

use tokio::net::windows::named_pipe::NamedPipeClient;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_SHARE_NONE, FILE_WRITE_DATA,
    OPEN_EXISTING, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};

use crate::PIPE_NAME;

/// Connect to island-core. Must be called inside a tokio runtime.
pub fn open_pipe() -> std::io::Result<NamedPipeClient> {
    let name: Vec<u16> = PIPE_NAME.encode_utf16().chain(Some(0)).collect();
    // SAFETY: valid NUL-terminated name; the handle is handed to tokio, which
    // owns and closes it. SECURITY_IDENTIFICATION stops a fake server from
    // impersonating us.
    unsafe {
        let handle = CreateFileW(
            PCWSTR(name.as_ptr()),
            (FILE_GENERIC_READ | FILE_WRITE_DATA).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
        .map_err(std::io::Error::from)?;
        NamedPipeClient::from_raw_handle(handle.0 as RawHandle)
    }
}

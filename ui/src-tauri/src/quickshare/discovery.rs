//! Windows side of being found:
//!
//! - **mDNS** through the OS's own DNS-SD responder (`DnsServiceRegister`,
//!   Windows 10 1809+). No second responder fighting Windows for UDP 5353.
//! - **Bluetooth LE**: Android broadcasts service data for UUID 0xFE2C while
//!   its share sheet is open. A passive `BluetoothLEAdvertisementWatcher`
//!   notices that and we re-announce the mDNS record, because Android
//!   sometimes misses services that were registered before it started looking.

use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::sync::mpsc;
use std::time::Duration;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::NetworkManagement::Dns::{
    DnsServiceConstructInstance, DnsServiceDeRegister, DnsServiceFreeInstance, DnsServiceRegister,
    DNS_QUERY_REQUEST_VERSION1, DNS_SERVICE_INSTANCE, DNS_SERVICE_REGISTER_REQUEST,
};

const DNS_REQUEST_PENDING: i32 = windows::Win32::Foundation::DNS_REQUEST_PENDING;

pub const SERVICE_TYPE: &str = "_FC9F5ED42C8A._tcp.local";

/// One registered service; deregistered on drop.
pub struct Registration {
    req: Box<DNS_SERVICE_REGISTER_REQUEST>,
    instance: *mut DNS_SERVICE_INSTANCE,
    done: Box<mpsc::Sender<u32>>,
    rx: mpsc::Receiver<u32>,
    /// Windows confirmed the registration (status 0) within 5 s.
    pub confirmed: bool,
}

// SAFETY: the raw pointers are owned by this struct and only touched by
// whoever owns it (behind a Mutex in mod.rs).
unsafe impl Send for Registration {}

unsafe extern "system" fn on_done(
    status: u32,
    ctx: *const c_void,
    inst: *const DNS_SERVICE_INSTANCE,
) {
    // SAFETY: ctx is the Box<Sender> kept alive by Registration; the instance
    // handed to the callback is ours to free.
    unsafe {
        if !inst.is_null() {
            DnsServiceFreeInstance(inst);
        }
        if let Some(tx) = (ctx as *const mpsc::Sender<u32>).as_ref() {
            let _ = tx.send(status);
        }
    }
}

impl Registration {
    /// Register `<instance>._FC9F5ED42C8A._tcp.local` with TXT `n=<info>`.
    pub fn new(instance: &str, port: u16, ip: Ipv4Addr, txt_n: &str) -> Result<Self, String> {
        let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "island".into());
        let full = HSTRING::from(format!("{instance}.{SERVICE_TYPE}"));
        let host = HSTRING::from(format!("{}.local", host.to_lowercase()));
        let key = HSTRING::from("n");
        let val = HSTRING::from(txt_n);
        let keys = [PCWSTR(key.as_ptr())];
        let vals = [PCWSTR(val.as_ptr())];
        let ip4 = u32::from_ne_bytes(ip.octets());
        // SAFETY: all strings outlive the call; the API copies them.
        let inst = unsafe {
            DnsServiceConstructInstance(
                &full,
                &host,
                Some(&ip4),
                None,
                port,
                0,
                0,
                1,
                keys.as_ptr(),
                vals.as_ptr(),
            )
        };
        if inst.is_null() {
            return Err("mDNS: Eintrag nicht erstellt".into());
        }
        let (tx, rx) = mpsc::channel();
        let done = Box::new(tx);
        let req = Box::new(DNS_SERVICE_REGISTER_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1.0,
            InterfaceIndex: 0,
            pServiceInstance: inst,
            pRegisterCompletionCallback: Some(on_done),
            pQueryContext: &*done as *const mpsc::Sender<u32> as *mut c_void,
            ..Default::default()
        });
        // From here on Drop deregisters and frees the instance.
        let mut me = Self {
            req,
            instance: inst,
            done,
            rx,
            confirmed: false,
        };
        // SAFETY: req and the context stay alive in `me` until deregistration.
        let rc = unsafe { DnsServiceRegister(&*me.req, None) };
        if rc != DNS_REQUEST_PENDING as u32 {
            return Err(format!("mDNS: Registrierung abgelehnt ({rc})"));
        }
        match me.rx.recv_timeout(Duration::from_secs(5)) {
            Ok(0) => {
                me.confirmed = true;
                Ok(me)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(me),
            Ok(code) => Err(format!("mDNS: Registrierung fehlgeschlagen ({code})")),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: same request as registered; wait for the callback before the
        // context (self.done) goes away.
        unsafe {
            if DnsServiceDeRegister(&*self.req, None) == DNS_REQUEST_PENDING as u32 {
                let _ = self.rx.recv_timeout(Duration::from_secs(3));
            }
            DnsServiceFreeInstance(self.instance);
        }
        let _ = &self.done;
    }
}

// ---- Bluetooth LE ------------------------------------------------------------

pub struct BleWatcher(windows::Devices::Bluetooth::Advertisement::BluetoothLEAdvertisementWatcher);

impl Drop for BleWatcher {
    fn drop(&mut self) {
        let _ = self.0.Stop();
    }
}

/// True for Android's "someone nearby is sharing" advertisement:
/// a service-data section (type 0x16) for UUID 0xFE2C (little endian).
pub fn is_sharing_ad(data_type: u8, data: &[u8]) -> bool {
    data_type == 0x16 && data.starts_with(&[0x2C, 0xFE])
}

/// Start a passive scan; `nearby` runs (on a WinRT thread) whenever a phone
/// near this PC opens its Quick Share sheet. None without Bluetooth.
pub fn watch_ble(nearby: impl Fn() + Send + 'static) -> Option<BleWatcher> {
    use windows::Devices::Bluetooth::Advertisement::*;
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::DataReader;

    let w = BluetoothLEAdvertisementWatcher::new().ok()?;
    w.SetScanningMode(BluetoothLEScanningMode::Passive).ok()?;
    w.Received(&TypedEventHandler::<
        BluetoothLEAdvertisementWatcher,
        BluetoothLEAdvertisementReceivedEventArgs,
    >::new(move |_, args| {
        let Some(args) = args.as_ref() else {
            return Ok(());
        };
        let sections = args.Advertisement()?.DataSections()?;
        for i in 0..sections.Size()? {
            let s = sections.GetAt(i)?;
            let buf = s.Data()?;
            let mut data = vec![0u8; buf.Length()? as usize];
            DataReader::FromBuffer(&buf)?.ReadBytes(&mut data)?;
            if is_sharing_ad(s.DataType()?, &data) {
                nearby();
                break;
            }
        }
        Ok(())
    }))
    .ok()?;
    w.Start().ok()?;
    Some(BleWatcher(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_ad_detection() {
        assert!(is_sharing_ad(0x16, &[0x2C, 0xFE, 0xFC, 0x12, 0x8E]));
        assert!(!is_sharing_ad(0x16, &[0x6F, 0xFD]));
        assert!(!is_sharing_ad(0xFF, &[0x2C, 0xFE]));
    }

    /// Registers for real and checks that Windows answers for it.
    /// `cargo test -p island-ui mdns_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn mdns_live() {
        let ip = match crate::share::lan_ip() {
            Some(std::net::IpAddr::V4(ip)) => ip,
            _ => panic!("kein IPv4"),
        };
        let name = crate::quickshare::crypto::mdns_name(b"TeSt");
        let reg = Registration::new(&name, 45678, ip, "AAAA").unwrap();
        assert!(reg.confirmed, "Windows hat nicht bestätigt");
        println!("registriert: {name}.{SERVICE_TYPE} auf {ip}:45678");
        std::thread::sleep(Duration::from_secs(20));
        drop(reg);
    }
}

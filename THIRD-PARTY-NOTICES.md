# Drittanbieter-Software

Island selbst steht unter der [MIT-Lizenz](LICENSE). Es nutzt unter anderem:

| Komponente | Lizenz | Wofür |
|---|---|---|
| [LibreHardwareMonitorLib](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) | MPL-2.0 | Sensoren im Hilfsprogramm `island-sensors.exe` (unverändert als NuGet-Paket eingebunden) |
| [PawnIO](https://github.com/namazso/PawnIO) (optional, separat installiert) | eigene Lizenz des Projekts | Treiber für CPU-Temperaturen und Lüfter |
| [Tauri](https://tauri.app) | MIT / Apache-2.0 | Fenster und App-Gerüst |
| [Svelte](https://svelte.dev), [Vite](https://vitejs.dev) | MIT | Oberfläche |
| [windows-rs](https://github.com/microsoft/windows-rs) | MIT / Apache-2.0 | Windows-Schnittstellen |
| RustCrypto (`p256`, `aes`, `cbc`, `hmac`, `hkdf`, `sha2`), `prost`, `serde`, `tokio` u. a. | MIT / Apache-2.0 | Quick Share, Protokolle, Grundlagen |

Die vollständige Liste der Rust-Abhängigkeiten steht in `Cargo.lock`, die der Oberfläche in
`ui/package-lock.json`. Den Quellcode von LibreHardwareMonitor gibt es unter dem Link oben.

## Quick Share

Die Quick-Share-Unterstützung ist eine eigene Umsetzung des Nearby-Share-Protokolls, damit
Android-Geräte Dateien an Windows senden können. Als Vorlage für das Protokoll dienten die
offenen Projekte [NearDrop](https://github.com/grishka/NearDrop) und
[rquickshare](https://github.com/Martichou/rquickshare); Code wurde nicht übernommen.
„Quick Share“, „Android“ und „Pixel“ sind Marken von Google LLC. Island steht in keiner
Verbindung zu Google.

„Claude“ und „Claude Code“ sind Marken von Anthropic. Island ruft nur die installierte
Claude-Code-CLI auf und steht in keiner Verbindung zu Anthropic.

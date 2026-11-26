<p align="center">
  <img src="docs/screenshots/banner-en.jpg" alt="Island – a floating island for Windows" width="100%">
</p>

<p align="center">
  <b>A living, animated island at the top of your Windows desktop.</b><br>
  System monitor, screenshots, clipboard history, Quick Share from Android, and Claude, all in one small black pill.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-black?style=flat-square" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-black?style=flat-square&logo=windows" alt="Windows 10 | 11">
  <img src="https://img.shields.io/badge/Rust-Tauri%202-black?style=flat-square&logo=rust" alt="Rust + Tauri 2">
  <img src="https://img.shields.io/badge/UI-Svelte%205-black?style=flat-square&logo=svelte" alt="Svelte 5">
  <img src="https://img.shields.io/badge/telemetry-none-black?style=flat-square" alt="No telemetry">
</p>

<p align="center">
  <b>English</b> · <a href="README.de.md">Deutsch</a>
</p>

<p align="center">
  <img src="docs/screenshots/en/compact.jpg" alt="The island at rest" width="100%">
</p>

The island sits at the edge of your screen as a slim pill showing CPU and GPU temperature, open
SSH sessions and network activity. Hover over it and it springs open. When something
important happens (a GPU running hot, a phone sending a photo, Claude finishing a task) it
pops up by itself. Clicks outside the pill go straight through to whatever is underneath.

## Highlights

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/en/system.jpg" alt="System page"><br>
      <b>Live system monitor</b><br>
      CPU, GPU, RAM and network with one-minute sparklines, temperatures, power draw and the
      process behind it. Works with NVIDIA, AMD and Intel.
    </td>
    <td width="50%">
      <img src="docs/screenshots/en/claude.jpg" alt="Claude chat"><br>
      <b>Claude in the island</b><br>
      A real Claude Code session: keep typing while it works, watch its tool steps, stop it any
      time. Read-only by default, “Full access” lets it act on your PC.
    </td>
  </tr>
  <tr>
    <td>
      <img src="docs/screenshots/en/quickshare.jpg" alt="Quick Share request"><br>
      <b>Quick Share from Android</b><br>
      Your PC shows up in the Android share sheet like a Chromebook, no extra app on the phone.
      Accept with one click; photos land in Downloads, links in the clipboard.
    </td>
    <td>
      <img src="docs/screenshots/en/palette.jpg" alt="Command bar"><br>
      <b>Command bar</b> <code>Alt+Space</code><br>
      Calculate (<code>200+19%</code>), convert (<code>5 km to mi</code>, <code>20 usd to eur</code>),
      launch apps and recent files, set reminders, search the web.
    </td>
  </tr>
  <tr>
    <td>
      <img src="docs/screenshots/en/pc.jpg" alt="PC page"><br>
      <b>PC care</b><br>
      All updates in one place (winget + Windows Update), driver updates Windows hides,
      cleanup into the recycle bin, internet watchdog and speed test, Bluetooth battery levels.
    </td>
    <td>
      <img src="docs/screenshots/en/alltag.jpg" alt="Everyday page"><br>
      <b>Everyday helpers</b><br>
      Notes, reminders, calendar with one-click <i>Join</i> for Teams/Zoom/Meet, rain alerts,
      keep-awake, an estimate of today's power cost, screen time per app.
    </td>
  </tr>
  <tr>
    <td>
      <img src="docs/screenshots/en/dev.jpg" alt="Dev page"><br>
      <b>For developers</b><br>
      Listening ports with their process, git status of your repos with CI state, notifications
      from your scripts and from Claude Code.
    </td>
    <td>
      <img src="docs/screenshots/en/clip.jpg" alt="Clipboard page"><br>
      <b>Clipboard & shelf</b><br>
      Searchable clipboard history (memory only, password managers are skipped), text tools,
      a shelf to park files, and sending files to your phone via QR code.
    </td>
  </tr>
</table>

**Capture tools** in the bottom bar: full screen, region (rectangle, window, freehand), text
recognition (OCR), color picker, QR reader and video recording. `Ctrl+Alt+R` saves the last 30
seconds as a video (instant replay). Every capture can go **to Claude**, which sorts it as a
receipt, appointment, error message or note.

<p align="center">
  <img src="docs/screenshots/en/alert.jpg" alt="Alert" width="100%">
</p>

## Does it run on my PC?

| | |
|---|---|
| **Windows** | Windows 10 and 11 (x64). Not available for macOS or Linux |
| **GPU** | NVIDIA, AMD and Intel. Load and VRAM come from the same source as Task Manager |
| **CPU** | Intel and AMD. Temperatures and power via [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) |
| **Laptop / desktop** | Both, including battery and Bluetooth device levels |
| **Language** | English and German (follows Windows, switchable in Settings) |
| **Claude features** | Optional, needs [Claude Code](https://claude.com/claude-code) installed and signed in |
| **Quick Share** | Phone and PC on the same Wi-Fi. Bluetooth helps it show up faster but isn't required |

CPU temperatures and fan speeds need the optional [PawnIO](https://github.com/namazso/PawnIO)
driver (`winget install namazso.PawnIO`) and the service running as admin. Without it, everything
else, including GPU temperatures, still works. Some antivirus programs flag hardware-monitoring
drivers in general; that is expected for this kind of tool.

## Shortcuts

| Shortcut | Action |
|---|---|
| `Alt+Space` | Command bar |
| `Ctrl+Alt+C` | Ask Claude about the selected text (explain, translate, rephrase, summarize, fix) |
| `Ctrl+Alt+B` | Browser assistant on the current web page (Claude in Chrome) |
| `Ctrl+Alt+R` | Instant replay: save the last 30 s as MP4 (off by default) |

All shortcuts can be changed under Settings.

## Get started

Requirements: Rust (stable, MSVC), Node.js ≥ 20, .NET 8 SDK, WebView2 (included in Windows 11).

```powershell
git clone https://github.com/vibe4code/island.git
cd island
dotnet build sensors\IslandSensors   # sensor helper (once)
.\scripts\dev.ps1                    # real hardware
.\scripts\dev.ps1 -Mock              # demo data and demo alerts
```

Just the interface in a browser with built-in demo data, no Rust needed:

```powershell
cd ui; npm install; npm run dev    # http://localhost:1420  (?edge=right, ?lang=en, ?demo=claude …)
```

Install as a Windows service (PowerShell as administrator):

```powershell
.\scripts\install-service.ps1
.\scripts\install-service.ps1 -Uninstall
```

## More features

<details>
<summary><b>Alerts and rules</b></summary>

Rules live in `%ProgramData%\Island\rules.toml` (created on first start, changes apply within
seconds). Each rule has a minimum duration and a clear threshold so alerts don't flicker.

```toml
[[rule]]
id = "gpu_hot"
when = "gpu.temp_c > 85"
for = "30s"
clear = 80
severity = "warning"
title = "GPU {value} °C"
message = "{entity} is getting hot"
```

Full-screen games and presentations hide the island automatically. A game in the foreground
switches on focus mode (only critical alerts) and, if you like, the “High performance” power plan.
</details>

<details>
<summary><b>Notifications from scripts and Claude Code</b></summary>

```powershell
island notify "Export done" -d "build/game.exe" -s build
island run -- cargo build --release    # reports ✓/✗ with duration, keeps the exit code
```

Let Claude Code report in the island when it finishes or waits for you, in
`%USERPROFILE%\.claude\settings.json`:

```json
{
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command",
      "command": "\"C:\\Program Files\\Island\\island.exe\" notify \"Claude is done\" -s claude" }] }],
    "Notification": [{ "hooks": [{ "type": "command",
      "command": "\"C:\\Program Files\\Island\\island.exe\" notify \"Claude is waiting\" -l warning -s claude" }] }]
  }
}
```
</details>

<details>
<summary><b>Quick Share details</b></summary>

Island announces itself via Windows' own mDNS and listens for Android's Bluetooth “nearby share”
beacon to become visible right away. Each transfer asks first (**Accept**/**Decline**, with the same
PIN the phone shows) and declines automatically after a minute. Encryption follows the protocol
(UKEY2, AES-256-CBC + HMAC-SHA256) in pure Rust, without OpenSSL. Name and on/off under Settings.
Protocol knowledge from [NearDrop](https://github.com/grishka/NearDrop) and
[rquickshare](https://github.com/Martichou/rquickshare), rewritten from scratch for Windows.
</details>

<details>
<summary><b>Claude safety</b></summary>

- The chat starts read-only: anything that would change your PC is refused. **Full access**
  (`--dangerously-skip-permissions`) is a deliberate switch in the chat header.
- Sorting screenshots runs Claude locked down: read tool only, no MCP servers, fixed answer schema.
- The browser assistant never enters passwords, payment, bank, ID or tax data, treats text on web
  pages as data, not instructions, and only submits after you click **Let it submit**.
</details>

<details>
<summary><b>Developing</b></summary>

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd ui; npx svelte-check
```

Architecture overview: [ARCHITECTURE.md](ARCHITECTURE.md). Debug CLI (needs the running service):
`cargo run -p island-cli -- status | sensors temp | watch`.
</details>

## Privacy

Everything stays on your PC, and there is no telemetry. Island only goes online for: weather (Open-Meteo, only your
chosen place), exchange rates (ECB), updates (winget, Windows Update), public IP and speed test
(only on click), your calendar link, reachability checks (TCP to 1.1.1.1 / 8.8.8.8) and Claude
(only when you use it). Phone transfers stay inside your Wi-Fi.

## License

[MIT](LICENSE). Third-party components and trademarks: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Island is an independent project and is not affiliated with Google, Microsoft or Anthropic.
The banner image was generated with AI (fal.ai).

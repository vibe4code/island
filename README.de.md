<p align="center">
  <img src="docs/screenshots/banner-de.jpg" alt="Island – die schwebende Insel für Windows" width="100%">
</p>

<p align="center">
  <b>Eine lebendige, animierte Insel oben auf dem Windows-Desktop.</b><br>
  Systemmonitor, Screenshots, Zwischenablage-Verlauf, Quick Share vom Android-Handy und Claude, alles in einer kleinen schwarzen Pille.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/Lizenz-MIT-black?style=flat-square" alt="MIT-Lizenz"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-black?style=flat-square&logo=windows" alt="Windows 10 | 11">
  <img src="https://img.shields.io/badge/Rust-Tauri%202-black?style=flat-square&logo=rust" alt="Rust + Tauri 2">
  <img src="https://img.shields.io/badge/UI-Svelte%205-black?style=flat-square&logo=svelte" alt="Svelte 5">
  <img src="https://img.shields.io/badge/Telemetrie-keine-black?style=flat-square" alt="Keine Telemetrie">
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Deutsch</b>
</p>

<p align="center">
  <img src="docs/screenshots/de/compact.jpg" alt="Die Insel in Ruhe" width="100%">
</p>

Die Insel sitzt als schmale Pille am Bildschirmrand und zeigt CPU- und GPU-Temperatur, offene
SSH-Sitzungen und Netzwerk-Aktivität. Fährst du mit der Maus darüber, klappt sie auf. Passiert
etwas Wichtiges, meldet sie sich von selbst, etwa wenn die Grafikkarte zu heiß wird, das Handy
ein Foto schickt oder Claude fertig ist. Klicks neben die Pille gehen an das, was darunter liegt.

## Was sie kann

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/de/system.jpg" alt="Seite System"><br>
      <b>Systemmonitor live</b><br>
      CPU, GPU, RAM und Netz mit Verlauf der letzten Minute, Temperaturen, Leistung und dem
      Prozess dahinter. Mit NVIDIA, AMD und Intel.
    </td>
    <td width="50%">
      <img src="docs/screenshots/de/claude.jpg" alt="Claude-Chat"><br>
      <b>Claude in der Insel</b><br>
      Eine echte Claude-Code-Sitzung. Du kannst weiterschreiben, während Claude arbeitet, siehst
      jeden Schritt und kannst jederzeit stoppen. Startet mit „Nur lesen“, mit „Volle Rechte“ darf
      Claude am PC handeln.
    </td>
  </tr>
  <tr>
    <td>
      <img src="docs/screenshots/de/quickshare.jpg" alt="Quick-Share-Anfrage"><br>
      <b>Quick Share vom Android-Handy</b><br>
      Der PC erscheint beim Teilen wie ein Chromebook, ohne Zusatz-App auf dem Handy. Annehmen
      mit einem Klick: Fotos landen in den Downloads, Links in der Zwischenablage.
    </td>
    <td>
      <img src="docs/screenshots/de/palette.jpg" alt="Befehlsleiste"><br>
      <b>Befehlsleiste</b> <code>Alt+Leertaste</code><br>
      Rechnen (<code>200+19%</code>), umrechnen (<code>5 km in mi</code>, <code>20 usd in eur</code>),
      Apps und zuletzt benutzte Dateien öffnen, Erinnerungen, Websuche.
    </td>
  </tr>
  <tr>
    <td>
      <img src="docs/screenshots/de/pc.jpg" alt="Seite PC"><br>
      <b>PC-Pflege</b><br>
      Alle Updates an einem Ort (winget und Windows Update) und die Treiber-Updates, die Windows
      sonst versteckt. Dazu Aufräumen in den Papierkorb, ein Internet-Wächter mit Speedtest und
      der Akkustand deiner Bluetooth-Geräte.
    </td>
    <td>
      <img src="docs/screenshots/de/alltag.jpg" alt="Seite Alltag"><br>
      <b>Alltag</b><br>
      Notiz, Erinnerungen, Kalender mit <i>Beitreten</i> für Teams/Zoom/Meet, Regenwarnung,
      Wach bleiben, geschätzte Stromkosten von heute, Bildschirmzeit pro App.
    </td>
  </tr>
  <tr>
    <td>
      <img src="docs/screenshots/de/dev.jpg" alt="Seite Dev"><br>
      <b>Für Entwickler</b><br>
      Lauschende Ports mit Prozess, Git-Status deiner Repos mit CI-Ergebnis, Meldungen aus
      Skripten und von Claude Code.
    </td>
    <td>
      <img src="docs/screenshots/de/clip.jpg" alt="Seite Ablage"><br>
      <b>Ablage</b><br>
      Durchsuchbarer Verlauf der Zwischenablage (nur im Speicher, Passwortmanager werden
      übersprungen), Text-Werkzeuge, Regal zum Parken von Dateien und Senden aufs Handy per QR-Code.
    </td>
  </tr>
</table>

**Aufnahme-Werkzeuge** in der Leiste unten: Bildschirm, Ausschnitt (Rechteck, Fenster,
Freiform), Texterkennung (OCR), Farbpipette, QR-Code lesen und Video. `Strg+Alt+R` speichert die
letzten 30 Sekunden als Video (Sofort-Wiederholung). Jede Aufnahme kann **an Claude** gehen. Claude
erkennt dann, ob es ein Beleg, ein Termin, eine Fehlermeldung oder eine Notiz ist.

<p align="center">
  <img src="docs/screenshots/de/alert.jpg" alt="Meldung" width="100%">
</p>

## Läuft das auf meinem PC?

| | |
|---|---|
| **Windows** | Windows 10 und 11 (x64). Nicht für macOS oder Linux |
| **Grafikkarte** | NVIDIA, AMD und Intel. Auslastung und VRAM kommen aus derselben Quelle wie im Task-Manager |
| **Prozessor** | Intel und AMD. Temperaturen und Leistung über [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) |
| **Laptop oder Desktop** | Beides, inklusive Akku und Akkustand von Bluetooth-Geräten |
| **Sprache** | Deutsch und Englisch, richtet sich nach Windows und ist in den Einstellungen umstellbar |
| **Claude-Funktionen** | Optional. Brauchen ein installiertes und angemeldetes [Claude Code](https://claude.com/claude-code) |
| **Quick Share** | Handy und PC im selben WLAN. Bluetooth hilft beim schnellen Finden, ist aber nicht nötig |

CPU-Temperaturen und Lüfter brauchen den optionalen Treiber [PawnIO](https://github.com/namazso/PawnIO)
(`winget install namazso.PawnIO`) und den Dienst mit Admin-Rechten. Ohne ihn funktioniert alles
andere trotzdem, auch die GPU-Temperaturen. Manche Virenscanner melden Treiber für
Hardware-Überwachung grundsätzlich. Bei dieser Art Programm ist das normal.

## Tastenkürzel

| Kürzel | Wirkung |
|---|---|
| `Alt+Leertaste` | Befehlsleiste |
| `Strg+Alt+C` | Markierten Text an Claude: erklären, übersetzen, umformulieren, zusammenfassen, korrigieren |
| `Strg+Alt+B` | Browser-Assistent auf der aktuellen Webseite (Claude in Chrome) |
| `Strg+Alt+R` | Sofort-Wiederholung: die letzten 30 s als MP4 (standardmäßig aus) |

Alle Kürzel sind unter Einstellungen änderbar.

## Loslegen

Voraussetzungen: Rust (stable, MSVC), Node.js ≥ 20, .NET 8 SDK und WebView2 (in Windows 11 enthalten).

```powershell
git clone https://github.com/vibe4code/island.git
cd island
dotnet build sensors\IslandSensors   # Sensor-Hilfsprogramm (einmalig)
.\scripts\dev.ps1                    # echte Hardware
.\scripts\dev.ps1 -Mock              # Testdaten und Demo-Meldungen
```

Nur die Oberfläche im Browser, mit eingebauten Testdaten und ohne Rust:

```powershell
cd ui; npm install; npm run dev    # http://localhost:1420  (?edge=right, ?lang=en, ?demo=claude …)
```

Als Windows-Dienst installieren (PowerShell als Administrator):

```powershell
.\scripts\install-service.ps1
.\scripts\install-service.ps1 -Uninstall
```

## Mehr

<details>
<summary><b>Meldungen und Regeln</b></summary>

Die Regeln stehen in `%ProgramData%\Island\rules.toml`. Die Datei wird beim ersten Start
angelegt, Änderungen gelten nach wenigen Sekunden. Jede Regel hat eine Mindestdauer und eine
Rückkehrschwelle, damit Meldungen nicht flackern.

```toml
[[rule]]
id = "gpu_hot"
when = "gpu.temp_c > 85"
for = "30s"
clear = 80
severity = "warning"
title = "GPU {value} °C"
message = "{entity} wird heiß"
```

Bei Vollbild-Spielen und Präsentationen blendet sich die Insel aus. Läuft ein Spiel im
Vordergrund, schaltet sie in den Fokus-Modus (nur Kritisches kommt durch) und auf Wunsch in den
Energieplan „Höchstleistung“.
</details>

<details>
<summary><b>Meldungen aus Skripten und Claude Code</b></summary>

```powershell
island notify "Export fertig" -d "build/game.exe" -s build
island run -- cargo build --release    # meldet ✓/✗ mit Dauer, Exit-Code bleibt erhalten
```

Claude Code meldet sich in der Insel, wenn es fertig ist oder auf dich wartet. Dafür kommt das
Folgende in `%USERPROFILE%\.claude\settings.json`:

```json
{
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command",
      "command": "\"C:\\Program Files\\Island\\island.exe\" notify \"Claude ist fertig\" -s claude" }] }],
    "Notification": [{ "hooks": [{ "type": "command",
      "command": "\"C:\\Program Files\\Island\\island.exe\" notify \"Claude wartet auf dich\" -l warning -s claude" }] }]
  }
}
```
</details>

<details>
<summary><b>Quick Share im Detail</b></summary>

Island meldet sich über das Windows-eigene mDNS an. Sobald ein Android-Handy in der Nähe teilen
will, merkt Island das über Bluetooth und wird sofort sichtbar. Jede Übertragung fragt vorher
nach (**Annehmen** oder **Ablehnen**, mit derselben PIN wie auf dem Handy). Ohne Antwort wird
nach einer Minute abgelehnt. Die Verschlüsselung folgt dem Protokoll (UKEY2, AES-256-CBC +
HMAC-SHA256) und ist in reinem Rust umgesetzt, ohne OpenSSL. Name und Ein/Aus stellst du unter
Einstellungen ein. Das Protokoll kenne ich aus [NearDrop](https://github.com/grishka/NearDrop) und
[rquickshare](https://github.com/Martichou/rquickshare), der Code ist für Windows neu geschrieben.
</details>

<details>
<summary><b>Sicherheit bei Claude</b></summary>

- Der Chat startet in „Nur lesen“: Alles, was den PC verändern würde, wird abgelehnt. **Volle
  Rechte** (`--dangerously-skip-permissions`) schaltest du bewusst im Kopf des Chats ein.
- Das Einordnen von Screenshots läuft abgeschottet: nur das Lese-Werkzeug, keine MCP-Server,
  festes Antwortschema.
- Der Browser-Assistent gibt nie Passwörter, Zahlungs-, Bank-, Ausweis- oder Steuerdaten ein.
  Text auf Webseiten behandelt er als Daten und nie als Anweisung. Abgeschickt wird erst nach
  **Absenden lassen**.
</details>

<details>
<summary><b>Entwickeln</b></summary>

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd ui; npx svelte-check
```

Aufbau: [ARCHITECTURE.md](ARCHITECTURE.md). Debug-CLI (braucht den laufenden Dienst):
`cargo run -p island-cli -- status | sensors temp | watch`.
</details>

## Datenschutz

Alles bleibt auf deinem PC, es gibt keine Telemetrie. Ins Internet geht Island nur für diese Funktionen:

- Wetter (Open-Meteo, nur der eingetragene Ort)
- Wechselkurse (EZB)
- Updates (winget, Windows Update)
- öffentliche IP und Speedtest, nur auf Klick
- dein Kalender-Link
- Erreichbarkeit (TCP zu 1.1.1.1 und 8.8.8.8)
- Claude, nur wenn du es nutzt

Senden und Empfangen mit dem Handy bleibt im WLAN.

## Lizenz

[MIT](LICENSE). Fremde Komponenten und Marken stehen in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Island ist ein unabhängiges Projekt. Es steht in keiner Verbindung zu Google, Microsoft oder Anthropic.
Das Banner ist mit KI (fal.ai) erzeugt.

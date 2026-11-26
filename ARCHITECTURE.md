# Architektur

```
island-core  (Windows-Dienst, LocalSystem)          crates/core
  sampler-Thread ── MetricsSource ──► broadcast ──► Pipe-Server (1 Task pro Client)
                    (SystemSource | MockSource)        \\.\pipe\island-core
                                                            │  JSON-Zeilen
island-ui    (Tauri v2, Benutzersitzung)                    │  ui/src-tauri + ui/src
  core_client ◄─────────────────────────────────────────────┘
     └─ emit("core://message") ──► Svelte-Frontend (Insel)
  overlay: Position, Hover-Hit-Test, Vollbild-Erkennung, Tray

island       (Debug-CLI)                               crates/cli
```

## Crates

| Pfad | Inhalt |
|---|---|
| `crates/proto` | Gemeinsame Typen (`Snapshot`, `Alert`, …), Protokoll-Version, Pipe-Name, Framing |
| `crates/collectors` | `MetricsSource`-Trait, `SystemSource` (sysinfo + DXGI/PDH), `MockSource` |
| `crates/core` | Dienst (`windows-service`), Sampler-Thread, Named-Pipe-Server mit ACL |
| `crates/cli` | `island status / watch / dump` |
| `ui/src-tauri` | Tauri-Host: Pipe-Client, Overlay-Verhalten, Tray |
| `ui/src` | Svelte-5-Frontend: Insel, Feder-Animation, Odometer, Sparklines |

## Protokoll

- Eine JSON-Nachricht pro Zeile, `serde`-getaggt (`{"type":"snapshot",…}`).
- Server → Client: `hello` (Version, Backend), `snapshot`, `alert`.
- Client → Server: `set_active` (Details sichtbar → schnelleres Sampling).
- `PROTOCOL_VERSION` erhöhen bei jeder inkompatiblen Änderung. Die TS-Typen in
  `ui/src/lib/types.ts` müssen synchron bleiben.

## Sampling

- Ein eigener Thread besitzt die Quelle, denn PDH- und COM-Handles sind threadgebunden.
- 2 s im Ruhezustand, 500 ms solange mindestens ein Client `set_active=true` meldet.
  Der Wechsel greift sofort (der Thread schläft in 25-ms-Schritten).
- Fehlt etwas (keine GPU-Counter, kein Treiber), bleibt der Wert leer und der Grund
  wird einmal geloggt. Es gibt keine Panics wegen fehlender Hardware.

### GPU (alle Hersteller)

- Adapter, Name, Hersteller und VRAM-Größe kommen aus DXGI. Software-Adapter werden übersprungen.
- Die Auslastung kommt aus `\GPU Engine(*)\Utilization Percentage`. Die Werte werden pro Engine
  über alle Prozesse summiert, die Auslastung des Adapters ist das Maximum über die Engines
  (wie im Task-Manager). Der Top-Prozess ergibt sich aus der PID im Instanznamen.
- Die VRAM-Nutzung kommt aus `\GPU Adapter Memory(*)\Dedicated Usage`, zugeordnet über die LUID.
- Die Insel zeigt die GPU mit dem meisten VRAM, damit kleine iGPUs nicht stören.

## Sicherheit der Pipe

SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12008B;;;IU)`:
- SYSTEM, Administratoren und der Besitzer haben Vollzugriff.
- Interaktive Benutzer dürfen nur lesen und Daten schreiben. Sie bekommen bewusst *kein*
  `FILE_CREATE_PIPE_INSTANCE`, damit kein Benutzerprozess eigene Instanzen unterschieben kann.
- `first_pipe_instance(true)` schlägt fehl, wenn ein fremder Prozess den Namen schon belegt.
- Remote-Clients werden abgewiesen.

## Overlay (ui/src-tauri/src/overlay.rs)

- Das Fenster ist 720×300, transparent, rahmenlos, `alwaysOnTop`, `focusable: false`
  (WS_EX_NOACTIVATE, stiehlt also nie den Fokus) und hat keinen Taskleisten-Eintrag.
- Standardmäßig ignoriert es die Maus. Das Frontend meldet das Ziel-Rechteck der Insel
  (`set_island_rect`). Ein Thread fragt mit ca. 30 Hz `GetCursorPos` ab und schaltet die
  Klick-Durchlässigkeit nur über der Insel ab. Er schickt außerdem `island://hover` ans Frontend.
- Vollbild-Erkennung über `SHQueryUserNotificationState` alle 1,5 s.

## Frontend

- Die Zustände sind `offline`, `compact`, `expanded` und `alert`. Jeder Zustand hat eine
  Zielgröße (`SIZE` in `App.svelte`).
- Breite, Höhe und Radius sind physikalische Federn (`spring.svelte.ts`, Steifigkeit 380,
  Dämpfung 30). Die Inhalte jedes Zustands sind in ihrer Endgröße gelayoutet und blenden
  80 ms nach der Form ein.
- Im reinen Browser (ohne Tauri) erzeugt `store.svelte.ts` eigene Testdaten. Das ist für
  Design-Arbeit gedacht.

## Phase 2

### Sensor-Sidecar (`sensors/IslandSensors`, .NET 8)

- Läuft als Kindprozess von island-core und spricht über stdin/stdout:
  `sample` → eine JSON-Zeile mit allen Rohsensoren.
- Der Start läuft in einem eigenen Thread, weil LHMs `Open()` ein paar Sekunden braucht. Bis dahin
  liefern die Windows-Zähler allein. Hängt oder stirbt das Programm, wird es beendet und mit
  wachsendem Abstand neu gestartet (5 s bis 5 min).
- `crates/collectors/src/mapping.rs` ordnet die Rohsensoren den typisierten Feldern zu
  (Namenslisten je Hersteller). Die GPU-Zuordnung zwischen DXGI und LHM läuft über den
  normalisierten Namen. Ein Wert von 0 °C bedeutet „unbekannt“ (fehlende Rechte).
- `SensorStatus` sagt der UI, warum etwas fehlt: `full`, `limited` (ohne Admin) oder `unavailable`.

### Regeln (`crates/rules`)

- `when` besteht aus Bedingungen der Form `metrik op zahl`, verknüpft mit ` and `. Die erste
  Bedingung bestimmt die Entität (GPU, Laufwerk, Volume). Jede Entität hat einen eigenen Zustand
  und eine eigene Alert-ID `regel|entität`.
- Eine Regel löst aus, wenn die Bedingung `for` lang durchgehend gilt. Sie erlischt erst, wenn
  der Wert `clear` passiert (Hysterese). Danach schickt der Core `alert_cleared`.
- Die Datei wird alle 3 s auf Änderungen geprüft. Bei TOML-Fehlern bleiben die alten Regeln
  aktiv, einzelne kaputte Regeln werden geloggt und übersprungen.
- Clients, die sich neu verbinden, bekommen die aktiven Alerts gleich mitgeschickt.

### Andocken (`ui/src-tauri/src/dock.rs`, `overlay.rs`)

- `dock.rs` enthält reine Geometrie in physischen Pixeln und ist getestet: nächster Rand,
  Fensterposition beim Ziehen und angedockte Position.
- Ziehen: Das Frontend meldet `begin_drag`, sobald sich der Zeiger 5 px bewegt hat. Ein Thread
  folgt `GetCursorPos`, solange die primäre Maustaste gedrückt ist, und wechselt die Ausrichtung,
  sobald ein anderer Rand näher ist. Beim Loslassen gleitet die Insel 180 ms lang in die
  Endposition, und die Position wird gespeichert.
- Fenstergröße: horizontal 720×320, vertikal 320×720 (logische Pixel). Die Insel hängt am
  Dock-Rand und wächst von ihm weg.

### SSH (`ui/src-tauri/src/ssh.rs`)

- Läuft im UI-Prozess, weil es die eigenen Prozesse, das Home-Verzeichnis und den Desktop des
  Benutzers braucht.
- Aktive Sitzungen: `ssh.exe`-Prozesse. Das Ziel wird aus der Kommandozeile geparst, Optionen
  mit Wert werden übersprungen.
- Fokus: Die Elternkette (ssh → Shell → Terminal) wird nach oben durchlaufen, bis ein Prozess
  ein sichtbares Top-Level-Fenster besitzt. Windows Terminal wird als Ganzes nach vorn geholt,
  einen bestimmten Tab kann man nicht gezielt auswählen.
- Neue Sitzung: `wt new-tab ssh <host>`, ohne Windows Terminal eine neue Konsole. Hosts müssen
  `valid_host` bestehen, damit nichts als ssh-Option eingeschleust werden kann.

### Screenshots & Video (`capture.rs`, `snip.rs`, `recorder.rs`)

Alles ist eigener Code, ohne Snipping Tool und ohne ffmpeg.

- **Aus Aufnahmen ausgenommen:** Die Insel, die Auswahl-Overlays und der Aufnahmerahmen laufen
  mit `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`. Sie bleiben auf dem Bildschirm sichtbar,
  tauchen aber in keinem Screenshot oder Video auf. Unter Windows-Versionen vor 10 2004 blendet
  sich die Insel ersatzweise 180 ms lang aus.
- **Bildschirm:** `xcap` nimmt den Monitor unter der Insel auf, `arboard` legt das Bild in die
  Zwischenablage.
- **Ausschnitt** (`snip.rs`):
  - `start` friert jeden Monitor ein (xcap), sammelt die sichtbaren Top-Level-Fenster in
    Z-Reihenfolge (DWM-Rahmen ohne unsichtbaren Resize-Rand, ohne verborgene Fenster) und öffnet
    pro Monitor ein Overlay-Fenster `snip-<i>`.
  - Jedes Overlay lädt sein eingefrorenes Bild über das eigene Protokoll
    `snip://frame/<i>` als unkomprimiertes BMP, damit kein Kodieren nötig ist.
  - Rückmeldung per `snip_finish(rect, lasso)` in physischen Pixeln. Zuschnitt aus dem
    eingefrorenen Bild. Bei Freiform setzt eine Even-Odd-Scanline-Füllung alles außerhalb auf
    Alpha 0.
- **Video** (`recorder.rs`):
  - Gleiche Auswahl, dann nimmt ein Thread mit 30 fps per GDI `BitBlt` (`CAPTUREBLT`) auf und
    zeichnet den Mauszeiger per `DrawIconEx` hinein.
  - Kodiert wird mit dem Media-Foundation-Sink-Writer (RGB32 rein, H.264 raus,
    Hardware-Encoder erlaubt).
  - Fällt die Aufnahme zurück, werden Frames übersprungen statt dass die Zeit wegläuft.
  - Die MP4 landet unter `%USERPROFILE%\Videos\Island` und als Datei (`CF_HDROP`) in der
    Zwischenablage.
- Tests decken ab: Kodieren synthetischer Frames, eine echte Bildschirmaufnahme von 0,7 s,
  Freiform-Maske (konvex und konkav), BMP-Header und Rechteck-Schnitt.

### Pipe-Clients

Die Clients öffnen die Pipe mit `island_proto::open_pipe()` (Feature `client`) und fordern dabei
genau `FILE_GENERIC_READ | FILE_WRITE_DATA` an. tokios `ClientOptions` würde `GENERIC_WRITE`
verlangen, das `FILE_CREATE_PIPE_INSTANCE` enthält. Dieses Recht verweigert die Pipe-ACL
normalen Benutzern absichtlich.

### Erweiterungen (UI-Prozess, `ui/src-tauri/src`)

| Modul | Aufgabe | Technik |
|---|---|---|
| `ocr.rs` | Text in einer Auswahl erkennen | `Windows.Media.Ocr`, Sprachen des Benutzerprofils. Kleine Ausschnitte werden hochskaliert, Hex-Codes korrigiert (`ox…` → `0x…`) |
| `snip.rs` (`Color`) | Farbpipette | Pixel aus dem eingefrorenen Bild. Die Lupe liest das Bild per CORS in ein Canvas |
| `ports.rs` | Lauschende Ports | `GetExtendedTcpTable` (v4/v6, Owner-PID), Beenden über sysinfo. System-PIDs ≤ 4 und der eigene Prozess sind gesperrt |
| `git.rs` | Repo-Status | `git status --porcelain=v2 --branch` alle 20 s für die 6 zuletzt benutzten Repos, CI über `gh run list` alle 2 min (nur wenn `gh` installiert ist) |
| `cliphist.rs` | Verlauf der Zwischenablage | `GetClipboardSequenceNumber` alle 400 ms. Beachtet `ExcludeClipboardContentFromMonitorProcessing` und `CanIncludeInClipboardHistory`. Nur im Speicher, max. 40 Einträge und 8 Bilder |
| `media.rs` | Aktuelle Wiedergabe | `GlobalSystemMediaTransportControlsSessionManager` |
| `audio.rs` | Ausgabegerät, Mikrofon | Core Audio (`IAudioEndpointVolume`). Das Standardgerät wird über das undokumentierte, seit Jahren stabile `IPolicyConfig` gesetzt (wie EarTrumpet) |
| `vault.rs` | Key in Bitwarden | Ruft nur `zugang-speichern.ps1` auf. Der Wert geht ausschließlich als Umgebungsvariable des Kindprozesses und wird danach überschrieben |
| `settings.rs` | Einstellungen | `%APPDATA%\Island\settings.json`, nur bekannte Schlüssel mit Typprüfung. Datendateien daneben (`data_file`) |
| `hotkeys.rs` | Globale Tastenkürzel | `RegisterHotKey` in eigenem Thread mit Nachrichtenschleife, Neu-Registrieren per `PostThreadMessage` |
| `palette.rs` | Befehlsleiste | Index der Startmenü-Verknüpfungen, Benutzerordner und `Recent`. Öffnet nur indizierte Pfade. Rechnen/Umrechnen im Frontend (`calc.ts`), Kurse aus dem EZB-XML |
| `claudetext.rs` | Markierter Text an Claude | Wartet, bis die Modifier losgelassen sind, `SendInput` Strg+C, wartet auf neue Clipboard-Sequenz. Dann `claude -p … --output-format text`, Text über stdin |
| `keepawake.rs` | Wach bleiben | `SetThreadExecutionState` in eigenem Thread; aus, an, bis Uhrzeit, bis ein Prozess endet |
| `reminders.rs` | Notiz, Erinnerungen | Deutsche Zeitangaben mit chrono, Planer-Thread löst Meldungen aus |
| `calendar.rs` | Termine | ICS-Abruf, `RRULE` DAILY/WEEKLY, Beitreten-Links von Teams/Zoom/Meet, Meldung 5 min vorher mit `action_url` |
| `weather.rs` | Wetter | Open-Meteo (Geocoding + Vorhersage), Regenwarnung aus den 15-min-Werten |
| `updates.rs` | Updates | `winget upgrade` (Spalten über die Kopfzeile), Windows Update über die COM-API in PowerShell. Installiert nur bekannte IDs |
| `cleanup.rs` | Aufräumen | Papierkorb, Temp, Downloads > 30 Tage, Dateien > 1 GB. Verschiebt per `SHFileOperation` mit `FOF_ALLOWUNDO` in den Papierkorb; Leeren zeigt den Windows-Dialog |
| `netwatch.rs` | Internet-Wächter | TCP-Proben alle 15 s, Meldung bei Ausfall, VPN-Adapter, IP (ipify), Speedtest (Cloudflare 25 MB) |
| `devices.rs` | Bluetooth-Akkus | PnP-Eigenschaft `{104EA319-…} 2` über PowerShell |
| `energy.rs` | Stromkosten | Integriert CPU- + Haupt-GPU-Leistung + Grundlast je Snapshot, getrennt nach Spielzeit |
| `wellbeing.rs` | Pausen, Bildschirmzeit | `GetLastInputInfo` (nur aktive Zeit), Vordergrund-App pro Minute |
| `gamemode.rs` | Spielmodus | `powercfg` Höchstleistung und zurück, nur wenn eingeschaltet |
| `killpick.rs` | Hängende App | Nächster Klick wählt das Fenster, Bestätigung in der Insel |
| `shelf.rs` | Regal | Geparkte Pfade, `CF_HDROP` für mehrere Dateien, Verschieben ohne Überschreiben |
| `share.rs`, `receive.rs` | Handy | Kleiner HTTP-Server im LAN, zufälliges 128-Bit-Token (`BCryptGenRandom`), Ablauf 10/15 min. Empfang: Uploads als rohe POSTs, erst `.teil`, dann umbenannt, sichere Dateinamen |
| `qr.rs` | QR | Lesen mit `rqrr`, Erzeugen als SVG mit `qrcode` |
| `captures.rs` | Aufnahmen speichern/auswerten | PNG nach `Bilder\Island` (Known Folder), `capture://saved`. Analyse mit `claude -p --tools Read --strict-mcp-config --setting-sources project --json-schema …` in leerem Arbeitsordner, Rückfragen per `--resume`. Ablegen nur per Klick, nur Island-eigene Dateien |
| `frames.rs` | Video-Standbilder | Media Foundation Source Reader → NV12, Szenenwechsel über ein 64×36-Graubild, max. 12 Bilder, NV12→RGB nur für die gewählten |
| `browser.rs` | Browser-Assistent | Adresse des aktiven Tabs per UI Automation, dann `claude -p --chrome` mit fester Werkzeugliste (kein JavaScript, keine Uploads) und Regeln im System-Prompt, Fortschritt aus `stream-json`, Folgeschritt per `--resume` |
| `drivers.rs` | Treiber | PowerShell: `Win32_VideoController`, Windows-Update-Suche `Type='Driver'` mit Abgleich gegen den installierten Treiber (`DriverHardwareID`), alte Treiber aus `Win32_PnPSignedDriver`. Installation über ein Skript mit genau den geprüften IDs, erhöht per `Start-Process -Verb RunAs`, akzeptiert keine Lizenzen |
| `quickshare/` | Quick Share empfangen | `discovery.rs`: mDNS über `DnsServiceRegister` (Windows-Responder, kein eigener auf 5353) + passiver BLE-Watcher auf Service-Daten 0xFE2C → neu ankündigen. `crypto.rs`: UKEY2 (P-256, HKDF) und SecureMessage (AES-256-CBC + HMAC-SHA256), RustCrypto. `proto.rs`: handgeschriebene prost-Nachrichten (kein protoc). `mod.rs`: TCP-Server, ein Thread pro Verbindung, Zustandsautomat, Zustimmung über die Insel, `*.teil` → umbenennen. Seiteneffekte über `Host`, End-to-End-Tests mit simuliertem Handy |
| `replay.rs` | Sofort-Wiederholung | GDI-Aufnahme des Hauptbildschirms in 10-s-MP4-Stücke (`%TEMP%\Island\replay`), nur so viele wie nötig. Speichern hängt die Stücke ohne Neukodierung aneinander (Source Reader → Sink Writer, Zeitstempel verschoben) |

Eingabefelder: Die Insel ist `focusable: false`. Die Svelte-Action `typing` schaltet beim
Klick in ein Feld `set_input_focus(true)` ein, und beim Verlassen des Felds oder Zuklappen
der Insel wieder aus.

### FPS (`crates/collectors/src/fps.rs`, im Dienst)

- Eine ETW-Sitzung `IslandFps` auf `Microsoft-Windows-DxgKrnl` zählt pro Prozess die
  Present-Ereignisse 166, 168, 171, 215 und 252 (Blit, Flip, PresentHistory, MPO), gefiltert
  nach Event-ID. Pro Prozess zählt die häufigste ID (ein Bild kann mehrere Ereignisse auslösen).
  Das funktioniert für DirectX, Vulkan und OpenGL.
- `dwm.exe` wird ausgeblendet. Die UI zeigt FPS nur für den Vordergrund-Prozess, und nur,
  wenn er Godot ist oder der größte GPU-Nutzer mit mehr als 20 % Last.

### Sprache (`ui/src-tauri/src/i18n.rs`, `ui/src/lib/i18n.svelte.ts`)

Deutsch und Englisch, Einstellung `sprache` (`auto` = wie Windows, `de`, `en`). Texte stehen
paarweise im Code: `t("Beenden", "Quit")` in Svelte, `tr(…)` / `trf!(…)` in Rust. Eine Änderung
schickt `island://lang`, die Oberfläche schaltet ohne Neustart um (das Tray-Menü erst nach
Neustart). Der Dienst wählt beim ersten Start `default_rules.toml` oder `default_rules.en.toml`.

### Meldungen

`ClientMessage::Notify` → Core → `ServerMessage::Alert` mit `source`. `island notify` und
`island run` scheitern nie am Aufrufer: Läuft Island nicht, gibt es nur einen Hinweis.

### Zentrale (`ui/src-tauri/src/zentrale.rs`)

Optionale Anbindung an einen eigenen Ordner „Zentrale“ (Leitstand, Sicherheitsbericht,
Tresor-Skripte). Nur aktiv, wenn `%APPDATA%\Island\settings.json` → `"zentrale"` gesetzt ist und
der Ordner `leitstand` enthält. Sonst bleiben Tab, Tresor und Beleg-Eintrag ausgeblendet.

- Die Ampel und die Server-Kacheln liest Island direkt aus dem neuesten
  `leitstand\berichte\sicherheit-*.json`. Das funktioniert auch ohne laufenden Leitstand
  und wird alle 60 s aktualisiert.
- Eine Meldung geht nur raus, wenn die Ampel schlechter wird. Beim Start meldet Island nur
  eine rote Ampel.
- Die Schnell-Eingabe schickt `POST /api/eingabe {text}` per schlankem HTTP/1.1 über TCP an
  `127.0.0.1:8765`, mit genau den Köpfen, die der Leitstand verlangt (`Host`, `Origin`).
- Ob der Leitstand läuft, prüft Island mit `GET /api/stand`.
- Private Mandanten tauchen nicht auf, denn der Sicherheitsbericht umfasst nur Server,
  Domains und diesen PC.

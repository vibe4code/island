# Prompt: „Island“ – System-Monitor mit animierter Insel für Windows (Rust)

> Kopiere alles ab hier in deinen KI-Coding-Agenten (z. B. Claude Code) in einem leeren Projektordner.

---

## Rolle & Arbeitsweise

Du bist ein erfahrener Rust- und Windows-Systementwickler. Baue mit mir **„Island“** (Arbeitstitel): ein Windows-10/11-Tool, das die gesamte Hardware und auffällige System- und Netzwerkereignisse überwacht. Es zeigt alles in einer **animierten Insel am oberen Bildschirmrand** an, inspiriert von der Dynamic Island beim iPhone (eigenes Design, keine Apple-Assets).

Arbeitsregeln:
- Arbeite **Phase für Phase** (siehe unten). Erstelle vor jeder Phase einen kurzen Plan, setze ihn um, teste ihn und **halte nach jeder Phase an**, damit ich prüfen kann.
- Halte `README.md` (für Nutzer) und `ARCHITECTURE.md` (für Entwickler) immer aktuell.
- Code: `cargo fmt`, `cargo clippy -D warnings`, Unit-Tests für Logik (Regeln, Heuristiken, Downsampling). Hardware-Zugriffe laufen hinter Traits, damit ein Mock-Backend Tests und Entwicklung ohne echte Sensoren erlaubt.
- Wenn eine Hardware-API fehlt oder fehlschlägt, **degradiere sauber**: Wert ausblenden, nie abstürzen, Ursache ins Log.
- Frag nach, bevor du neue große Abhängigkeiten, Treiber oder Netzwerkzugriffe einführst.

## Ziel & Abgrenzung

- **Ist:** Monitor und Frühwarnsystem. Er macht sichtbar, meldet und zeigt den Verlauf.
- **Ist nicht:** ein Antivirus. Keine Signaturen, kein Blockieren, keine eigenen Kernel-Treiber für Sicherheit. Einzige Aktion ist „Prozess beenden“ per Klick mit Bestätigung.
- Wird als Installer an Freunde verteilt. Muss also auf **beliebiger Hardware** laufen (Intel/AMD-CPU; NVIDIA/AMD/Intel-GPU; Desktop und Laptop), mit Auto-Update.
- **Datenschutz:** alles lokal, keine Telemetrie. Einzige ausgehende Verbindungen sind Update-Check und Blocklist-Updates. Beide lassen sich abschalten.

## Architektur

Zwei Prozesse plus ein optionaler Sensor-Sidecar:

```
island-core (Windows-Dienst, LocalSystem, Session 0)
  Collectors ─► Event-Bus (tokio broadcast) ─► Rules-Engine ─► Alerts
                          └─► Storage (SQLite, Zeitreihen + Downsampling)
        ▲ Sensor-Backend-Trait
        └── island-sensors (Sidecar, siehe „Sensoren“)
                 │
          Named Pipe (versioniertes Protokoll, serde; ACL: nur interaktive Benutzer)
                 │
island-ui (Tauri v2, User-Session): Insel-Overlay + Dashboard + Einstellungen + Tray
```

Cargo-Workspace:
- `crates/proto`: gemeinsame Typen (Messwerte, Alerts, Befehle) und Protokoll-Version.
- `crates/core`: Dienst, Scheduler, Event-Bus, Storage.
- `crates/collectors`: ein Modul pro Quelle, jeweils hinter einem Trait.
- `crates/rules`: Regel-Engine und Heuristiken.
- `crates/ui`: Tauri-App. Das Frontend ist schlank (Svelte oder Solid + TypeScript); die Logik steckt in Rust.
- `crates/cli`: `island status | sensors | alerts | dump`, zum Debuggen.

Wichtige Aufteilung: Alles, was den **Benutzerkontext** braucht, läuft im UI-Prozess, nicht im Dienst:
- Privacy-Dots, weil die Registry-Daten in `HKCU` liegen
- Mediensteuerung (GSMTC)
- Vollbild-Erkennung

Der UI-Prozess meldet diese Werte an den Dienst zurück, falls sie für Regeln gebraucht werden.

## Die Insel (UI)

- Fenster in Tauri v2: transparent, randlos, `always-on-top`, ohne Taskleisten-Eintrag, oben mittig.
  - Durchklickbar (`WS_EX_LAYERED | WS_EX_TRANSPARENT`); nur die sichtbare Insel nimmt Maus-Events an.
  - Multi-Monitor (wählbarer Monitor), Per-Monitor-DPI.
- **Animationen:** federbasiert (Spring-Physik) beim Morphen zwischen den Zuständen, 60 fps. `prefers-reduced-motion` wird respektiert.

### Festgelegtes Design: „Midnight Pill“

Referenzbild: https://v3b.fal.media/files/b/0ab3ed15/HAv_Op-bfwujYXbmOrfeV_T7qbtZbb.png
Das Bild ist KI-generiert. Es zeigt Stil und Form, nicht exakte Werte. Lade es zu Beginn herunter und speichere es als `docs/design-reference.png` im Repo.

- **Grundidee:** Echtes Schwarz, weiße Typografie, viel Luft. Ruhig und minimalistisch, Apple-Qualität, aber ein eigenes Design. Farbe gibt es **nur** als Bedeutung (Status, Alerts), nie als Deko.
- **Fläche:** `#000000`, 1px-Rand `rgba(255,255,255,0.08)`, weicher Schatten `0 8px 32px rgba(0,0,0,0.45)`. Kein Blur, kein Glas, keine Verläufe.
- **Form:**
  - Kompakt: volle Pille (Radius = halbe Höhe), ca. 200×36 px.
  - Erweitert: Radius 28 px, ca. 640×150 px.
  - Alert: Radius 24 px.
  - Alle Maße skalieren mit DPI.
- **Typografie:** `Segoe UI Variable` (Display für Zahlen, Text für Labels). Zahlen immer mit `font-variant-numeric: tabular-nums`, damit sie beim Aktualisieren nicht springen.
  - Werte: 600, Weiß.
  - Labels: 500, `rgba(255,255,255,0.55)`, Großbuchstaben, leichtes Letter-Spacing.
- **Farben (Tokens):**
  - `--text: #FFFFFF`
  - `--text-dim: rgba(255,255,255,0.55)`
  - `--ok: #34C759`
  - `--warn: #FF9F0A`
  - `--crit: #FF453A`
  - `--info: #0A84FF`
  - Privacy: Kamera `--ok`, Mikrofon `--warn`.
- **Kompakt:** links ein Status-Punkt (Farbe = schlimmster aktueller Zustand), dann „62°“ CPU und „71°“ GPU, rechts eine winzige Netzaktivitäts-Welle und die Privacy-Dots.
- **Erweitert:** vier Spalten (CPU, GPU, RAM, NETZ). Pro Spalte:
  - Label, großer Wert, Zweitwert (z. B. Temperatur)
  - eine dünne weiße Sparkline (1.5px, 60 s Verlauf, dezente Füllung `rgba(255,255,255,0.06)`)
  - darunter klein der Top-Prozess dieser Ressource
- **Alert:** Die Insel wächst nach unten.
  - Links ein 3px-Akzentstreifen in der Schweregrad-Farbe, daneben Icon, Titel (600) und Detailzeile (`--text-dim`).
  - Rechts zwei Pill-Buttons: primär weiß gefüllt mit schwarzem Text, sekundär `rgba(255,255,255,0.12)`.
  - Kritisch pulsiert der Status-Punkt sanft (nicht die ganze Insel).
- **Bewegung:**
  - Morphen per Spring (Steifigkeit ~380, Dämpfung ~30, leichter Überschwinger). Inhalte blenden mit 80 ms Versatz nach der Form ein (erst Form, dann Inhalt).
  - Zahlenwechsel als kurzes vertikales Durchrollen der Ziffern.
  - Nichts animiert im Ruhezustand außer der Netzwelle.
- **Helles Theme:** gibt es bewusst nicht. Die Insel ist immer schwarz, wie ein Hardware-Element.
- **Zustände:**
  1. *Kompakt:* Pille mit Mini-Indikatoren (CPU-/GPU-Temperatur als Farbpunkt, Netzaktivität, Privacy-Dots).
  2. *Erweitert* (Hover oder Klick): CPU, GPU, RAM, Datenträger, Netz mit Sparklines (60 s) und dem Top-Prozess pro Ressource.
  3. *Alert:* Die Insel fährt animiert aus. Farbe nach Schweregrad (Info, Warnung, Kritisch), mit Aktionsbuttons (Details, Ignorieren, Prozess beenden). Kritisch bleibt sichtbar, bis man reagiert.
  4. *Live Activities:* Medienwiedergabe (GSMTC), Timer, langer Kopier- oder Download-Vorgang (optional).
- **Privacy-Dots:** grün für Kamera, orange für Mikrofon, mit dem nutzenden Prozess. Quelle: `HKCU\...\CapabilityAccessManager\ConsentStore\{webcam,microphone}`; aktiv, wenn `LastUsedTimeStop == 0`.
- Blendet sich bei Vollbild-Spielen und Präsentationen automatisch aus (`SHQueryUserNotificationState`), mit Einstellung „trotzdem anzeigen bei Kritisch“.
- **Dashboard-Fenster:** Verlaufsgrafiken (1 h / 24 h / 7 d / 90 d), Alert-Historie, Netzwerkverbindungen, Sensorliste.
- **Einstellungen:** Schwellwerte, Monitor, Sprache (DE/EN), Autostart, Updates, „Erweiterte Sensoren“.
- **Tray-Icon:** Insel ein/aus, Dashboard, Beenden.

## Sensoren & Collectors

| Bereich | Quelle / API | Hinweise |
|---|---|---|
| CPU-Last, Takt, RAM, Prozesse | `sysinfo`, PDH-Counter, `windows`-Crate | Last pro Kern, Commit-Charge, Prozess mit Speicherleck (stetig wachsend) |
| GPU-Last (alle Hersteller) | PDH `GPU Engine` / D3DKMT | herstellerneutraler Fallback |
| GPU-Details NVIDIA | `nvml-wrapper` | Temperatur, Hotspot, VRAM, Leistung, Lüfter, Takt |
| GPU-Details AMD / Intel | über den Sensor-Sidecar (siehe unten) | ADLX bzw. IGCL später als native Backends möglich |
| CPU-Temperatur, Lüfter, Spannungen, Mainboard | **Sensor-Sidecar** mit LibreHardwareMonitorLib + **PawnIO**-Treiber | Opt-in „Erweiterte Sensoren“; ohne Treiber sauber degradieren |
| Thermal Throttling | Sidecar / PDH `Processor Information` (% Performance Limit) | als Alert |
| Datenträger | `IOCTL_STORAGE_QUERY_PROPERTY` (NVMe-Health-Log), ATA-SMART-Passthrough | Temperatur, Lebensdauer, Fehler, Füllstand + Prognose „voll in X Tagen“ |
| Akku (Laptop) | `IOCTL_BATTERY_QUERY_INFORMATION` | Design- vs. Vollladekapazität = Gesundheit, Ladezyklen |
| Netzwerk | `GetExtendedTcpTable`/`UdpTable` (Crate `netstat2`), ETW Kernel-Network + DNS-Client (`ferrisetw`) | Verbindung → PID → Exe → Signatur (`WinVerifyTrust`) |
| Latenz | ICMP zu Gateway und 1.1.1.1 | Ping und Paketverlust |
| Eventlog | `EvtSubscribe` | siehe „Kritische Ereignisse“ |
| Sicherheitsstatus | WMI `root\SecurityCenter2`, Firewall-API | Defender/Firewall aus → Alert |

**Sensor-Sidecar (bewusste Ausnahme von „alles in Rust“):**
- Ein kleines .NET-8-Programm `island-sensors.exe` (self-contained) nutzt LibreHardwareMonitorLib und liefert alle Sensoren als JSON über eine Named Pipe an `island-core`.
- Grund: Nur so gibt es sofort eine Abdeckung *aller* CPUs, Mainboards, Lüfter-Controller und AMD/Intel-GPUs.
- Kapsle den Sidecar hinter dem Trait `SensorBackend`, damit native Rust-Backends ihn später schrittweise ersetzen können.
- Lizenzen beachten: LHM steht unter MPL-2.0; PawnIO-Lizenz und Installer-Bedingungen prüfen.
- Die Option „Erweiterte Sensoren“ erklärt in der UI, dass ein signierter Treiber (PawnIO) installiert wird und dass manche Anti-Cheat-Systeme darauf reagieren können.

**Polling:** adaptiv.
- Insel kompakt: alle 2 s.
- Erweitert oder Dashboard offen: alle 250–500 ms.
- Langsame Werte (SMART, Akku): alle 5–10 min.

## Netzwerk-Heuristiken (nur melden)

- Unsignierter Prozess oder Prozess aus `%TEMP%`/`AppData` baut eine Verbindung nach außen auf.
- Ziel-IP steht auf einer Blocklist. Lokale Feeds, täglich aktualisiert: FireHOL Level 1, abuse.ch Feodo Tracker, Spamhaus DROP.
- **Beaconing:** wiederholte Verbindungen eines Prozesses zum selben Ziel mit regelmäßigem Intervall (geringe Varianz der Abstände).
- Neuer lauschender Port; ungewöhnlicher Ziel-Port; Upload-Spitze eines Prozesses.
- Länder-Zuordnung offline mit **DB-IP Lite** (CC BY 4.0, weitergabefähig). Optional eine Länder-Warnliste.
- **Baseline-Lernen:** Die ersten 7 Tage im Lernmodus. Danach wird nur gemeldet, was neu ist (neuer Prozess × Ziel). Allowlist per Klick „Vertrauen“.

## Kritische Ereignisse (Eventlog & System)

- Neue Autostarts: Run-Keys, Startup-Ordner, neue geplante Tasks, neue Dienste (System 7045). Jeweils als Diff zur Baseline.
- Fehlgeschlagene Logins (Security 4625), RDP-Login (4624 Typ 10), neuer Benutzer oder Admin (4720, 4732).
- Unerwarteter Neustart oder BSOD (Kernel-Power 41, BugCheck 1001) mit Stop-Code.
- **WHEA-Hardwarefehler** (WHEA-Logger) → Kritisch.
- Defender-Echtzeitschutz oder Firewall deaktiviert, Hosts-Datei oder DNS-Server geändert.
- Neues USB-Gerät (Info), insbesondere neue HID-Tastatur (Warnung).
- Platte < 10 % frei, SMART-Warnung, Akku-Gesundheit < 70 %, dauerhafte Temperatur über Schwellwert.

## Regeln & Alerts

- Regeln in `rules.toml` mit Hot-Reload. Beispiel:
  ```toml
  [[rule]]
  id = "gpu_hot"
  when = "gpu.temp_c > 85"
  for = "30s"
  clear_below = 80        # Hysterese
  severity = "warning"
  message = "GPU {gpu.name} ist {gpu.temp_c} °C heiß"
  ```
- Sinnvolle Standardregeln pro Hardwareklasse. Der Nutzer kann sie in den Einstellungen anpassen.
- Entprellung, Hysterese, „Nicht stören“-Zeiten, Gruppierung gleicher Alerts. Pro Alert-Typ „nie wieder zeigen“.

## Speicherung

- SQLite (`rusqlite`, WAL) unter `%ProgramData%\Island`.
- Downsampling: Rohdaten 1 s für 1 h, 1-min-Aggregate (min/avg/max) für 7 d, 15-min-Aggregate für 90 d.
- Alerts und Ereignisse 90 Tage, danach automatisches Aufräumen.

## Performance-Budget

- Dienst + Sidecar: **< 1 % CPU** im Mittel, **< 80 MB RAM** zusammen.
- UI im kompakten Zustand: kaum CPU-Last; Animationen nur bei Zustandswechsel.
- Mach diese Werte mit einem Benchmark-/Profiling-Skript messbar.

## Veröffentlichung an Freunde

- **Installer:** Tauri-NSIS-Bundle, Installation für alle Benutzer (benötigt Admin).
  - Installer-Hooks registrieren den Dienst und richten Autostart der UI ein.
  - Optionaler Schritt: „Erweiterte Sensoren (PawnIO-Treiber)“.
  - Der Deinstaller entfernt Dienst, Autostart, optional Treiber und Daten.
- **Updates:** `tauri-plugin-updater` mit signierten Update-Manifesten (Minisign-Schlüssel), Releases über GitHub Releases.
  - Der Dienst wird beim Update gestoppt und wieder gestartet.
- **Code-Signing:** Ohne Signatur zeigt Windows SmartScreen eine Warnung.
  - Bereite die Signierung mit **Azure Trusted Signing** im Build vor (günstig, ohne Hardware-Token).
  - Bis dahin bekommen die Freunde in der README eine Anleitung: „Weitere Informationen → Trotzdem ausführen“.
- **CI:** GitHub Actions (`windows-latest`) für fmt, clippy, Tests, Release-Build und Installer als Artefakt.
- **Crash-Handling:**
  - Lokales Log mit Rotation (`tracing` + `tracing-appender`) unter `%ProgramData%\Island\logs`.
  - In den Einstellungen gibt es den Button „Diagnosepaket erstellen“ (ZIP mit Logs und Sensorliste, ohne persönliche Daten), damit Freunde Fehler melden können.
  - Ein Watchdog startet abgestürzte Komponenten neu. Ist der Dienst nicht erreichbar, zeigt die Insel „Dienst offline“.

## Phasen (jeweils mit Abnahmekriterien)

1. **Grundgerüst:** Workspace, Dienst (`windows-service`), Named-Pipe-IPC, Tauri-Insel mit Zustand kompakt und erweitert (inklusive Spring-Animation), CPU/RAM/GPU-Last live, Mock-Backend, CLI.
   *Abnahme:* Dienst installieren/starten per Skript; die Insel zeigt Live-Werte; Durchklicken funktioniert; Vollbild blendet aus.
2. **Sensoren & Alerts:** Sensor-Sidecar mit LHM + PawnIO (Opt-in), NVML, SMART/NVMe, Akku, Regel-Engine mit TOML, Alert-Zustand der Insel.
   *Abnahme:* Temperaturen von CPU, GPU und SSD sichtbar; ohne Treiber keine Abstürze; eine Testregel löst Alert aus und wird wieder gelöscht.
3. **Speicher & Dashboard:** SQLite mit Downsampling, Dashboard mit Verläufen und Alert-Historie, Einstellungen.
4. **Netzwerk:** Verbindungsliste pro Prozess, Signaturprüfung, Blocklists, Beaconing, Baseline-Lernen, Privacy-Dots.
5. **Kritische Ereignisse:** Eventlog-Abos, Autostart-Diffs, Sicherheitsstatus, WHEA.
6. **Release:** NSIS-Installer mit Dienst und Treiber-Option, Updater, CI, Signierung vorbereitet, Diagnosepaket, README für Freunde (DE/EN), Live Activities (Medien) als Feinschliff.

Beginne mit **Phase 1**. Zeig mir zuerst die geplante Ordnerstruktur und die Liste der Crates mit Begründung, bevor du Code schreibst.

---

## Nachträge (während Phase 2 festgelegt)

- **Verschieben & Andocken:** Die Insel lässt sich ziehen und rastet am nächsten Bildschirmrand
  ein. Oben und unten ist sie horizontal, links und rechts hochkant, im selben Midnight-Pill-Design.
  Sie wächst vom Rand weg. Die Position wird pro Monitor gespeichert, im Tray gibt es
  „Zurück nach oben“.
- **SSH:** Die aufgeklappte Insel zeigt laufende `ssh`-Sitzungen (grün, mit Laufzeit). Ein Klick
  holt das zugehörige Terminal nach vorn. Darunter stehen die Hosts aus `~/.ssh/config`
  (grau), ein Klick öffnet `ssh <host>` in Windows Terminal. In der kompakten Insel zeigt ein
  Zähler die aktiven Sitzungen.
- **Sensoren:** LibreHardwareMonitor deckt auch NVIDIA ab, ein eigenes NVML-Backend ist
  nicht nötig.

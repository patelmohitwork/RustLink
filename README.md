<div align="center">
  <img src="assets/logo.png" alt="RustLink Logo" width="96" />

  <h1>RustLink</h1>

  <p>
    <strong>A fast, low-memory, privacy-first Windows companion for Android — built with Rust &amp; native Kotlin.</strong><br />
    Messages, calls, notifications, photos, apps, screen control, file transfer, and a shared clipboard pool — <strong>100% local &amp; end-to-end encrypted</strong>.
  </p>

  <p>
    <a href="https://github.com/patelmohitwork/RustLink"><img alt="Rust" src="https://img.shields.io/badge/Rust-Edition_2024-F97316?style=flat-square&logo=rust&logoColor=white" /></a>
    <a href="https://github.com/patelmohitwork/RustLink"><img alt="Kotlin Android" src="https://img.shields.io/badge/Android-Kotlin_%7C_API_26--36-3DDC84?style=flat-square&logo=android&logoColor=white" /></a>
    <img alt="PC RAM" src="https://img.shields.io/badge/RAM-54_MB_active_%7C_30_MB_tray-22C55E?style=flat-square" />
    <img alt="Binary Size" src="https://img.shields.io/badge/EXE-13.2_MB_static-3B82F6?style=flat-square" />
    <img alt="Encryption" src="https://img.shields.io/badge/TLS_1.3-AES--256--GCM_%2B_DPAPI-0EA5E9?style=flat-square" />
    <a href="LICENSE"><img alt="License MIT" src="https://img.shields.io/badge/License-MIT-64748B?style=flat-square" /></a>
  </p>

  <p>
    <a href="https://rustlink.mohitpatel.work/"><strong>Website</strong></a> ·
    <a href="https://github.com/patelmohitwork/RustLink/releases/latest"><strong>Download</strong></a> ·
    <a href="#low-memory-benchmark">Benchmarks</a> ·
    <a href="#screenshots">Screenshots</a> ·
    <a href="#features">Features</a> ·
    <a href="#roadmap--what-still-needs-work">Roadmap</a> ·
    <a href="#security--encryption">Security</a>
  </p>
</div>

---

## Why RustLink?

Most desktop-to-phone suites rely on cloud accounts, heavy web/GPU runtimes, or background telemetry. **RustLink** talks directly between your PC and phone over **LAN → Wi-Fi → Tailscale → VPN** with certificate pinning, encrypted SQLite storage, and a tiny native `glow` desktop footprint.

| | RustLink | Typical Phone Suites |
| --- | :---: | :---: |
| **Account / Cloud Relay** | None — direct local / VPN | Usually required |
| **Encryption in Transit** | TLS 1.2/1.3 + SHA-256 Pinning | Varies |
| **Storage at Rest** | AES-256-GCM + Windows DPAPI / Android Keystore | Varies |
| **Foreground Memory (Task Manager)** | **~54 MB** (`Private WS`) | Often 150–400+ MB |
| **Background Tray Memory** | **~30 MB** (`Private WS`, drops lower when idle) | Often 100–250+ MB |
| **Release Executable** | **~13.2 MB** standalone static `.exe` | Usually 100+ MB |
| **Telemetry / Tracking** | **Zero** | Common |

---

## Low-Memory Benchmark

Measured on Windows 11 (x64) with a paired Android phone connected over encrypted TLS:

| Metric | Before (`wgpu`) | After (`glow` + Low-Mem) | Reduction |
| --- | ---: | ---: | ---: |
| **Task Manager Memory (Foreground)** | ~160 MB | **54.3 MB** (`Private WS`) | **~−66%** |
| **Task Manager Memory (Background Tray)** | — | **29.6 MB** (`Private WS`) | — |
| **Total Working Set (Foreground)** | 271.6 MB | **84.3 MB** | **−69%** |
| **Total Working Set (Background Tray)** | — | **42.2 MB** | — |
| **Private Commit Memory** | 560.8 MB | **94.9 MB** | **−83%** |
| **OS Threads** | 55 | **19** | **−65%** |
| **Release Executable Size** | 24.86 MB | **10.10 MB** | **−59%** |

**How it stays lean:**
- **`glow` (OpenGL) renderer** instead of `wgpu` — avoids loading 370+ MB of DX12/Vulkan/RayTracing shader compilers and dozens of driver threads.
- **Size-optimized LTO release profile** (`opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`).
- **Single thumbnail worker thread**, viewport culling (`is_rect_visible`), and a bounded **36-texture LRU cache** (`280 px` previews).
- **Automatic cache eviction & trimming** — releases textures when leaving image tabs or hiding to tray, plus periodic `K32EmptyWorkingSet` trimming while idle.
- **Bounded Tokio runtime & SQLite** — `2` worker threads, `4` max blocking threads, `1 MB` stacks, `1 MB` SQLite cache (`mmap_size = 0`).
- **Integrated GPU preference** (`NvOptimusEnablement = 0`, `AmdPowerXpressRequestHighPerformance = 0`).

---

## Screenshots

| Messages (Dark) | Calls & Dialer |
| :---: | :---: |
| ![Messages Dark](docs/screenshots/01_messages_dark.png) | ![Calls](docs/screenshots/03_calls.png) |

| Photos (Preview Grid + Sort) | Apps & Remote Screen |
| :---: | :---: |
| ![Photos](docs/screenshots/04_photos_gallery.png) | ![Apps](docs/screenshots/06_apps.png) |

| Contacts | Messages (Light Theme) |
| :---: | :---: |
| ![Contacts](docs/screenshots/08_contacts.png) | ![Messages Light](docs/screenshots/23_messages_light_theme.png) |

<sub>Screenshots above are rendered with built-in sample data via <code>--capture-dir</code>.</sub>

---

## Architecture

```mermaid
flowchart LR
    subgraph PC["Windows PC (Rust · egui/glow)"]
        UI["Desktop UI & Tray<br/>(WM_CLIPBOARDUPDATE)"]
        SRV["Axum HTTPS / WSS<br/>(TLS 1.3 · Port 37842)"]
        DB["Encrypted SQLite WAL<br/>(AES-256-GCM + DPAPI)"]
        BT["Bluetooth RFCOMM<br/>IP Discovery"]
        ADB["Wireless MediaProjection Cast<br/>& Optional ADB Input"]
        UI <--> SRV
        UI <--> DB
        UI <--> ADB
        UI <--> BT
    end

    subgraph NET["Direct Encrypted Link"]
        LINK["LAN → Wi-Fi → Tailscale → VPN<br/>SHA-256 Cert Pinning"]
    end

    subgraph PHONE["Android Companion (Kotlin · API 26–36)"]
        SVC["RustLinkSyncService<br/>(Foreground Data Sync)"]
        NLS["NotificationListener<br/>(Quick Reply & SMS)"]
        TRIG["Zero-App-Open Triggers<br/>(Notification · QS Tile · Send to PC)"]
        QR["CameraX + Offline<br/>ML Kit QR Scanner"]
        KS["Android Keystore<br/>(AES-256-GCM)"]
        SVC <--> KS
        NLS <--> SVC
        TRIG --> SVC
        QR --> SVC
    end

    SRV <--> LINK <--> SVC
    BT -. IP change .-> SVC
```

---

## Features

### Windows Desktop App (`src/`)
- **Device Rail & System Tray:** Live battery, Wi-Fi, and Bluetooth status, explicit offline warning banner with **Refresh connection**, quick toggles (**Do Not Disturb**, **Ring/Vibrate/Silent**, **Audio player**), `Send file` / `Pair device`, instant media-session sync with interactive seek scrubber (`−10s` / `+10s`), and mirrored Notifications feed with quick reply, pin, dismiss, and per-app mute.
- **Messages (`Ctrl+1`):** Split-pane SMS threads, auto mark-as-read on open (persists across reconnects & dismisses matching Android alerts), attachments, labeled **Call** / **Info** / **+ New** actions, full-color emoji picker & rendering, Indic script support (`Nirmala.ttc`), contact info drawer, search, and pin/mute/delete.
- **Calls (`Ctrl+2`):** Filterable call history (`All / Missed / Incoming / Outgoing`), flush dialer keypad with contact matching, live **Answer / Decline**, **Mute ringer / mic**, and **To PC / To phone** Bluetooth Hands-Free (`HFP`/`SCO`) call routing with Android 12–15 caller ID (`PHONE_STATE` receiver).
- **Photos (`Ctrl+3`):** Aspect-preserved lazy preview grid (no stretching, full-res lightbox on click), real capture-date sorting (`Recent → Oldest`, `Oldest → Recent`, `Name A → Z / Z → A`, `Largest / Smallest`), drag-and-drop import/send, labeled lightbox actions (**Favorite**, **Save**, **Send**, **Delete**), rotate, zoom, and copy.
- **Apps & Wireless Screen Cast (`Ctrl+4` / `Ctrl+P`):** Synced app list with real icons and sorting, app launch, and a floating **Control screen** window powered by user-consented **wireless `MediaProjection` (~30 fps, no USB/ADB or PNG fallback)** with optional Android `AccessibilityService` remote touch/navigation, explicit **`Stopped` / `Requesting` / `Live` / `Paused` / `Error`** states, per-request ID cancellation (closing cancels pending prompts and rejects late connections), and side volume/power + bottom Recents/Home/Back pills.
- **Contacts (`Ctrl+5`):** A–Z synced directory, favorites filter, sorting (`Favorites first`, `Name A → Z / Z → A`), quick call and message actions.
- **Ring PC:** Dedicated `ring_pc` event wakes RustLink from the tray, plays a looping native Windows alert WAV (`winmm.dll`), shows a toast, and opens a pulsing **Ringing this PC** overlay with **Stop ringing**.
- **Resumable Indexed Chunked File Transfer (`Ctrl+H`) & Share Shortcut (`v0.4.0`):** `16 MiB` default chunked uploads (`32 MiB` ceiling, 4× fewer round-trips) staged in a hidden temp folder (`.rustlink_chunks\<transfer_id>\`, `FILE_ATTRIBUTE_HIDDEN`) with per-chunk index, `total_chunks`, byte-size, and `X-Chunk-SHA256` verification, out-of-order resume, `64 KiB` streaming assembly and SHA-256 (zero full-file RAM spike), automatic cleanup, HTTP `Range` (`206`) downloads, Pause/Resume/Cancel, collision-safe staging, drag-and-drop, and per-user **Share with RustLink** context-menu / `SendTo` shortcut.
- **Live Notification Progress Bars (`v0.4.0`):** Native Windows Toast `<progress>` bars updated silently in place via `NotificationData` (`Tag`/`Group`, FIFO worker thread) plus a low-importance Android transfer notification channel (`rustlink_transfers`) with inline **Pause / Resume** and **Cancel** buttons.
- **Guest "Web Send" Link & Remote Phone File Browser (`v0.4.0`):** Ephemeral local HTTP upload/share server (`port+1`) with 24-hex CSPRNG token, QR code, expiry (`15/30/60 min`), and `250 MB` cap for guests without the app; remote `MediaStore` browser (`Downloads`, `DCIM`, `Pictures`, `Documents`, `Music`) with Download/Delete actions.
- **One-Click Screenshot, Phone-as-Scanner & PC → Phone Text (`v0.4.0`):** Capture phone screenshots via Android 11+ `AccessibilityService.takeScreenshot()` (`Shot`, tray menu, or `Ctrl+Shift+S`); scan barcodes/QR directly to the PC clipboard or documents to crisp PDF/PNG via `ScannerActivity`; send text from **Control screen** as a heads-up Android notification (`rustlink_pc_text`, tap copies to clipboard).
- **Encrypted Backup Wizard, Camera Roll Auto-Backup & USB Direct Mode (`v0.4.0`):** AES-256-GCM `.rlbak` backups (optional passphrase or DPAPI Vault key) with portable `contacts.vcf`/`messages.json`/`messages.csv`/`calls.csv`/`apps.csv` exports and preview-before-restore; automatic Wi-Fi Camera Roll backup; automatic `adb reverse` USB Direct probing (`127.0.0.1` first).
- **Call Controls, Fast Streaming Uploads & Android 15 Caller ID (`v0.4.5`):** Wired PC **Answer / Decline**, **Mute ringer / mic**, and **To PC / To phone** Bluetooth Hands-Free (`HFP`/`SCO`) call routing end-to-end with `MODIFY_AUDIO_SETTINGS`, real state sync, and honest failure alerts; added `PHONE_STATE` `BroadcastReceiver` so incoming caller numbers appear on Android 12–15; sped up file transfer initiation & throughput (`TCP_NODELAY`, off-thread SHA-256 hashing, disabled bulk upload ping timer, `8 MiB` Wi-Fi / `16 MiB` USB chunks, and `256 KiB` live streaming progress ticking every `150 ms`).
- **Native WinRT Toasts, Health Panel, Chunk GC, 2× Parallel Uploads & CI Installer (`v0.4.4`):** Native WinRT Toast API (`windows 0.62.2`, zero PowerShell spawn, interactive **Copy OTP** button), clickable **Health & phone permissions** modal (`Send prompt to phone`, `Copy diagnostics`), hourly stale chunk GC (>48h dirs / >1h `.tmp`), encrypted persistent Android upload queue, **2× parallel `16 MiB` chunk uploads**, Android JUnit tests, uniform `34 px` Settings buttons, and automated Inno Setup `Setup-x64.exe` CI builds.
- **Notification Deduplication DB & `PackageInstaller.Session` OTA (`v0.4.3`):** Privacy-safe SHA-256 deduplication tables on both PC (`notification_seen`) and Android (`rustlink_notif_dedupe.db`) suppress repeated alerts across reconnects/dismissals while allowing content updates; Android OTA updates now stream directly through `PackageInstaller.Session` with explicit failure feedback instead of stalling on ColorOS 16.
- **Structured `hello` Permission & Bluetooth Reporting (`v0.4.2`):** Android reports exact `bluetooth_state` (`ready`/`no_permission`/`bt_off`/`not_paired`/`no_mac`) and 12 permission flags on connect, Bluetooth state changes, and resume so PC shows accurate diagnostics instead of generic warnings.
- **Notification Replies, Windows Toast Health & UI Polish (`v0.4.0`):** Expanded Android quick-reply extraction (`WearableExtender`, `sbn.key`), automatic Windows `AppUserModelId\RustLink` registration with live toast-disabled warnings and test button, UTF-16LE `-EncodedCommand` toast delivery with tray balloon fallback, and consistent alignment across all 23 screens.
- **Full-Color Emoji, Multilingual Text & Accessible UI (`v0.3.1`):** Native `epaint` `color_fonts` (`COLR`/`CPAL`) with Windows `seguiemj.ttf`, `seguisym.ttf`, and `Nirmala.ttc` (Devanagari/Hindi, Gujarati, Tamil, etc.) across all text families; larger WCAG AA-contrast typography, labeled primary actions, `accesskit` accessibility names, responsive `980px+` layouts, and actionable empty/offline states.
- **PC Remote & Smart OTP (`v0.3.0`):** Local OTP / 2FA code detection inside incoming SMS/notifications with 1-click **Copy** toast and 45s clipboard auto-clear; **PC Remote** controls from Android (Play/Pause, Prev/Next, Vol −/Mute/+, Slide ←/→, Lock PC, and confirmed Sleep PC) gated by PC Settings toggles and audit logs.
- **Background Mode & Settings (`Ctrl+,`):** Single-instance mutex (`Local\RustLinkSingleInstance`), optional Windows startup toggle (**off by default**), Light / Dark / System themes, wallpaper tint, banner privacy modes, My Devices & Security view, and single-line Features tabs with `|` dividers.

### Shared Clipboard Pool (PC ↔ Android)
- **Single timestamped pool** (`text`, `ts_ms`, `source`) with echo prevention, consecutive-entry deduping, and encrypted history on PC.
- **PC → Phone (instant, even in tray):** `WM_CLIPBOARDUPDATE` listener in `tray.rs` syncs Windows copies live even while hidden in the system tray.
- **PC-first on initial connect:** Seeds the pool on first connect per device; subsequent reconnects only push if the PC clipboard actually changed so newer phone items are never overwritten.
- **Phone → PC (without opening RustLink):**
  - **Send to PC** in Android's text-selection menu (`ACTION_PROCESS_TEXT`) right beside **Copy** — copies to both clipboards without opening the app.
  - **Send clipboard** button directly on the persistent RustLink notification (transparent, task-isolated helper finishes immediately).
  - **Send clipboard** Quick Settings tile (`ClipboardTileService`) for one-tap pushing from any app.
  - **Auto-sync on open & offline queue:** Anything copied normally syncs automatically when opening RustLink; offline pushes queue safely and flush automatically on reconnect.
- **PC Pool Modal:** Click the top-bar clipboard icon to inspect the 20-item encrypted pool history with `PC` / `Phone` badges, **Auto sync** toggle, **Push PC clipboard**, **Copy**, and **Send**.

### Android Companion App (`android/`)
Native Kotlin + ViewBinding (`work.mohitpatel.rustlink`, `minSdk 26`, `targetSdk 35`, `compileSdk 36`, **~23 MB** R8-minified APK with bundled offline ML Kit model):
- **5 Screens:** **Devices**, **Share & Clipboard**, **Permissions** (14 live rows + `Grant all missing`), **Pair with PC** (**CameraX `1.4.1` + bundled offline Google ML Kit Barcode Scanning `17.3.0`** with autofocus, tap-to-focus, Start/Stop toggle, and gallery QR scan), and **Mobile Settings** (Light / Dark / System, boot start, Wi-Fi-only media, vibrate on ring, unpair).
- **Deep Android Integration:** Persistent `RustLinkSyncService` (`stopWithTask="false"`, auto-restart after updates), `RustLinkNotificationListener` (Android 15 redacted SMS enrichment via `READ_SMS` + `READ_CONTACTS`, quick reply, notification dismiss on PC read), multi-file `Share with RustLink` (`ACTION_SEND` / `ACTION_SEND_MULTIPLE`), `MediaStore.Downloads` saves to `Downloads/RustLink/`, and HEIC/JPEG/PNG/WebP photo previews with `DATE_TAKEN` timestamps.

---

## Quick Start

### 1. Build & Run on Windows
**Prerequisites:** Rust stable (`edition 2024`, 1.95+), Windows 10/11 SDK.  
**Optional:** `adb` (USB/wireless phone control) and `ffmpeg` (H.264 screen streaming where supported).

```powershell
# Run unit tests (38 Rust tests)
cargo test

# Build optimized low-memory release binary (~13.5 MB static CRT)
cargo build --release

# Run normally or silently in the system tray
.\target\release\rustlink.exe
.\target\release\rustlink.exe --background
```

Generate clean sample-data UI screenshots without touching your real database:
```powershell
.\target\release\rustlink.exe --capture-dir .\docs\screenshots_tmp
```

### 2. Build the Android Companion
**Prerequisites:** Android SDK (`compileSdk 36`, `targetSdk 35`), JDK 17+, Gradle 9.x. Create `android/local.properties` with your `sdk.dir`.

```powershell
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio1\jbr"
gradle -p .\android assembleRelease --no-daemon
# APK: android\app\build\outputs\apk\release\app-release.apk
```

### 3. Pair Your Devices
1. Open **RustLink** on Windows → click **Pair device** to show the multi-endpoint QR code (`LAN → Wi-Fi → Tailscale → VPN` + Bluetooth MAC).
2. Open **RustLink** on Android → tap the QR icon → scan the code (or pick a QR screenshot / enter IP & PIN manually).
3. Grant the permissions you want in the **Permissions** tab (Notifications, SMS, Calls, Photos, Nearby Devices, Unrestricted Battery).
4. *(Optional)* Add the **Send clipboard** Quick Settings tile in Android's shade for one-tap phone → PC clipboard sync.

---

## Roadmap — What Still Needs Work

This project is actively evolving. Here is the honest checklist of known gaps and planned work:

### High Priority
- [x] **GitHub Actions CI & Releases:** Automated builds for `rustlink.exe`, `RustLink-windows-x64.zip`, universal APK (`work.mohitpatel.rustlink`), and `SHA256SUMS.txt` on every `v*` tag.
- [x] **Verified In-App OTA Updates (PC & Android):** Checks GitHub Releases API on startup / on demand, downloads updates over HTTPS, verifies the release asset's SHA-256 `digest` before installing, and launches the detached Windows self-updater or Android Package Installer.
- [x] **Bluetooth RFCOMM IP-Change Fix (Android 12–16):** Removed unguarded `cancelDiscovery()` (`BLUETOOTH_SCAN` requirement) so bonded devices reconnect over RFCOMM with only `BLUETOOTH_CONNECT`.
- [x] **Clean Sample Screenshots:** `--capture-dir` binds an ephemeral free port (`0`) so captures never show `"Port already in use"` toasts.
- [x] **Clipboard Pool & Updater Unit Tests:** Added Rust tests for consecutive dedupe, 20-item capping, echo/stale-overwrite suppression, semver comparison, and SHA-256 digest parsing/verification.
- [x] **Android Shared Clipboard Pool History:** Displays recent encrypted pool items (`PC` / `Phone` badges, tap to copy) inside **Share & Clipboard**.
- [x] **Resumable Indexed Chunked File Transfers + Live Notification Progress Bars (`v0.4.0`):** `16 MiB` chunks staged in hidden `.rustlink_chunks\<transfer_id>\` (`FILE_ATTRIBUTE_HIDDEN`) with per-chunk index/size/SHA-256 verification, streaming `64 KiB` SHA-256 & assembly, plus live Windows Toast `<progress>` bars and Android progress notifications with Pause/Resume/Cancel.
- [x] **Guest Web Send, Remote File Browser, Phone-as-Scanner, Encrypted Backup, Camera Roll Auto-Backup, Screenshot & USB Direct (`v0.4.0`):** All implemented and verified locally, along with notification reply fixes, Windows toast diagnostics, and `packaging/` manifests (`rustlink.iss`, Scoop, `winget`).
- [x] **True 30 fps Wireless Screen Cast on ColorOS 16+ (`v0.3.1`):** User-authorized `MediaProjection` casting over pinned `/ws/screen` with optional `AccessibilityService` touch, explicit state machine, and request-ID cancel propagation (PNG fallback removed).
- [x] **Instant Media Sync, Seek & Full-Color Emoji / Indic Text (`v0.3.1`):** Real-time `MediaSession` callbacks with interactive seek bar, `epaint` `color_fonts` (`seguiemj.ttf`, `seguisym.ttf`, `Nirmala.ttc`), larger contrast-checked UI, and labeled primary actions.
- [ ] **Android Release Signing Guide:** Document custom release keystore setup cleanly (without committing secrets) and add repeatable APK versioning.
- [ ] **Large-File (100 MB–2 GB) Field Benchmark:** Run real multi-hundred-MB and 2 GB PC↔phone transfer stress benchmarks across Wi-Fi and Tailscale.

### Desktop (Windows)
- [x] **Native Windows Toast API (`v0.4.4`):** Replaced PowerShell-invoked toast notifications with direct WinRT (`windows 0.62.2`) calls for instant zero-spawn alerts, interactive **Copy OTP** button, and smoother `<progress>` bar updates.
- [ ] **Installer & Package Managers:** Inno Setup script (`packaging/rustlink.iss`), Scoop manifest, and `winget` manifests are drafted in `packaging/` — still needs code signing, compiled `.exe` installer release asset, and submission to Scoop/winget repos.
- [ ] **Multi-Device Switching Polish:** Support viewing/switching between multiple paired phones cleanly with per-device settings and connection history.
- [x] **Call Controls, Android 15 Caller ID & Fast Streaming Uploads (`v0.4.5`):** Wired **Answer / Decline**, **Mute ringer / mic** (`MODIFY_AUDIO_SETTINGS`), and **To PC / To phone** Bluetooth HFP/SCO routing (10/10 verified on Android 15 emulator; live voice confirmation on Windows Hands-Free HF Audio pending); added `TCP_NODELAY`, off-thread SHA-256, `8 MiB` Wi-Fi / `16 MiB` USB chunks, and `256 KiB` live streaming progress (30–40 MB/s on 5 GHz Wi-Fi 6).
- [ ] **Modern Windows 11 Share Sheet:** Package an optional signed MSIX sparse package so **Share with RustLink** appears directly in the modern Windows 11 Share flyout (not just **Show more options** / **Send to**).

### Android Companion
- [ ] **Zero-Tap Clipboard Option (Optional IME Companion):** Explore an optional standalone `InputMethodService` / keyboard companion for users who want zero-tap phone → PC clipboard sync without root or replacing Gboard via workarounds.
- [ ] **Bluetooth IP-Change Sync Hardening:** Test and refine automatic RFCOMM IP updates across more OEM ROMs (Pixel, Samsung One UI, Xiaomi HyperOS, OnePlus ColorOS).
- [ ] **Default-SMS Option (Optional):** Evaluate optional default-SMS role support if users want full `content://sms` `read=1` sync (currently only cancels mirrored notification on PC read).
- [ ] **Android Automated Tests:** Add unit tests for `PairingPayload`, `EndpointProber`, clipboard timestamp conflict handling, and `SecureStore` serialization.

### Platforms & Docs
- [ ] **iOS Companion App:** Desktop schema/UI has iOS readiness placeholders, but no native iOS companion exists yet.
- [ ] **Linux & macOS Desktop Support:** Audit and implement non-Windows stubs for system tray, `WM_CLIPBOARDUPDATE` equivalent, startup registration, Share integration, and Bluetooth discovery.
- [ ] **Troubleshooting & Architecture Docs:** Expand `docs/` with Tailscale setup, firewall rules, ColorOS battery optimization checklist, and protocol specification (`docs/PROTOCOL.md`).

---

## Security & Encryption
- **Transport (HTTPS/WSS, TLS 1.2/1.3):** Self-signed ECDSA P-256 certificate (`rcgen`) served over `tokio-rustls` + `hyper-util`; private key encrypted at rest (`server_key.enc`). Android pins the leaf certificate SHA-256 fingerprint using constant-time `MessageDigest.isEqual`.
- **Encryption at Rest:** SQLite WAL encrypted per-column with **AES-256-GCM** (`v1:` envelope, random 96-bit nonce). PC master key wrapped with **Windows DPAPI** (`vault.key.dpapi`). Android stores tokens, transfers, and clipboard state with **Android Keystore AES-256-GCM** (`allowBackup="false"`).
- **Auth & Abuse Protection:** CSPRNG bearer tokens hashed with SHA-256 and compared in constant time (`subtle::ConstantTimeEq`) in Axum middleware *before* multipart/WS extractors. Pairing PINs are one-time, expire in 5 minutes (`410 Gone`), and rate-limit per IP (`429 Too Many Requests`).
- **File Safety:** Canonical path confinement inside the transfer folder, basename sanitization, SHA-256 verification (`X-File-SHA256`), and strict response headers (`X-Content-Type-Options: nosniff`).

## Known OS Limitations
- **Android 10–16 Background Clipboard Privacy:** Android's `ClipboardService` (`op=29`) blocks normal apps (including foreground services) from reading the clipboard while another app is in focus. Only the focused window, the active default keyboard (IME), or a preinstalled privileged system app can read silently in the background. RustLink works cleanly within Android's rules via **Send to PC**, the notification **Send clipboard** button, the **Quick Settings tile**, and automatic sync on app open.
- **ColorOS 16+ (Oppo / OnePlus / Realme Android 16):** `/system/bin/screenrecord` is blocked under `adb shell` SELinux. RustLink removes PNG polling fallback and uses encrypted wireless **`MediaProjection` screen casting** (~30 fps, no USB/ADB required) with optional `AccessibilityService` remote touch.
- **Non-default SMS `read=1`:** Android restricts `content://sms` write access to the default SMS app; opening a thread on PC persists read state on PC and clears the mirrored Android notification.

## Project Layout
```text
src/
  main.rs           # Entry point, launch args, Tokio config, glow options, iGPU hints
  adb.rs            # ADB discovery, H.264 + PNG screen stream, input worker
  backup.rs         # Local AES-256-GCM .rlbak backup & portable VCF/JSON/CSV exports
  bt_discovery.rs   # Win32 Bluetooth RFCOMM SDP responder for IP updates
  crypto.rs         # DPAPI master key, AES-256-GCM vault, TLS identity & rotation
  db.rs             # Encrypted SQLite WAL storage (1 MB cache)
  guest_share.rs    # Ephemeral token-gated Guest Web Send HTTP server (port+1)
  network.rs        # Multi-endpoint IP classification & hybrid QR payload
  platform.rs       # Windows Startup, Share shortcut, Toast progress, PlaySound, hidden attrs, WS trim
  server.rs         # Axum HTTPS/WSS companion API, indexed chunk store & auth middleware
  settings.rs       # Persisted settings.json
  state.rs          # Domain types, clipboard pool state & sort enums
  theme.rs          # Obsidian palette, typography, uniform 34px controls
  tray.rs           # Win32 system tray, single-instance mutex, WM_CLIPBOARDUPDATE
  ui/               # Messages, Calls, Photos, Apps, Contacts, Settings, Pairing, Control, Pool
android/            # Native Kotlin + ViewBinding companion (CameraX + ML Kit + Scanner + QS Tile + PROCESS_TEXT)
packaging/          # Inno Setup script, Scoop manifest, winget manifests, portable install scripts
assets/             # App logo, icon resource, bundled OFL fonts
docs/screenshots/   # Sample-data UI showcase screenshots
```

## Contributing
Issues, pull requests, and real-device test reports (especially across different Android OEM ROMs) are welcome! Pick any checkbox from the [Roadmap](#roadmap--what-still-needs-work) above and open a PR against `main`.

## License
Released under the [MIT License](LICENSE).

# RustLink

<p align="center">
  <img src="assets/logo.png" alt="RustLink Logo" width="88" />
</p>

<p align="center">
  <strong>A lightweight, privacy-first, encrypted Windows companion app inspired by Phone Link — built in Rust + native Kotlin/Android.</strong>
</p>

<p align="center">
  <img alt="PC Memory" src="https://img.shields.io/badge/PC_RAM-54_MB_active_%7C_30_MB_tray-22C55E" />
  <img alt="Binary Size" src="https://img.shields.io/badge/Windows_EXE-10.1_MB-ACC7FF" />
  <img alt="Encryption" src="https://img.shields.io/badge/Security-TLS_1.3_%2B_AES--256--GCM_%2B_DPAPI-0059BA" />
  <img alt="License" src="https://img.shields.io/badge/License-MIT-blue" />
</p>

RustLink keeps **all synced data strictly local** between your PC and Android phone over LAN, Wi-Fi, Tailscale, or VPN — no cloud relay, no telemetry, no account required.

---

## Low-Memory Benchmark (Windows)

Measured on Windows 11 (x64) with a paired Android phone connected over encrypted TLS:

| Metric | Before (`wgpu`) | After (`glow` + Low-Mem) | Reduction |
| --- | ---: | ---: | ---: |
| **Task Manager Memory (Foreground)** | ~160 MB | **54.3 MB** (`Private Working Set`) | **~−66%** |
| **Task Manager Memory (Background Tray)** | — | **29.6 MB** (`Private Working Set`) | — |
| **Total Working Set (Foreground)** | 271.6 MB | **84.3 MB** | **−69%** |
| **Total Working Set (Background Tray)** | — | **42.2 MB** | — |
| **Private Commit Memory** | 560.8 MB | **94.9 MB** | **−83%** |
| **OS Threads** | 55 | **19** | **−65%** |
| **Release Executable Size** | 24.86 MB | **10.10 MB** | **−59%** |

How it stays lean:
- **`glow` (OpenGL) renderer** instead of `wgpu` (avoids loading 370+ MB of DX12/Vulkan/RayTracing shader compilers and dozens of driver threads)
- **Size-optimized LTO release profile** (`opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`)
- **Single background thumbnail worker**, viewport culling (`is_rect_visible`), and bounded **36-texture LRU cache** (`280 px` previews)
- **Automatic texture release** when switching tabs or minimizing to the system tray + periodic `K32EmptyWorkingSet` trimming while hidden
- **Bounded Tokio runtime** (`2` workers, `4` max blocking threads, `1 MB` stacks) and **1 MB SQLite cache** (`mmap_size = 0`)
- **Hybrid GPU hint** (`NvOptimusEnablement = 0`, `AmdPowerXpressRequestHighPerformance = 0`) to prefer integrated graphics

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

*(All screenshots above use built-in sample data via `--capture-dir`.)*

---

## Key Features

### Windows Desktop App (`src/`)
- **TopNavShell + Left Device Rail:** Live battery/Wi-Fi/Bluetooth status, quick toggles (**Do Not Disturb**, **Ring/Vibrate/Silent**, **Audio player**), `Send file` / `Pair device`, manual **Refresh connection** button (visible only when disconnected), inline media player, and mirrored Notifications feed with quick reply, pin, dismiss, and per-app mute.
- **Persistent System Tray Mode:** Keeps sync and alerts running in the background until PC shutdown, single-instance guard (`Local\RustLinkSingleInstance`), optional Windows Startup toggle (`HKCU\...\Run\RustLink`, **off by default**), and `WM_QUERYENDSESSION` handling.
- **Messages (`Ctrl+1`):** Split-pane SMS threads, auto mark-as-read on open (synced across reconnects + cancels matching Android notifications), attachments, emoji tray, contact info drawer, search, and pin/mute/delete.
- **Calls (`Ctrl+2`):** Call history filters (`All / Missed / Incoming / Outgoing`), flush dialer keypad with contact matching, active-call overlay, and real Android dial handoff.
- **Photos (`Ctrl+3`):** Fast aspect-preserved preview grid (no stretching, lazy full-res lightbox on click), real capture-date sorting (`Recent → Oldest`, `Oldest → Recent`, `Name A → Z`, `Name Z → A`, `Largest / Smallest`), drag-and-drop import/send, rotate, zoom, copy, save, and delete confirmation.
- **Apps & Phone Control (`Ctrl+4` / `Ctrl+P`):** Full synced app list with real icons and sorting (`Name A → Z / Z → A / Package`), ADB launch, plus a separate floating **Control screen** window (side volume/power pills, bottom Recents/Home/Back bar, H.264 via `screenrecord` + `ffmpeg` where supported, automatic fast PNG fallback with watchdog on ColorOS 16+).
- **Contacts (`Ctrl+5`):** Full A–Z directory sync, favorites filter, sorting (`Favorites first`, `Name A → Z / Z → A`), quick call and message actions.
- **Ring PC:** Dedicated `ring_pc` WebSocket event wakes RustLink from the tray, plays a looping native Windows alert WAV (`winmm.dll`), shows a toast, and pops a pulsing **Ringing this PC** overlay with **Stop ringing**.
- **Bidirectional File Transfer (`Ctrl+H`) & Share Shortcut:** Collision-safe staging, SHA-256 verification, drag-and-drop, and per-user **Share with RustLink** Windows context-menu / `SendTo` shortcut.
- **Synced Clipboard:** Auto-sync toggle with PC-first priority on connect and echo prevention.
- **Bluetooth RFCOMM IP Discovery:** SDP responder (`RustLink IP Sync`) advertises the PC's current IP over Bluetooth when networks change.
- **Full Settings (`Ctrl+,`):** General, Background & Startup, Theme (**Light / Dark / System**), Wallpaper tint, Badges & Banner previews, My Devices & Security controls, single-line Features tabs with `|` dividers, Help, and About.

### Android Companion App (`android/`)
Native Kotlin + ViewBinding companion (`io.rustlink.companion`, `minSdk 26`, `targetSdk 35`, `compileSdk 36`, **~24 MB** R8-minified release APK including bundled offline ML Kit model):
- **5 Views:** **Devices** (hero PC card, `Send file`, `Ring PC`, conditional `Refresh connection` button when disconnected, quick controls, multi-PC switcher), **Share** (clipboard + **Auto sync clipboard** switch, file/photo/URL upload, transfer log), **Permissions** (14 individual live permission rows with `Grant all missing` batch button & App Info shortcut), **Pair with PC** (**CameraX `1.4.1` + bundled offline Google ML Kit Barcode Scanning `17.3.0`** with autofocus, tap-to-focus, Start/Stop toggle, and gallery image QR scan), and **Mobile Settings** (boot start, Wi-Fi-only media, vibrate on ring, **White / Black / System** theme, unpair).
- **Android Integration:** `RustLinkSyncService` foreground service (`stopWithTask="false"`, `MY_PACKAGE_REPLACED` restart), `RustLinkNotificationListener` (Android 15 redacted SMS enrichment via `READ_SMS` + `READ_CONTACTS`, quick-reply, notification cancel on PC read), `Share with RustLink` multi-file `ACTION_SEND` / `ACTION_SEND_MULTIPLE` target, public `Downloads/RustLink/` saves via `MediaStore.Downloads`, HEIC/JPEG/PNG/WebP thumbnail preview upload with `DATE_TAKEN` timestamps.

---

## Security & Encryption
- **Transport (HTTPS/WSS, TLS 1.2/1.3):** Self-signed ECDSA P-256 cert (`rcgen`) served over `tokio-rustls` + `hyper-util`. Private key encrypted at rest (`server_key.enc`). Android pins against the leaf certificate's SHA-256 fingerprint using constant-time `MessageDigest.isEqual`.
- **Storage at Rest:** SQLite WAL encrypted per-column with **AES-256-GCM** (`v1:` envelope, random 96-bit nonce). Master key wrapped with **Windows DPAPI** (`vault.key.dpapi`). Android stores tokens/transfers encrypted via **Android Keystore AES-256-GCM** (`allowBackup="false"`).
- **Auth & Abuse Controls:** CSPRNG bearer tokens hashed with SHA-256 and checked in constant time (`subtle::ConstantTimeEq`) in Axum middleware *before* multipart/WS extractors. Pairing PINs are one-time, expire in 5 minutes (`410 Gone`), and rate-limit per IP (`429 Too Many Requests`).
- **Multi-Endpoint QR Priority:** `LAN → Wi-Fi → Tailscale → VPN → Other`, with Bluetooth RFCOMM fallback when PC IPs change.
- **File Safety:** Canonical path confinement inside the transfer folder, basename sanitization, SHA-256 digests (`X-File-SHA256`), and strict security response headers.
- **Privacy Note on SMS Read Sync:** Android prevents non-default SMS apps from writing `content://sms` (`read=1`). Opening a thread on PC marks it read permanently on PC (until a newer message arrives) and dismisses the mirrored notification on the phone, while Google Messages' own OS badge requires opening it on the phone.

---

## Build, Test & Run

### Windows PC
Prerequisites: Rust toolchain (edition 2024 / stable 1.95+), Windows 10/11 SDK. Optional: `adb` (USB/wireless phone control) and `ffmpeg` (H.264 screen streaming where supported).

```powershell
# Run unit tests (15 tests)
cargo test

# Build optimized low-memory release binary (target\release\rustlink.exe)
cargo build --release

# Run normally or minimized to the system tray
.\target\release\rustlink.exe
.\target\release\rustlink.exe --background
```

Generate clean sample-data UI screenshots (does not touch your real DB):
```powershell
.\target\release\rustlink.exe --capture-dir .\docs\screenshots_tmp
```

### Android Companion
Prerequisites: Android SDK (`compileSdk 36`, `targetSdk 35`), JDK 17+, Gradle 9.x. Create `android/local.properties` pointing to your `sdk.dir`.

```powershell
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio1\jbr"
gradle -p .\android assembleRelease --no-daemon
# Output: android\app\build\outputs\apk\release\app-release.apk
```

*(Distribute built `rustlink.exe` and `app-release.apk` via **GitHub Releases** rather than committing binaries to Git.)*

---

## Project Layout
```text
src/
  main.rs           # Entry point, launch args, Tokio config, glow options, iGPU hints
  adb.rs            # ADB device discovery, H.264 + PNG screen stream, input worker
  bt_discovery.rs   # Win32 Bluetooth RFCOMM SDP responder for IP updates
  crypto.rs         # DPAPI master key, AES-256-GCM vault, TLS identity & rotation
  db.rs             # Encrypted SQLite WAL storage (1 MB cache)
  network.rs        # Multi-endpoint IP classification & hybrid QR payload
  platform.rs       # Windows Startup, Share shortcut, Toast, PlaySound, working-set trim
  server.rs         # Axum HTTPS/WSS companion API + auth middleware
  settings.rs       # Persisted settings.json
  state.rs          # Domain types & sort enums
  theme.rs          # RustLink Obsidian palette, typography, uniform 32px controls
  tray.rs           # Win32 system tray & single-instance mutex
  ui/               # Messages, Calls, Photos, Apps, Contacts, Settings, Pairing, Control window
android/            # Native Kotlin + ViewBinding companion (CameraX + ML Kit QR)
assets/             # App logo, icon resource, bundled OFL fonts
```

## Known Limitations
- **ColorOS 16+ (Oppo / OnePlus / Realme Android 16):** `/system/bin/screenrecord` is restricted under `adb shell` SELinux, so Control screen automatically falls back to fast PNG streaming (~2–3 fps) instead of 30–60 fps H.264.
- **Classic Bluetooth HFP audio routing:** Calls are initiated/ended natively on the phone; PC microphone/speaker routing over HFP is not yet implemented.
- **Windows 11 Share flyout:** Classic Explorer `Share with RustLink` appears under **Show more options** / **Send to**; the modern UWP Share sheet requires a signed MSIX sparse package.

## License
[MIT](LICENSE)

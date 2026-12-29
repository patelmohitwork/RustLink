RustLink v0.3.0 for Windows (x64)
===================================

OPTION 1 — Portable (zero setup)
  Run rustlink.exe directly from this folder.
  All fonts, icons, SQLite, and the C runtime are self-contained (zero extra DLLs).
  Uses OpenGL (glow) on GPUs with OpenGL 2.0+ (~54 MB RAM) and automatically falls back
  to built-in Direct3D 12 (wgpu/WARP) on Hyper-V VMs, RDP, or Basic Display Adapters.

OPTION 2 — Install per-user (no administrator needed)
  Double-click Install-RustLink.cmd.
  - Installs to %LOCALAPPDATA%\Programs\RustLink
  - Creates Desktop & Start Menu shortcuts
  - Adds RustLink to Windows "Installed apps" with Uninstall-RustLink.cmd

FIRST-LAUNCH NOTES
  - Unsigned open-source build: if Windows SmartScreen says "Windows protected your PC",
    click "More info" -> "Run anyway".
  - Windows Firewall: click "Allow" on Private networks so your phone can connect on port 37842
    over LAN, Wi-Fi, Tailscale, or VPN.
  - Android companion: install RustLink-v0.3.0-android-universal.apk (Android 8.0 - 16,
    arm64-v8a / armeabi-v7a / x86 / x86_64). Allow "Install unknown apps" when prompted.
    If Play Protect warns about an unknown developer, tap "More details" -> "Install anyway".
  - In-app updates: Settings -> Updates & About downloads and SHA-256 verifies new GitHub releases.

Source & Docs: https://rustlink.mohitpatel.work

# RustLink Windows Distribution Pack

This folder contains ready-to-use packaging files for RustLink (`v0.3.1` SHA-256 hashes verified against the published release):

## 1. Inno Setup Installer (`rustlink.iss`)
Builds a per-user Windows installer (`RustLink-v0.3.1-Setup-x64.exe`) with Start Menu shortcut, optional Desktop icon, optional tray autostart, and `AppUserModelId\RustLink` registration for Windows 11 notifications.

```powershell
# Prerequisite: Inno Setup 6 (`winget install JRSoftware.InnoSetup`)
cargo build --release
iscc packaging\rustlink.iss
# Output: packaging\dist\RustLink-v0.3.1-Setup-x64.exe
```

> **Note:** Check that `assets\logo.ico` exists before compiling with `iscc`, or update `SetupIconFile` to your `.ico` path.

## 2. Scoop Manifest (`scoop/rustlink.json`)
Host in a Scoop bucket repo (`bucket/rustlink.json`) or install directly from a local path:

```powershell
scoop install .\packaging\scoop\rustlink.json
```

## 3. WinGet Manifests (`winget/*.yaml`)
Validate locally before opening a PR to `microsoft/winget-pkgs`:

```powershell
winget validate --manifest .\packaging\winget
```

Remember to bump `PackageVersion`, `InstallerUrl`, and `InstallerSha256` (from `SHA256SUMS.txt`) when releasing a new version.

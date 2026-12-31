(() => {
  const REPO = "patelmohitwork/RustLink";
  const RELEASE_API = `https://api.github.com/repos/${REPO}/releases/latest`;
  const FALLBACK_RELEASE = {
    tag_name: "v0.4.5",
    published_at: "2026-12-31T17:15:00Z",
    html_url: `https://github.com/${REPO}/releases/tag/v0.4.5`,
    assets: [
      {
        name: "RustLink-v0.4.5-Setup-x64.exe",
        size: 7035530,
        browser_download_url: `https://github.com/${REPO}/releases/download/v0.4.5/RustLink-v0.4.5-Setup-x64.exe`,
        label: "Windows 10/11 (x64) · Setup Installer",
        desc: "Inno Setup installer (per-user by default, optional desktop shortcut & startup entry, AUMID toast registration).",
        sha256: "911027fd38444f570e4d72d6fe8ee056fb7f2141ddfae64e4fc507c9475d8edf"
      },
      {
        name: "RustLink-v0.4.5-windows-x64.zip",
        size: 6875116,
        browser_download_url: `https://github.com/${REPO}/releases/download/v0.4.5/RustLink-v0.4.5-windows-x64.zip`,
        label: "Windows 10/11 (x64) · Portable Zip",
        desc: "Includes static-CRT rustlink.exe (zero external DLLs), Install-RustLink.cmd (per-user, no admin), Uninstall-RustLink.cmd, LICENSE, and README.txt.",
        sha256: "4a86f678e6cf9c4181a2f4ffd9e0b215611969244eacf485d63733cec195794d"
      },
      {
        name: "rustlink.exe",
        size: 14321664,
        browser_download_url: `https://github.com/${REPO}/releases/download/v0.4.5/rustlink.exe`,
        label: "Windows 10/11 (x64) · Standalone EXE",
        desc: "Single executable with embedded fonts, full-color emoji rendering, SQLite, and static C runtime (no VC++ Redistributable required).",
        sha256: "1548d313472a4bfb2e47325c01c6a1455373a20940898d5921913d0f3b567695"
      },
      {
        name: "RustLink-v0.4.5-android-universal.apk",
        size: 24110110,
        browser_download_url: `https://github.com/${REPO}/releases/download/v0.4.5/RustLink-v0.4.5-android-universal.apk`,
        label: "Android 8.0–16 · Universal APK (work.mohitpatel.rustlink)",
        desc: "Includes all 4 ABIs (arm64-v8a, armeabi-v7a, x86, x86_64) plus bundled offline Google ML Kit barcode scanner.",
        sha256: "20c888d59ecfe3171db5cca4a02e248f233b387ac0dc816bef6f593dd523b0c4"
      },
      {
        name: "SHA256SUMS.txt",
        size: 360,
        browser_download_url: `https://github.com/${REPO}/releases/download/v0.4.5/SHA256SUMS.txt`,
        label: "Checksums",
        desc: "SHA-256 verification digests for every asset published in this release.",
        sha256: ""
      }
    ]
  };

  const SHOTS = [
    { src: "screenshots/01_messages_dark.png", title: "Messages (Dark)", meta: "Split pane · Attachments · Read sync" },
    { src: "screenshots/03_calls.png", title: "Calls & Dialer", meta: "History filters · Flush keypad" },
    { src: "screenshots/04_photos_gallery.png", title: "Photos Gallery", meta: "Lazy previews · Capture-date sort" },
    { src: "screenshots/06_apps.png", title: "Apps & Remote Screen", meta: "Synced icons · Control window" },
    { src: "screenshots/08_contacts.png", title: "Contacts", meta: "Favorites first · Quick call/message" },
    { src: "screenshots/23_messages_light_theme.png", title: "Light Theme", meta: "Light / Dark / System modes" }
  ];

  const FEATURES = [
    { area: "windows", title: "Low-memory glow + DX12 VM fallback", desc: "Runs OpenGL (glow) at ~54 MB RAM on real GPUs with LTO, single thumbnail worker, and 36-texture LRU cache, and auto-falls back to DX12/WARP (wgpu) on Hyper-V VMs, RDP, or Basic Display Adapters lacking OpenGL 2.0+.", tags: ["Windows", "54 MB RAM"] },
    { area: "windows", title: "Persistent system tray & single-instance guard", desc: "Stays running in the tray until shutdown via Local\\RustLinkSingleInstance, optional Windows startup entry (off by default), and WM_QUERYENDSESSION handling.", tags: ["Windows", "Tray"] },
    { area: "windows", title: "Messages with auto mark-as-read", desc: "Opening a thread marks it read persistently on PC until a newer message arrives and dismisses the matching notification on Android.", tags: ["Windows", "Android"] },
    { area: "windows", title: "Live call controls, Android 15 caller ID & HFP routing", desc: "Answer/Decline, Mute ringer/mic (MODIFY_AUDIO_SETTINGS), and To PC / To phone Bluetooth Hands-Free (HFP/SCO) audio routing with honest failure alerts, PHONE_STATE caller number delivery on Android 12–15, plus filterable call history, dialer keypad, and Ring PC alert.", tags: ["Windows", "Android", "Calls"] },
    { area: "windows", title: "Photos lazy preview grid & real date sort", desc: "Aspect-preserved 280 px previews, lazy full-res lightbox, DATE_TAKEN + filename date fallback sorting, drag-and-drop import/send, rotate, zoom, and delete confirmation.", tags: ["Windows", "Android"] },
    { area: "windows", title: "Apps & wireless MediaProjection screen cast", desc: "Synced app icons, app launch, and a floating Control screen window streaming ~30 fps over pinned /ws/screen (no USB/ADB or PNG fallback), with optional AccessibilityService touch, explicit Stopped/Requesting/Live/Paused/Error states, and cancel-safe request IDs.", tags: ["Windows", "Android"] },
    { area: "windows", title: "Fast 2× parallel chunked transfers (30–40 MB/s on 5 GHz)", desc: "8 MiB Wi-Fi / 16 MiB USB Direct chunks staged in hidden .rustlink_chunks folders (FILE_ATTRIBUTE_HIDDEN) with TCP_NODELAY, off-thread SHA-256 verification, 256 KiB live streaming progress every 150 ms, hourly stale chunk GC, encrypted persistent upload queue, HTTP Range downloads, and Share with RustLink targets.", tags: ["Windows", "Android", "Fast"] },
    { area: "windows", title: "Native WinRT toasts & live progress bars", desc: "Direct WinRT Toast API (windows 0.62.2, zero PowerShell spawn) with interactive Copy OTP button and silent adaptive <progress> bars, plus a low-importance Android transfer channel with inline Pause/Resume and Cancel buttons.", tags: ["Windows", "Android"] },
    { area: "security", title: "Notification deduplication DB & PackageInstaller OTA", desc: "Privacy-safe SHA-256 deduplication tables on both PC (notification_seen) and Android (rustlink_notif_dedupe.db) block repeat alerts across reconnects, while Android OTA updates install directly via PackageInstaller.Session with explicit status feedback.", tags: ["Security", "Android", "OTA"] },
    { area: "windows", title: "Clickable Health & Phone Permissions panel", desc: "Android reports exact bluetooth_state and 12 permission flags in every hello packet so PC displays self-diagnosing status with Send prompt to phone and Copy diagnostics actions.", tags: ["Windows", "Android"] },
    { area: "windows", title: "Guest Web Send link & remote phone file browser", desc: "Share an ephemeral QR upload page (port+1, 24-hex CSPRNG token, 15/30/60 min expiry, 250 MB cap) for guests without the app, and browse/download/delete phone MediaStore files right from Windows.", tags: ["Windows", "Android"] },
    { area: "android", title: "One-click phone screenshot & Phone-as-Scanner", desc: "Take phone screenshots via Android 11+ AccessibilityService (Shot, tray menu, or Ctrl+Shift+S), scan barcodes straight to PC clipboard, or scan documents to crisp PDF/PNG offline via ML Kit.", tags: ["Android", "Windows"] },
    { area: "security", title: "Encrypted .rlbak backup & Wi-Fi Camera Roll backup", desc: "Export/restore AES-256-GCM .rlbak archives (optional passphrase or DPAPI Vault key) plus portable VCF/JSON/CSV files with preview-before-restore, and auto-back up Camera Roll photos over Wi-Fi.", tags: ["Security", "Windows", "Android"] },
    { area: "windows", title: "USB Direct mode, PC → Phone text alerts & quick replies", desc: "Auto-probes adb reverse (127.0.0.1 first) for USB Direct transfers, sends Control screen text as tap-to-copy Android notifications, fixes WearableExtender/sbn.key quick replies, and registers Windows AppUserModelId with live toast-block diagnostics.", tags: ["Windows", "Android"] },
    { area: "windows", title: "Instant media sync & interactive seek scrubber", desc: "Real-time Android MediaSession callbacks push song title, artist, and duration immediately; click or drag the PC scrubber or tap −10s/+10s to seek right on your phone.", tags: ["Windows", "Android"] },
    { area: "windows", title: "Full-color emoji, Indic scripts & accessible UI", desc: "Native epaint color_fonts (seguiemj.ttf + seguisym.ttf) and Nirmala.ttc Indic fallback render original emojis and regional SMS text; larger WCAG AA-contrast typography, labeled actions, and accesskit names across 980px+ layouts.", tags: ["Windows", "Accessibility"] },
    { area: "windows", title: "Contacts directory & quick actions", desc: "Full A–Z contact sync, favorites filter, Favorites first / A–Z / Z–A sorting, and one-click call or message buttons.", tags: ["Windows", "Android"] },
    { area: "clipboard", title: "Timestamped shared clipboard pool", desc: "Single encrypted pool with PC-first seeding on initial connect, non-clobbering reconnects, echo guards, and a 20-item PC pool modal with Copy / Send / Auto sync.", tags: ["Clipboard", "Windows", "Android"] },
    { area: "clipboard", title: "Instant PC → phone sync while hidden in tray", desc: "Native Win32 WM_CLIPBOARDUPDATE listener pushes Windows copies immediately even when the desktop window is closed to the tray.", tags: ["Clipboard", "Windows"] },
    { area: "clipboard", title: "Zero-app-open Android clipboard triggers", desc: "Push phone copies without opening RustLink via Send to PC (ACTION_PROCESS_TEXT), the ongoing notification Send clipboard action, and the Quick Settings tile.", tags: ["Clipboard", "Android"] },
    { area: "android", title: "Offline CameraX + ML Kit QR scanner", desc: "CameraX 1.4.1 with bundled Google ML Kit Barcode Scanning 17.3.0 (no internet needed), autofocus, tap-to-focus, Start/Stop toggle, and gallery QR scan.", tags: ["Android", "Pairing"] },
    { area: "android", title: "Foreground sync & Notification Listener", desc: "Persistent RustLinkSyncService (stopWithTask=false), auto-restart on package update, Android 15 redacted SMS enrichment via READ_SMS, and quick reply.", tags: ["Android", "Background"] },
    { area: "android", title: "14-item live Permissions dashboard", desc: "Shows granted/missing state for notifications, DND, SMS, contacts, calls, photos, camera, Bluetooth, and unrestricted battery with a Grant all missing button.", tags: ["Android"] },
    { area: "security", title: "Multi-endpoint TLS 1.2/1.3 with SHA-256 pinning", desc: "Hybrid QR payload probes LAN → Wi-Fi → Tailscale → VPN → Other in order, verifying the ECDSA P-256 cert fingerprint with constant-time MessageDigest.isEqual.", tags: ["Security", "TLS"] },
    { area: "security", title: "AES-256-GCM storage with DPAPI & Keystore", desc: "SQLite WAL encrypted per column on PC (DPAPI master key). Android stores tokens, transfers, and clipboard state in Android Keystore AES-256-GCM (allowBackup=false).", tags: ["Security", "At Rest"] },
    { area: "security", title: "Constant-time auth & pairing abuse limits", desc: "SHA-256 hashed CSPRNG bearer tokens checked before multipart/WS extractors, one-time 5-minute pairing PINs (410 Gone), and per-IP rate limiting (429).", tags: ["Security", "API"] },
    { area: "security", title: "Static-CRT Windows build & Bluetooth IP sync", desc: "Windows release exe statically links the MSVC CRT (zero VCRUNTIME140.dll dependency). Win32 Bluetooth RFCOMM responder advertises changed PC IPs (works on Android 12–16 with BLUETOOTH_CONNECT only).", tags: ["Windows", "Security"] },
    { area: "security", title: "SHA-256 verified in-app GitHub OTA updates", desc: "Both Windows and Android check GitHub Releases API, stream new binaries/APKs over HTTPS, verify the release SHA-256 digest before installing, and hand off cleanly to the detached updater or Android Package Installer.", tags: ["Windows", "Android", "OTA"] },
    { area: "clipboard", title: "Android encrypted clipboard pool history", desc: "Share & Clipboard displays recent synced pool entries with PC/Phone badges and one-tap copy, stored encrypted inside Android Keystore.", tags: ["Clipboard", "Android"] },
    { area: "security", title: "Local OTP / 2FA smart copy & auto-clear", desc: "Detects 4–8 digit verification codes inside mirrored SMS/notifications locally (with strict false-positive guards), shows a 1-click Copy button, and clears the Windows clipboard after 45 seconds.", tags: ["Security", "Windows"] },
    { area: "android", title: "PC Remote (Media, Volume, Slides & Power)", desc: "Control Windows playback, volume/mute, presentation arrow keys, Lock PC, and confirmed Sleep PC directly from Android's Devices tab over pinned WSS.", tags: ["Android", "Windows"] }
  ];

  const ROADMAP = [
    { group: "high", title: "Large-file (100 MB–2 GB) field benchmarks", desc: "Stress-test multi-hundred-MB and 2 GB resumable transfers end-to-end across real 5 GHz Wi-Fi, USB Direct, and Tailscale links (30–40 MB/s verified on 5 GHz Wi-Fi 6).", tags: ["High Priority", "Desktop", "Android"] },
    { group: "desktop", title: "Scoop & winget submissions + code signing", desc: "Inno Setup Setup-x64.exe is now automated in CI; Scoop and winget manifests are updated in packaging/ — still needs code signing certificate and upstream PR submissions.", tags: ["Desktop", "Distribution"] },
    { group: "desktop", title: "Multi-device switching polish", desc: "Improve managing multiple paired phones concurrently with per-device preferences and connection history.", tags: ["Desktop"] },
    { group: "desktop", title: "Modern Windows 11 Share flyout", desc: "Optional signed MSIX sparse package so Share with RustLink appears directly in the modern Share sheet instead of only Send to.", tags: ["Desktop"] },
    { group: "android", title: "Field-verify live BT HFP voice audio", desc: "Call routing commands and Android 15 caller ID passed 10/10 emulator checks; still needs live two-way voice confirmation on Windows Hands-Free HF Audio.", tags: ["Android", "Bluetooth"] },
    { group: "android", title: "Optional IME companion for zero-tap copy", desc: "Investigate an optional standalone InputMethodService companion for users who want zero-tap phone → PC clipboard sync without root.", tags: ["Android"] },
    { group: "android", title: "OEM Bluetooth IP-change hardening", desc: "Test and tighten automatic RFCOMM IP updates across Pixel, Samsung One UI, Xiaomi HyperOS, and OnePlus ColorOS.", tags: ["Android", "Bluetooth"] },
    { group: "android", title: "Optional default-SMS role evaluation", desc: "Evaluate full content://sms read=1 marking for users willing to assign the default SMS role (currently cancels mirrored notifications).", tags: ["Android"] },
    { group: "platforms", title: "iOS companion app", desc: "Desktop schema and UI include iOS placeholders, but no native iOS companion app exists yet.", tags: ["Platforms"] },
    { group: "platforms", title: "Linux & macOS desktop support", desc: "Replace non-Windows stubs for system tray, clipboard listener, startup registration, Share menu, and Bluetooth discovery.", tags: ["Platforms"] },
    { group: "platforms", title: "Protocol & troubleshooting docs", desc: "Publish docs/PROTOCOL.md plus Tailscale setup, Windows Firewall, and OEM battery-optimization guides.", tags: ["Docs"] }
  ];

  const CHECK_SVG = `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>`;
  const OPEN_SVG = `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="4"/></svg>`;
  const DL_SVG = `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3v12"/><path d="m7 10 5 5 5-5"/><path d="M5 21h14"/></svg>`;

  const toastEl = document.getElementById("toast");
  let toastTimer = null;
  function showToast(msg) {
    toastEl.textContent = msg;
    toastEl.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toastEl.hidden = true; }, 2200);
  }

  function formatBytes(bytes) {
    if (!bytes || bytes < 1024) return `${bytes || 0} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, c => ({
      "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;", "'": "&#39;"
    })[c]);
  }

  // Theme toggle
  const savedTheme = localStorage.getItem("rl_theme");
  const initialTheme = savedTheme || "dark";
  document.documentElement.dataset.theme = initialTheme;
  const themeBtn = document.getElementById("themeToggle");
  function syncThemeIcon() {
    const isLight = document.documentElement.dataset.theme === "light";
    themeBtn.setAttribute("aria-label", isLight ? "Switch to dark theme" : "Switch to light theme");
    themeBtn.innerHTML = isLight
      ? `<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12.8A9 9 0 1 1 11.2 3 7 7 0 0 0 21 12.8z"/></svg>`
      : `<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M2 12h2m16 0h2M4.9 19.1l1.4-1.4m11.4-11.4 1.4-1.4"/></svg>`;
  }
  syncThemeIcon();
  themeBtn.addEventListener("click", () => {
    const next = document.documentElement.dataset.theme === "light" ? "dark" : "light";
    document.documentElement.dataset.theme = next;
    localStorage.setItem("rl_theme", next);
    syncThemeIcon();
  });

  // Hero screenshot stage
  const stageImg = document.getElementById("stageImg");
  const stageTabs = document.querySelectorAll(".stage-tab");
  let activeShotIdx = 0;
  stageTabs.forEach((btn, idx) => {
    btn.addEventListener("click", () => {
      activeShotIdx = idx;
      stageTabs.forEach(t => t.setAttribute("aria-selected", t === btn ? "true" : "false"));
      stageImg.style.opacity = "0";
      setTimeout(() => {
        stageImg.src = SHOTS[idx].src;
        stageImg.alt = SHOTS[idx].title;
        stageImg.style.opacity = "1";
      }, 120);
    });
  });

  // Lightbox
  const lb = document.getElementById("lightbox");
  const lbImg = document.getElementById("lbImg");
  const lbCap = document.getElementById("lbCap");
  let lbIdx = 0;
  function openLightbox(idx) {
    lbIdx = (idx + SHOTS.length) % SHOTS.length;
    lbImg.src = SHOTS[lbIdx].src;
    lbImg.alt = SHOTS[lbIdx].title;
    lbCap.textContent = `${SHOTS[lbIdx].title} — ${SHOTS[lbIdx].meta}`;
    lb.hidden = false;
    document.body.style.overflow = "hidden";
  }
  function closeLightbox() {
    lb.hidden = true;
    document.body.style.overflow = "";
  }
  document.getElementById("stageFrame").addEventListener("click", () => openLightbox(activeShotIdx));
  document.querySelectorAll(".shot-card").forEach((el, idx) => {
    el.addEventListener("click", () => openLightbox(idx));
  });
  document.getElementById("lbClose").addEventListener("click", closeLightbox);
  document.getElementById("lbPrev").addEventListener("click", () => openLightbox(lbIdx - 1));
  document.getElementById("lbNext").addEventListener("click", () => openLightbox(lbIdx + 1));
  lb.addEventListener("click", e => { if (e.target === lb) closeLightbox(); });
  document.addEventListener("keydown", e => {
    if (lb.hidden) return;
    if (e.key === "Escape") closeLightbox();
    if (e.key === "ArrowLeft") openLightbox(lbIdx - 1);
    if (e.key === "ArrowRight") openLightbox(lbIdx + 1);
  });

  // Install tabs
  document.querySelectorAll("[data-install-tab]").forEach(btn => {
    btn.addEventListener("click", () => {
      const target = btn.getAttribute("data-install-tab");
      document.querySelectorAll("[data-install-tab]").forEach(b => b.setAttribute("aria-pressed", b === btn ? "true" : "false"));
      document.querySelectorAll("[data-install-pane]").forEach(p => {
        p.hidden = p.getAttribute("data-install-pane") !== target;
      });
    });
  });

  // Render features list with filter
  const featureList = document.getElementById("featureList");
  const featureCount = document.getElementById("featureCount");
  featureList.innerHTML = FEATURES.map(f => `
    <div class="list-row" data-feature-area="${escapeHtml(f.area)}">
      <div class="row-icon">${CHECK_SVG}</div>
      <div>
        <div class="row-title">${escapeHtml(f.title)}</div>
        <div class="row-desc">${escapeHtml(f.desc)}</div>
      </div>
      <div class="row-tags">
        <span class="pill pill-shipped">Shipped</span>
        ${f.tags.map(t => `<span class="pill">${escapeHtml(t)}</span>`).join("")}
      </div>
    </div>
  `).join("");
  function updateFeatureFilter(area) {
    let shown = 0;
    featureList.querySelectorAll(".list-row").forEach(row => {
      const match = area === "all" || row.getAttribute("data-feature-area") === area;
      row.hidden = !match;
      if (match) shown++;
    });
    featureCount.textContent = `${shown} of ${FEATURES.length} shipped`;
  }
  updateFeatureFilter("all");
  document.querySelectorAll("[data-feature-filter]").forEach(btn => {
    btn.addEventListener("click", () => {
      document.querySelectorAll("[data-feature-filter]").forEach(b => b.setAttribute("aria-pressed", b === btn ? "true" : "false"));
      updateFeatureFilter(btn.getAttribute("data-feature-filter"));
    });
  });

  // Render roadmap list with filter
  const roadmapList = document.getElementById("roadmapList");
  const roadmapCount = document.getElementById("roadmapCount");
  roadmapList.innerHTML = ROADMAP.map(r => `
    <div class="list-row" data-roadmap-group="${escapeHtml(r.group)}">
      <div class="row-icon row-icon-open">${OPEN_SVG}</div>
      <div>
        <div class="row-title">${escapeHtml(r.title)}</div>
        <div class="row-desc">${escapeHtml(r.desc)}</div>
      </div>
      <div class="row-tags">
        ${r.tags.map(t => `<span class="pill ${t === "High Priority" ? "pill-high" : ""}">${escapeHtml(t)}</span>`).join("")}
      </div>
    </div>
  `).join("");
  function updateRoadmapFilter(group) {
    let shown = 0;
    roadmapList.querySelectorAll(".list-row").forEach(row => {
      const match = group === "all" || row.getAttribute("data-roadmap-group") === group;
      row.hidden = !match;
      if (match) shown++;
    });
    roadmapCount.textContent = `${shown} of ${ROADMAP.length} open items`;
  }
  updateRoadmapFilter("all");
  document.querySelectorAll("[data-roadmap-filter]").forEach(btn => {
    btn.addEventListener("click", () => {
      document.querySelectorAll("[data-roadmap-filter]").forEach(b => b.setAttribute("aria-pressed", b === btn ? "true" : "false"));
      updateRoadmapFilter(btn.getAttribute("data-roadmap-filter"));
    });
  });

  // Describe release assets nicely
  function describeAsset(asset) {
    const n = asset.name.toLowerCase();
    if (n.endsWith("-setup-x64.exe")) {
      return { label: "Windows 10/11 (x64) · Setup Installer", desc: "Recommended. Inno Setup installer with per-user install, optional desktop shortcut & startup entry, and Windows Toast AUMID registration.", primary: true };
    }
    if (n.endsWith("-windows-x64.zip")) {
      return { label: "Windows 10/11 (x64) · Portable Zip", desc: "Includes static-CRT rustlink.exe (zero external DLLs), Install-RustLink.cmd (per-user, no admin), Uninstall-RustLink.cmd, LICENSE, and README.txt.", primary: false };
    }
    if (n === "rustlink.exe") {
      return { label: "Windows 10/11 (x64) · Standalone EXE", desc: "Single executable with embedded fonts, icons, bundled SQLite, and static C runtime (no VC++ Redistributable required).", primary: false };
    }
    if (n.endsWith(".apk")) {
      return { label: "Android 8.0–16 · Universal APK (work.mohitpatel.rustlink)", desc: "Includes arm64-v8a, armeabi-v7a, x86, and x86_64 plus bundled offline Google ML Kit barcode scanner.", primary: true };
    }
    if (n.includes("sha256")) {
      return { label: "SHA-256 Checksums", desc: "Verification digests for all files in this release.", primary: false };
    }
    return { label: asset.name, desc: "Release artifact published via GitHub Actions.", primary: false };
  }

  function renderRelease(rel, shaMap, isLive) {
    const releaseLine = document.getElementById("heroReleaseMeta");
    const dateStr = rel.published_at
      ? new Date(rel.published_at).toLocaleDateString("en-US", { year: "numeric", month: "short", day: "numeric" })
      : "Latest";
    releaseLine.innerHTML = `<span><span class="status-dot"></span>${escapeHtml(rel.tag_name)}</span><span>${escapeHtml(dateStr)}</span><span>MIT License</span><span>${isLive ? "Synced live from GitHub" : "Static fallback metadata"}</span>`;

    const tagBadge = document.getElementById("downloadTag");
    tagBadge.textContent = rel.tag_name;

    const list = document.getElementById("downloadList");
    const order = a => {
      if (a.name.endsWith("-Setup-x64.exe")) return 0;
      if (a.name.endsWith("-windows-x64.zip")) return 1;
      if (a.name === "rustlink.exe") return 2;
      if (a.name.endsWith(".apk")) return 3;
      return 4;
    };
    const sorted = [...(rel.assets || [])].sort((a, b) => order(a) - order(b));
    list.innerHTML = sorted.map(asset => {
      const info = describeAsset(asset);
      const hash = shaMap[asset.name] || asset.sha256 || "";
      return `
        <div class="ledger-row">
          <div>
            <div class="row-title">
              <span class="mono">${escapeHtml(asset.name)}</span>
              ${info.primary ? `<span class="pill pill-accent">Recommended</span>` : ""}
            </div>
            <div class="row-desc">${escapeHtml(info.label)} — ${escapeHtml(info.desc)}</div>
            ${hash ? `<div class="hash-line"><span class="mono">sha256:${escapeHtml(hash.slice(0, 16))}…</span><button type="button" class="copy-mini" data-copy="${escapeHtml(hash)}">Copy SHA-256</button></div>` : ""}
          </div>
          <div class="asset-meta mono">${formatBytes(asset.size)}</div>
          <div>
            <a class="btn ${info.primary ? "btn-primary" : "btn-secondary"} btn-sm" href="${escapeHtml(asset.browser_download_url)}" rel="noopener">
              ${DL_SVG} Download
            </a>
          </div>
        </div>
      `;
    }).join("");

    list.querySelectorAll("[data-copy]").forEach(btn => {
      btn.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(btn.getAttribute("data-copy"));
          showToast("SHA-256 checksum copied");
        } catch {
          showToast("Copy failed — open SHA256SUMS.txt directly");
        }
      });
    });
  }

  // Render immediately with verified v0.4.5 fallback, then hydrate live from GitHub Releases API
  renderRelease(FALLBACK_RELEASE, {}, false);

  (async () => {
    try {
      const res = await fetch(RELEASE_API, { headers: { Accept: "application/vnd.github+json" } });
      if (!res.ok) return;
      const rel = await res.json();
      const shaMap = {};
      (rel.assets || []).forEach(a => {
        if (typeof a.digest === "string" && a.digest.startsWith("sha256:")) {
          shaMap[a.name] = a.digest.slice(7);
        }
      });
      renderRelease(rel, shaMap, true);
    } catch {
      // Offline or rate-limited — verified fallback stays visible cleanly.
    }
  })();
})();

pub mod apps;
pub mod calls;
pub mod contacts;
pub mod control_window;
pub mod dialogs;
pub mod left_rail;
pub mod messages;
pub mod pairing;
pub mod photos;
pub mod settings_view;

use crate::adb;
use crate::crypto::{sha256_hex, TlsIdentity, Vault};
use crate::db::{AuditEntry, EncryptedDb};
use crate::icons::{self, icon_text};
use crate::network::{discover_host_endpoints, HostEndpoints};
use crate::platform;
use crate::server::{spawn_companion_server, DesktopCommand, ServerEvent, ServerHandle};
use crate::settings::{AppNotificationMode, AppSettings, BannerPreviewMode, ThemeMode};
use crate::state::{
    ActiveCall, AppData, BrowserHistoryItem, CallDirection, CallRecord, ChatMessage, Contact,
    DeviceInfo, DeviceKind, FeatureSettingsTab, FileTransferItem, MainTab, MessageThread,
    NotificationItem, PairingSession, PairingTab, PhoneAppItem, PhotoItem, RingerMode,
    SettingsSection, ToastBanner,
};
use crate::theme::{
    apply_palette, badge_pill, heading, icon_square_btn, install_fonts, muted_badge_pill,
    semibold, Palette,
};
use chrono::{DateTime, Local};
use egui::{Align, Color32, CornerRadius, Key, Layout, Stroke};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};
use tokio::sync::mpsc;
use uuid::Uuid;

pub struct RustLinkApp {
    pub settings: AppSettings,
    pub data: AppData,
    pub system_is_dark: bool,
    pub has_fluent_icons: bool,
    pub active_tab: MainTab,
    pub settings_section: SettingsSection,
    pub feature_tab: FeatureSettingsTab,
    pub notif_search: String,
    pub notif_expanded: bool,
    pub settings_app_search: String,

    pub messages_ui: messages::MessagesUiState,
    pub calls_ui: calls::CallsUiState,
    pub photos_ui: photos::PhotosUiState,
    pub apps_ui: apps::AppsUiState,
    pub contacts_ui: contacts::ContactsUiState,

    pub pairing: PairingSession,
    pub show_shortcuts: bool,
    pub show_file_transfer: bool,
    pub show_guest_share: bool,
    pub show_phone_files: bool,
    pub show_health_panel: bool,
    pub show_browser_history: bool,
    pub show_clipboard_pool: bool,
    guest_share: crate::guest_share::GuestShareController,
    guest_duration_mins: i64,
    guest_allow_upload: bool,
    phone_browser: dialogs::PhoneBrowserState,
    backup_passphrase: String,
    backup_status: String,
    backup_preview: Option<(PathBuf, crate::backup::BackupPreview)>,
    camera_backup_count: usize,
    camera_backup_status: String,
    usb_direct_active: Option<String>,
    tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
    pub active_call: Option<ActiveCall>,
    pub ring_pc_alert: Option<(String, Instant)>,
    pub toasts: Vec<ToastBanner>,

    vault: Arc<Vault>,
    tls_dir: PathBuf,
    app_icons_dir: PathBuf,
    thumbs_dir: PathBuf,
    photo_previews_dir: PathBuf,
    cert_fingerprint: String,
    cert_fingerprint_hex: String,
    cert_san_ips: Vec<String>,
    host_endpoints: HostEndpoints,
    db: EncryptedDb,
    encryption_status: String,
    audit_count: usize,
    recent_audit: Vec<AuditEntry>,
    show_audit_log: bool,

    server_handle: ServerHandle,
    rx_from_server: mpsc::UnboundedReceiver<ServerEvent>,
    adb_scan_rx: mpsc::UnboundedReceiver<AdbPollResult>,
    adb_scan_tx: mpsc::UnboundedSender<AdbPollResult>,
    adb_screen_busy: Arc<std::sync::atomic::AtomicBool>,
    adb_screen_seq: u64,
    control_shared: Arc<control_window::ControlWindowShared>,
    live_stream: Option<adb::LiveScreenStream>,
    lan_ip: String,
    last_clipboard: String,
    last_clipboard_poll: Instant,
    clipboard_seeded_devices: HashSet<String>,
    last_banner_by_app: HashMap<String, DateTime<Local>>,
    transfer_toasts: HashMap<String, (Instant, u8, u32)>,
    last_window_title: String,
    logo_tex: Option<egui::TextureHandle>,
    cached_window_icon: egui::IconData,
    prev_tab: MainTab,
    last_mem_trim: Instant,
    tray: Option<crate::tray::TrayHandle>,
    allow_quit: bool,
    pending_initial_hide: bool,
    shown_bg_notice: bool,
    win_toast_block_reason: Option<String>,
    last_win_toast_check: Instant,
    prev_win_focused: bool,
    bt_rfcomm_active: bool,
    bt_status_detail: String,
    phone_perms: Option<crate::state::PhonePermissionReport>,
    update_rx: mpsc::UnboundedReceiver<Result<platform::UpdateCheckResult, String>>,
    update_tx: mpsc::UnboundedSender<Result<platform::UpdateCheckResult, String>>,
    update_install_rx: mpsc::UnboundedReceiver<Result<PathBuf, String>>,
    update_install_tx: mpsc::UnboundedSender<Result<PathBuf, String>>,
    update_checking: bool,
    update_downloading: bool,
    update_status: String,
    update_download_url: Option<String>,
    update_exe_url: Option<String>,
    update_exe_sha256: Option<String>,
    update_latest_version: Option<String>,
    pending_otp_clear: Option<(String, Instant)>,
    last_otp_seen: Option<(String, Instant)>,
    _rt: tokio::runtime::Runtime,
    capture: Option<CaptureState>,
}

struct CaptureState {
    dir: PathBuf,
    step: usize,
    wait_frames: u32,
    pending: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    orig_theme: ThemeMode,
}

const CAPTURE_PAGES: &[&str] = &[
    "01_messages_dark.png",
    "02_messages_info_drawer.png",
    "03_calls.png",
    "04_photos_gallery.png",
    "05_photos_lightbox.png",
    "06_apps.png",
    "07_phone_screen_modal.png",
    "08_contacts.png",
    "09_pairing_qr_code.png",
    "10_pairing_manual_pin.png",
    "11_pairing_adb_usb.png",
    "12_file_transfer_window.png",
    "13_browser_history_continuity.png",
    "14_keyboard_shortcuts.png",
    "15_active_call_overlay.png",
    "16_settings_general.png",
    "17_settings_my_devices.png",
    "18_settings_features_messages.png",
    "19_settings_features_notifications.png",
    "20_settings_features_apps_screen.png",
    "21_settings_help_troubleshooting.png",
    "22_settings_updates_about.png",
    "23_messages_light_theme.png",
];

enum AdbPollResult {
    Devices {
        adb_path: Option<String>,
        devices: Vec<String>,
        snapshot: Option<adb::AdbDeviceSnapshot>,
    },
    Screen {
        result: Result<adb::PhoneScreenFrame, String>,
    },
}

impl RustLinkApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: tokio::runtime::Runtime,
        capture_dir: Option<PathBuf>,
        start_background: bool,
        initial_share_paths: Vec<PathBuf>,
    ) -> Self {
        let has_fluent_icons = install_fonts(&cc.egui_ctx);
        let settings = AppSettings::load();
        let orig_theme = settings.theme;
        let system_is_dark = platform::detect_windows_dark_theme();
        let host_endpoints = discover_host_endpoints();
        let san_ips = host_endpoints.ip_list();
        let lan_ip = host_endpoints.primary_ip();

        let is_capture = capture_dir.is_some();
        let base_config_dir = AppSettings::config_dir();
        let base_data_dir = directories::ProjectDirs::from("io", "rustlink", "RustLink")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(|| base_config_dir.join("data"));

        let (vault_path, tls_dir, db_path, app_icons_dir, thumbs_dir, photo_previews_dir) = if is_capture {
            let cap_root = std::env::temp_dir().join(format!("rustlink_cap_{}", Uuid::new_v4().simple()));
            (
                cap_root.join("vault.key.dpapi"),
                cap_root.join("tls"),
                cap_root.join("rustlink.db"),
                cap_root.join("app_icons"),
                cap_root.join("thumbs"),
                cap_root.join("photo_previews"),
            )
        } else {
            (
                base_config_dir.join("vault.key.dpapi"),
                base_config_dir.join("tls"),
                base_data_dir.join("rustlink.db"),
                base_data_dir.join("app_icons"),
                base_data_dir.join("thumbs"),
                base_data_dir.join("photo_previews"),
            )
        };
        let _ = std::fs::create_dir_all(&app_icons_dir);
        let _ = std::fs::create_dir_all(&thumbs_dir);
        let _ = std::fs::create_dir_all(&photo_previews_dir);

        let (vault_raw, enc_status_key) = match Vault::load_or_create(&vault_path) {
            Ok((v, _created)) => (v, "SQLite + AES-256-GCM (Windows DPAPI master key)"),
            Err(_) => (
                Vault::from_raw_key(sha256_bytes_fallback()),
                "AES-256-GCM (ephemeral fallback key — DPAPI unavailable)",
            ),
        };
        let vault = Arc::new(vault_raw);

        let db = EncryptedDb::open(&db_path, vault.clone())
            .or_else(|_| {
                let fallback = std::env::temp_dir().join(format!("rustlink_tmp_{}.db", Uuid::new_v4().simple()));
                EncryptedDb::open(&fallback, vault.clone())
            })
            .expect("Failed to initialize encrypted SQLite DB");

        // Auto-regenerate cert SANs to cover new IPs only if no devices are pinned yet
        let regen_sans = !db.has_paired_devices();
        let tls_id = TlsIdentity::load_or_create(&tls_dir, &san_ips, regen_sans, &vault)
            .expect("Failed to initialize TLS identity");
        let cert_fingerprint = tls_id.fingerprint_colon.clone();
        let cert_fingerprint_hex = tls_id.fingerprint_hex.clone();
        let cert_san_ips = tls_id.san_ips.clone();

        let mut data = if is_capture {
            let sample_base = AppData::with_sample_data();
            let _ = db.seed_from_app_data(&sample_base);
            db.log_audit("app_start", "Capture mode initialized with sample encrypted DB");
            sample_base
        } else {
            if !settings.sample_data_enabled {
                let _ = db.delete_known_sample_rows();
            }
            if db.is_empty() {
                if settings.sample_data_enabled {
                    let sample_base = AppData::with_sample_data();
                    let _ = db.seed_from_app_data(&sample_base);
                    db.log_audit("db_seeded", "Initial sample dataset encrypted into SQLite");
                    db.load_into_app_data(&sample_base)
                } else {
                    db.log_audit("app_start", "Started with empty encrypted DB (no sample data)");
                    db.load_into_app_data(&AppData::empty())
                }
            } else {
                db.log_audit("app_start", "Loaded real encrypted SQLite database");
                let base = if settings.sample_data_enabled {
                    AppData::with_sample_data()
                } else {
                    AppData::empty()
                };
                db.load_into_app_data(&base)
            }
        };
        // Older mirrored notifications (pre-v0.3.2) stored a random UUID instead of Android's
        // StatusBarNotification key (which contains `|`) and hardcoded supports_reply = true.
        // Disable false Reply buttons on those legacy rows without losing history.
        if !is_capture {
            for n in &mut data.notifications {
                if n.supports_reply && !n.id.contains('|') {
                    n.supports_reply = false;
                    let _ = db.save_notification(n);
                }
            }
        }

        let capture = capture_dir.map(|dir| {
            let _ = std::fs::create_dir_all(&dir);
            CaptureState {
                dir,
                step: 0,
                wait_frames: 6,
                pending: None,
                orig_theme,
            }
        });
        let pairing = PairingSession::new(
            &host_endpoints,
            settings.server_port,
            &cert_fingerprint,
            &cert_fingerprint_hex,
        );

        let adb_input_tx = adb::spawn_input_worker();
        let adb_screen_busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let init_palette = Palette::for_mode(settings.effective_is_dark(system_is_dark), None);
        let control_shared = control_window::ControlWindowShared::new(adb_input_tx, init_palette);
        let cast_sink = crate::server::ScreenCastSink {
            frame: control_shared.latest_frame.clone(),
            seq: control_shared.frame_seq.clone(),
            fps: control_shared.fps.clone(),
            backend: control_shared.backend.clone(),
            active: control_shared.cast_active.clone(),
            coordinator: control_shared.cast_coordinator.clone(),
            viewport_id: control_window::ControlWindowShared::viewport_id(),
        };

        let (tx, rx) = mpsc::unbounded_channel();
        let tx_to_ui = tx.clone();
        let bind_port = if is_capture { 0 } else { settings.server_port };
        let server_handle = spawn_companion_server(
            &rt,
            bind_port,
            pairing.pin_code.clone(),
            pairing.session_token.clone(),
            PathBuf::from(&settings.file_transfer_folder),
            photo_previews_dir.clone(),
            tls_id.server_config.clone(),
            cert_fingerprint.clone(),
            cert_fingerprint_hex.clone(),
            host_endpoints.clone(),
            db.clone(),
            tx,
            cc.egui_ctx.clone(),
            Some(cast_sink),
        );
        server_handle.update_camera_backup_dir(PathBuf::from(&settings.camera_backup_folder));
        control_shared.set_server_handle(server_handle.clone());
        let camera_backup_count = db.camera_backup_count();

        let audit_count = db.audit_count();
        let recent_audit = db.recent_audit_entries(20);
        let init_clip = platform::get_clipboard_text().unwrap_or_default();

        let (adb_tx, adb_rx) = mpsc::unbounded_channel();
        let (update_tx, update_rx) = mpsc::unbounded_channel();
        let (update_install_tx, update_install_rx) = mpsc::unbounded_channel();
        let tray = if !is_capture {
            if settings.share_context_menu && !platform::is_share_shortcut_enabled() {
                let _ = platform::set_share_shortcut_enabled(true);
            }
            let startup_active = settings.start_on_login || platform::is_run_at_startup_enabled();
            let handle = crate::tray::TrayHandle::start(cc.egui_ctx.clone(), startup_active);
            Some(handle)
        } else {
            None
        };
        let mut app = Self {
            settings,
            data,
            system_is_dark,
            has_fluent_icons,
            active_tab: MainTab::Messages,
            settings_section: SettingsSection::General,
            feature_tab: FeatureSettingsTab::Messages,
            notif_search: String::new(),
            notif_expanded: true,
            settings_app_search: String::new(),

            messages_ui: messages::MessagesUiState::default(),
            calls_ui: calls::CallsUiState::default(),
            photos_ui: photos::PhotosUiState::default(),
            apps_ui: apps::AppsUiState::default(),
            contacts_ui: contacts::ContactsUiState::default(),

            pairing,
            show_shortcuts: false,
            show_file_transfer: false,
            show_guest_share: false,
            show_phone_files: false,
            show_health_panel: false,
            show_browser_history: false,
            show_clipboard_pool: false,
            guest_share: crate::guest_share::GuestShareController::default(),
            guest_duration_mins: 30,
            guest_allow_upload: true,
            phone_browser: dialogs::PhoneBrowserState::default(),
            backup_passphrase: String::new(),
            backup_status: String::new(),
            backup_preview: None,
            camera_backup_count,
            camera_backup_status: String::new(),
            usb_direct_active: None,
            tx_to_ui,
            active_call: None,
            ring_pc_alert: None,
            toasts: Vec::new(),

            vault,
            tls_dir,
            app_icons_dir,
            thumbs_dir,
            photo_previews_dir,
            cert_fingerprint,
            cert_fingerprint_hex,
            cert_san_ips,
            host_endpoints,
            db,
            encryption_status: enc_status_key.to_string(),
            audit_count,
            recent_audit,
            show_audit_log: false,

            server_handle,
            rx_from_server: rx,
            adb_scan_rx: adb_rx,
            adb_scan_tx: adb_tx,
            adb_screen_busy,
            adb_screen_seq: 0,
            control_shared,
            live_stream: None,
            lan_ip,
            last_clipboard: init_clip,
            last_clipboard_poll: Instant::now(),
            clipboard_seeded_devices: HashSet::new(),
            last_banner_by_app: HashMap::new(),
            transfer_toasts: HashMap::new(),
            last_window_title: String::new(),
            logo_tex: None,
            cached_window_icon: {
                let (rgba, width, height) = platform::build_app_icon_rgba();
                egui::IconData { rgba, width, height }
            },
            prev_tab: MainTab::Messages,
            last_mem_trim: Instant::now(),
            tray,
            allow_quit: false,
            pending_initial_hide: start_background,
            shown_bg_notice: start_background,
            win_toast_block_reason: if is_capture {
                None
            } else {
                platform::ensure_windows_toast_registered();
                platform::windows_toast_block_reason()
            },
            last_win_toast_check: Instant::now(),
            prev_win_focused: true,
            bt_rfcomm_active: false,
            bt_status_detail: String::new(),
            phone_perms: None,
            update_rx,
            update_tx,
            update_install_rx,
            update_install_tx,
            update_checking: false,
            update_downloading: false,
            update_status: String::new(),
            update_download_url: None,
            update_exe_url: None,
            update_exe_sha256: None,
            update_latest_version: None,
            pending_otp_clear: None,
            last_otp_seen: None,
            _rt: rt,
            capture,
        };
        app.trigger_adb_scan();
        if !is_capture {
            app.trigger_update_check();
        }
        if !is_capture {
            for p in initial_share_paths {
                if p.exists() && p.is_file() {
                    app.queue_outgoing_file(&p);
                }
            }
            for p in platform::drain_share_queue() {
                app.queue_outgoing_file(&p);
            }
        }
        app
    }

    fn reset_overlays(&mut self) {
        self.pairing.open = false;
        self.show_shortcuts = false;
        self.show_file_transfer = false;
        self.show_guest_share = false;
        self.show_phone_files = false;
        self.show_browser_history = false;
        self.show_clipboard_pool = false;
        self.control_shared.open.store(false, std::sync::atomic::Ordering::SeqCst);
        self.stop_live_stream();
        self.photos_ui.selected_photo_id = None;
        self.messages_ui.show_info_panel = false;
        self.active_call = None;
    }

    fn apply_capture_step(&mut self, step: usize) {
        self.reset_overlays();
        self.settings.theme = ThemeMode::Dark;
        match step {
            0 => {
                self.active_tab = MainTab::Messages;
            }
            1 => {
                self.active_tab = MainTab::Messages;
                self.messages_ui.show_info_panel = true;
            }
            2 => {
                self.active_tab = MainTab::Calls;
            }
            3 => {
                self.active_tab = MainTab::Photos;
            }
            4 => {
                self.active_tab = MainTab::Photos;
                self.photos_ui.selected_photo_id = self.data.photos.first().map(|p| p.id.clone());
            }
            5 => {
                self.active_tab = MainTab::Apps;
            }
            6 => {
                self.active_tab = MainTab::Apps;
                self.control_shared.open.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            7 => {
                self.active_tab = MainTab::Contacts;
            }
            8 => {
                self.active_tab = MainTab::Messages;
                self.pairing.open = true;
                self.pairing.tab = PairingTab::QrCode;
            }
            9 => {
                self.active_tab = MainTab::Messages;
                self.pairing.open = true;
                self.pairing.tab = PairingTab::ManualPin;
            }
            10 => {
                self.active_tab = MainTab::Messages;
                self.pairing.open = true;
                self.pairing.tab = PairingTab::AdbUsb;
            }
            11 => {
                self.active_tab = MainTab::Messages;
                self.show_file_transfer = true;
            }
            12 => {
                self.active_tab = MainTab::Messages;
                self.show_browser_history = true;
            }
            13 => {
                self.active_tab = MainTab::Messages;
                self.show_shortcuts = true;
            }
            14 => {
                self.active_tab = MainTab::Calls;
                self.active_call = Some(ActiveCall {
                    name: "Aarav Sharma".into(),
                    number: "+1 (555) 234-8910".into(),
                    status: "Active call".into(),
                    is_live: true,
                    ringing: false,
                    started_at: Local::now() - chrono::Duration::seconds(83),
                    muted: false,
                    speaker: false,
                    on_pc: true,
                    minimized: false,
                });
            }
            15 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::General;
            }
            16 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::MyDevices;
            }
            17 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::Features;
                self.feature_tab = FeatureSettingsTab::Messages;
            }
            18 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::Features;
                self.feature_tab = FeatureSettingsTab::Notifications;
            }
            19 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::Features;
                self.feature_tab = FeatureSettingsTab::AppsAndScreen;
            }
            20 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::Help;
            }
            21 => {
                self.active_tab = MainTab::Settings;
                self.settings_section = SettingsSection::UpdatesAndAbout;
            }
            22 => {
                self.active_tab = MainTab::Messages;
                self.settings.theme = ThemeMode::Light;
            }
            _ => {}
        }
    }

    fn tick_capture(&mut self, ctx: &egui::Context) {
        let mut advance_to: Option<usize> = None;
        let mut close_now = false;
        let mut init_step0 = false;
        let mut shoot: Option<PathBuf> = None;

        if let Some(ref mut cap) = self.capture {
            ctx.global_style_mut(|s| s.animation_time = 0.0);
            ctx.request_repaint();

            if let Some(ref done) = cap.pending {
                if !done.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                cap.pending = None;
                cap.step += 1;
                if cap.step >= CAPTURE_PAGES.len() {
                    close_now = true;
                } else {
                    cap.wait_frames = 5;
                    advance_to = Some(cap.step);
                }
            } else if cap.step == 0 && cap.wait_frames == 6 {
                cap.wait_frames = 5;
                init_step0 = true;
            } else if cap.wait_frames > 0 {
                cap.wait_frames -= 1;
            } else {
                shoot = Some(cap.dir.join(CAPTURE_PAGES[cap.step]));
            }
        } else {
            return;
        }

        if close_now {
            if let Some(cap) = self.capture.take() {
                self.settings.theme = cap.orig_theme;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if init_step0 {
            self.apply_capture_step(0);
            return;
        }
        if let Some(next_step) = advance_to {
            self.apply_capture_step(next_step);
            return;
        }
        if let Some(out_path) = shoot {
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let done_c = done.clone();
            let ctx_c = ctx.clone();
            if let Some(ref mut cap) = self.capture {
                cap.pending = Some(done);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(
                move |img| {
                    let w = img.width() as u32;
                    let h = img.height() as u32;
                    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                    for px in img.pixels() {
                        rgba.extend_from_slice(&px.to_array());
                    }
                    let _ = image::save_buffer(
                        &out_path,
                        &rgba,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    );
                    done_c.store(true, std::sync::atomic::Ordering::SeqCst);
                    ctx_c.request_repaint();
                },
            )));
        }
    }

    fn trigger_update_check(&mut self) {
        if self.update_checking || self.update_downloading {
            return;
        }
        self.update_checking = true;
        self.update_status = "Checking GitHub Releases…".into();
        let tx = self.update_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(platform::check_latest_github_release());
        });
    }

    fn trigger_update_install(&mut self) {
        if self.update_downloading {
            return;
        }
        let (Some(url), Some(sha), Some(ver)) = (
            self.update_exe_url.clone(),
            self.update_exe_sha256.clone(),
            self.update_latest_version.clone(),
        ) else {
            if let Some(ref fallback) = self.update_download_url {
                platform::open_path_or_url(fallback);
            }
            return;
        };
        self.update_downloading = true;
        self.update_status = format!("Downloading & verifying v{ver}…");
        let tx = self.update_install_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(platform::download_and_verify_windows_update(&url, &sha, &ver));
        });
    }

    fn trigger_adb_scan(&self) {
        let tx = self.adb_scan_tx.clone();
        let usb_direct = self.settings.usb_direct_enabled;
        let port = self.settings.server_port;
        std::thread::spawn(move || {
            let adb_path = adb::find_adb();
            let (devices, snapshot) = if let Some(ref p) = adb_path {
                let devs = adb::list_devices(p);
                if usb_direct {
                    for s in &devs {
                        if adb::is_usb_serial(s) {
                            let _ = adb::ensure_adb_reverse(p, s, port);
                        }
                    }
                }
                let snap = devs.first().and_then(|s| adb::inspect_device(p, s));
                (devs, snap)
            } else {
                (Vec::new(), None)
            };
            let _ = tx.send(AdbPollResult::Devices {
                adb_path,
                devices,
                snapshot,
            });
        });
    }

    fn open_control_window(&mut self, ctx: &egui::Context) {
        self.control_shared.mark_opened();
        self.ensure_live_stream_state(ctx);
        ctx.send_viewport_cmd_to(
            control_window::ControlWindowShared::viewport_id(),
            egui::ViewportCommand::Focus,
        );
    }

    fn stop_live_stream(&mut self) {
        if let Some(stream) = self.live_stream.take() {
            stream.stop();
        }
    }

    fn ensure_live_stream_state(&mut self, ctx: &egui::Context) {
        let want_open = self.control_shared.open.load(std::sync::atomic::Ordering::Relaxed);
        let want_live = self.control_shared.live_enabled.load(std::sync::atomic::Ordering::Relaxed);
        let target = self
            .data
            .adb_path
            .clone()
            .zip(self.data.adb_devices.first().cloned());
        if let Ok(mut g) = self.control_shared.adb_target.lock() {
            *g = target.clone();
        }
        let cast_on = self.control_shared.cast_active.load(std::sync::atomic::Ordering::Relaxed);
        if want_open && want_live && !cast_on && let Some((adb_p, serial)) = target {
            if self.live_stream.is_none() {
                let stream = adb::LiveScreenStream::start(
                    adb_p,
                    serial,
                    self.control_shared.latest_frame.clone(),
                    self.control_shared.frame_seq.clone(),
                    self.control_shared.fps.clone(),
                    self.control_shared.backend.clone(),
                    ctx.clone(),
                    control_window::ControlWindowShared::viewport_id(),
                );
                self.live_stream = Some(stream);
            }
        } else {
            self.stop_live_stream();
        }
    }

    fn trigger_adb_screenshot(&self) {
        let (Some(adb_p), Some(serial)) = (self.data.adb_path.clone(), self.data.adb_devices.first().cloned()) else {
            return;
        };
        if self
            .adb_screen_busy
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .is_err()
        {
            return;
        }
        let tx = self.adb_scan_tx.clone();
        let busy = self.adb_screen_busy.clone();
        std::thread::spawn(move || {
            let result = adb::capture_screen_fast(&adb_p, &serial);
            busy.store(false, std::sync::atomic::Ordering::SeqCst);
            let _ = tx.send(AdbPollResult::Screen { result });
        });
    }

    fn queue_outgoing_file(&mut self, path: &std::path::Path) {
        let (item, digest) = match dialogs::stage_outgoing_file(&self.settings.file_transfer_folder, path) {
            Ok(pair) => pair,
            Err(err) => {
                self.notify_desktop("File send failed", &err, "File transfer", None);
                return;
            }
        };
        let fname = item.filename.clone();
        let _ = self.db.save_transfer(&item, if digest.is_empty() { None } else { Some(&digest) });
        self.db.log_audit("file_queued", &fname);
        let sent = self.server_handle.send_command(DesktopCommand::FileAvailable {
            id: item.id.clone(),
            filename: fname.clone(),
            size_bytes: item.size_bytes,
            sha256: digest,
        });
        self.data.transfers.insert(0, item);
        self.refresh_audit();
        let msg = if sent {
            format!("Sending {fname} to phone…")
        } else {
            format!("Staged {fname} (will send when phone reconnects)")
        };
        self.notify_desktop("File queued", &msg, "File transfer", None);
    }

    fn push_toast(&mut self, title: impl Into<String>, body: impl Into<String>, source: impl Into<String>) {
        self.toasts.push(ToastBanner {
            id: Uuid::new_v4().simple().to_string(),
            title: title.into(),
            body: body.into(),
            source: source.into(),
            created_at: Local::now(),
            action_label: None,
            action_copy_text: None,
            is_otp: false,
        });
    }

    fn maybe_prompt_otp(&mut self, text: &str, sender: &str) {
        if !self.settings.otp_smart_copy || self.capture.is_some() {
            return;
        }
        let Some(code) = platform::extract_otp_code(text) else {
            return;
        };
        if let Some((prev, at)) = &self.last_otp_seen
            && prev == &code
            && at.elapsed() < StdDuration::from_secs(60)
        {
            return;
        }
        self.last_otp_seen = Some((code.clone(), Instant::now()));
        let clear_secs = self.settings.otp_auto_clear_secs;
        let body = if clear_secs > 0 {
            format!("From {sender} • auto-clears {clear_secs}s after copy")
        } else {
            format!("From {sender}")
        };
        self.toasts.push(ToastBanner {
            id: Uuid::new_v4().simple().to_string(),
            title: format!("OTP code: {code}"),
            body,
            source: "Security".into(),
            created_at: Local::now(),
            action_label: Some(format!("Copy {code}")),
            action_copy_text: Some(code.clone()),
            is_otp: true,
        });
        if let Some(ref tray) = self.tray {
            tray.show_main_window();
        }
        platform::show_windows_otp_toast(
            "Verification code detected",
            &format!("Code {code} from {sender}"),
            &code,
        );
    }

    fn notify_desktop(&mut self, title: &str, body: &str, source: &str, app_name: Option<&str>) {
        if !self.settings.show_notification_banners {
            return;
        }
        if let Some(app) = app_name {
            let mode = self
                .settings
                .notifications_per_app
                .get(app)
                .copied()
                .unwrap_or(AppNotificationMode::FeedsAndBanners);
            if mode != AppNotificationMode::FeedsAndBanners {
                return;
            }
            if self.settings.notifications_throttle_frequent {
                let now = Local::now();
                if let Some(last) = self.last_banner_by_app.get(app) {
                    if now.signed_duration_since(*last).num_seconds() < 3 {
                        return;
                    }
                }
                self.last_banner_by_app.insert(app.to_string(), now);
            }
        }
        self.push_toast(title, body, source);
        if self.capture.is_none() {
            let (t, b) = match self.settings.banner_preview_mode {
                BannerPreviewMode::HideAllContent => (format!("1 new {} item", source.to_lowercase()), String::new()),
                BannerPreviewMode::SenderOnly => (title.to_string(), String::new()),
                BannerPreviewMode::ShowPreviews => (title.to_string(), body.to_string()),
            };
            platform::show_windows_toast(&t, &b);
        }
    }

    fn refresh_audit(&mut self) {
        self.audit_count = self.db.audit_count();
        self.recent_audit = self.db.recent_audit_entries(20);
    }

    fn record_clipboard_pool(&mut self, text: String, source: &str, ts_ms: i64) {
        let eff_ts = if ts_ms > 0 {
            ts_ms
        } else {
            Local::now().timestamp_millis()
        };
        let dt = ts_from_millis(eff_ts);
        let direction = if source == "phone" {
            "phone_to_pc"
        } else {
            "pc_to_phone"
        };
        self.data.clipboard_last_synced = text.clone();
        self.data.clipboard_last_ts_ms = eff_ts;
        self.data.clipboard_last_source = source.to_string();
        if insert_clipboard_pool_entry(&mut self.data.clipboard_history, text.clone(), source, dt) {
            let _ = self.db.save_clipboard(&text, direction, eff_ts);
        }
    }

    fn push_pc_clipboard_to_pool(&mut self, force_send: bool, show_toast: bool) -> bool {
        let Some(txt) = platform::get_clipboard_text() else {
            if show_toast {
                self.notify_desktop("Clipboard empty", "Copy some text on your PC first.", "Clipboard", None);
            }
            return false;
        };
        if txt.trim().is_empty() {
            if show_toast {
                self.notify_desktop("Clipboard empty", "Copy some text on your PC first.", "Clipboard", None);
            }
            return false;
        }
        if !force_send && (txt == self.last_clipboard || txt == self.data.clipboard_last_synced) {
            return false;
        }
        let ts_ms = Local::now().timestamp_millis();
        self.last_clipboard = txt.clone();
        self.record_clipboard_pool(txt.clone(), "pc", ts_ms);
        let ok = self.server_handle.send_command(DesktopCommand::Clipboard {
            text: txt,
            ts_ms,
            source: "pc".into(),
        });
        if show_toast {
            if ok {
                self.notify_desktop("Clipboard sent", "Pushed PC clipboard text to your phone.", "Clipboard", None);
            } else {
                self.notify_desktop("Phone offline", "Saved in pool — reconnect your phone to push clipboard text.", "Clipboard", None);
            }
        }
        ok
    }

    fn poll_clipboard(&mut self, ctx: &egui::Context) {
        if !self.settings.cross_device_copy_paste || self.capture.is_some() {
            return;
        }
        if self.last_clipboard_poll.elapsed() >= StdDuration::from_millis(1200) {
            self.last_clipboard_poll = Instant::now();
            self.push_pc_clipboard_to_pool(false, false);
        }
        // On Windows, `tray.rs` listens for WM_CLIPBOARDUPDATE via AddClipboardFormatListener,
        // so we don't wake the UI/GPU every 1.2s when idle (huge win on Hyper-V/WARP VMs).
        if self.tray.is_none() {
            ctx.request_repaint_after(StdDuration::from_millis(1200));
        }
    }

    fn update_window_title(&mut self, ctx: &egui::Context) {
        let mut unread = 0u32;
        if self.settings.show_taskbar_badges {
            if self.settings.messages_taskbar_badge {
                unread += *self.data.unread_counts_by_tab.get("messages").unwrap_or(&0);
            }
            if self.settings.notifications_taskbar_badge {
                unread += *self.data.unread_counts_by_tab.get("notifications").unwrap_or(&0);
            }
            if self.settings.calls_taskbar_badge {
                unread += *self.data.unread_counts_by_tab.get("calls").unwrap_or(&0);
            }
        }
        let title = if unread > 0 {
            format!("RustLink ({unread})")
        } else {
            "RustLink".to_string()
        };
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            if let Some(ref tray) = self.tray {
                let tip = if unread > 0 {
                    format!("RustLink ({unread}) — Running in background")
                } else {
                    "RustLink — Running in background".to_string()
                };
                tray.set_tooltip(&tip);
            }
        }
    }

    fn drain_tray_actions(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        let mut shutdown = false;
        if let Some(ref mut tray) = self.tray {
            tray.ensure_main_hwnd();
            shutdown = tray.shutdown_requested();
            while let Some(a) = tray.try_recv_action() {
                actions.push(a);
            }
        }
        if shutdown {
            self.allow_quit = true;
            self.stop_live_stream();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        for act in actions {
            match act {
                crate::tray::TrayAction::ShowMain => {
                    if let Some(ref tray) = self.tray {
                        tray.show_main_window();
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                crate::tray::TrayAction::OpenControlScreen => {
                    self.open_control_window(ctx);
                }
                crate::tray::TrayAction::TakeScreenshot => {
                    if let Err(e) = self.control_shared.request_screenshot() {
                        self.push_toast("Screenshot failed", e, "Screen");
                    } else {
                        self.push_toast("Screenshot requested", "Waiting for phone screenshot…", "Screen");
                    }
                }
                crate::tray::TrayAction::ToggleStartup => {
                    let next = !self.settings.start_on_login;
                    self.settings.start_on_login = next;
                    let _ = self.settings.save();
                    match platform::set_run_at_startup(next, self.settings.open_in_foreground_on_login) {
                        Ok(()) => {
                            if let Some(ref tray) = self.tray {
                                tray.set_startup_checked(next);
                            }
                            let body = if next {
                                if self.settings.open_in_foreground_on_login {
                                    "RustLink will open automatically when you sign in."
                                } else {
                                    "RustLink will start silently in the system tray at sign-in."
                                }
                            } else {
                                "Removed RustLink from Windows startup."
                            };
                            if self.capture.is_none() {
                                platform::show_windows_toast("Startup updated", body);
                            }
                        }
                        Err(e) => {
                            self.push_toast("Startup error", e, "Settings");
                        }
                    }
                }
                crate::tray::TrayAction::ShareFiles => {
                    for p in platform::drain_share_queue() {
                        self.queue_outgoing_file(&p);
                    }
                }
                crate::tray::TrayAction::ClipboardChanged => {
                    if self.settings.cross_device_copy_paste && self.capture.is_none() {
                        self.push_pc_clipboard_to_pool(false, false);
                    }
                }
                crate::tray::TrayAction::Quit => {
                    self.allow_quit = true;
                    self.stop_live_stream();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn refresh_host_endpoints(&mut self) {
        self.host_endpoints = discover_host_endpoints();
        self.lan_ip = self.host_endpoints.primary_ip();
        self.server_handle.update_endpoints(self.host_endpoints.clone());
        let missing = self
            .host_endpoints
            .ip_list()
            .iter()
            .any(|ip| !self.cert_san_ips.iter().any(|s| s == ip));
        if missing && !self.db.has_paired_devices() {
            let san_ips = self.host_endpoints.ip_list();
            if let Ok(new_id) = TlsIdentity::rotate(&self.tls_dir, &san_ips, &self.vault) {
                self.cert_fingerprint = new_id.fingerprint_colon.clone();
                self.cert_fingerprint_hex = new_id.fingerprint_hex.clone();
                self.cert_san_ips = new_id.san_ips.clone();
                self.server_handle.update_tls(
                    new_id.server_config,
                    self.cert_fingerprint.clone(),
                    self.cert_fingerprint_hex.clone(),
                );
                self.db.log_audit("tls_san_updated", "Updated TLS cert SANs with new network IPs");
            }
        }
        self.pairing.refresh(
            &self.host_endpoints,
            self.settings.server_port,
            &self.cert_fingerprint,
            &self.cert_fingerprint_hex,
        );
        self.server_handle
            .update_pairing(&self.pairing.pin_code, &self.pairing.session_token);
        self.refresh_audit();
    }

    fn clear_synced_phone_data(&mut self) {
        let _ = self.db.clear_synced_device_data();
        self.data.threads.clear();
        self.data.calls.clear();
        self.data.contacts.clear();
        self.data.notifications.clear();
        self.data.apps.clear();
        self.data.photos.clear();
        self.data.browser_history.clear();
        self.data.clipboard_last_synced.clear();
        self.data.clipboard_last_ts_ms = 0;
        self.data.clipboard_last_source.clear();
        self.data.clipboard_history.clear();
        self.clipboard_seeded_devices.clear();
        self.data.audio.active = false;
        self.messages_ui.selected_thread_id = None;
        self.messages_ui.pending_attachment = None;
        self.photos_ui.selected_photo_id = None;
        self.active_call = None;
        self.apps_ui.invalidate_icon_cache();
        // Remove cached thumbnails, previews, and app icons from the previous phone.
        for dir in [&self.thumbs_dir, &self.photo_previews_dir, &self.app_icons_dir] {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        self.data.recalc_unread();
    }

    fn release_background_caches(&mut self) {
        self.photos_ui.release_textures();
        self.apps_ui.release_textures();
        self.logo_tex = None;
        if !self.control_shared.open.load(std::sync::atomic::Ordering::Relaxed)
            && let Ok(mut slot) = self.control_shared.latest_frame.lock()
        {
            *slot = None;
        }
        platform::trim_working_set();
        self.last_mem_trim = Instant::now();
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.rx_from_server.try_recv() {
            match ev {
                ServerEvent::ServerReady { port } => {
                    let orig_port = self.settings.server_port;
                    if self.capture.is_none() && port != orig_port {
                        self.settings.server_port = port;
                        self.pairing.refresh(
                            &self.host_endpoints,
                            port,
                            &self.cert_fingerprint,
                            &self.cert_fingerprint_hex,
                        );
                        self.server_handle
                            .update_pairing(&self.pairing.pin_code, &self.pairing.session_token);
                        self.push_toast(
                            "Port already in use",
                            format!("Port {orig_port} is busy (another RustLink running?). Listening on {port}."),
                            "Server",
                        );
                    }
                    self.data.last_status_note = format!("Encrypted HTTPS/WSS server active at https://{}:{port}", self.lan_ip);
                    self.refresh_audit();
                }
                ServerEvent::ServerError { message } => {
                    self.data.last_status_note = message;
                    self.refresh_audit();
                }
                ServerEvent::BluetoothStatus { active, detail } => {
                    self.bt_rfcomm_active = active;
                    self.bt_status_detail = detail;
                    if let Some(d) = self.data.active_device_mut(self.settings.primary_device_id.as_deref()) {
                        d.bluetooth_connected = active;
                    }
                }
                ServerEvent::ScreenCastStatus { kind, request_id, detail } => {
                    match kind {
                        crate::server::CastEventKind::Live => {
                            self.control_shared.cast_active.store(true, std::sync::atomic::Ordering::SeqCst);
                            self.stop_live_stream();
                            self.push_toast("Screen cast live", detail, "Screen");
                        }
                        crate::server::CastEventKind::Stopped => {
                            self.control_shared.cast_active.store(false, std::sync::atomic::Ordering::SeqCst);
                            self.push_toast("Screen cast stopped", detail, "Screen");
                        }
                        crate::server::CastEventKind::Denied => {
                            self.control_shared.cast_active.store(false, std::sync::atomic::Ordering::SeqCst);
                            self.push_toast("Cast permission denied", detail, "Screen");
                        }
                        crate::server::CastEventKind::Error => {
                            self.control_shared.cast_active.store(false, std::sync::atomic::Ordering::SeqCst);
                            self.push_toast("Screen cast error", detail, "Screen");
                        }
                        crate::server::CastEventKind::IgnoredLate => {
                            self.db.log_audit("cast_late_ignored", &format!("Ignored canceled/late cast request_id={request_id}"));
                        }
                    }
                }
                ServerEvent::PhoneFilesList {
                    folder,
                    files,
                    error,
                } => {
                    if self.phone_browser.folder == folder || self.phone_browser.loading {
                        self.phone_browser.folder = folder;
                        self.phone_browser.files = files;
                        self.phone_browser.error = error;
                        self.phone_browser.loading = false;
                    }
                }
                ServerEvent::PhoneFileDeleteResult {
                    uri,
                    name,
                    ok,
                    reason,
                } => {
                    if ok {
                        self.phone_browser.files.retain(|f| f.uri != uri);
                        self.push_toast("File deleted", format!("Deleted {name} from phone."), "Phone files");
                    } else {
                        self.push_toast(
                            "Delete failed",
                            if reason.is_empty() { "Phone denied file deletion.".into() } else { reason },
                            "Phone files",
                        );
                    }
                }
                ServerEvent::ScreenshotReceived {
                    filename,
                    saved_path,
                } => {
                    let mut copied = false;
                    if let Ok(bytes) = std::fs::read(&saved_path)
                        && let Ok(img) = image::load_from_memory(&bytes)
                    {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            copied = cb
                                .set_image(arboard::ImageData {
                                    width: w as usize,
                                    height: h as usize,
                                    bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                                })
                                .is_ok();
                        }
                    }
                    let msg = if copied {
                        format!("Saved {filename} and copied image to Windows clipboard.")
                    } else {
                        format!("Saved {filename} to transfer folder.")
                    };
                    self.notify_desktop("Phone screenshot saved", &msg, "Screen", None);
                }
                ServerEvent::ScreenshotFailed { reason } => {
                    self.notify_desktop("Screenshot failed", &reason, "Screen", None);
                }
                ServerEvent::CameraBackupProgress {
                    total_backed_up,
                    status,
                } => {
                    self.camera_backup_count = total_backed_up;
                    self.camera_backup_status = status;
                }
                ServerEvent::DevicePaired {
                    device_id,
                    token,
                    name,
                    model,
                    os_version,
                    battery_percent,
                    charging,
                } => {
                    let kind = if os_version.to_lowercase().contains("ios") {
                        DeviceKind::Ios
                    } else {
                        DeviceKind::Android
                    };
                    let token_hash = sha256_hex(token.as_bytes());
                    let dev = DeviceInfo {
                        id: device_id.clone(),
                        name: name.clone(),
                        model,
                        os_version,
                        kind,
                        battery_percent,
                        charging,
                        power_saver: false,
                        wifi_connected: true,
                        wifi_name: "Local Wi-Fi (TLS)".into(),
                        cellular_bars: 4,
                        bluetooth_connected: self.bt_rfcomm_active,
                        dnd_enabled: false,
                        ringer_mode: RingerMode::Sound,
                        connected: true,
                        is_live_lan: true,
                        is_adb: false,
                        adb_serial: None,
                        wallpaper_tint: [0, 128, 198],
                        last_updated: Local::now(),
                        paired_token: Some(token_hash),
                    };
                    let prev_primary = self.settings.primary_device_id.clone();
                    if prev_primary.as_deref() != Some(device_id.as_str()) {
                        self.clear_synced_phone_data();
                    }
                    self.data.devices.retain(|d| !d.id.starts_with("sample-"));
                    let _ = self.db.remove_device("sample-android-1");
                    let _ = self.db.save_device(&dev, Some(&token));
                    self.data.devices.retain(|d| d.id != device_id);
                    self.data.devices.insert(0, dev);
                    self.settings.primary_device_id = Some(device_id);
                    let _ = self.settings.save();
                    self.db.log_audit("device_switched", &format!("Cleared previous device data for {name}"));
                    self.pairing.refresh(
                        &self.host_endpoints,
                        self.settings.server_port,
                        &self.cert_fingerprint,
                        &self.cert_fingerprint_hex,
                    );
                    self.server_handle
                        .update_pairing(&self.pairing.pin_code, &self.pairing.session_token);
                    self.pairing.open = false;
                    self.refresh_audit();
                    self.notify_desktop("Device paired (TLS)", &format!("{name} connected over HTTPS/WSS"), "Device", None);
                }
                ServerEvent::WsConnectionChanged {
                    device_id,
                    connected,
                } => {
                    let mut changed_name: Option<String> = None;
                    if let Some(d) = self.data.devices.iter_mut().find(|d| d.id == device_id) {
                        if d.connected != connected {
                            changed_name = Some(d.name.clone());
                        }
                        d.connected = connected;
                        d.last_updated = Local::now();
                    }
                    if connected {
                        // PC clipboard takes priority on the first connection per device;
                        // on reconnects, only push if the PC clipboard changed so newer phone clips win.
                        if self.settings.cross_device_copy_paste && self.capture.is_none() {
                            let is_first_connect = self.clipboard_seeded_devices.insert(device_id.clone());
                            self.push_pc_clipboard_to_pool(is_first_connect, false);
                        }
                        if self.settings.primary_device_id.as_deref() != Some(device_id.as_str()) {
                            self.phone_perms = None;
                            self.clear_synced_phone_data();
                            self.settings.primary_device_id = Some(device_id.clone());
                            let _ = self.settings.save();
                        }
                        self.server_handle.send_command(DesktopCommand::SyncNow);
                    } else if self.settings.primary_device_id.as_deref() == Some(device_id.as_str()) {
                        self.phone_perms = None;
                    }
                    if let Some(dname) = changed_name {
                        if connected {
                            self.notify_desktop("Phone connected", &format!("{dname} is synced over TLS."), "Device", None);
                        } else {
                            let cast_drop = self
                                .control_shared
                                .cast_coordinator
                                .lock()
                                .ok()
                                .and_then(|mut c| c.on_phone_disconnected());
                            if let Some((_k, req_id, msg)) = cast_drop {
                                self.control_shared.cast_active.store(false, std::sync::atomic::Ordering::SeqCst);
                                self.server_handle.send_command(DesktopCommand::StopScreenCast {
                                    request_id: Some(req_id),
                                });
                                self.push_toast("Screen cast disconnected", msg, "Screen");
                            }
                            self.notify_desktop("Phone disconnected", &format!("Waiting for {dname} to reconnect…"), "Device", None);
                        }
                    }
                }
                ServerEvent::Hello { device_id, report } => {
                    let bt_ok = report.bluetooth_state == "ready";
                    if let Some(d) = self.data.devices.iter_mut().find(|d| d.id == device_id) {
                        d.bluetooth_connected = self.bt_rfcomm_active && bt_ok;
                        d.last_updated = Local::now();
                        let _ = self.db.save_device(d, None);
                    }
                    self.phone_perms = Some(report);
                }
                ServerEvent::StatusUpdate {
                    device_id,
                    battery_percent,
                    charging,
                    wifi_connected,
                    bluetooth_ready,
                    bluetooth_state,
                } => {
                    let mut low_bat_name: Option<String> = None;
                    let mut updated_dev: Option<DeviceInfo> = None;
                    if let Some(ref bs) = bluetooth_state {
                        if let Some(ref mut rep) = self.phone_perms {
                            rep.bluetooth_state = bs.clone();
                        } else {
                            self.phone_perms = Some(crate::state::PhonePermissionReport {
                                bluetooth_state: bs.clone(),
                                ..Default::default()
                            });
                        }
                    }
                    if let Some(d) = self.data.devices.iter_mut().find(|d| d.id == device_id) {
                        d.battery_percent = battery_percent;
                        d.charging = charging;
                        d.wifi_connected = wifi_connected;
                        if let Some(ref bs) = bluetooth_state {
                            d.bluetooth_connected = self.bt_rfcomm_active && bs == "ready";
                        } else if let Some(bt_ok) = bluetooth_ready {
                            d.bluetooth_connected = self.bt_rfcomm_active && bt_ok;
                        }
                        d.last_updated = Local::now();
                        updated_dev = Some(d.clone());
                        if battery_percent <= 20 && !charging && self.settings.notifications_low_battery_toast {
                            low_bat_name = Some(d.name.clone());
                        }
                    }
                    if let Some(d) = updated_dev {
                        let _ = self.db.save_device(&d, None);
                    }
                    if let Some(dname) = low_bat_name {
                        self.notify_desktop(&format!("{dname} has a low battery"), "Charge it to stay connected.", "Device", None);
                    }
                }
                ServerEvent::IncomingMessage { sender, body } => {
                    let msg = ChatMessage {
                        id: Uuid::new_v4().simple().to_string(),
                        sender: sender.clone(),
                        body: body.clone(),
                        timestamp: Local::now(),
                        from_me: false,
                        attachment_name: None,
                        attachment_kind: None,
                    };
                    if let Some(th) = self.data.threads.iter_mut().find(|t| t.title == sender) {
                        th.messages.push(msg.clone());
                        if self.active_tab != MainTab::Messages || self.messages_ui.selected_thread_id.as_deref() != Some(&th.id) {
                            th.unread_count += 1;
                        }
                        let _ = self.db.save_thread(th);
                    } else {
                        let new_id = Uuid::new_v4().simple().to_string()[..8].to_string();
                        let th = MessageThread {
                            id: new_id,
                            title: sender.clone(),
                            participants: vec![sender.clone()],
                            phone_number: sender.clone(),
                            is_group: false,
                            pinned: false,
                            muted: false,
                            unread_count: 1,
                            birthday_today: false,
                            avatar_color: [0, 120, 212],
                            messages: vec![msg],
                        };
                        let _ = self.db.save_thread(&th);
                        self.data.threads.insert(0, th);
                    }
                    self.data.recalc_unread();
                    if self.settings.messages_banners {
                        self.notify_desktop(&sender, &body, "Messages", None);
                    }
                    self.maybe_prompt_otp(&body, &sender);
                }
                ServerEvent::SyncMessages { threads } => {
                    if !threads.is_empty() {
                        let mut mapped = Vec::with_capacity(threads.len());
                        for (idx, t) in threads.into_iter().enumerate() {
                            let col = SYNC_COLORS[idx % SYNC_COLORS.len()];
                            let tid = if t.id.is_empty() {
                                Uuid::new_v4().simple().to_string()[..8].to_string()
                            } else {
                                format!("sms-{}", t.id)
                            };
                            let title = if t.title.is_empty() { t.phone_number.clone() } else { t.title };
                            let msgs: Vec<ChatMessage> = t
                                .messages
                                .into_iter()
                                .map(|m| ChatMessage {
                                    id: if m.id.is_empty() { Uuid::new_v4().simple().to_string() } else { format!("smsm-{}", m.id) },
                                    sender: if m.from_me { "You".into() } else if m.sender.is_empty() { title.clone() } else { m.sender },
                                    body: m.body,
                                    timestamp: ts_from_millis(m.timestamp_ms),
                                    from_me: m.from_me,
                                    attachment_name: None,
                                    attachment_kind: None,
                                })
                                .collect();
                            let thread = MessageThread {
                                id: tid,
                                title: title.clone(),
                                participants: vec![title],
                                phone_number: t.phone_number,
                                is_group: false,
                                pinned: false,
                                muted: false,
                                unread_count: t.unread_count,
                                birthday_today: false,
                                avatar_color: col,
                                messages: msgs,
                            };
                            let _ = self.db.save_thread(&thread);
                            mapped.push(thread);
                        }
                        // Replace old SMS threads with the active phone's latest snapshot.
                        let incoming_ids: std::collections::HashSet<String> =
                            mapped.iter().map(|t| t.id.clone()).collect();
                        let stale_ids: Vec<String> = self
                            .data
                            .threads
                            .iter()
                            .filter(|th| {
                                matches!(th.id.as_str(), "t1" | "t2" | "t3" | "t4")
                                    || (th.id.starts_with("sms-") && !incoming_ids.contains(&th.id))
                            })
                            .map(|th| th.id.clone())
                            .collect();
                        for old_id in stale_ids {
                            let _ = self.db.delete_thread(&old_id);
                            self.data.threads.retain(|th| th.id != old_id);
                        }
                        for mut th in mapped {
                            let is_open_now = self.active_tab == MainTab::Messages
                                && self.messages_ui.selected_thread_id.as_deref() == Some(th.id.as_str());
                            if let Some(existing) = self.data.threads.iter_mut().find(|x| x.id == th.id) {
                                // Keep read state set on PC until a genuinely newer message arrives
                                let prev_last_id = existing.messages.last().map(|m| m.id.as_str());
                                let next_last_id = th.messages.last().map(|m| m.id.as_str());
                                let prev_last_ts = existing.messages.last().map(|m| m.timestamp.timestamp_millis()).unwrap_or(0);
                                let next_last_ts = th.messages.last().map(|m| m.timestamp.timestamp_millis()).unwrap_or(0);
                                let no_newer_msg = next_last_ts <= prev_last_ts && next_last_id == prev_last_id;
                                if is_open_now || (existing.unread_count == 0 && no_newer_msg) {
                                    th.unread_count = 0;
                                    let _ = self.db.save_thread(&th);
                                }
                                th.pinned = existing.pinned;
                                th.muted = existing.muted;
                                *existing = th;
                            } else {
                                if is_open_now {
                                    th.unread_count = 0;
                                    let _ = self.db.save_thread(&th);
                                }
                                self.data.threads.push(th);
                            }
                        }
                        self.data.recalc_unread();
                        let still_valid = self
                            .messages_ui
                            .selected_thread_id
                            .as_ref()
                            .is_some_and(|sel| self.data.threads.iter().any(|t| &t.id == sel));
                        if !still_valid {
                            self.messages_ui.selected_thread_id = self.data.threads.first().map(|t| t.id.clone());
                        }
                    }
                }
                ServerEvent::SyncContacts { contacts, append } => {
                    if !append {
                        let _ = self.db.clear_contacts();
                        self.data.contacts.clear();
                    }
                    if !contacts.is_empty() {
                        let base_idx = self.data.contacts.len();
                        for (idx, c) in contacts.into_iter().enumerate() {
                            let cid = if c.id.is_empty() {
                                format!("phc-{}", base_idx + idx)
                            } else {
                                format!("phc-{}", c.id)
                            };
                            let contact = Contact {
                                id: cid.clone(),
                                name: if c.name.is_empty() { c.phone.clone() } else { c.name },
                                phone_numbers: vec![("Mobile".into(), c.phone)],
                                email: c.email.filter(|e| !e.is_empty()),
                                company: None,
                                favorite: c.favorite,
                                birthday_today: false,
                                avatar_color: SYNC_COLORS[(base_idx + idx) % SYNC_COLORS.len()],
                            };
                            let _ = self.db.save_contact(&contact);
                            if let Some(ex) = self.data.contacts.iter_mut().find(|x| x.id == cid) {
                                *ex = contact;
                            } else {
                                self.data.contacts.push(contact);
                            }
                        }
                        self.data.contacts.sort_by(|a, b| {
                            b.favorite
                                .cmp(&a.favorite)
                                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                        });
                    }
                }
                ServerEvent::SyncCalls { calls } => {
                    if !calls.is_empty() {
                        let _ = self.db.clear_calls();
                        self.data.calls.clear();
                        for (idx, c) in calls.into_iter().enumerate() {
                            let cid = if c.id.is_empty() {
                                format!("phcall-{idx}")
                            } else {
                                format!("phcall-{}", c.id)
                            };
                            let dir = match c.direction.as_str() {
                                "Missed" => CallDirection::Missed,
                                "Outgoing" => CallDirection::Outgoing,
                                _ => CallDirection::Incoming,
                            };
                            let rec = CallRecord {
                                id: cid.clone(),
                                name: if c.name.is_empty() { c.number.clone() } else { c.name },
                                number: c.number,
                                direction: dir,
                                timestamp: ts_from_millis(c.timestamp_ms),
                                duration_secs: c.duration_secs,
                                avatar_color: SYNC_COLORS[idx % SYNC_COLORS.len()],
                            };
                            let _ = self.db.save_call(&rec);
                            self.data.calls.push(rec);
                        }
                        self.data.calls.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
                        self.data.recalc_unread();
                    }
                }
                ServerEvent::SyncApps { apps, append } => {
                    if !append {
                        let _ = self.db.clear_apps();
                        self.data.apps.clear();
                    }
                    if !apps.is_empty() {
                        use base64::Engine;
                        let mut saved_any_icon = false;
                        let _ = std::fs::create_dir_all(&self.app_icons_dir);
                        let base_idx = self.data.apps.len();
                        for (idx, a) in apps.into_iter().enumerate() {
                            if let Some(b64) = a.icon_b64.as_deref() {
                                if !b64.is_empty() {
                                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                                        let icon_path = self
                                            .app_icons_dir
                                            .join(format!("{}.png", apps::sanitize_pkg_filename(&a.package_name)));
                                        if std::fs::write(&icon_path, &bytes).is_ok() {
                                            saved_any_icon = true;
                                        }
                                    }
                                }
                            }
                            let glyph: String = a
                                .name
                                .chars()
                                .take(2)
                                .collect::<String>()
                                .to_uppercase();
                            let pkg = a.package_name.clone();
                            let item = PhoneAppItem {
                                id: format!("phapp-{}", apps::sanitize_pkg_filename(&pkg)),
                                name: a.name,
                                package_name: pkg.clone(),
                                category: "Installed".into(),
                                favorite: base_idx + idx < 4,
                                recent: base_idx + idx < 4,
                                accent: SYNC_COLORS[(base_idx + idx) % SYNC_COLORS.len()],
                                glyph,
                            };
                            if let Some(ex) = self.data.apps.iter_mut().find(|x| x.package_name == pkg) {
                                *ex = item;
                            } else {
                                self.data.apps.push(item);
                            }
                        }
                        self.data.apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                        if saved_any_icon {
                            self.apps_ui.invalidate_icon_cache();
                        }
                        let _ = self.db.save_apps(&self.data.apps);
                    }
                }
                ServerEvent::PhotoPreviewReceived {
                    filename,
                    size_bytes,
                    saved_path,
                    taken_at_ms,
                } => {
                    if self.data.photos.iter().any(|p| p.filename == filename) {
                        continue;
                    }
                    if let Ok(img) = image::open(&saved_path) {
                        let (w, h) = (img.width(), img.height());
                        let pid = Uuid::new_v4().simple().to_string();
                        let _ = std::fs::create_dir_all(&self.thumbs_dir);
                        let thumb = img.thumbnail(360, 360);
                        let _ = thumb.to_rgb8().save_with_format(
                            self.thumbs_dir.join(format!("{pid}.jpg")),
                            image::ImageFormat::Jpeg,
                        );
                        let taken_at = if taken_at_ms > 0 {
                            ts_from_millis(taken_at_ms)
                        } else {
                            photos::parse_filename_datetime(&filename).unwrap_or_else(Local::now)
                        };
                        let ph = PhotoItem {
                            id: pid,
                            filename,
                            taken_at,
                            width: w,
                            height: h,
                            size_bytes,
                            favorite: false,
                            palette: [[72, 128, 224], [38, 72, 146], [22, 30, 52]],
                            local_path: Some(saved_path),
                            rgba_cache: None,
                            rotation_deg: 0,
                        };
                        let _ = self.db.save_photo(&ph);
                        self.data.photos.push(ph);
                        self.data.photos.sort_by(|a, b| {
                            photos::effective_photo_time(b).cmp(&photos::effective_photo_time(a))
                        });
                    }
                }
                ServerEvent::RingPc { device_name } => {
                    platform::play_ring_alert_sound();
                    if let Some(ref tray) = self.tray {
                        tray.show_main_window();
                    }
                    self.ring_pc_alert = Some((device_name.clone(), Instant::now()));
                    let msg = if device_name.trim().is_empty() {
                        "Your paired phone triggered Ring PC.".to_string()
                    } else {
                        format!("Triggered from {device_name}")
                    };
                    self.push_toast("Ring PC", msg.clone(), "Device");
                    platform::show_windows_toast("Ring PC alert", &msg);
                }
                ServerEvent::PcControl { action } => {
                    let Some((label, is_power)) = platform::classify_pc_control_action(&action) else {
                        self.db.log_audit("pc_control_rejected", &action);
                        continue;
                    };
                    let allowed = if is_power {
                        self.settings.allow_remote_pc_control && self.settings.allow_remote_power_actions
                    } else {
                        self.settings.allow_remote_pc_control
                    };
                    if !allowed {
                        self.db.log_audit("pc_control_blocked", &action);
                        self.push_toast("PC Remote blocked", format!("{label} is disabled in Settings."), "Security");
                        continue;
                    }
                    match platform::execute_pc_control(&action) {
                        Ok(done_lbl) => {
                            self.db.log_audit("pc_control", done_lbl);
                            if is_power {
                                self.push_toast("PC Remote", format!("{done_lbl} triggered from phone"), "Device");
                            }
                        }
                        Err(e) => {
                            self.db.log_audit("pc_control_error", &e);
                            self.push_toast("PC Remote error", e, "Device");
                        }
                    }
                    self.refresh_audit();
                }
                ServerEvent::IncomingNotification {
                    key,
                    app_name,
                    title,
                    body,
                    can_reply,
                } => {
                    self.settings
                        .notifications_per_app
                        .entry(app_name.clone())
                        .or_insert(AppNotificationMode::FeedsAndBanners);
                    let now_ms = Local::now().timestamp_millis();
                    let is_new = self
                        .db
                        .check_and_mark_notification_seen(&key, &app_name, &title, &body, now_ms);
                    if !is_new {
                        // Suppress repeat banner/card/OTP prompt; quietly refresh reply capability if changed.
                        if !key.is_empty()
                            && let Some(existing) = self.data.notifications.iter_mut().find(|n| n.id == key)
                            && existing.supports_reply != can_reply
                        {
                            existing.supports_reply = can_reply;
                            let _ = self.db.save_notification(existing);
                        }
                        continue;
                    }
                    let notif_id = if key.is_empty() {
                        Uuid::new_v4().simple().to_string()
                    } else {
                        key.clone()
                    };
                    let was_pinned = self
                        .data
                        .notifications
                        .iter()
                        .find(|n| n.id == notif_id)
                        .is_some_and(|n| n.pinned);
                    let notif = NotificationItem {
                        id: notif_id.clone(),
                        app_name: app_name.clone(),
                        title: title.clone(),
                        body: body.clone(),
                        timestamp: Local::now(),
                        pinned: was_pinned,
                        unread: true,
                        supports_reply: can_reply && !key.is_empty(),
                        accent: [0, 120, 212],
                        quick_reply_draft: String::new(),
                        reply_expanded: false,
                    };
                    let _ = self.db.save_notification(&notif);
                    // Replace existing entry with the same Android sbn.key (or upgrade an older legacy
                    // pre-key row with the same app/title so users don't see duplicate cards).
                    let old_legacy_ids: Vec<String> = self
                        .data
                        .notifications
                        .iter()
                        .filter(|n| {
                            n.id == notif_id
                                || (!n.id.contains('|') && n.app_name == app_name && n.title == title)
                        })
                        .map(|n| n.id.clone())
                        .collect();
                    for oid in &old_legacy_ids {
                        if oid != &notif_id {
                            let _ = self.db.delete_notification(oid);
                        }
                    }
                    self.data.notifications.retain(|n| !old_legacy_ids.contains(&n.id));
                    self.data.notifications.insert(0, notif);
                    self.data.recalc_unread();
                    self.notify_desktop(&format!("{app_name}: {title}"), &body, "Notifications", Some(&app_name));
                    self.maybe_prompt_otp(&format!("{title} {body}"), &app_name);
                }
                ServerEvent::NotificationReplyResult { id, ok, reason } => {
                    if ok {
                        self.push_toast("Reply delivered", "Sent via your phone notification.", "Notifications");
                    } else {
                        if let Some(n) = self.data.notifications.iter_mut().find(|n| n.id == id) {
                            n.supports_reply = false;
                            n.reply_expanded = false;
                            let _ = self.db.save_notification(n);
                        }
                        self.push_toast(
                            "Reply failed",
                            if reason.is_empty() {
                                "This notification can no longer accept replies.".into()
                            } else {
                                reason
                            },
                            "Notifications",
                        );
                    }
                }
                ServerEvent::IncomingClipboard { text, ts_ms } => {
                    if self.settings.cross_device_copy_paste && !text.trim().is_empty() {
                        let eff_ts = if ts_ms > 0 {
                            ts_ms
                        } else {
                            Local::now().timestamp_millis()
                        };
                        if should_accept_incoming_clipboard(
                            &text,
                            eff_ts,
                            &self.last_clipboard,
                            self.data.clipboard_last_ts_ms,
                            &self.data.clipboard_last_source,
                        ) {
                            let prev_pool = self.data.clipboard_last_synced.clone();
                            let mut set_ok = platform::set_clipboard_text(&text);
                            if !set_ok {
                                std::thread::sleep(StdDuration::from_millis(60));
                                set_ok = platform::set_clipboard_text(&text);
                            }
                            if set_ok {
                                self.last_clipboard = text.clone();
                            }
                            self.record_clipboard_pool(text.clone(), "phone", eff_ts);
                            let preview: String = text.lines().next().unwrap_or("").chars().take(60).collect();
                            let suffix = if text.chars().count() > 60 { "…" } else { "" };
                            if !set_ok {
                                self.notify_desktop(
                                    "Clipboard pool updated",
                                    "Windows clipboard was busy — open Shared clipboard pool to copy.",
                                    "Clipboard",
                                    None,
                                );
                            } else if text != prev_pool {
                                self.notify_desktop(
                                    "Clipboard synced",
                                    &format!("From phone: {preview}{suffix}"),
                                    "Clipboard",
                                    None,
                                );
                            }
                        }
                    }
                }
                ServerEvent::IncomingCallEvent {
                    name,
                    number,
                    direction,
                    duration_secs,
                } => {
                    let dir = match direction.as_str() {
                        "Missed" => CallDirection::Missed,
                        "Outgoing" => CallDirection::Outgoing,
                        _ => CallDirection::Incoming,
                    };
                    let rec = CallRecord {
                        id: Uuid::new_v4().simple().to_string(),
                        name: name.clone(),
                        number,
                        direction: dir,
                        timestamp: Local::now(),
                        duration_secs,
                        avatar_color: [0, 120, 212],
                    };
                    let _ = self.db.save_call(&rec);
                    self.data.calls.insert(0, rec);
                    self.data.recalc_unread();
                    if dir == CallDirection::Missed {
                        self.notify_desktop("Missed call", &name, "Calls", None);
                    }
                }
                ServerEvent::CallStateUpdate {
                    state,
                    number,
                    reason,
                    muted,
                    on_pc,
                    ringing,
                } => {
                    match state.as_str() {
                        "dialing" => {
                            if let Some(ref mut c) = self.active_call {
                                c.status = "Dialing on phone…".into();
                                c.is_live = false;
                                c.ringing = ringing.unwrap_or(false);
                                if let Some(m) = muted { c.muted = m; }
                                if let Some(pc) = on_pc { c.on_pc = pc; }
                            } else {
                                self.active_call = Some(ActiveCall {
                                    name: if number.is_empty() { "Phone call".into() } else { number.clone() },
                                    number,
                                    status: "Dialing on phone…".into(),
                                    is_live: false,
                                    ringing: ringing.unwrap_or(false),
                                    started_at: Local::now(),
                                    muted: muted.unwrap_or(false),
                                    speaker: false,
                                    on_pc: on_pc.unwrap_or(false),
                                    minimized: false,
                                });
                            }
                        }
                        "ringing" => {
                            if let Some(ref mut c) = self.active_call {
                                if !number.is_empty() {
                                    c.name = number.clone();
                                    c.number = number.clone();
                                }
                                c.status = "Incoming call…".into();
                                c.is_live = false;
                                c.ringing = ringing.unwrap_or(true);
                                if let Some(m) = muted { c.muted = m; }
                                if let Some(pc) = on_pc { c.on_pc = pc; }
                            } else {
                                self.active_call = Some(ActiveCall {
                                    name: if number.is_empty() { "Incoming call".into() } else { number.clone() },
                                    number: number.clone(),
                                    status: "Incoming call…".into(),
                                    is_live: false,
                                    ringing: ringing.unwrap_or(true),
                                    started_at: Local::now(),
                                    muted: muted.unwrap_or(false),
                                    speaker: false,
                                    on_pc: on_pc.unwrap_or(false),
                                    minimized: false,
                                });
                                if self.settings.calls_active_call_toast {
                                    self.notify_desktop("Incoming call", &number, "Calls", None);
                                }
                            }
                        }
                        "offhook" => {
                            if let Some(ref mut c) = self.active_call {
                                if !c.is_live {
                                    c.started_at = Local::now();
                                }
                                c.status = "Active call".into();
                                c.is_live = true;
                                c.ringing = ringing.unwrap_or(false);
                                if let Some(m) = muted { c.muted = m; }
                                if let Some(pc) = on_pc { c.on_pc = pc; }
                            } else {
                                self.active_call = Some(ActiveCall {
                                    name: if number.is_empty() { "Phone call".into() } else { number.clone() },
                                    number,
                                    status: "Active call".into(),
                                    is_live: true,
                                    ringing: ringing.unwrap_or(false),
                                    started_at: Local::now(),
                                    muted: muted.unwrap_or(false),
                                    speaker: false,
                                    on_pc: on_pc.unwrap_or(false),
                                    minimized: false,
                                });
                            }
                        }
                        "audio_route_failed" | "mute_failed" | "answer_failed" => {
                            if let Some(ref mut c) = self.active_call {
                                if let Some(m) = muted { c.muted = m; }
                                if let Some(pc) = on_pc { c.on_pc = pc; }
                                if let Some(r) = ringing { c.ringing = r; }
                            }
                            let title = match state.as_str() {
                                "audio_route_failed" => "Call audio route unavailable",
                                "mute_failed" => "Call mute failed",
                                _ => "Could not answer call",
                            };
                            let detail = if reason.is_empty() {
                                "Check phone Bluetooth Hands-Free & permissions.".into()
                            } else {
                                reason
                            };
                            self.notify_desktop(title, &detail, "Calls", None);
                        }
                        "audio_route_pending" => {
                            if let Some(ref mut c) = self.active_call {
                                if let Some(pc) = on_pc { c.on_pc = pc; }
                            }
                            let detail = if reason.is_empty() {
                                "Will transfer call audio to PC when answered.".into()
                            } else {
                                reason
                            };
                            self.push_toast("Call audio queued", detail, "Calls");
                        }
                        "failed" => {
                            self.active_call = None;
                            let detail = if reason.is_empty() {
                                "Phone could not start the call. Check CALL_PHONE permission.".into()
                            } else {
                                reason
                            };
                            self.notify_desktop("Call failed", &detail, "Calls", None);
                        }
                        _ => {
                            // "idle" or "ended"
                            if let Some(prev) = self.active_call.take() {
                                self.notify_desktop("Call ended", &prev.name, "Calls", None);
                            }
                        }
                    }
                }
                ServerEvent::IncomingBrowserUrl {
                    title,
                    url,
                    device_name,
                } => {
                    let item = BrowserHistoryItem {
                        title: title.clone(),
                        url: url.clone(),
                        device_name,
                        visited_at: Local::now(),
                    };
                    let _ = self.db.save_browser_history(&item);
                    self.data.browser_history.insert(0, item);
                    self.notify_desktop("Shared link", &title, "Browser", None);
                }
                ServerEvent::AudioUpdate {
                    active,
                    playing,
                    source_app,
                    title,
                    artist,
                    position_ms,
                    duration_ms,
                    playback_speed,
                } => {
                    self.data.audio.active = active;
                    self.data.audio.playing = playing;
                    self.data.audio.source_app = source_app;
                    self.data.audio.title = title;
                    self.data.audio.artist = artist;
                    self.data.audio.position_ms = position_ms;
                    self.data.audio.duration_ms = duration_ms;
                    self.data.audio.playback_speed = playback_speed;
                    self.data.audio.position_updated_at = Some(Instant::now());
                    self.data.audio.progress = if duration_ms > 0 {
                        (position_ms as f32 / duration_ms as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
                ServerEvent::TransferProgress {
                    id,
                    filename,
                    total_bytes,
                    bytes_done,
                    speed_bps,
                    outgoing,
                    status,
                } => {
                    let progress = if total_bytes > 0 {
                        (bytes_done as f32 / total_bytes as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let pct = (progress * 100.0).round().clamp(0.0, 100.0) as u8;
                    if self.settings.show_notification_banners
                        && self.capture.is_none()
                        && total_bytes > 0
                        && bytes_done < total_bytes
                    {
                        let title = if outgoing {
                            "Sending file to phone"
                        } else {
                            "Receiving file from phone"
                        };
                        let item_label = match self.settings.banner_preview_mode {
                            BannerPreviewMode::HideAllContent => "File transfer".to_string(),
                            _ => filename.clone(),
                        };
                        let speed_str = if speed_bps > 0 {
                            format!(" • {}/s", crate::state::format_bytes(speed_bps))
                        } else {
                            String::new()
                        };
                        let status_text = format!(
                            "{} / {}{}",
                            crate::state::format_bytes(bytes_done),
                            crate::state::format_bytes(total_bytes),
                            speed_str
                        );
                        let value_text = format!("{pct}%");
                        match self.transfer_toasts.get_mut(&id) {
                            None => {
                                self.transfer_toasts.insert(id.clone(), (Instant::now(), pct, 1));
                                platform::upsert_windows_progress_toast(
                                    &id,
                                    title,
                                    &item_label,
                                    Some(progress),
                                    &value_text,
                                    &status_text,
                                    1,
                                    true,
                                );
                            }
                            Some((last_sent, last_pct, seq)) => {
                                if pct != *last_pct && last_sent.elapsed() >= std::time::Duration::from_millis(900) {
                                    *seq = seq.saturating_add(1);
                                    *last_pct = pct;
                                    *last_sent = Instant::now();
                                    let seq_now = *seq;
                                    platform::upsert_windows_progress_toast(
                                        &id,
                                        title,
                                        &item_label,
                                        Some(progress),
                                        &value_text,
                                        &status_text,
                                        seq_now,
                                        false,
                                    );
                                }
                            }
                        }
                    }
                    if let Some(tr) = self.data.transfers.iter_mut().find(|t| t.id == id) {
                        tr.size_bytes = total_bytes;
                        tr.bytes_done = bytes_done;
                        tr.progress = progress;
                        tr.speed_bps = speed_bps;
                        tr.status = status;
                    } else {
                        self.data.transfers.insert(
                            0,
                            FileTransferItem {
                                id,
                                filename,
                                size_bytes: total_bytes,
                                outgoing,
                                progress,
                                status,
                                timestamp: Local::now(),
                                saved_path: None,
                                sha256: None,
                                bytes_done,
                                speed_bps,
                            },
                        );
                    }
                }
                ServerEvent::TransferCanceled { id } => {
                    if self.transfer_toasts.remove(&id).is_some() {
                        platform::dismiss_windows_progress_toast(&id);
                    }
                    if let Some(tr) = self.data.transfers.iter_mut().find(|t| t.id == id) {
                        tr.status = "Canceled".into();
                        tr.speed_bps = 0;
                    }
                }
                ServerEvent::FileReceived {
                    transfer_id,
                    filename,
                    size_bytes,
                    saved_path,
                    sha256,
                    is_image,
                } => {
                    let tr_id = transfer_id.unwrap_or_else(|| Uuid::new_v4().simple().to_string());
                    if self.transfer_toasts.remove(&tr_id).is_some() {
                        platform::dismiss_windows_progress_toast(&tr_id);
                    }
                    let tr = FileTransferItem {
                        id: tr_id.clone(),
                        filename: filename.clone(),
                        size_bytes,
                        outgoing: false,
                        progress: 1.0,
                        status: "Received (SHA-256 verified)".into(),
                        timestamp: Local::now(),
                        saved_path: Some(saved_path.clone()),
                        sha256: Some(sha256.clone()),
                        bytes_done: size_bytes,
                        speed_bps: 0,
                    };
                    let _ = self.db.save_transfer(&tr, Some(&sha256));
                    if let Some(existing) = self.data.transfers.iter_mut().find(|t| t.id == tr_id) {
                        *existing = tr;
                    } else {
                        self.data.transfers.insert(0, tr);
                    }
                    if is_image {
                        if let Ok(img) = image::open(&saved_path) {
                            let (w, h) = (img.width(), img.height());
                            let pid = Uuid::new_v4().simple().to_string();
                            let _ = std::fs::create_dir_all(&self.thumbs_dir);
                            let thumb = img.thumbnail(360, 360);
                            let _ = thumb.to_rgb8().save_with_format(
                                self.thumbs_dir.join(format!("{pid}.jpg")),
                                image::ImageFormat::Jpeg,
                            );
                            let ph = PhotoItem {
                                id: pid,
                                filename: filename.clone(),
                                taken_at: Local::now(),
                                width: w,
                                height: h,
                                size_bytes,
                                favorite: false,
                                palette: [[72, 128, 224], [38, 72, 146], [22, 30, 52]],
                                local_path: Some(saved_path),
                                rgba_cache: None,
                                rotation_deg: 0,
                            };
                            let _ = self.db.save_photo(&ph);
                            self.data.photos.insert(0, ph);
                        }
                    }
                    self.refresh_audit();
                    self.notify_desktop("File received (HTTPS)", &filename, "File transfer", None);
                }
                ServerEvent::FileDownloadedByPhone { id, filename } => {
                    if self.transfer_toasts.remove(&id).is_some() {
                        platform::dismiss_windows_progress_toast(&id);
                    }
                    if let Some(tr) = self.data.transfers.iter_mut().find(|t| t.id == id) {
                        tr.status = "Downloaded by phone".into();
                        tr.progress = 1.0;
                        tr.bytes_done = tr.size_bytes;
                        tr.speed_bps = 0;
                    }
                    self.refresh_audit();
                    self.notify_desktop("File delivered", &filename, "File transfer", None);
                }
            }
        }

        while let Ok(res) = self.update_rx.try_recv() {
            self.update_checking = false;
            match res {
                Ok(info) => {
                    if info.has_update {
                        let can_ota = info.exe_download_url.is_some() && info.exe_sha256.is_some();
                        self.update_status = if can_ota {
                            format!(
                                "Update available: v{} (you have v{}) — SHA-256 verified in-app install ready",
                                info.latest_version, info.current_version
                            )
                        } else {
                            format!(
                                "Update available: v{} (you have v{})",
                                info.latest_version, info.current_version
                            )
                        };
                        self.update_download_url = Some(info.download_url);
                        self.update_exe_url = info.exe_download_url;
                        self.update_exe_sha256 = info.exe_sha256;
                        self.update_latest_version = Some(info.latest_version.clone());
                        self.notify_desktop(
                            "RustLink update available",
                            &format!("Version v{} is ready to install from Settings → Updates & About.", info.latest_version),
                            "Updates",
                            None,
                        );
                    } else {
                        self.update_status = format!("Up to date (v{})", info.current_version);
                        self.update_download_url = None;
                        self.update_exe_url = None;
                        self.update_exe_sha256 = None;
                        self.update_latest_version = None;
                    }
                }
                Err(e) => {
                    self.update_status = format!("Update check failed: {e}");
                    self.update_download_url = None;
                    self.update_exe_url = None;
                    self.update_exe_sha256 = None;
                    self.update_latest_version = None;
                }
            }
        }

        while let Ok(res) = self.update_install_rx.try_recv() {
            self.update_downloading = false;
            match res {
                Ok(staged) => match platform::launch_windows_update_installer(&staged) {
                    Ok(()) => {
                        self.update_status = "Restarting into updated RustLink…".into();
                        self.allow_quit = true;
                    }
                    Err(e) => {
                        self.update_status = format!("Failed starting updater: {e}");
                    }
                },
                Err(e) => {
                    self.update_status = format!("Update install failed: {e}");
                }
            }
        }

        while let Ok(res) = self.adb_scan_rx.try_recv() {
            match res {
                AdbPollResult::Devices {
                    adb_path,
                    devices,
                    snapshot,
                } => {
                    self.data.adb_available = adb_path.is_some();
                    self.data.adb_path = adb_path;
                    self.usb_direct_active = if self.settings.usb_direct_enabled {
                        devices.iter().find(|s| adb::is_usb_serial(s)).cloned()
                    } else {
                        None
                    };
                    self.data.adb_devices = devices;
                    if let Some(snap) = snapshot {
                        self.data.adb_status = format!("{} ({})", snap.model, snap.android_version);
                        let id = format!("adb-{}", snap.serial);
                        if !self.data.devices.iter().any(|d| d.id == id) {
                            self.data.devices.push(DeviceInfo {
                                id: id.clone(),
                                name: snap.model.clone(),
                                model: snap.model,
                                os_version: snap.android_version,
                                kind: DeviceKind::Android,
                                battery_percent: snap.battery_percent,
                                charging: snap.charging,
                                power_saver: false,
                                wifi_connected: true,
                                wifi_name: "ADB".into(),
                                cellular_bars: 4,
                                bluetooth_connected: self.bt_rfcomm_active,
                                dnd_enabled: false,
                                ringer_mode: RingerMode::Sound,
                                connected: true,
                                is_live_lan: false,
                                is_adb: true,
                                adb_serial: Some(snap.serial),
                                wallpaper_tint: [36, 134, 118],
                                last_updated: Local::now(),
                                paired_token: None,
                            });
                            if self.data.devices.len() == 1 {
                                self.settings.primary_device_id = Some(id);
                            }
                        }
                    } else {
                        self.data.adb_status = if self.data.adb_available {
                            "No Android USB device detected".into()
                        } else {
                            "ADB not installed".into()
                        };
                    }
                }
                AdbPollResult::Screen { result } => match result {
                    Ok(frame) => {
                        self.data.adb_screen_preview = Some((frame.preview_w, frame.preview_h, frame.rgba.clone()));
                        self.adb_screen_seq = self.adb_screen_seq.wrapping_add(1);
                        if let Ok(mut slot) = self.control_shared.latest_frame.lock() {
                            *slot = Some(frame);
                        }
                        self.control_shared.frame_seq.fetch_add(1, std::sync::atomic::Ordering::Release);
                    }
                    Err(e) => self.data.adb_status = e,
                },
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            if i.modifiers.ctrl && i.key_pressed(Key::Num1) {
                self.active_tab = MainTab::Messages;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num2) {
                self.active_tab = MainTab::Calls;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num3) {
                self.active_tab = MainTab::Photos;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num4) {
                self.active_tab = MainTab::Apps;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num5) {
                self.active_tab = MainTab::Contacts;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Comma) {
                self.active_tab = MainTab::Settings;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::P) {
                self.control_shared.mark_opened();
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::D) {
                let updated = self
                    .data
                    .active_device_mut(self.settings.primary_device_id.as_deref())
                    .map(|d| {
                        d.dnd_enabled = !d.dnd_enabled;
                        d.clone()
                    });
                if let Some(d) = updated {
                    let _ = self.db.save_device(&d, None);
                    self.server_handle.send_command(DesktopCommand::SetDnd { enabled: d.dnd_enabled });
                }
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::V) {
                let updated = self
                    .data
                    .active_device_mut(self.settings.primary_device_id.as_deref())
                    .map(|d| {
                        d.ringer_mode = d.ringer_mode.next();
                        d.clone()
                    });
                if let Some(d) = updated {
                    let _ = self.db.save_device(&d, None);
                    self.server_handle.send_command(DesktopCommand::SetRinger {
                        mode: format!("{:?}", d.ringer_mode),
                    });
                }
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::A) {
                self.settings.audio_player_enabled = !self.settings.audio_player_enabled;
                let _ = self.settings.save();
            }
            if i.modifiers.ctrl && i.key_pressed(Key::H) {
                self.show_file_transfer = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::S) {
                if let Err(e) = self.control_shared.request_screenshot() {
                    self.push_toast("Screenshot failed", e, "Screen");
                } else {
                    self.push_toast("Screenshot requested", "Waiting for phone screenshot…", "Screen");
                }
            }
            if i.key_pressed(Key::Escape) {
                self.show_shortcuts = false;
                self.show_file_transfer = false;
                self.show_guest_share = false;
                self.show_phone_files = false;
                self.show_health_panel = false;
                self.pairing.open = false;
                self.photos_ui.close_lightbox();
            }
        });
    }
}

impl eframe::App for RustLinkApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.pending_initial_hide {
            self.pending_initial_hide = false;
            if let Some(ref tray) = self.tray {
                tray.hide_main_window();
            }
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.release_background_caches();
        }
        self.drain_tray_actions(ui.ctx());
        if self.capture.is_none()
            && self.settings.run_in_background_on_close
            && !self.allow_quit
            && ui.ctx().input(|i| i.viewport().close_requested())
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if let Some(ref tray) = self.tray {
                tray.hide_main_window();
            }
            self.release_background_caches();
            if !self.shown_bg_notice {
                self.shown_bg_notice = true;
                platform::show_windows_toast(
                    "RustLink is still running",
                    "Sync and notifications stay active in the system tray until PC shutdown. Right-click the tray icon to quit.",
                );
            }
        }
        // Release GPU/RAM caches immediately when leaving image-heavy tabs
        if self.prev_tab != self.active_tab {
            if self.prev_tab == MainTab::Photos {
                self.photos_ui.release_textures();
            } else if self.prev_tab == MainTab::Apps {
                self.apps_ui.release_textures();
            }
            self.prev_tab = self.active_tab;
        }
        // Periodically trim cold pages while hidden in the tray (first trim quickly after startup)
        if let Some(ref tray) = self.tray
            && !tray.is_main_visible()
            && self.last_mem_trim.elapsed() >= StdDuration::from_secs(15)
        {
            self.release_background_caches();
        }
        self.drain_events();
        if self.allow_quit {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.poll_clipboard(ui.ctx());
        self.update_window_title(ui.ctx());
        self.handle_shortcuts(ui.ctx());
        if self.capture.is_none() {
            let focused = ui.ctx().input(|i| i.focused);
            if focused
                && !self.prev_win_focused
                && self.last_win_toast_check.elapsed() >= StdDuration::from_secs(2)
            {
                self.last_win_toast_check = Instant::now();
                self.win_toast_block_reason = platform::windows_toast_block_reason();
            }
            self.prev_win_focused = focused;
        }
        if self.pairing.open {
            ui.ctx().request_repaint_after(StdDuration::from_secs(1));
        }
        if self.settings.audio_player_enabled
            && self.data.audio.active
            && self.data.audio.playing
            && self.data.audio.duration_ms > 0
            && self.tray.as_ref().is_none_or(|t| t.is_main_visible())
        {
            ui.ctx().request_repaint_after(StdDuration::from_secs(1));
        }
        if let Some((_, started)) = &self.ring_pc_alert {
            if started.elapsed() >= StdDuration::from_secs(15) {
                platform::stop_ring_alert_sound();
                self.ring_pc_alert = None;
            } else {
                ui.ctx().request_repaint_after(StdDuration::from_millis(120));
            }
        }

        let is_dark = self.settings.effective_is_dark(self.system_is_dark);
        let wp_tint = if self.settings.use_device_wallpaper {
            self.data
                .active_device(self.settings.primary_device_id.as_deref())
                .map(|d| d.wallpaper_tint)
        } else {
            None
        };
        let p = Palette::for_mode(is_dark, wp_tint);
        apply_palette(ui.ctx(), p);

        if let Some(msg) = self.control_shared.check_timeout() {
            self.push_toast("Cast request timed out", msg, "Screen");
        }
        if let Ok(mut g) = self.control_shared.palette.lock() {
            *g = p;
        }
        self.ensure_live_stream_state(ui.ctx());
        if self.control_shared.open.load(std::sync::atomic::Ordering::Relaxed) {
            control_window::show_control_viewport(
                ui.ctx(),
                self.control_shared.clone(),
                self.cached_window_icon.clone(),
            );
        }

        // Top Navigation Bar — responsive 60px layout with larger text & labeled primary actions
        let top_w = ui.available_width();
        let wide_toolbar = top_w >= 1180.0;
        egui::Panel::top("top_nav")
            .exact_size(60.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_window)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(18, 8)),
            )
            .show(ui, |ui| {
                let outer = ui.max_rect().expand2(egui::vec2(18.0, 8.0));
                ui.painter().line_segment(
                    [egui::pos2(outer.left(), outer.bottom() - 0.5), egui::pos2(outer.right(), outer.bottom() - 0.5)],
                    Stroke::new(1.0, p.border),
                );
                let msg_unread = *self.data.unread_counts_by_tab.get("messages").unwrap_or(&0);
                let call_unread = *self.data.unread_counts_by_tab.get("calls").unwrap_or(&0);
                let ctrl_open = self.control_shared.open.load(std::sync::atomic::Ordering::Relaxed);
                let cast_state = self
                    .control_shared
                    .cast_coordinator
                    .lock()
                    .map(|c| c.state.clone())
                    .unwrap_or(crate::server::CastState::Stopped);
                let screen_lbl = match cast_state {
                    crate::server::CastState::Live { .. } => "Screen • Live",
                    crate::server::CastState::Requesting { .. } => "Screen…",
                    crate::server::CastState::Paused { .. } => "Screen • Paused",
                    _ => "Screen",
                };

                ui.horizontal_centered(|ui| {
                    // Left brand logo (user-supplied RustLink mark)
                    let (br, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
                    if self.logo_tex.is_none() {
                        let (rgba, w, h) = platform::build_app_icon_rgba();
                        let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                        self.logo_tex = Some(ui.ctx().load_texture("rustlink_logo", ci, egui::TextureOptions::LINEAR));
                    }
                    if let Some(tex) = &self.logo_tex {
                        ui.painter().image(
                            tex.id(),
                            br,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(heading("RustLink", 20.5, p.text_primary));
                    ui.add_space(if wide_toolbar { 18.0 } else { 10.0 });

                    // Main tab navigation pill bar (flows inline — never overlaps toolbar buttons!)
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(5, 4))
                        .show(ui, |ui| {
                            ui.horizontal_centered(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for (tab, icon, label, badge) in [
                                    (MainTab::Messages, icons::MESSAGE, "Messages", msg_unread),
                                    (MainTab::Calls, icons::PHONE, "Calls", call_unread),
                                    (MainTab::Photos, icons::PHOTO, "Photos", 0),
                                    (MainTab::Apps, icons::APPS, "Apps", 0),
                                    (MainTab::Contacts, icons::CONTACT, "Contacts", 0),
                                ] {
                                    let active = self.active_tab == tab;
                                    let fill = if active { p.bg_card_hover } else { Color32::TRANSPARENT };
                                    let fg = if active { p.text_primary } else { p.text_secondary };
                                    let resp = egui::Frame::new()
                                        .fill(fill)
                                        .stroke(if active { Stroke::new(1.0, p.border) } else { Stroke::NONE })
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(egui::Margin::symmetric(if wide_toolbar { 11 } else { 8 }, 6))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                ui.label(icon_text(icon, 13.5, fg, self.has_fluent_icons));
                                                ui.label(semibold(label, 13.5, fg));
                                                if badge > 0 && self.settings.show_taskbar_badges {
                                                    if active {
                                                        badge_pill(ui, badge, p);
                                                    } else {
                                                        muted_badge_pill(ui, badge, p);
                                                    }
                                                }
                                            });
                                        })
                                        .response;
                                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, label));
                                    if resp.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        self.active_tab = tab;
                                    }
                                }
                            });
                        });

                    // Right action toolbar: visible labels for primary actions + accessible tooltips on icons
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if wide_toolbar {
                            if crate::theme::labeled_toolbar_btn(
                                ui,
                                icons::SETTINGS,
                                "Settings",
                                self.active_tab == MainTab::Settings,
                                self.has_fluent_icons,
                                p,
                                "Settings (Ctrl+,)",
                            ) {
                                self.active_tab = MainTab::Settings;
                            }
                            if crate::theme::labeled_toolbar_btn(
                                ui,
                                icons::MOBILE,
                                screen_lbl,
                                ctrl_open,
                                self.has_fluent_icons,
                                p,
                                "Open Control screen window (Ctrl+P)",
                            ) {
                                self.open_control_window(ui.ctx());
                            }
                            if crate::theme::labeled_toolbar_btn(
                                ui,
                                icons::REFRESH,
                                "Sync",
                                false,
                                self.has_fluent_icons,
                                p,
                                "Refresh messages, calls, contacts, photos, and apps from phone",
                            ) {
                                self.server_handle.send_command(DesktopCommand::SyncNow);
                                self.notify_desktop("Sync requested", "Asked connected phone to refresh messages, calls, contacts, and apps.", "Sync", None);
                            }
                            if icon_square_btn(ui, icons::GLOBE, 34.0, self.show_browser_history, self.has_fluent_icons, p, "Recent websites shared from phone") {
                                self.show_browser_history = !self.show_browser_history;
                            }
                            if icon_square_btn(ui, icons::CLIPBOARD, 34.0, self.show_clipboard_pool, self.has_fluent_icons, p, "Shared clipboard pool") {
                                self.show_clipboard_pool = !self.show_clipboard_pool;
                            }
                        } else {
                            if icon_square_btn(ui, icons::SETTINGS, 34.0, self.active_tab == MainTab::Settings, self.has_fluent_icons, p, "Settings (Ctrl+,)") {
                                self.active_tab = MainTab::Settings;
                            }
                            if crate::theme::labeled_toolbar_btn(
                                ui,
                                icons::MOBILE,
                                "Screen",
                                ctrl_open,
                                self.has_fluent_icons,
                                p,
                                "Open Control screen window (Ctrl+P)",
                            ) {
                                self.open_control_window(ui.ctx());
                            }
                            if icon_square_btn(ui, icons::REFRESH, 34.0, false, self.has_fluent_icons, p, "Sync phone now") {
                                self.server_handle.send_command(DesktopCommand::SyncNow);
                                self.notify_desktop("Sync requested", "Asked connected phone to refresh messages, calls, contacts, and apps.", "Sync", None);
                            }
                            if icon_square_btn(ui, icons::GLOBE, 34.0, self.show_browser_history, self.has_fluent_icons, p, "Recent websites shared from phone") {
                                self.show_browser_history = !self.show_browser_history;
                            }
                            if icon_square_btn(ui, icons::CLIPBOARD, 34.0, self.show_clipboard_pool, self.has_fluent_icons, p, "Shared clipboard pool") {
                                self.show_clipboard_pool = !self.show_clipboard_pool;
                            }
                        }
                    });
                });
            });

        // Left Device + Notifications Rail (292px for crisp readable text)
        let compact_rail = self.active_tab == MainTab::Settings;
        egui::Panel::left("left_rail")
            .resizable(false)
            .exact_size(292.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_rail)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui, |ui| {
                let outer = ui.max_rect().expand(14.0);
                ui.painter().line_segment(
                    [egui::pos2(outer.right() - 0.5, outer.top()), egui::pos2(outer.right() - 0.5, outer.bottom())],
                    Stroke::new(1.0, p.border),
                );
                let actions = left_rail::render_left_rail(
                    ui,
                    &mut self.data,
                    &mut self.settings,
                    &mut self.notif_search,
                    &mut self.notif_expanded,
                    &mut self.active_tab,
                    compact_rail,
                    self.win_toast_block_reason.as_deref(),
                    self.bt_rfcomm_active,
                    &self.bt_status_detail,
                    self.phone_perms.as_ref(),
                    self.has_fluent_icons,
                    p,
                );
                for cmd in actions.send_command {
                    self.server_handle.send_command(cmd);
                }
                if actions.save_device_state {
                    if let Some(d) = self.data.active_device(self.settings.primary_device_id.as_deref()) {
                        let _ = self.db.save_device(d, None);
                    }
                }
                if let Some(id) = actions.removed_notif_id {
                    let _ = self.db.delete_notification(&id);
                }
                if actions.cleared_unpinned_notifs {
                    let _ = self.db.clear_unpinned_notifications();
                }
                if let Some(id) = actions.updated_notif_id {
                    if let Some(n) = self.data.notifications.iter().find(|n| n.id == id) {
                        let _ = self.db.save_notification(n);
                    }
                }
                if actions.open_pairing {
                    self.pairing.open = true;
                }
                if actions.open_health_panel {
                    self.show_health_panel = true;
                }
                if actions.open_settings_notifications {
                    self.active_tab = MainTab::Settings;
                    self.settings_section = SettingsSection::Features;
                    self.feature_tab = FeatureSettingsTab::Notifications;
                }
                if actions.open_settings_audio {
                    self.active_tab = MainTab::Settings;
                    self.settings_section = SettingsSection::Features;
                    self.feature_tab = FeatureSettingsTab::AudioPlayer;
                }
                if actions.open_file_transfer {
                    self.show_file_transfer = true;
                }
                if actions.open_browser_history {
                    self.show_browser_history = true;
                }
                if actions.refresh_connection {
                    self.refresh_host_endpoints();
                    self.trigger_adb_scan();
                    self.server_handle.send_command(DesktopCommand::SyncNow);
                    self.push_toast(
                        "Refreshing connection",
                        format!("Refreshed {} network endpoint(s); waiting for phone.", self.host_endpoints.endpoints.len()),
                        "Device",
                    );
                }
                if let Some((t, b, s)) = actions.toast_msg {
                    self.push_toast(t, b, s);
                }
            });

        // Main Content Frame (edge-to-edge obsidian canvas)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg_window)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| match self.active_tab {
                MainTab::Messages => {
                    let act = messages::render_messages(
                        ui,
                        &mut self.data,
                        &self.settings,
                        &mut self.messages_ui,
                        self.has_fluent_icons,
                        p,
                    );
                    for cmd in act.send_command {
                        self.server_handle.send_command(cmd);
                    }
                    if let Some(tid) = act.upsert_thread_id {
                        if let Some(th) = self.data.threads.iter().find(|t| t.id == tid) {
                            let _ = self.db.save_thread(th);
                        }
                    }
                    if !act.mark_read_targets.is_empty() {
                        let mut changed_notifs = false;
                        for (phone, title) in &act.mark_read_targets {
                            let p_digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
                            let p_tail = if p_digits.len() >= 6 { &p_digits[p_digits.len() - 6..] } else { "" };
                            let t_low = title.trim().to_lowercase();
                            for n in &mut self.data.notifications {
                                if !n.unread {
                                    continue;
                                }
                                let n_low = n.title.trim().to_lowercase();
                                let n_digits: String = n.title.chars().filter(|c| c.is_ascii_digit()).collect();
                                let match_title = !t_low.is_empty() && n_low == t_low;
                                let match_phone = !p_tail.is_empty() && n_digits.ends_with(p_tail);
                                if n.app_name.to_lowercase().contains("message") && (match_title || match_phone) {
                                    n.unread = false;
                                    let _ = self.db.save_notification(n);
                                    changed_notifs = true;
                                }
                            }
                        }
                        if changed_notifs {
                            self.data.recalc_unread();
                        }
                    }
                    if let Some((tid, msg)) = act.append_message {
                        let _ = self.db.append_message(&tid, &msg);
                    }
                    if let Some(tid) = act.delete_thread_id {
                        let _ = self.db.delete_thread(&tid);
                    }
                    if let Some((n, num)) = act.start_call {
                        let has_live_lan = self.data.devices.iter().any(|d| d.is_live_lan);
                        let num_cmd = num.clone();
                        match calls::trigger_call(&mut self.data, n, num) {
                            Some(call) => {
                                if !has_live_lan {
                                    if let Some(c) = self.data.calls.first() {
                                        let _ = self.db.save_call(c);
                                    }
                                    self.active_call = Some(call);
                                } else if self.server_handle.send_command(DesktopCommand::Dial { number: num_cmd }) {
                                    self.active_call = Some(call);
                                } else {
                                    self.active_call = None;
                                    self.push_toast("Phone offline", "Wait for your phone to reconnect before calling.", "Calls");
                                }
                            }
                            None => {
                                self.push_toast("No phone connected", "Pair your phone or connect ADB before placing calls.", "Calls");
                            }
                        }
                    }
                    if let Some((t, b)) = act.toast {
                        self.push_toast(t, b, "Messages");
                    }
                }
                MainTab::Calls => {
                    let act = calls::render_calls(
                        ui,
                        &mut self.data,
                        &self.settings,
                        &mut self.calls_ui,
                        self.has_fluent_icons,
                        p,
                    );
                    if let Some((n, num)) = act.start_call {
                        let has_live_lan = self.data.devices.iter().any(|d| d.is_live_lan);
                        let num_cmd = num.clone();
                        match calls::trigger_call(&mut self.data, n, num) {
                            Some(call) => {
                                if !has_live_lan {
                                    if let Some(c) = self.data.calls.first() {
                                        let _ = self.db.save_call(c);
                                    }
                                    self.active_call = Some(call);
                                } else if self.server_handle.send_command(DesktopCommand::Dial { number: num_cmd }) {
                                    self.active_call = Some(call);
                                } else {
                                    self.active_call = None;
                                    self.push_toast("Phone offline", "Wait for your phone to reconnect before calling.", "Calls");
                                }
                            }
                            None => {
                                self.push_toast("No phone connected", "Pair your phone or connect ADB before placing calls.", "Calls");
                            }
                        }
                    }
                    if let Some(name) = act.message_contact {
                        if let Some(th) = self.data.threads.iter().find(|t| t.title == name) {
                            self.messages_ui.selected_thread_id = Some(th.id.clone());
                        }
                        self.active_tab = MainTab::Messages;
                    }
                    if let Some((t, b)) = act.toast {
                        self.push_toast(t, b, "Calls");
                    }
                }
                MainTab::Photos => {
                    let act = photos::render_photos(
                        ui,
                        &mut self.data,
                        &self.settings,
                        &mut self.photos_ui,
                        &self.thumbs_dir,
                        self.has_fluent_icons,
                        p,
                    );
                    for pid in act.upsert_photo_ids {
                        if let Some(ph) = self.data.photos.iter().find(|x| x.id == pid) {
                            let _ = self.db.save_photo(ph);
                        }
                    }
                    if let Some(pid) = act.delete_photo_id {
                        let _ = self.db.delete_photo(&pid);
                    }
                    for path in act.send_to_phone_paths {
                        self.queue_outgoing_file(&path);
                    }
                    if let Some(att_name) = act.attach_to_messages {
                        self.messages_ui.pending_attachment = Some(att_name);
                        self.active_tab = MainTab::Messages;
                    }
                    if let Some((t, b)) = act.toast {
                        self.push_toast(t, b, "Photos");
                    }
                }
                MainTab::Apps => {
                    let (cast_state, cast_detail) = self.control_shared.current_cast_state();
                    let act = apps::render_apps(
                        ui,
                        &mut self.data,
                        &self.settings,
                        &mut self.apps_ui,
                        &self.app_icons_dir,
                        self.adb_screen_seq,
                        &cast_state,
                        &cast_detail,
                        self.has_fluent_icons,
                        p,
                    );
                    if act.open_file_transfer {
                        self.show_file_transfer = true;
                    }
                    if act.refresh_adb_screen {
                        self.trigger_adb_screenshot();
                    }
                    if act.open_control_window {
                        self.open_control_window(ui.ctx());
                    }
                    if act.cancel_screen_cast {
                        let was_req = cast_state.is_requesting();
                        self.control_shared.stop_screen_cast(if was_req {
                            "Cast request canceled."
                        } else {
                            "Screen cast stopped."
                        });
                        self.push_toast(
                            if was_req { "Cast request canceled" } else { "Screen cast stopped" },
                            if was_req {
                                "Canceled the pending cast request on your phone."
                            } else {
                                "Stopped active wireless screen cast."
                            },
                            "Screen",
                        );
                    }
                    if act.request_screen_cast {
                        self.open_control_window(ui.ctx());
                        match self.control_shared.request_screen_cast() {
                            Ok(_) => {
                                self.push_toast(
                                    "Screen cast requested",
                                    "Approve the prompt on your phone. Close Control screen or click Cancel to abort.",
                                    "Screen",
                                );
                            }
                            Err(msg) => {
                                self.push_toast("Phone offline", msg, "Screen");
                            }
                        }
                    }
                    if let Some(pkg) = act.launch_package {
                        self.server_handle.send_command(DesktopCommand::LaunchApp { package_name: pkg });
                    }
                    if let Some((t, b)) = act.toast {
                        self.push_toast(t, b, "Apps");
                    }
                }
                MainTab::Contacts => {
                    let act = contacts::render_contacts(
                        ui,
                        &mut self.data,
                        &self.settings,
                        &mut self.contacts_ui,
                        self.has_fluent_icons,
                        p,
                    );
                    if let Some(cid) = act.upsert_contact_id {
                        if let Some(ct) = self.data.contacts.iter().find(|c| c.id == cid) {
                            let _ = self.db.save_contact(ct);
                        }
                    }
                    if let Some((n, num)) = act.start_call {
                        let has_live_lan = self.data.devices.iter().any(|d| d.is_live_lan);
                        let num_cmd = num.clone();
                        match calls::trigger_call(&mut self.data, n, num) {
                            Some(call) => {
                                if !has_live_lan {
                                    if let Some(c) = self.data.calls.first() {
                                        let _ = self.db.save_call(c);
                                    }
                                    self.active_call = Some(call);
                                } else if self.server_handle.send_command(DesktopCommand::Dial { number: num_cmd }) {
                                    self.active_call = Some(call);
                                } else {
                                    self.active_call = None;
                                    self.push_toast("Phone offline", "Wait for your phone to reconnect before calling.", "Calls");
                                }
                            }
                            None => {
                                self.push_toast("No phone connected", "Pair your phone or connect ADB before placing calls.", "Calls");
                            }
                        }
                    }
                    if let Some(name) = act.message_contact {
                        if let Some(th) = self.data.threads.iter().find(|t| t.title == name) {
                            self.messages_ui.selected_thread_id = Some(th.id.clone());
                        }
                        self.active_tab = MainTab::Messages;
                    }
                }
                MainTab::Settings => {
                    let missing_cert_sans = self
                        .host_endpoints
                        .ip_list()
                        .iter()
                        .any(|ip| !self.cert_san_ips.iter().any(|s| s == ip));
                    let sec_info = settings_view::SecurityInfo {
                        cert_fingerprint: &self.cert_fingerprint,
                        db_path: &self.db.db_path.to_string_lossy(),
                        encryption_status: &self.encryption_status,
                        audit_count: self.audit_count,
                        recent_audit: &self.recent_audit,
                        show_audit_log: &mut self.show_audit_log,
                        lan_ip: &self.lan_ip,
                        endpoints: &self.host_endpoints.endpoints,
                        bt_mac: self.host_endpoints.bt_mac.as_deref(),
                        missing_cert_sans,
                        bt_status_detail: &self.bt_status_detail,
                        update_status: &self.update_status,
                        update_checking: self.update_checking,
                        update_downloading: self.update_downloading,
                        update_can_install: self.update_exe_url.is_some() && self.update_exe_sha256.is_some(),
                        update_download_url: self.update_download_url.as_deref(),
                        win_toast_block_reason: self.win_toast_block_reason.as_deref(),
                        usb_direct_active: self.usb_direct_active.as_deref(),
                        backup_passphrase: &mut self.backup_passphrase,
                        backup_status: &self.backup_status,
                        backup_preview: self.backup_preview.as_ref().map(|(_, pv)| pv),
                        camera_backup_count: self.camera_backup_count,
                        camera_backup_status: &self.camera_backup_status,
                    };
                    let act = settings_view::render_settings(
                        ui,
                        &mut self.data,
                        &mut self.settings,
                        &mut self.settings_section,
                        &mut self.feature_tab,
                        &mut self.settings_app_search,
                        sec_info,
                        self.has_fluent_icons,
                        p,
                    );
                    if act.open_pairing {
                        self.pairing.open = true;
                    }
                    if act.open_shortcuts {
                        self.show_shortcuts = true;
                    }
                    if act.check_updates {
                        self.trigger_update_check();
                    }
                    if act.install_update {
                        self.trigger_update_install();
                    }
                    if act.test_notification {
                        self.last_win_toast_check = Instant::now();
                        self.win_toast_block_reason = platform::windows_toast_block_reason();
                        platform::show_windows_toast(
                            "RustLink test notification",
                            "Desktop notifications are working on this PC.",
                        );
                        if let Some(ref reason) = self.win_toast_block_reason {
                            self.push_toast("Blocked by Windows", reason.clone(), "Notifications");
                        } else {
                            self.push_toast(
                                "Test notification sent",
                                "Check Windows Action Center (Win + N) for the RustLink banner.",
                                "Notifications",
                            );
                        }
                    }
                    if act.recheck_win_notifications {
                        self.last_win_toast_check = Instant::now();
                        self.win_toast_block_reason = platform::windows_toast_block_reason();
                        if self.win_toast_block_reason.is_none() {
                            self.push_toast(
                                "Windows notifications enabled",
                                "RustLink desktop banners are allowed on this PC.",
                                "Notifications",
                            );
                        } else {
                            self.push_toast(
                                "Still turned off",
                                "Enable Notifications in Windows Settings → System → Notifications.",
                                "Notifications",
                            );
                        }
                    }
                    if act.update_download_dir {
                        self.server_handle.update_download_dir(PathBuf::from(&self.settings.file_transfer_folder));
                    }
                    if act.update_camera_backup_dir {
                        self.server_handle.update_camera_backup_dir(PathBuf::from(&self.settings.camera_backup_folder));
                    }
                    if act.camera_backup_config_changed {
                        self.server_handle.send_command(DesktopCommand::ConfigureCameraBackup {
                            enabled: self.settings.camera_backup_enabled,
                            wifi_only: self.settings.camera_backup_wifi_only,
                            trigger_now: false,
                        });
                    }
                    if act.camera_backup_now {
                        let sent = self.server_handle.send_command(DesktopCommand::ConfigureCameraBackup {
                            enabled: true,
                            wifi_only: false,
                            trigger_now: true,
                        });
                        self.camera_backup_status = if sent {
                            "Requested incremental camera backup from phone…".into()
                        } else {
                            "Phone is offline — connect first.".into()
                        };
                    }
                    if act.create_encrypted_backup {
                        let def = format!("rustlink-backup-{}.rlbak", Local::now().format("%Y%m%d-%H%M"));
                        if let Some(path) = rfd::FileDialog::new().set_file_name(&def).save_file() {
                            match crate::backup::write_encrypted_backup(
                                &path,
                                &self.data,
                                &self.vault,
                                Some(&self.backup_passphrase),
                            ) {
                                Ok(sz) => {
                                    let ts = Local::now().format("%Y-%m-%d %H:%M").to_string();
                                    self.settings.last_backup_at = Some(ts);
                                    let _ = self.settings.save();
                                    self.backup_status = format!("Saved encrypted backup ({sz} bytes) to {}", path.display());
                                    self.db.log_audit("backup_created", &path.to_string_lossy());
                                    self.refresh_audit();
                                }
                                Err(e) => self.backup_status = format!("Backup failed: {e}"),
                            }
                        }
                    }
                    if act.export_portable_backup {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            let target = dir.join(format!("RustLink-Export-{}", Local::now().format("%Y%m%d-%H%M")));
                            match crate::backup::export_portable_bundle(&target, &self.data) {
                                Ok(files) => {
                                    self.backup_status = format!("Exported {} files to {}", files.len(), target.display());
                                    platform::open_path_or_url(&target.to_string_lossy());
                                }
                                Err(e) => self.backup_status = format!("Export failed: {e}"),
                            }
                        }
                    }
                    if act.pick_restore_backup {
                        if let Some(path) = rfd::FileDialog::new().add_filter("RustLink backup", &["rlbak"]).pick_file() {
                            match crate::backup::read_encrypted_backup(&path, &self.vault, Some(&self.backup_passphrase)) {
                                Ok(pv) => {
                                    self.backup_status = "Preview ready — click Confirm restore to import.".into();
                                    self.backup_preview = Some((path, pv));
                                }
                                Err(e) => {
                                    self.backup_preview = None;
                                    self.backup_status = e;
                                }
                            }
                        }
                    }
                    if act.confirm_restore_backup {
                        if let Some((_, pv)) = self.backup_preview.take() {
                            match self.db.apply_backup_bundle(&pv.bundle) {
                                Ok(()) => {
                                    self.data = self.db.load_into_app_data(&AppData::empty());
                                    self.backup_status = format!(
                                        "Restored {} contacts, {} threads, {} calls, {} apps.",
                                        pv.contacts_count, pv.threads_count, pv.calls_count, pv.apps_count
                                    );
                                    self.refresh_audit();
                                }
                                Err(e) => self.backup_status = format!("Restore failed: {e}"),
                            }
                        }
                    }
                    if act.cancel_restore_backup {
                        self.backup_preview = None;
                        self.backup_status.clear();
                    }
                    if let Some(dev_id) = act.remove_device_id {
                        let _ = self.db.remove_device(&dev_id);
                        self.db.log_audit("device_removed", &dev_id);
                        if self.data.devices.is_empty() {
                            self.clear_synced_phone_data();
                        }
                        self.refresh_audit();
                    }
                    if act.primary_changed.is_some() {
                        self.clear_synced_phone_data();
                        self.server_handle.send_command(DesktopCommand::SyncNow);
                        self.push_toast("Device switched", "Cleared old phone data and requested a fresh sync.", "Device");
                    }
                    if act.refresh_endpoints {
                        self.refresh_host_endpoints();
                        self.push_toast(
                            "Endpoints refreshed",
                            format!("Found {} active IP(s).", self.host_endpoints.endpoints.len()),
                            "Network",
                        );
                    }
                    if act.rotate_tls_cert {
                        let san_ips = self.host_endpoints.ip_list();
                        match TlsIdentity::rotate(&self.tls_dir, &san_ips, &self.vault) {
                            Ok(new_id) => {
                                self.cert_fingerprint = new_id.fingerprint_colon.clone();
                                self.cert_fingerprint_hex = new_id.fingerprint_hex.clone();
                                self.cert_san_ips = new_id.san_ips.clone();
                                self.server_handle.update_tls(
                                    new_id.server_config,
                                    self.cert_fingerprint.clone(),
                                    self.cert_fingerprint_hex.clone(),
                                );
                                self.pairing.refresh(
                                    &self.host_endpoints,
                                    self.settings.server_port,
                                    &self.cert_fingerprint,
                                    &self.cert_fingerprint_hex,
                                );
                                self.server_handle.update_pairing(&self.pairing.pin_code, &self.pairing.session_token);
                                self.db.log_audit("tls_cert_rotated", "Generated new ECDSA P-256 certificate with updated SANs");
                                self.refresh_audit();
                                self.push_toast("Certificate rotated", "Updated SANs; re-pin your phone to the new SHA-256 fingerprint.", "Security");
                            }
                            Err(e) => self.push_toast("Rotation failed", e, "Security"),
                        }
                    }
                    if act.revoke_all_devices {
                        let n = self.db.revoke_all_paired_tokens().unwrap_or(0);
                        self.data.devices.retain(|d| !d.is_live_lan);
                        self.settings.primary_device_id = self.data.devices.first().map(|d| d.id.clone());
                        let _ = self.settings.save();
                        self.clear_synced_phone_data();
                        self.db.log_audit("devices_revoked", &format!("Revoked {n} paired device token(s)"));
                        self.refresh_audit();
                        self.push_toast("Devices revoked", format!("Invalidated {n} paired token(s) and cleared synced data."), "Security");
                    }
                    if act.export_diagnostics {
                        match self.db.export_redacted_diagnostics(&self.cert_fingerprint) {
                            Ok(json) => {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_file_name("rustlink-diagnostics.json")
                                    .save_file()
                                {
                                    if std::fs::write(&path, json).is_ok() {
                                        self.db.log_audit("diagnostics_exported", "Exported redacted JSON diagnostics");
                                        self.refresh_audit();
                                        self.push_toast("Diagnostics exported", path.to_string_lossy().to_string(), "Security");
                                    }
                                }
                            }
                            Err(e) => self.push_toast("Export failed", e, "Security"),
                        }
                    }
                    if act.refresh_audit_log {
                        self.refresh_audit();
                    }
                    if let Some(enabled) = act.startup_changed {
                        if let Some(ref tray) = self.tray {
                            tray.set_startup_checked(enabled);
                        }
                    }
                    if act.quit_app {
                        self.allow_quit = true;
                        self.stop_live_stream();
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if let Some(enabled) = act.toggle_sample_data {
                        if enabled {
                            let sample = AppData::with_sample_data();
                            let _ = self.db.seed_from_app_data(&sample);
                            self.data = self.db.load_into_app_data(&sample);
                            self.trigger_adb_scan();
                        } else {
                            let _ = self.db.clear_sample_data();
                            self.data.clear_sample_data();
                        }
                    }
                    if let Some((t, b)) = act.toast {
                        self.push_toast(t, b, "Settings");
                    }
                }
            });

        // Modals & overlays
        let pair_act = pairing::render_pairing_modal(ui.ctx(), &mut self.pairing, &self.data, p);
        if pair_act.refresh_endpoints {
            self.refresh_host_endpoints();
            self.push_toast(
                "Endpoints refreshed",
                format!("Found {} active IP(s).", self.host_endpoints.endpoints.len()),
                "Pairing",
            );
        } else if pair_act.refresh_code {
            self.pairing.refresh(
                &self.host_endpoints,
                self.settings.server_port,
                &self.cert_fingerprint,
                &self.cert_fingerprint_hex,
            );
            self.server_handle
                .update_pairing(&self.pairing.pin_code, &self.pairing.session_token);
        }
        if pair_act.rescan_adb {
            self.trigger_adb_scan();
        }
        if let Some((t, b)) = pair_act.toast {
            self.push_toast(t, b, "Pairing");
        }

        dialogs::render_shortcuts_dialog(ui.ctx(), &mut self.show_shortcuts, p);
        let ft_act = dialogs::render_file_transfer_window(
            ui.ctx(),
            &mut self.show_file_transfer,
            &mut self.data,
            &self.settings,
            self.has_fluent_icons,
            p,
        );
        for (item, sha) in ft_act.queued_files {
            let fname = item.filename.clone();
            let _ = self.db.save_transfer(&item, if sha.is_empty() { None } else { Some(&sha) });
            self.db.log_audit("file_queued", &fname);
            let sent = self.server_handle.send_command(DesktopCommand::FileAvailable {
                id: item.id,
                filename: fname.clone(),
                size_bytes: item.size_bytes,
                sha256: sha,
            });
            self.refresh_audit();
            let msg = if sent {
                format!("Sending {fname} to phone…")
            } else {
                format!("Staged {fname} (will send when phone reconnects)")
            };
            self.notify_desktop("File queued", &msg, "File transfer", None);
        }
        for err in ft_act.errors {
            self.notify_desktop("File send failed", &err, "File transfer", None);
        }
        if ft_act.open_guest_share {
            self.show_file_transfer = false;
            self.show_guest_share = true;
        }
        if ft_act.open_phone_files {
            self.show_file_transfer = false;
            self.show_phone_files = true;
            self.phone_browser.loading = true;
            self.phone_browser.error = None;
            self.server_handle.send_command(DesktopCommand::ListPhoneFiles {
                req_id: Uuid::new_v4().simple().to_string()[..8].to_string(),
                folder: self.phone_browser.folder.clone(),
            });
        }

        // #1 Guest Web Send modal lifecycle & expiry tick
        self.guest_share.sync_expiry();
        if self.guest_share.status.active {
            ui.ctx().request_repaint_after(StdDuration::from_secs(1));
        }
        let guest_act = dialogs::render_guest_share_window(
            ui.ctx(),
            &mut self.show_guest_share,
            &self.guest_share.status,
            &self.lan_ip,
            &mut self.guest_duration_mins,
            &mut self.guest_allow_upload,
            p,
        );
        if guest_act.start {
            let paths: Vec<PathBuf> = self.guest_share.status.files.iter().map(|f| f.path.clone()).collect();
            self.guest_share.start(
                &self._rt,
                self.settings.server_port,
                self.guest_duration_mins,
                self.guest_allow_upload,
                PathBuf::from(&self.settings.file_transfer_folder),
                paths,
                self.tx_to_ui.clone(),
                ui.ctx().clone(),
            );
            if self.guest_share.status.active {
                self.push_toast("Guest link ready", "Share the QR code or link over local Wi-Fi.", "Guest share");
            }
        }
        if guest_act.stop {
            self.guest_share.stop();
            self.push_toast("Guest link stopped", "Closed temporary HTTP listener.", "Guest share");
        }
        if !guest_act.add_files.is_empty() {
            self.guest_share.add_files(&guest_act.add_files);
        }
        if let Some(id) = guest_act.remove_file_id {
            self.guest_share.remove_file(&id);
        }
        if let Some(allow) = guest_act.toggle_allow_upload {
            self.guest_share.set_allow_upload(allow);
        }
        if let Some(url) = guest_act.copy_url {
            if platform::set_clipboard_text(&url) {
                self.push_toast("Copied guest link", url, "Guest share");
            }
        }

        // #3 Remote Phone File Browser modal
        let pb_act = dialogs::render_phone_files_window(
            ui.ctx(),
            &mut self.show_phone_files,
            &mut self.phone_browser,
            p,
        );
        // #2 Clickable Health & Phone Permissions Panel
        let (hp_name, hp_conn) = self
            .data
            .active_device(self.settings.primary_device_id.as_deref())
            .map(|d| (d.name.clone(), d.connected))
            .unwrap_or_else(|| ("No phone paired".to_string(), false));
        let hp_act = dialogs::render_health_panel_window(
            ui.ctx(),
            &mut self.show_health_panel,
            &hp_name,
            hp_conn,
            &self.lan_ip,
            self.settings.server_port,
            &self.cert_fingerprint,
            &self.host_endpoints.endpoints,
            self.bt_rfcomm_active,
            &self.bt_status_detail,
            self.phone_perms.as_ref(),
            p,
        );
        if hp_act.refresh {
            self.server_handle.send_command(DesktopCommand::SyncNow);
            self.push_toast("Status refresh requested", "Asked phone to resend permissions and status.", "Device");
        }
        if hp_act.prompt_phone {
            if self.server_handle.send_command(DesktopCommand::OpenPermissions) {
                self.push_toast("Prompt sent", "Sent a Permissions alert to your phone.", "Device");
            } else {
                self.push_toast("Phone offline", "Connect your phone first to send a prompt.", "Device");
            }
        }
        if hp_act.copy_diagnostics {
            let missing = self
                .phone_perms
                .as_ref()
                .map(|r| r.missing_labels().join(", "))
                .unwrap_or_else(|| "unknown".into());
            let diag = format!(
                "RustLink v{}\nDevice: {} ({})\nServer: {}:{} (TLS {})\nBT RFCOMM PC: {} ({})\nBT Phone: {}\nMissing perms: {}",
                env!("CARGO_PKG_VERSION"),
                hp_name,
                if hp_conn { "connected" } else { "offline" },
                self.lan_ip,
                self.settings.server_port,
                &self.cert_fingerprint.chars().take(16).collect::<String>(),
                self.bt_rfcomm_active,
                self.bt_status_detail,
                self.phone_perms.as_ref().map(|r| r.bluetooth_state.as_str()).unwrap_or("none"),
                if missing.is_empty() { "none" } else { &missing }
            );
            if platform::set_clipboard_text(&diag) {
                self.push_toast("Copied diagnostics", "Health summary copied to clipboard.", "Device");
            }
        }
        if let Some(folder) = pb_act.refresh_folder {
            let sent = self.server_handle.send_command(DesktopCommand::ListPhoneFiles {
                req_id: Uuid::new_v4().simple().to_string()[..8].to_string(),
                folder,
            });
            if !sent {
                self.phone_browser.loading = false;
                self.phone_browser.error = Some("Phone is offline — connect your phone and click Refresh.".into());
            }
        }
        if let Some(entry) = pb_act.download {
            self.server_handle.send_command(DesktopCommand::PullPhoneFile {
                req_id: Uuid::new_v4().simple().to_string()[..8].to_string(),
                uri: entry.uri,
                name: entry.name.clone(),
                size_bytes: entry.size_bytes,
            });
            self.push_toast("Download requested", format!("Pulling {} from phone…", entry.name), "Phone files");
        }
        if let Some((uri, name)) = pb_act.delete {
            self.server_handle.send_command(DesktopCommand::DeletePhoneFile {
                req_id: Uuid::new_v4().simple().to_string()[..8].to_string(),
                uri,
                name,
            });
        }
        dialogs::render_browser_history_window(ui.ctx(), &mut self.show_browser_history, &self.data, p);
        let clip_act = dialogs::render_clipboard_pool_window(
            ui.ctx(),
            &mut self.show_clipboard_pool,
            &self.data,
            self.settings.cross_device_copy_paste,
            p,
        );
        if clip_act.toggle_auto_sync {
            self.settings.cross_device_copy_paste = !self.settings.cross_device_copy_paste;
            let _ = self.settings.save();
            let msg = if self.settings.cross_device_copy_paste {
                "Shared clipboard auto-sync enabled."
            } else {
                "Shared clipboard auto-sync paused."
            };
            self.notify_desktop("Clipboard sync", msg, "Clipboard", None);
        }
        if clip_act.push_pc {
            self.push_pc_clipboard_to_pool(true, true);
        }
        if let Some(txt) = clip_act.copy_text {
            if platform::set_clipboard_text(&txt) {
                self.last_clipboard = txt;
                self.notify_desktop("Copied", "Copied pool item to Windows clipboard.", "Clipboard", None);
            } else {
                self.notify_desktop("Copy failed", "Windows clipboard is currently busy.", "Clipboard", None);
            }
        }
        if let Some(txt) = clip_act.send_text {
            let ts_ms = Local::now().timestamp_millis();
            self.last_clipboard = txt.clone();
            let _ = platform::set_clipboard_text(&txt);
            self.record_clipboard_pool(txt.clone(), "pc", ts_ms);
            let ok = self.server_handle.send_command(DesktopCommand::Clipboard {
                text: txt,
                ts_ms,
                source: "pc".into(),
            });
            if ok {
                self.notify_desktop("Clipboard sent", "Sent pool item to your phone.", "Clipboard", None);
            } else {
                self.notify_desktop("Phone offline", "Reconnect your phone to send this item.", "Clipboard", None);
            }
        }
        if let Some(call_action) =
            dialogs::render_active_call_overlay(ui.ctx(), &mut self.active_call, self.has_fluent_icons, p)
        {
            match call_action {
                dialogs::CallOverlayAction::Answer => {
                    self.server_handle.send_command(DesktopCommand::AnswerCall);
                }
                dialogs::CallOverlayAction::SetMute(muted) => {
                    self.server_handle.send_command(DesktopCommand::SetCallMute { muted });
                }
                dialogs::CallOverlayAction::SetAudioToPc(to_pc) => {
                    self.server_handle.send_command(DesktopCommand::SetCallAudioRoute { to_pc });
                }
                dialogs::CallOverlayAction::End => {
                    self.server_handle.send_command(DesktopCommand::EndCall);
                }
            }
        }
        if dialogs::render_ring_pc_overlay(ui.ctx(), &mut self.ring_pc_alert, self.has_fluent_icons, p) {
            platform::stop_ring_alert_sound();
        }
        if let Some((code, started)) = self.pending_otp_clear.clone() {
            let secs = self.settings.otp_auto_clear_secs as u64;
            if secs == 0 {
                self.pending_otp_clear = None;
            } else if started.elapsed() >= StdDuration::from_secs(secs) {
                self.pending_otp_clear = None;
                if platform::get_clipboard_text().as_deref() == Some(code.as_str()) {
                    let _ = platform::set_clipboard_text("");
                    self.last_clipboard.clear();
                    self.push_toast("OTP cleared", "Removed verification code from clipboard.", "Security");
                }
            } else {
                ui.ctx().request_repaint_after(StdDuration::from_secs(1));
            }
        }
        if let Some((copied_val, is_otp)) =
            dialogs::render_toasts(ui, &mut self.toasts, &self.settings, self.active_call.is_some(), p)
        {
            if platform::set_clipboard_text(&copied_val) {
                self.last_clipboard = copied_val.clone();
                if is_otp && self.settings.otp_auto_clear_secs > 0 {
                    self.pending_otp_clear = Some((copied_val.clone(), Instant::now()));
                    self.push_toast(
                        "OTP copied",
                        format!("Will auto-clear clipboard in {}s.", self.settings.otp_auto_clear_secs),
                        "Security",
                    );
                }
            }
        }
        self.tick_capture(ui.ctx());
    }
}

impl Drop for RustLinkApp {
    fn drop(&mut self) {
        platform::stop_ring_alert_sound();
        self.stop_live_stream();
    }
}

fn sha256_bytes_fallback() -> [u8; 32] {
    let tok = crate::crypto::random_token_hex();
    crate::crypto::sha256_bytes(tok.as_bytes())
}

const SYNC_COLORS: &[[u8; 3]] = &[
    [0, 120, 212],
    [16, 137, 62],
    [180, 76, 160],
    [202, 80, 16],
    [0, 153, 188],
    [135, 100, 184],
];

fn ts_from_millis(ms: i64) -> DateTime<Local> {
    if ms > 0 {
        chrono::DateTime::from_timestamp_millis(ms)
            .map(|d| d.with_timezone(&Local))
            .unwrap_or_else(Local::now)
    } else {
        Local::now()
    }
}

/// Inserts an entry into the bounded 20-item clipboard pool, deduplicating consecutive
/// identical entries from the same source. Returns `true` when the item should be persisted.
pub(crate) fn insert_clipboard_pool_entry(
    history: &mut Vec<crate::state::ClipboardPoolItem>,
    text: String,
    source: &str,
    timestamp: DateTime<Local>,
) -> bool {
    if let Some(first) = history.first_mut()
        && first.text == text
        && first.source == source
    {
        first.timestamp = timestamp;
        return false;
    }
    history.insert(
        0,
        crate::state::ClipboardPoolItem {
            text,
            source: source.to_string(),
            timestamp,
        },
    );
    history.truncate(20);
    true
}

/// Decides whether an incoming phone clipboard update should overwrite the local pool.
/// Suppresses echoes of the exact same text at an older/equal timestamp and ignores stale
/// phone packets that predate a newer PC copy (allowing 5 s clock-skew tolerance).
pub(crate) fn should_accept_incoming_clipboard(
    incoming_text: &str,
    incoming_ts_ms: i64,
    last_local_clipboard: &str,
    pool_ts_ms: i64,
    pool_source: &str,
) -> bool {
    if incoming_text.trim().is_empty() {
        return false;
    }
    if incoming_text == last_local_clipboard && incoming_ts_ms <= pool_ts_ms {
        return false;
    }
    if pool_ts_ms > 0 && pool_source == "pc" && incoming_ts_ms + 5_000 < pool_ts_ms {
        return false;
    }
    true
}

#[cfg(test)]
mod clipboard_pool_tests {
    use super::{insert_clipboard_pool_entry, should_accept_incoming_clipboard, ts_from_millis};
    use crate::state::ClipboardPoolItem;

    #[test]
    fn dedupes_consecutive_same_source_and_caps_at_20() {
        let mut hist: Vec<ClipboardPoolItem> = Vec::new();
        assert!(insert_clipboard_pool_entry(&mut hist, "alpha".into(), "pc", ts_from_millis(1000)));
        // Exact duplicate from same source updates timestamp without inserting a duplicate row
        assert!(!insert_clipboard_pool_entry(&mut hist, "alpha".into(), "pc", ts_from_millis(2000)));
        assert_eq!(hist.len(), 1);
        // Same text arriving from opposite source records source transition cleanly
        assert!(insert_clipboard_pool_entry(&mut hist, "alpha".into(), "phone", ts_from_millis(3000)));
        assert_eq!(hist.len(), 2);

        for i in 0..25 {
            assert!(insert_clipboard_pool_entry(
                &mut hist,
                format!("item-{i}"),
                "phone",
                ts_from_millis(4000 + i),
            ));
        }
        assert_eq!(hist.len(), 20);
        assert_eq!(hist[0].text, "item-24");
    }

    #[test]
    fn suppresses_echo_and_stale_phone_overwrite() {
        // Exact echo with equal or older timestamp is ignored
        assert!(!should_accept_incoming_clipboard("hello", 10_000, "hello", 10_000, "phone"));
        assert!(!should_accept_incoming_clipboard("hello", 9_000, "hello", 10_000, "pc"));
        // Stale phone clip well behind a newer PC clip is ignored
        assert!(!should_accept_incoming_clipboard("old", 10_000, "new-pc", 20_000, "pc"));
        // Fresh phone clip within clock-skew tolerance or newer is accepted
        assert!(should_accept_incoming_clipboard("fresh", 18_000, "new-pc", 20_000, "pc"));
        assert!(should_accept_incoming_clipboard("fresh", 25_000, "new-pc", 20_000, "pc"));
        // Whitespace-only input is never accepted
        assert!(!should_accept_incoming_clipboard("   ", 30_000, "a", 10_000, "phone"));
    }
}

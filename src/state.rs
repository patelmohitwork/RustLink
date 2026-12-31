use chrono::{DateTime, Duration, Local};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainTab {
    Messages,
    Calls,
    Photos,
    Apps,
    Contacts,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    MyDevices,
    Features,
    Help,
    UpdatesAndAbout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureSettingsTab {
    Messages,
    Calls,
    Notifications,
    Photos,
    Contacts,
    AppsAndScreen,
    AudioPlayer,
    CrossDevice,
    InstantHotspot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    Android,
    Ios,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RingerMode {
    Sound,
    Vibrate,
    Silent,
}

impl RingerMode {
    pub fn next(self) -> Self {
        match self {
            RingerMode::Sound => RingerMode::Vibrate,
            RingerMode::Vibrate => RingerMode::Silent,
            RingerMode::Silent => RingerMode::Sound,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            RingerMode::Sound => "Volume on",
            RingerMode::Vibrate => "Vibrate mode",
            RingerMode::Silent => "Volume off",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhonePermissionReport {
    pub app_version: String,
    pub android_sdk: u32,
    pub bluetooth_state: String,
    pub nearby_devices: Option<bool>,
    pub notifications_post: Option<bool>,
    pub notification_listener: Option<bool>,
    pub sms_read: Option<bool>,
    pub contacts_read: Option<bool>,
    pub call_log_read: Option<bool>,
    pub phone_state: Option<bool>,
    pub answer_calls: Option<bool>,
    pub photos_read: Option<bool>,
    pub camera: Option<bool>,
    pub accessibility: Option<bool>,
    pub battery_unrestricted: Option<bool>,
}

impl PhonePermissionReport {
    /// Human-readable labels for permissions explicitly reported as missing by the phone.
    pub fn missing_labels(&self) -> Vec<&'static str> {
        let checks = [
            (self.nearby_devices, "Nearby devices"),
            (self.notification_listener, "Notification access"),
            (self.notifications_post, "Notifications"),
            (self.sms_read, "SMS"),
            (self.contacts_read, "Contacts"),
            (self.call_log_read, "Call log"),
            (self.phone_state, "Phone state"),
            (self.answer_calls, "Answer/end calls"),
            (self.photos_read, "Photos"),
            (self.camera, "Camera"),
            (self.accessibility, "Accessibility (cast touch/shot)"),
            (self.battery_unrestricted, "Unrestricted battery"),
        ];
        checks
            .into_iter()
            .filter_map(|(flag, label)| if flag == Some(false) { Some(label) } else { None })
            .collect()
    }
}

/// Returns a specific, honest reason why Bluetooth auto-IP discovery is unavailable.
pub fn bt_unavailable_reason(
    pc_rfcomm_active: bool,
    pc_bt_detail: &str,
    report: Option<&PhonePermissionReport>,
) -> String {
    if !pc_rfcomm_active {
        let d = pc_bt_detail.trim();
        if !d.is_empty() {
            return format!("BT discovery off • PC: {d}");
        }
        return "BT discovery off • PC Bluetooth listener unavailable.".into();
    }
    match report.map(|r| r.bluetooth_state.as_str()).unwrap_or("") {
        "no_permission" => "BT discovery off • Grant Nearby devices permission on phone.".into(),
        "bt_off" => "BT discovery off • Turn on Bluetooth on phone.".into(),
        "not_paired" => "BT discovery off • Pair this PC in phone Bluetooth settings.".into(),
        "no_mac" => "BT discovery off • PC Bluetooth MAC not available.".into(),
        _ => "BT discovery off • Check Bluetooth & Nearby devices on phone.".into(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub model: String,
    pub os_version: String,
    pub kind: DeviceKind,
    pub battery_percent: u8,
    pub charging: bool,
    pub power_saver: bool,
    pub wifi_connected: bool,
    pub wifi_name: String,
    pub cellular_bars: u8, // 0..=4
    pub bluetooth_connected: bool,
    pub dnd_enabled: bool,
    pub ringer_mode: RingerMode,
    pub connected: bool,
    pub is_live_lan: bool,
    pub is_adb: bool,
    pub adb_serial: Option<String>,
    pub wallpaper_tint: [u8; 3],
    pub last_updated: DateTime<Local>,
    pub paired_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub sender: String,
    pub body: String,
    pub timestamp: DateTime<Local>,
    pub from_me: bool,
    pub attachment_name: Option<String>,
    pub attachment_kind: Option<String>, // "image" | "file" | "audio"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageThread {
    pub id: String,
    pub title: String,
    pub participants: Vec<String>,
    pub phone_number: String,
    pub is_group: bool,
    pub pinned: bool,
    pub muted: bool,
    pub unread_count: u32,
    pub birthday_today: bool,
    pub avatar_color: [u8; 3],
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallDirection {
    Incoming,
    Outgoing,
    Missed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallRecord {
    pub id: String,
    pub name: String,
    pub number: String,
    pub direction: CallDirection,
    pub timestamp: DateTime<Local>,
    pub duration_secs: u32,
    pub avatar_color: [u8; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub phone_numbers: Vec<(String, String)>, // (label, number)
    pub email: Option<String>,
    pub company: Option<String>,
    pub favorite: bool,
    pub birthday_today: bool,
    pub avatar_color: [u8; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationItem {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp: DateTime<Local>,
    pub pinned: bool,
    pub unread: bool,
    pub supports_reply: bool,
    pub accent: [u8; 3],
    pub quick_reply_draft: String,
    pub reply_expanded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhotoItem {
    pub id: String,
    pub filename: String,
    pub taken_at: DateTime<Local>,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub favorite: bool,
    pub palette: [[u8; 3]; 3],
    #[serde(skip)]
    pub local_path: Option<String>,
    #[serde(skip)]
    #[allow(dead_code)]
    pub rgba_cache: Option<(u32, u32, Vec<u8>)>,
    pub rotation_deg: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhoneAppItem {
    pub id: String,
    pub name: String,
    pub package_name: String,
    pub category: String,
    pub favorite: bool,
    pub recent: bool,
    pub accent: [u8; 3],
    pub glyph: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTransferItem {
    pub id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub outgoing: bool,
    pub progress: f32,
    pub status: String,
    pub timestamp: DateTime<Local>,
    pub saved_path: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub bytes_done: u64,
    #[serde(skip)]
    pub speed_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserHistoryItem {
    pub title: String,
    pub url: String,
    pub device_name: String,
    pub visited_at: DateTime<Local>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioState {
    pub active: bool,
    pub playing: bool,
    pub source_app: String,
    pub title: String,
    pub artist: String,
    pub progress: f32,
    #[serde(default)]
    pub position_ms: u64,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub playback_speed: f32,
    #[serde(skip)]
    pub position_updated_at: Option<std::time::Instant>,
}

impl AudioState {
    pub fn live_position_ms(&self) -> u64 {
        let extra = if self.playing
            && let Some(t) = self.position_updated_at
        {
            let speed = if self.playback_speed > 0.05 { self.playback_speed as f64 } else { 1.0 };
            (t.elapsed().as_millis() as f64 * speed) as u64
        } else {
            0
        };
        let raw = self.position_ms.saturating_add(extra);
        if self.duration_ms > 0 {
            raw.min(self.duration_ms)
        } else {
            raw
        }
    }

    pub fn live_progress(&self) -> f32 {
        if self.duration_ms > 0 {
            (self.live_position_ms() as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            self.progress.clamp(0.0, 1.0)
        }
    }
}

pub fn format_mm_ss(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    if mins >= 60 {
        format!("{}:{:02}:{:02}", mins / 60, mins % 60, secs)
    } else {
        format!("{mins}:{secs:02}")
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ActiveCall {
    pub name: String,
    pub number: String,
    pub status: String,
    pub is_live: bool,
    pub ringing: bool,
    pub started_at: DateTime<Local>,
    pub muted: bool,
    pub speaker: bool,
    pub on_pc: bool,
    pub minimized: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ToastBanner {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source: String,
    pub created_at: DateTime<Local>,
    pub action_label: Option<String>,
    pub action_copy_text: Option<String>,
    pub is_otp: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallFilter {
    All,
    Missed,
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoFilter {
    All,
    Favorites,
    Recent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoSort {
    RecentFirst,
    OldestFirst,
    NameAsc,
    NameDesc,
    SizeDesc,
    SizeAsc,
}

impl PhotoSort {
    pub const ALL: [Self; 6] = [
        Self::RecentFirst,
        Self::OldestFirst,
        Self::NameAsc,
        Self::NameDesc,
        Self::SizeDesc,
        Self::SizeAsc,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::RecentFirst => "Recent → Oldest",
            Self::OldestFirst => "Oldest → Recent",
            Self::NameAsc => "Name A → Z",
            Self::NameDesc => "Name Z → A",
            Self::SizeDesc => "Largest first",
            Self::SizeAsc => "Smallest first",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSort {
    NameAsc,
    NameDesc,
    PackageAsc,
}

impl AppSort {
    pub const ALL: [Self; 3] = [Self::NameAsc, Self::NameDesc, Self::PackageAsc];
    pub fn label(self) -> &'static str {
        match self {
            Self::NameAsc => "Name A → Z",
            Self::NameDesc => "Name Z → A",
            Self::PackageAsc => "Package A → Z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactSort {
    FavoritesFirst,
    NameAsc,
    NameDesc,
}

impl ContactSort {
    pub const ALL: [Self; 3] = [Self::FavoritesFirst, Self::NameAsc, Self::NameDesc];
    pub fn label(self) -> &'static str {
        match self {
            Self::FavoritesFirst => "Favorites first",
            Self::NameAsc => "Name A → Z",
            Self::NameDesc => "Name Z → A",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingTab {
    QrCode,
    ManualPin,
    AdbUsb,
}

#[allow(dead_code)]
pub struct PairingSession {
    pub open: bool,
    pub tab: PairingTab,
    pub target_kind: DeviceKind,
    pub pin_code: String,
    pub session_token: String,
    pub cert_fingerprint: String,
    pub cert_fingerprint_hex: String,
    pub endpoints: Vec<crate::network::NetworkEndpoint>,
    pub bt_mac: Option<String>,
    pub primary_ip: String,
    pub port: u16,
    pub payload_json: String,
    pub created_at: DateTime<Local>,
    pub pin_expires_at: DateTime<Local>,
    pub qr_matrix: Vec<Vec<bool>>,
    pub pair_url: String,
    pub status_message: String,
}

impl PairingSession {
    pub fn new(
        host: &crate::network::HostEndpoints,
        port: u16,
        cert_fingerprint_colon: &str,
        cert_fingerprint_hex: &str,
    ) -> Self {
        let token = crate::crypto::random_token_hex()[..24].to_string();
        let pin = crate::crypto::random_pin_6();
        let now = Local::now();
        let primary_ip = host.primary_ip();
        let payload = crate::network::PairingPayload::from_host(
            host,
            port,
            &pin,
            &token,
            cert_fingerprint_hex,
        );
        let url = payload.to_hybrid_url(&primary_ip);
        let payload_json = payload.to_pretty_json();
        let qr_matrix = build_qr_matrix(&url);
        Self {
            open: false,
            tab: PairingTab::QrCode,
            target_kind: DeviceKind::Android,
            pin_code: pin,
            session_token: token,
            cert_fingerprint: cert_fingerprint_colon.to_string(),
            cert_fingerprint_hex: cert_fingerprint_hex.to_string(),
            endpoints: host.endpoints.clone(),
            bt_mac: host.bt_mac.clone(),
            primary_ip,
            port,
            payload_json,
            created_at: now,
            pin_expires_at: now + Duration::seconds(300),
            qr_matrix,
            pair_url: url,
            status_message: "Hybrid QR embeds all active IPs (LAN → Wi-Fi → Tailscale/VPN), BT MAC, and TLS SHA-256 pin.".into(),
        }
    }

    pub fn refresh(
        &mut self,
        host: &crate::network::HostEndpoints,
        port: u16,
        cert_fingerprint_colon: &str,
        cert_fingerprint_hex: &str,
    ) {
        let was_open = self.open;
        let tab = self.tab;
        let kind = self.target_kind;
        *self = Self::new(host, port, cert_fingerprint_colon, cert_fingerprint_hex);
        self.open = was_open;
        self.tab = tab;
        self.target_kind = kind;
    }

    pub fn base_url(&self) -> String {
        format!("https://{}:{}/", self.primary_ip, self.port)
    }

    pub fn seconds_remaining(&self) -> i64 {
        self.pin_expires_at
            .signed_duration_since(Local::now())
            .num_seconds()
            .max(0)
    }
}

pub fn build_qr_matrix(data: &str) -> Vec<Vec<bool>> {
    use qrcode::{Color, QrCode};
    if let Ok(code) = QrCode::new(data.as_bytes()) {
        let w = code.width();
        let mut grid = Vec::with_capacity(w);
        for y in 0..w {
            let mut row = Vec::with_capacity(w);
            for x in 0..w {
                row.push(code[(x, y)] == Color::Dark);
            }
            grid.push(row);
        }
        grid
    } else {
        vec![]
    }
}

#[derive(Debug, Clone)]
pub struct ClipboardPoolItem {
    pub text: String,
    pub source: String,
    pub timestamp: DateTime<Local>,
}

pub struct AppData {
    pub devices: Vec<DeviceInfo>,
    pub threads: Vec<MessageThread>,
    pub calls: Vec<CallRecord>,
    pub contacts: Vec<Contact>,
    pub notifications: Vec<NotificationItem>,
    pub photos: Vec<PhotoItem>,
    pub apps: Vec<PhoneAppItem>,
    pub transfers: Vec<FileTransferItem>,
    pub browser_history: Vec<BrowserHistoryItem>,
    pub audio: AudioState,
    pub clipboard_last_synced: String,
    pub clipboard_last_ts_ms: i64,
    pub clipboard_last_source: String,
    pub clipboard_history: Vec<ClipboardPoolItem>,
    pub adb_available: bool,
    pub adb_path: Option<String>,
    pub adb_devices: Vec<String>,
    pub adb_screen_preview: Option<(u32, u32, Vec<u8>)>,
    pub adb_status: String,
    pub last_status_note: String,
    pub unread_counts_by_tab: BTreeMap<&'static str, u32>,
}

impl AppData {
    pub fn empty() -> Self {
        Self {
            devices: Vec::new(),
            threads: Vec::new(),
            calls: Vec::new(),
            contacts: Vec::new(),
            notifications: Vec::new(),
            photos: Vec::new(),
            apps: Vec::new(),
            transfers: Vec::new(),
            browser_history: Vec::new(),
            audio: AudioState {
                active: false,
                playing: false,
                source_app: "Media".into(),
                title: "No media playing".into(),
                artist: "Start audio on your phone to control it here".into(),
                progress: 0.0,
                position_ms: 0,
                duration_ms: 0,
                playback_speed: 1.0,
                position_updated_at: None,
            },
            clipboard_last_synced: String::new(),
            clipboard_last_ts_ms: 0,
            clipboard_last_source: String::new(),
            clipboard_history: Vec::new(),
            adb_available: false,
            adb_path: None,
            adb_devices: Vec::new(),
            adb_screen_preview: None,
            adb_status: "No ADB device connected".into(),
            last_status_note: "Waiting for a device to connect.".into(),
            unread_counts_by_tab: BTreeMap::new(),
        }
    }

    pub fn with_sample_data() -> Self {
        let now = Local::now();
        let devices = vec![DeviceInfo {
            id: "sample-android-1".into(),
            name: "Pixel 9 (Sample)".into(),
            model: "Pixel 9 Pro".into(),
            os_version: "Android 16".into(),
            kind: DeviceKind::Android,
            battery_percent: 82,
            charging: true,
            power_saver: false,
            wifi_connected: true,
            wifi_name: "HomeWiFi-5G".into(),
            cellular_bars: 4,
            bluetooth_connected: true,
            dnd_enabled: false,
            ringer_mode: RingerMode::Sound,
            connected: true,
            is_live_lan: false,
            is_adb: false,
            adb_serial: None,
            wallpaper_tint: [36, 98, 212],
            last_updated: now,
            paired_token: None,
        }];

        let threads = vec![
            MessageThread {
                id: "t1".into(),
                title: "Aarav Sharma".into(),
                participants: vec!["Aarav Sharma".into()],
                phone_number: "+1 (555) 234-8910".into(),
                is_group: false,
                pinned: true,
                muted: false,
                unread_count: 2,
                birthday_today: false,
                avatar_color: [0, 120, 212],
                messages: vec![
                    ChatMessage {
                        id: "m1".into(),
                        sender: "Aarav Sharma".into(),
                        body: "Hey! Did you test the Rust build on Windows yet?".into(),
                        timestamp: now - Duration::minutes(18),
                        from_me: false,
                        attachment_name: None,
                        attachment_kind: None,
                    },
                    ChatMessage {
                        id: "m2".into(),
                        sender: "You".into(),
                        body: "Almost done — putting the last touches on Settings and QR pairing.".into(),
                        timestamp: now - Duration::minutes(12),
                        from_me: true,
                        attachment_name: None,
                        attachment_kind: None,
                    },
                    ChatMessage {
                        id: "m3".into(),
                        sender: "Aarav Sharma".into(),
                        body: "Awesome! Send me a screenshot once it's running.".into(),
                        timestamp: now - Duration::minutes(4),
                        from_me: false,
                        attachment_name: None,
                        attachment_kind: None,
                    },
                    ChatMessage {
                        id: "m4".into(),
                        sender: "Aarav Sharma".into(),
                        body: "Also grab coffee at 6?".into(),
                        timestamp: now - Duration::minutes(2),
                        from_me: false,
                        attachment_name: None,
                        attachment_kind: None,
                    },
                ],
            },
            MessageThread {
                id: "t2".into(),
                title: "Weekend Trip Group".into(),
                participants: vec!["Maya".into(), "Rohan".into(), "Elena".into()],
                phone_number: "Group (3)".into(),
                is_group: true,
                pinned: true,
                muted: false,
                unread_count: 1,
                birthday_today: false,
                avatar_color: [16, 137, 62],
                messages: vec![
                    ChatMessage {
                        id: "m5".into(),
                        sender: "Maya".into(),
                        body: "I booked the cabin for Saturday morning!".into(),
                        timestamp: now - Duration::hours(2),
                        from_me: false,
                        attachment_name: None,
                        attachment_kind: None,
                    },
                    ChatMessage {
                        id: "m6".into(),
                        sender: "Rohan".into(),
                        body: "Uploading the trail map photo now.".into(),
                        timestamp: now - Duration::minutes(55),
                        from_me: false,
                        attachment_name: Some("trail_map.png".into()),
                        attachment_kind: Some("image".into()),
                    },
                ],
            },
            MessageThread {
                id: "t3".into(),
                title: "Priya Nair".into(),
                participants: vec!["Priya Nair".into()],
                phone_number: "+1 (555) 740-1122".into(),
                is_group: false,
                pinned: false,
                muted: false,
                unread_count: 0,
                birthday_today: true,
                avatar_color: [180, 76, 160],
                messages: vec![
                    ChatMessage {
                        id: "m7".into(),
                        sender: "You".into(),
                        body: "Happy birthday Priya! Hope you have a great day!".into(),
                        timestamp: now - Duration::hours(5),
                        from_me: true,
                        attachment_name: None,
                        attachment_kind: None,
                    },
                ],
            },
            MessageThread {
                id: "t4".into(),
                title: "Courier Updates".into(),
                participants: vec!["Courier Updates".into()],
                phone_number: "584920".into(),
                is_group: false,
                pinned: false,
                muted: true,
                unread_count: 0,
                birthday_today: false,
                avatar_color: [202, 80, 16],
                messages: vec![ChatMessage {
                    id: "m8".into(),
                    sender: "Courier Updates".into(),
                    body: "Your package is out for delivery and arrives between 2:00 PM – 5:00 PM.".into(),
                    timestamp: now - Duration::hours(6),
                    from_me: false,
                    attachment_name: None,
                    attachment_kind: None,
                }],
            },
        ];

        let calls = vec![
            CallRecord {
                id: "c1".into(),
                name: "Aarav Sharma".into(),
                number: "+1 (555) 234-8910".into(),
                direction: CallDirection::Missed,
                timestamp: now - Duration::minutes(32),
                duration_secs: 0,
                avatar_color: [0, 120, 212],
            },
            CallRecord {
                id: "c2".into(),
                name: "Maya Patel".into(),
                number: "+1 (555) 891-4432".into(),
                direction: CallDirection::Incoming,
                timestamp: now - Duration::hours(3),
                duration_secs: 412,
                avatar_color: [16, 137, 62],
            },
            CallRecord {
                id: "c3".into(),
                name: "Priya Nair".into(),
                number: "+1 (555) 740-1122".into(),
                direction: CallDirection::Outgoing,
                timestamp: now - Duration::hours(7),
                duration_secs: 185,
                avatar_color: [180, 76, 160],
            },
            CallRecord {
                id: "c4".into(),
                name: "Rohan Verma".into(),
                number: "+1 (555) 318-9901".into(),
                direction: CallDirection::Outgoing,
                timestamp: now - Duration::days(1),
                duration_secs: 94,
                avatar_color: [0, 153, 188],
            },
        ];

        let contacts = vec![
            Contact {
                id: "ct1".into(),
                name: "Aarav Sharma".into(),
                phone_numbers: vec![
                    ("Mobile".into(), "+1 (555) 234-8910".into()),
                    ("Work".into(), "+1 (555) 234-0001".into()),
                ],
                email: Some("aarav.sharma@example.com".into()),
                company: Some("Northstar Systems".into()),
                favorite: true,
                birthday_today: false,
                avatar_color: [0, 120, 212],
            },
            Contact {
                id: "ct2".into(),
                name: "Elena Brooks".into(),
                phone_numbers: vec![("Mobile".into(), "+1 (555) 602-7745".into())],
                email: Some("elena.brooks@example.com".into()),
                company: Some("Studio Eight".into()),
                favorite: true,
                birthday_today: false,
                avatar_color: [135, 100, 184],
            },
            Contact {
                id: "ct3".into(),
                name: "Maya Patel".into(),
                phone_numbers: vec![("Mobile".into(), "+1 (555) 891-4432".into())],
                email: Some("maya.patel@example.com".into()),
                company: Some("Cascade Labs".into()),
                favorite: true,
                birthday_today: false,
                avatar_color: [16, 137, 62],
            },
            Contact {
                id: "ct4".into(),
                name: "Priya Nair".into(),
                phone_numbers: vec![("Mobile".into(), "+1 (555) 740-1122".into())],
                email: Some("priya.nair@example.com".into()),
                company: Some("Helios Design".into()),
                favorite: false,
                birthday_today: true,
                avatar_color: [180, 76, 160],
            },
            Contact {
                id: "ct5".into(),
                name: "Rohan Verma".into(),
                phone_numbers: vec![("Mobile".into(), "+1 (555) 318-9901".into())],
                email: Some("rohan.verma@example.com".into()),
                company: None,
                favorite: false,
                birthday_today: false,
                avatar_color: [0, 153, 188],
            },
        ];

        let notifications = vec![
            NotificationItem {
                id: "n1".into(),
                app_name: "WhatsApp".into(),
                title: "Aarav Sharma".into(),
                body: "Are we still on for coffee at 6?".into(),
                timestamp: now - Duration::minutes(3),
                pinned: true,
                unread: true,
                supports_reply: true,
                accent: [37, 211, 102],
                quick_reply_draft: String::new(),
                reply_expanded: false,
            },
            NotificationItem {
                id: "n2".into(),
                app_name: "Calendar".into(),
                title: "Design Sync in 15 min".into(),
                body: "Desktop & mobile companion review — Room 4B".into(),
                timestamp: now - Duration::minutes(11),
                pinned: false,
                unread: true,
                supports_reply: false,
                accent: [0, 120, 212],
                quick_reply_draft: String::new(),
                reply_expanded: false,
            },
            NotificationItem {
                id: "n3".into(),
                app_name: "Gmail".into(),
                title: "Build succeeded: rustlink v0.1".into(),
                body: "All release artifacts are ready to download.".into(),
                timestamp: now - Duration::minutes(40),
                pinned: false,
                unread: false,
                supports_reply: false,
                accent: [216, 59, 1],
                quick_reply_draft: String::new(),
                reply_expanded: false,
            },
            NotificationItem {
                id: "n4".into(),
                app_name: "Spotify".into(),
                title: "Now playing".into(),
                body: "Midnight Drift — Lofi Waves".into(),
                timestamp: now - Duration::minutes(45),
                pinned: false,
                unread: false,
                supports_reply: false,
                accent: [29, 185, 84],
                quick_reply_draft: String::new(),
                reply_expanded: false,
            },
        ];

        let photos = vec![
            PhotoItem {
                id: "p1".into(),
                filename: "IMG_20261227_Sunset.jpg".into(),
                taken_at: now - Duration::hours(1),
                width: 4032,
                height: 3024,
                size_bytes: 3_420_000,
                favorite: true,
                palette: [[255, 128, 72], [202, 68, 122], [46, 32, 92]],
                local_path: None,
                rgba_cache: None,
                rotation_deg: 0,
            },
            PhotoItem {
                id: "p2".into(),
                filename: "IMG_20261226_AlpineLake.jpg".into(),
                taken_at: now - Duration::days(1),
                width: 4032,
                height: 3024,
                size_bytes: 4_110_000,
                favorite: true,
                palette: [[62, 168, 224], [32, 96, 152], [24, 58, 72]],
                local_path: None,
                rgba_cache: None,
                rotation_deg: 0,
            },
            PhotoItem {
                id: "p3".into(),
                filename: "IMG_20261225_CoffeeDesk.jpg".into(),
                taken_at: now - Duration::days(2),
                width: 3024,
                height: 4032,
                size_bytes: 2_890_000,
                favorite: false,
                palette: [[182, 134, 92], [116, 78, 52], [42, 30, 24]],
                local_path: None,
                rgba_cache: None,
                rotation_deg: 0,
            },
            PhotoItem {
                id: "p4".into(),
                filename: "IMG_20261224_ForestTrail.jpg".into(),
                taken_at: now - Duration::days(3),
                width: 4032,
                height: 3024,
                size_bytes: 5_040_000,
                favorite: false,
                palette: [[64, 152, 88], [32, 94, 62], [18, 44, 34]],
                local_path: None,
                rgba_cache: None,
                rotation_deg: 0,
            },
            PhotoItem {
                id: "p5".into(),
                filename: "IMG_20261223_CityNight.jpg".into(),
                taken_at: now - Duration::days(4),
                width: 4032,
                height: 3024,
                size_bytes: 3_760_000,
                favorite: true,
                palette: [[112, 86, 224], [46, 56, 148], [18, 22, 54]],
                local_path: None,
                rgba_cache: None,
                rotation_deg: 0,
            },
            PhotoItem {
                id: "p6".into(),
                filename: "IMG_20261222_MorningFog.jpg".into(),
                taken_at: now - Duration::days(5),
                width: 4032,
                height: 3024,
                size_bytes: 2_450_000,
                favorite: false,
                palette: [[166, 186, 206], [104, 128, 152], [52, 68, 86]],
                local_path: None,
                rgba_cache: None,
                rotation_deg: 0,
            },
        ];

        let apps = vec![
            PhoneAppItem { id: "a1".into(), name: "WhatsApp".into(), package_name: "com.whatsapp".into(), category: "Social".into(), favorite: true, recent: true, accent: [37, 211, 102], glyph: "W".into() },
            PhoneAppItem { id: "a2".into(), name: "Spotify".into(), package_name: "com.spotify.music".into(), category: "Media".into(), favorite: true, recent: true, accent: [29, 185, 84], glyph: "S".into() },
            PhoneAppItem { id: "a3".into(), name: "Camera".into(), package_name: "com.google.android.GoogleCamera".into(), category: "Tools".into(), favorite: true, recent: false, accent: [74, 90, 112], glyph: "C".into() },
            PhoneAppItem { id: "a4".into(), name: "Maps".into(), package_name: "com.google.android.apps.maps".into(), category: "Travel".into(), favorite: true, recent: true, accent: [52, 168, 83], glyph: "M".into() },
            PhoneAppItem { id: "a5".into(), name: "Calendar".into(), package_name: "com.google.android.calendar".into(), category: "Productivity".into(), favorite: false, recent: true, accent: [0, 120, 212], glyph: "31".into() },
            PhoneAppItem { id: "a6".into(), name: "Gmail".into(), package_name: "com.google.android.gm".into(), category: "Productivity".into(), favorite: false, recent: false, accent: [216, 59, 1], glyph: "G".into() },
            PhoneAppItem { id: "a7".into(), name: "Signal".into(), package_name: "org.thoughtcrime.securesms".into(), category: "Social".into(), favorite: false, recent: false, accent: [58, 118, 240], glyph: "Sg".into() },
            PhoneAppItem { id: "a8".into(), name: "Instagram".into(), package_name: "com.instagram.android".into(), category: "Social".into(), favorite: false, recent: false, accent: [225, 48, 108], glyph: "I".into() },
            PhoneAppItem { id: "a9".into(), name: "Files".into(), package_name: "com.google.android.apps.nbu.files".into(), category: "Tools".into(), favorite: false, recent: false, accent: [244, 180, 0], glyph: "F".into() },
            PhoneAppItem { id: "a10".into(), name: "Notes".into(), package_name: "com.google.android.keep".into(), category: "Productivity".into(), favorite: false, recent: false, accent: [245, 196, 66], glyph: "N".into() },
        ];

        let browser_history = vec![
            BrowserHistoryItem {
                title: "The Rust Programming Language".into(),
                url: "https://doc.rust-lang.org/book/".into(),
                device_name: "Pixel 9 (Sample)".into(),
                visited_at: now - Duration::minutes(24),
            },
            BrowserHistoryItem {
                title: "egui — Immediate mode GUI in Rust".into(),
                url: "https://github.com/emilk/egui".into(),
                device_name: "Pixel 9 (Sample)".into(),
                visited_at: now - Duration::hours(2),
            },
        ];

        let mut data = Self {
            devices,
            threads,
            calls,
            contacts,
            notifications,
            photos,
            apps,
            transfers: Vec::new(),
            browser_history,
            audio: AudioState {
                active: true,
                playing: true,
                source_app: "Spotify".into(),
                title: "Midnight Drift".into(),
                artist: "Lofi Waves".into(),
                progress: 0.38,
                position_ms: 82_000,
                duration_ms: 215_000,
                playback_speed: 1.0,
                position_updated_at: None,
            },
            clipboard_last_synced: String::new(),
            clipboard_last_ts_ms: 0,
            clipboard_last_source: String::new(),
            clipboard_history: Vec::new(),
            adb_available: false,
            adb_path: None,
            adb_devices: Vec::new(),
            adb_screen_preview: None,
            adb_status: "Scanning for ADB devices...".into(),
            last_status_note: "Sample preview mode — scan QR code in Add Device to pair your real phone.".into(),
            unread_counts_by_tab: BTreeMap::new(),
        };
        data.recalc_unread();
        data
    }

    pub fn active_device(&self, primary_id: Option<&str>) -> Option<&DeviceInfo> {
        if let Some(pid) = primary_id {
            if let Some(d) = self.devices.iter().find(|d| d.id == pid) {
                return Some(d);
            }
        }
        self.devices.first()
    }

    pub fn active_device_mut(&mut self, primary_id: Option<&str>) -> Option<&mut DeviceInfo> {
        if let Some(pid) = primary_id {
            if let Some(idx) = self.devices.iter().position(|d| d.id == pid) {
                return Some(&mut self.devices[idx]);
            }
        }
        self.devices.first_mut()
    }

    pub fn recalc_unread(&mut self) {
        let msgs: u32 = self.threads.iter().map(|t| t.unread_count).sum();
        let notifs: u32 = self.notifications.iter().filter(|n| n.unread).count() as u32;
        let missed: u32 = self
            .calls
            .iter()
            .filter(|c| c.direction == CallDirection::Missed)
            .count() as u32;
        self.unread_counts_by_tab.insert("messages", msgs);
        self.unread_counts_by_tab.insert("notifications", notifs);
        self.unread_counts_by_tab.insert("calls", missed);
    }

    pub fn clear_sample_data(&mut self) {
        self.devices.retain(|d| !d.id.starts_with("sample-"));
        self.threads.clear();
        self.calls.clear();
        self.contacts.clear();
        self.notifications.clear();
        self.photos.retain(|p| p.local_path.is_some());
        self.browser_history.clear();
        self.audio.active = false;
        self.audio.playing = false;
        self.recalc_unread();
    }
}

pub fn format_duration(secs: u32) -> String {
    if secs == 0 {
        return "0s".into();
    }
    let m = secs / 60;
    let s = secs % 60;
    if m == 0 {
        format!("{s}s")
    } else {
        format!("{m}m {s:02}s")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_eta(bytes_done: u64, total_bytes: u64, speed_bps: u64) -> String {
    if total_bytes == 0 || bytes_done >= total_bytes || speed_bps == 0 {
        return String::new();
    }
    let secs = (total_bytes - bytes_done).div_ceil(speed_bps);
    if secs < 60 {
        format!("ETA {secs}s")
    } else if secs < 3600 {
        format!("ETA {}m {}s", secs / 60, secs % 60)
    } else {
        format!("ETA {}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

pub fn relative_time(dt: DateTime<Local>) -> String {
    let diff = Local::now().signed_duration_since(dt);
    if diff.num_seconds() < 60 {
        "Just now".into()
    } else if diff.num_minutes() < 60 {
        format!("{}m ago", diff.num_minutes())
    } else if diff.num_hours() < 24 {
        format!("{}h ago", diff.num_hours())
    } else {
        format!("{}d ago", diff.num_days())
    }
}

#[cfg(test)]
mod audio_tests {
    use super::{format_mm_ss, AudioState};

    #[test]
    fn formats_mm_ss_and_hours() {
        assert_eq!(format_mm_ss(0), "0:00");
        assert_eq!(format_mm_ss(65_000), "1:05");
        assert_eq!(format_mm_ss(3_725_000), "1:02:05");
    }

    #[test]
    fn clamps_live_progress_when_paused_or_finished() {
        let paused = AudioState {
            active: true,
            playing: false,
            source_app: "Music".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            progress: 0.0,
            position_ms: 90_000,
            duration_ms: 180_000,
            playback_speed: 1.0,
            position_updated_at: Some(std::time::Instant::now() - std::time::Duration::from_secs(30)),
        };
        assert_eq!(paused.live_position_ms(), 90_000);
        assert!((paused.live_progress() - 0.5).abs() < 0.001);

        let finished = AudioState {
            playing: true,
            position_ms: 175_000,
            position_updated_at: Some(std::time::Instant::now() - std::time::Duration::from_secs(20)),
            ..paused
        };
        assert_eq!(finished.live_position_ms(), 180_000);
        assert!((finished.live_progress() - 1.0).abs() < 0.001);
    }
}

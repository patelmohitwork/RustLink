use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Dark,
    System,
}

impl ThemeMode {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
            ThemeMode::System => "Use Windows setting",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BadgeClearMode {
    CategoryOfItems,
    UnreadItems,
}

impl BadgeClearMode {
    pub fn label(self) -> &'static str {
        match self {
            BadgeClearMode::CategoryOfItems => "Clear when I view that category of items",
            BadgeClearMode::UnreadItems => "Clear when I view unread items",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BannerPreviewMode {
    HideAllContent,
    SenderOnly,
    ShowPreviews,
}

impl BannerPreviewMode {
    pub fn label(self) -> &'static str {
        match self {
            BannerPreviewMode::HideAllContent => "Hide all content",
            BannerPreviewMode::SenderOnly => "Show with sender only",
            BannerPreviewMode::ShowPreviews => "Show with previews",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppNotificationMode {
    FeedsAndBanners,
    FeedsOnly,
    Disabled,
}

impl AppNotificationMode {
    pub fn label(self) -> &'static str {
        match self {
            AppNotificationMode::FeedsAndBanners => "Feeds + banners",
            AppNotificationMode::FeedsOnly => "Feeds only",
            AppNotificationMode::Disabled => "Disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioOutputTarget {
    Computer,
    MobileDevice,
}

impl AudioOutputTarget {
    pub fn label(self) -> &'static str {
        match self {
            AudioOutputTarget::Computer => "Computer",
            AudioOutputTarget::MobileDevice => "Mobile device",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToastLaunchTarget {
    RustLink,
    DefaultBrowser,
    DesktopAppWhenAvailable,
}

impl ToastLaunchTarget {
    pub fn label(self) -> &'static str {
        match self {
            ToastLaunchTarget::RustLink => "RustLink",
            ToastLaunchTarget::DefaultBrowser => "Default browser",
            ToastLaunchTarget::DesktopAppWhenAvailable => "Desktop app when available",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_otp_clear_secs() -> u32 {
    45
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // --- General / App behavior ---
    pub start_on_login: bool,
    pub open_in_foreground_on_login: bool,
    #[serde(default = "default_true")]
    pub run_in_background_on_close: bool,
    #[serde(default = "default_true")]
    pub share_context_menu: bool,
    pub pin_to_taskbar_hint_dismissed: bool,
    pub show_whats_new: bool,

    // --- Personalization / Theme & Wallpaper ---
    pub theme: ThemeMode,
    pub use_device_wallpaper: bool,
    pub enable_transparency_effects: bool,

    // --- Badges & Banners ---
    pub show_taskbar_badges: bool,
    pub badge_clear_mode: BadgeClearMode,
    pub show_notification_banners: bool,
    pub banner_preview_mode: BannerPreviewMode,

    // --- Start menu & Windows integration ---
    pub dedicated_windows_for_messages_calls: bool,
    pub start_menu_badges: bool,
    pub start_menu_hover_previews: bool,
    pub start_menu_recent_content: bool,
    pub start_menu_recent_audio: bool,
    pub start_menu_recent_calls: bool,
    pub start_menu_recent_messages: bool,
    pub start_menu_recent_notifications: bool,
    pub start_menu_recent_photos: bool,

    // --- Devices & Connectivity ---
    pub primary_device_id: Option<String>,
    pub bluetooth_connectivity: bool,
    pub recent_apps_in_tray: bool,
    pub recent_websites_in_tray: bool,
    pub server_port: u16,

    // --- Messages ---
    pub messages_enabled: bool,
    pub messages_send_mms: bool,
    pub messages_receive_mms: bool,
    pub messages_auto_download_mms: bool,
    pub messages_hybrid_group_chat: bool,
    pub messages_group_replies_individual: bool,
    pub messages_birthday_badges: bool,
    pub messages_banners: bool,
    pub messages_taskbar_badge: bool,

    // --- Calls ---
    pub calls_enabled: bool,
    pub calls_taskbar_badge: bool,
    pub calls_active_call_toast: bool,

    // --- Notifications ---
    pub notifications_enabled: bool,
    pub notifications_taskbar_badge: bool,
    pub notifications_open_in_browser: bool,
    pub notifications_launch_desktop_app: bool,
    pub notifications_toast_launch_target: ToastLaunchTarget,
    pub notifications_low_battery_toast: bool,
    pub notifications_throttle_frequent: bool,
    pub notifications_per_app: BTreeMap<String, AppNotificationMode>,

    // --- Photos ---
    pub photos_enabled: bool,
    pub photos_allow_delete: bool,

    // --- Contacts ---
    pub contacts_enabled: bool,

    // --- Apps & Phone Screen / Mirroring ---
    pub apps_enabled: bool,
    pub mirror_hide_mobile_screen: bool,
    pub mirror_optimize_window_sizing: bool,
    pub mirror_freeform_windows: bool,
    pub mirror_high_quality_streaming: bool,
    pub mirror_audio_output: AudioOutputTarget,
    pub mirror_accessibility_support: bool,

    // --- Audio player ---
    pub audio_player_enabled: bool,

    // --- Cross-device features / File Transfer / Hotspot ---
    pub cross_device_copy_paste: bool,
    #[serde(default = "default_true")]
    pub otp_smart_copy: bool,
    #[serde(default = "default_otp_clear_secs")]
    pub otp_auto_clear_secs: u32,
    #[serde(default = "default_true")]
    pub allow_remote_pc_control: bool,
    #[serde(default = "default_true")]
    pub allow_remote_power_actions: bool,
    pub file_transfer_folder: String,
    pub instant_hotspot_enabled: bool,
    // --- Camera Roll Auto-Backup, USB Direct & Local Backup (#22, #28, #20) ---
    pub camera_backup_enabled: bool,
    pub camera_backup_folder: String,
    #[serde(default = "default_true")]
    pub camera_backup_wifi_only: bool,
    #[serde(default = "default_true")]
    pub usb_direct_enabled: bool,
    pub last_backup_at: Option<String>,

    // --- Preview & Feedback ---
    pub preview_channel: bool,
    pub skip_feedback_tutorial: bool,
    pub sample_data_enabled: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let downloads = directories::UserDirs::new()
            .and_then(|u| u.download_dir().map(|p| p.join("RustLink")))
            .unwrap_or_else(|| PathBuf::from("Downloads").join("RustLink"));

        let per_app = BTreeMap::new();

        Self {
            start_on_login: false,
            open_in_foreground_on_login: false,
            run_in_background_on_close: true,
            share_context_menu: true,
            pin_to_taskbar_hint_dismissed: false,
            show_whats_new: true,

            theme: ThemeMode::System,
            use_device_wallpaper: true,
            enable_transparency_effects: true,

            show_taskbar_badges: true,
            badge_clear_mode: BadgeClearMode::UnreadItems,
            show_notification_banners: true,
            banner_preview_mode: BannerPreviewMode::ShowPreviews,

            dedicated_windows_for_messages_calls: false,
            start_menu_badges: true,
            start_menu_hover_previews: true,
            start_menu_recent_content: true,
            start_menu_recent_audio: true,
            start_menu_recent_calls: true,
            start_menu_recent_messages: true,
            start_menu_recent_notifications: true,
            start_menu_recent_photos: true,

            primary_device_id: None,
            bluetooth_connectivity: true,
            recent_apps_in_tray: true,
            recent_websites_in_tray: true,
            server_port: 37842,

            messages_enabled: true,
            messages_send_mms: true,
            messages_receive_mms: true,
            messages_auto_download_mms: true,
            messages_hybrid_group_chat: false,
            messages_group_replies_individual: false,
            messages_birthday_badges: true,
            messages_banners: true,
            messages_taskbar_badge: true,

            calls_enabled: true,
            calls_taskbar_badge: true,
            calls_active_call_toast: true,

            notifications_enabled: true,
            notifications_taskbar_badge: true,
            notifications_open_in_browser: true,
            notifications_launch_desktop_app: true,
            notifications_toast_launch_target: ToastLaunchTarget::RustLink,
            notifications_low_battery_toast: true,
            notifications_throttle_frequent: true,
            notifications_per_app: per_app,

            photos_enabled: true,
            photos_allow_delete: false,

            contacts_enabled: true,

            apps_enabled: true,
            mirror_hide_mobile_screen: true,
            mirror_optimize_window_sizing: true,
            mirror_freeform_windows: false,
            mirror_high_quality_streaming: true,
            mirror_audio_output: AudioOutputTarget::Computer,
            mirror_accessibility_support: false,

            audio_player_enabled: true,

            cross_device_copy_paste: true,
            otp_smart_copy: true,
            otp_auto_clear_secs: 45,
            allow_remote_pc_control: true,
            allow_remote_power_actions: true,
            file_transfer_folder: downloads.to_string_lossy().to_string(),
            instant_hotspot_enabled: false,
            camera_backup_enabled: false,
            camera_backup_folder: directories::UserDirs::new()
                .and_then(|u| u.picture_dir().map(|p| p.join("RustLink Backup")))
                .unwrap_or_else(|| PathBuf::from("Pictures").join("RustLink Backup"))
                .to_string_lossy()
                .to_string(),
            camera_backup_wifi_only: true,
            usb_direct_enabled: true,
            last_backup_at: None,

            preview_channel: false,
            skip_feedback_tutorial: false,
            sample_data_enabled: false,
        }
    }
}

impl AppSettings {
    pub fn config_dir() -> PathBuf {
        directories::ProjectDirs::from("io", "rustlink", "RustLink")
            .map(|p| p.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".rustlink"))
    }

    pub fn settings_path() -> PathBuf {
        Self::config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = Self::config_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("Failed to create config dir: {e}"))?;
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        fs::write(Self::settings_path(), json)
            .map_err(|e| format!("Failed to write settings.json: {e}"))
    }

    pub fn effective_is_dark(&self, system_is_dark: bool) -> bool {
        match self.theme {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => system_is_dark,
        }
    }
}

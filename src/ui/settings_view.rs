use crate::db::AuditEntry;
use crate::icons::{self, icon_text};
use crate::platform;
use crate::settings::{
    AppNotificationMode, AppSettings, AudioOutputTarget, BadgeClearMode, BannerPreviewMode,
    ThemeMode, ToastLaunchTarget,
};
use crate::state::{AppData, FeatureSettingsTab, SettingsSection};
use crate::theme::{
    card_frame, danger_button, heading, mono, search_input, secondary_button, segmented_pill,
    semibold, setting_toggle_row, Palette,
};
use egui::{Align, Color32, CornerRadius, Layout, RichText, Ui};

pub struct SecurityInfo<'a> {
    pub cert_fingerprint: &'a str,
    pub db_path: &'a str,
    pub encryption_status: &'a str,
    pub audit_count: usize,
    pub recent_audit: &'a [AuditEntry],
    pub show_audit_log: &'a mut bool,
    pub lan_ip: &'a str,
    pub endpoints: &'a [crate::network::NetworkEndpoint],
    pub bt_mac: Option<&'a str>,
    pub missing_cert_sans: bool,
    pub bt_status_detail: &'a str,
    pub update_status: &'a str,
    pub update_checking: bool,
    pub update_downloading: bool,
    pub update_can_install: bool,
    pub update_download_url: Option<&'a str>,
    pub win_toast_block_reason: Option<&'a str>,
    pub usb_direct_active: Option<&'a str>,
    pub backup_passphrase: &'a mut String,
    pub backup_status: &'a str,
    pub backup_preview: Option<&'a crate::backup::BackupPreview>,
    pub camera_backup_count: usize,
    pub camera_backup_status: &'a str,
}

pub struct SettingsActions {
    pub open_pairing: bool,
    pub open_shortcuts: bool,
    pub update_download_dir: bool,
    pub toggle_sample_data: Option<bool>,
    pub remove_device_id: Option<String>,
    pub rotate_tls_cert: bool,
    pub refresh_endpoints: bool,
    pub revoke_all_devices: bool,
    pub export_diagnostics: bool,
    pub refresh_audit_log: bool,
    pub startup_changed: Option<bool>,
    pub primary_changed: Option<String>,
    pub check_updates: bool,
    pub install_update: bool,
    pub test_notification: bool,
    pub recheck_win_notifications: bool,
    pub create_encrypted_backup: bool,
    pub export_portable_backup: bool,
    pub pick_restore_backup: bool,
    pub confirm_restore_backup: bool,
    pub cancel_restore_backup: bool,
    pub camera_backup_now: bool,
    pub update_camera_backup_dir: bool,
    pub camera_backup_config_changed: bool,
    pub quit_app: bool,
    pub toast: Option<(String, String)>,
}

pub fn render_settings(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &mut AppSettings,
    section: &mut SettingsSection,
    feature_tab: &mut FeatureSettingsTab,
    app_search: &mut String,
    sec: SecurityInfo<'_>,
    has_icons: bool,
    p: Palette,
) -> SettingsActions {
    let mut actions = SettingsActions {
        open_pairing: false,
        open_shortcuts: false,
        update_download_dir: false,
        toggle_sample_data: None,
        remove_device_id: None,
        rotate_tls_cert: false,
        refresh_endpoints: false,
        revoke_all_devices: false,
        export_diagnostics: false,
        refresh_audit_log: false,
        startup_changed: None,
        primary_changed: None,
        check_updates: false,
        install_update: false,
        test_notification: false,
        recheck_win_notifications: false,
        create_encrypted_backup: false,
        export_portable_backup: false,
        pick_restore_backup: false,
        confirm_restore_backup: false,
        cancel_restore_backup: false,
        camera_backup_now: false,
        update_camera_backup_dir: false,
        camera_backup_config_changed: false,
        quit_app: false,
        toast: None,
    };
    let mut dirty = false;

    let total_h = ui.available_height();
    let total_w = ui.available_width();
    let nav_w = 190.0_f32.min(total_w * 0.22);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Left Settings Navigation Rail
        ui.allocate_ui_with_layout(egui::vec2(nav_w, total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(16, 20))
                .show(ui, |ui| {
                    ui.label(heading("Settings", 22.0, p.text_primary));
                    ui.add_space(12.0);
                    for (sec, icon, lbl) in [
                        (SettingsSection::General, icons::SETTINGS, "General"),
                        (SettingsSection::MyDevices, icons::MOBILE, "My devices"),
                        (SettingsSection::Features, icons::APPS, "Features"),
                        (SettingsSection::Help, icons::HELP, "Help & learning"),
                        (SettingsSection::UpdatesAndAbout, icons::INFO, "Updates & About"),
                    ] {
                        let active = *section == sec;
                        let fill = if active { p.bg_card_hover } else { Color32::TRANSPARENT };
                        let fg = if active { p.text_primary } else { p.text_secondary };
                        let resp = egui::Frame::new()
                            .fill(fill)
                            .corner_radius(CornerRadius::same(9))
                            .inner_margin(egui::Margin::symmetric(12, 9))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    ui.label(icon_text(icon, 13.5, fg, has_icons));
                                    ui.label(semibold(lbl, 13.0, fg));
                                });
                            })
                            .response;
                        if resp.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            *section = sec;
                        }
                        ui.add_space(3.0);
                    }
                });
        });

        // 1px vertical hairline divider
        let (div_r, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), egui::Sense::hover());
        ui.painter().rect_filled(div_r, CornerRadius::ZERO, p.border);

        // Right Settings Content Area
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(24, 20))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("settings_content")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if *section != SettingsSection::Features {
                                ui.set_max_width(720.0);
                            }
                            match *section {
                                SettingsSection::General => {
                                    dirty |= render_general(ui, settings, &mut actions, p);
                                }
                                SettingsSection::MyDevices => {
                                    dirty |= render_devices(ui, data, settings, sec, &mut actions, has_icons, p);
                                }
                                SettingsSection::Features => {
                                    dirty |= render_features(
                                        ui,
                                        settings,
                                        feature_tab,
                                        app_search,
                                        sec.win_toast_block_reason,
                                        sec.camera_backup_count,
                                        sec.camera_backup_status,
                                        &mut actions,
                                        p,
                                    );
                                }
                                SettingsSection::Help => {
                                    render_help(ui, settings, &mut actions, &mut dirty, p);
                                }
                                SettingsSection::UpdatesAndAbout => {
                                    render_updates_about(ui, settings, sec, &mut actions, &mut dirty, p);
                                }
                            }
                            ui.add_space(36.0);
                        });
                });
        });
    });

    if dirty {
        if let Err(e) = settings.save() {
            actions.toast = Some(("Settings error".into(), e));
        }
    }

    actions
}

fn render_general(ui: &mut Ui, s: &mut AppSettings, actions: &mut SettingsActions, p: Palette) -> bool {
    let mut dirty = false;
    ui.label(heading("General", 24.0, p.text_primary));
    ui.add_space(8.0);

    // App behavior
    section_header(ui, "App behavior", p);
    dirty |= setting_toggle_row(
        ui,
        "Keep RustLink running in the background until PC shutdown",
        "Closing hides to the system tray so sync and alerts stay active. Use the tray menu to quit.",
        &mut s.run_in_background_on_close,
        p,
    );
    ui.add_space(6.0);
    if setting_toggle_row(
        ui,
        "Start RustLink when I sign in to Windows",
        "Adds RustLink to Windows startup (HKCU Run) in tray mode unless foreground is enabled below.",
        &mut s.start_on_login,
        p,
    ) {
        dirty = true;
        match platform::set_run_at_startup(s.start_on_login, s.open_in_foreground_on_login) {
            Ok(()) => {
                actions.startup_changed = Some(s.start_on_login);
                actions.toast = Some((
                    "Startup updated".into(),
                    if s.start_on_login {
                        if s.open_in_foreground_on_login {
                            "Enabled on sign-in (opens window)."
                        } else {
                            "Enabled on sign-in (runs in tray until shutdown)."
                        }
                    } else {
                        "Removed from Windows startup."
                    }
                    .into(),
                ));
            }
            Err(e) => actions.toast = Some(("Startup error".into(), e)),
        }
    }
    ui.add_space(6.0);
    if setting_toggle_row(
        ui,
        "Open RustLink in foreground when I sign in to Windows",
        "When off, sign-in starts RustLink minimized to the system tray (--background).",
        &mut s.open_in_foreground_on_login,
        p,
    ) {
        dirty = true;
        if s.start_on_login {
            match platform::set_run_at_startup(true, s.open_in_foreground_on_login) {
                Ok(()) => actions.toast = Some((
                    "Startup mode updated".into(),
                    if s.open_in_foreground_on_login {
                        "Will open the window at sign-in."
                    } else {
                        "Will start silently in the system tray at sign-in."
                    }
                    .into(),
                )),
                Err(e) => actions.toast = Some(("Startup error".into(), e)),
            }
        }
    }
    ui.add_space(6.0);
    if setting_toggle_row(
        ui,
        "Add 'Share with RustLink' to Windows right-click & Send to menu",
        "Registers per-user Explorer context menu and Send to shortcut.",
        &mut s.share_context_menu,
        p,
    ) {
        dirty = true;
        match platform::set_share_shortcut_enabled(s.share_context_menu) {
            Ok(()) => actions.toast = Some((
                "Share shortcut updated".into(),
                if s.share_context_menu {
                    "Added 'Share with RustLink' to right-click and Send to menus."
                } else {
                    "Removed 'Share with RustLink' shortcuts."
                }
                .into(),
            )),
            Err(e) => actions.toast = Some(("Share shortcut error".into(), e)),
        }
    }
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Show What's New when new features become available",
        "Highlight newly added capabilities inside RustLink.",
        &mut s.show_whats_new,
        p,
    );

    // Theme & Wallpaper
    ui.add_space(14.0);
    section_header(ui, "Theme", p);
    card_frame(p).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 216.0).max(160.0));
                ui.label(semibold("Color mode", 13.5, p.text_primary));
                ui.label(RichText::new("Choose a theme for RustLink. This won't affect your Windows theme.").size(12.0).color(p.text_secondary));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if segmented_pill(
                    ui,
                    &mut s.theme,
                    &[
                        (ThemeMode::Light, "Light"),
                        (ThemeMode::Dark, "Dark"),
                        (ThemeMode::System, "System"),
                    ],
                    p,
                ) {
                    dirty = true;
                }
            });
        });
    });
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Wallpaper",
        "Make app background subtly reflect my linked device's wallpaper tint.",
        &mut s.use_device_wallpaper,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Transparency effects",
        "Use layered surface tinting across panels and cards.",
        &mut s.enable_transparency_effects,
        p,
    );

    // Badges
    ui.add_space(14.0);
    section_header(ui, "Badges", p);
    dirty |= setting_toggle_row(
        ui,
        "Show badges for unread messages and notifications on your taskbar",
        "Displays unread counts on tabs and app badge indicators.",
        &mut s.show_taskbar_badges,
        p,
    );
    ui.add_space(6.0);
    card_frame(p).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(semibold("Clear badges when I view", 13.5, p.text_primary));
        ui.add_space(6.0);
        for mode in [BadgeClearMode::CategoryOfItems, BadgeClearMode::UnreadItems] {
            if ui.radio_value(&mut s.badge_clear_mode, mode, mode.label()).clicked() {
                dirty = true;
            }
        }
    });

    // Banners
    ui.add_space(14.0);
    section_header(ui, "Banners", p);
    dirty |= setting_toggle_row(
        ui,
        "Show notification banners",
        "Choose whether incoming messages and alerts display pop-up banners.",
        &mut s.show_notification_banners,
        p,
    );
    ui.add_space(6.0);
    card_frame(p).show(ui, |ui| {
        ui.label(RichText::new("Choose how to display your PC notification banners").size(14.0).strong().color(p.text_primary));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for mode in [
                BannerPreviewMode::HideAllContent,
                BannerPreviewMode::SenderOnly,
                BannerPreviewMode::ShowPreviews,
            ] {
                if ui.selectable_label(s.banner_preview_mode == mode, mode.label()).clicked() {
                    s.banner_preview_mode = mode;
                    dirty = true;
                }
            }
        });
    });

    // Start menu & Windows integration
    ui.add_space(14.0);
    section_header(ui, "Start menu & windows", p);
    dirty |= setting_toggle_row(
        ui,
        "Dedicated windows",
        "Open Messages and Calls in their own windows when launching from notifications.",
        &mut s.dedicated_windows_for_messages_calls,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Show badges in Start menu",
        "Show unread badges for messages and notifications in Start menu companions.",
        &mut s.start_menu_badges,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Notification previews on hover",
        "Show full notifications when hovering over them in the Start menu.",
        &mut s.start_menu_hover_previews,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Show my recent mobile device content in the Start menu",
        "Controls recent Audio, Calls, Messages, Notifications, and Photos.",
        &mut s.start_menu_recent_content,
        p,
    );
    if s.start_menu_recent_content {
        ui.add_space(4.0);
        card_frame(p).show(ui, |ui| {
            dirty |= ui.checkbox(&mut s.start_menu_recent_audio, "Show recent audio").changed();
            dirty |= ui.checkbox(&mut s.start_menu_recent_calls, "Show recent calls").changed();
            dirty |= ui.checkbox(&mut s.start_menu_recent_messages, "Show recent messages").changed();
            dirty |= ui.checkbox(&mut s.start_menu_recent_notifications, "Show recent notifications").changed();
            dirty |= ui.checkbox(&mut s.start_menu_recent_photos, "Show recent photos").changed();
        });
    }

    // Data & Shortcuts
    ui.add_space(14.0);
    section_header(ui, "Keyboard shortcuts & preview data", p);
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        ui.horizontal_wrapped(|ui| {
            if secondary_button(ui, "View keyboard shortcuts", p).clicked() {
                actions.open_shortcuts = true;
            }
            if secondary_button(ui, "Windows Startup settings", p).clicked() {
                platform::open_path_or_url("ms-settings:startupapps");
            }
            if secondary_button(ui, "Windows Notification settings", p).clicked() {
                platform::open_path_or_url("ms-settings:notifications");
            }
            if danger_button(ui, "Quit RustLink", p).clicked() {
                actions.quit_app = true;
            }
        });
    });
    ui.add_space(6.0);
    if setting_toggle_row(
        ui,
        "Show sample preview data when no real phone is paired",
        "Populates example messages, calls, photos, contacts, and notifications so you can explore the UI.",
        &mut s.sample_data_enabled,
        p,
    ) {
        dirty = true;
        actions.toggle_sample_data = Some(s.sample_data_enabled);
    }

    dirty
}

fn render_devices(
    ui: &mut Ui,
    data: &mut AppData,
    s: &mut AppSettings,
    sec: SecurityInfo<'_>,
    actions: &mut SettingsActions,
    has_icons: bool,
    p: Palette,
) -> bool {
    let mut dirty = false;
    ui.label(heading("My devices", 24.0, p.text_primary));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if crate::theme::primary_icon_button(ui, icons::ADD, "+", "Add a mobile device", has_icons, p).clicked() {
            actions.open_pairing = true;
        }
        if secondary_button(ui, "Manage devices in Windows Settings", p).clicked() {
            platform::open_path_or_url("ms-settings:mobile-devices");
        }
    });
    ui.add_space(10.0);

    let mut remove_id: Option<String> = None;
    for dev in &data.devices {
        let is_primary = s.primary_device_id.as_deref() == Some(dev.id.as_str());
        card_frame(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(icon_text(icons::MOBILE, 26.0, p.accent, has_icons));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new(&dev.name).size(15.0).strong().color(p.text_primary));
                        if is_primary {
                            ui.label(RichText::new("Primary").size(11.0).color(p.accent));
                        }
                    });
                    ui.label(RichText::new(format!("{} • {} • Battery {}%", dev.model, dev.os_version, dev.battery_percent)).size(12.0).color(p.text_secondary));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let rm_btn = egui::Button::new(semibold("Remove", 13.0, p.danger))
                        .fill(p.bg_card)
                        .stroke(egui::Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(egui::vec2(0.0, crate::theme::CONTROL_H));
                    if ui.add(rm_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        remove_id = Some(dev.id.clone());
                    }
                    if !is_primary && secondary_button(ui, "Set primary", p).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        s.primary_device_id = Some(dev.id.clone());
                        actions.primary_changed = Some(dev.id.clone());
                        dirty = true;
                    }
                });
            });
        });
        ui.add_space(6.0);
    }

    if let Some(id) = remove_id {
        data.devices.retain(|d| d.id != id);
        actions.remove_device_id = Some(id.clone());
        if s.primary_device_id.as_deref() == Some(&id) {
            let next = data.devices.first().map(|d| d.id.clone());
            s.primary_device_id = next.clone();
            actions.primary_changed = next;
            dirty = true;
        }
    }

    ui.add_space(10.0);
    section_header(ui, "Local encrypted backup & export", p);
    card_frame(p).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let last_lbl = s
            .last_backup_at
            .as_deref()
            .unwrap_or("No backup created yet");
        ui.label(
            RichText::new(format!("Back up contacts, SMS, calls, and apps locally with AES-256-GCM. Last backup: {last_lbl}"))
                .size(12.0)
                .color(p.text_secondary),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new("Optional passphrase:").size(12.0).color(p.text_secondary));
            let pw_w = ui.available_width().max(260.0);
            egui::Frame::new()
                .fill(p.bg_input)
                .stroke(egui::Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(10, 0))
                .show(ui, |ui| {
                    ui.set_min_height(crate::theme::CONTROL_H - 2.0);
                    ui.set_max_height(crate::theme::CONTROL_H - 2.0);
                    ui.add_sized(
                        egui::vec2((pw_w - 22.0).max(180.0), crate::theme::CONTROL_H - 2.0),
                        egui::TextEdit::singleline(sec.backup_passphrase)
                            .frame(egui::Frame::NONE)
                            .password(true)
                            .hint_text("Leave blank to use Windows DPAPI key")
                            .align(egui::Align2::LEFT_CENTER),
                    );
                });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if secondary_button(ui, "Save encrypted backup (.rlbak)", p).clicked() {
                actions.create_encrypted_backup = true;
            }
            if secondary_button(ui, "Export .vcf / CSV / JSON", p).clicked() {
                actions.export_portable_backup = true;
            }
            if secondary_button(ui, "Restore .rlbak…", p).clicked() {
                actions.pick_restore_backup = true;
            }
        });
        if !sec.backup_status.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(sec.backup_status).size(12.0).color(p.accent));
        }
        if let Some(pv) = sec.backup_preview {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(p.bg_window)
                .stroke(egui::Stroke::new(1.0, p.accent))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.label(semibold(format!("Restore preview (v{}, {})", pv.app_version, pv.created_at.get(..19).unwrap_or(&pv.created_at)), 12.5, p.text_primary));
                    ui.label(
                        RichText::new(format!(
                            "{} contacts • {} threads ({} messages) • {} calls • {} apps",
                            pv.contacts_count, pv.threads_count, pv.messages_count, pv.calls_count, pv.apps_count
                        ))
                        .size(12.0)
                        .color(p.text_secondary),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if secondary_button(ui, "Confirm restore", p).clicked() {
                            actions.confirm_restore_backup = true;
                        }
                        if secondary_button(ui, "Cancel", p).clicked() {
                            actions.cancel_restore_backup = true;
                        }
                    });
                });
        }
    });

    ui.add_space(10.0);
    section_header(ui, "Connectivity & tray", p);
    dirty |= setting_toggle_row(
        ui,
        "USB Direct Mode (adb reverse fallback)",
        sec.usb_direct_active
            .map(|s| format!("Active on USB device {s} — syncing directly over USB without Wi-Fi."))
            .unwrap_or_else(|| "Automatically tunnel RustLink over USB when a phone is plugged in (great for locked-down Wi-Fi).".into())
            .as_str(),
        &mut s.usb_direct_enabled,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Bluetooth connectivity",
        "Allow Bluetooth to improve PC and mobile device connectivity.",
        &mut s.bluetooth_connectivity,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Show recently used apps in notification area",
        "Surface recent mobile apps in the taskbar overflow flyout.",
        &mut s.recent_apps_in_tray,
        p,
    );
    ui.add_space(6.0);
    dirty |= setting_toggle_row(
        ui,
        "Show recently used apps and websites in notification area",
        "Include browser continuity history alongside recent apps.",
        &mut s.recent_websites_in_tray,
        p,
    );
    ui.add_space(12.0);
    section_header(ui, "Security & encryption", p);
    render_security_card(ui, s, sec, actions, p);

    dirty
}

fn render_security_card(
    ui: &mut Ui,
    s: &AppSettings,
    sec: SecurityInfo<'_>,
    actions: &mut SettingsActions,
    p: Palette,
) {
    card_frame(p).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(semibold("Transport", 13.5, p.text_primary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono("HTTPS/WSS • TLS 1.2/1.3", 11.5, p.success));
            });
        });
        ui.label(mono(format!("https://{}:{}", sec.lan_ip, s.server_port), 12.0, p.accent));
        ui.add_space(8.0);
        ui.label(semibold("Connection endpoints (probe priority)", 12.0, p.text_secondary));
        if sec.endpoints.is_empty() {
            ui.label(mono("No active real IPv4 interfaces detected", 10.5, p.danger));
        } else {
            for (idx, ep) in sec.endpoints.iter().enumerate() {
                ui.label(mono(
                    format!("{}. {} ({}) — {}", idx + 1, ep.kind.display_name(), ep.label, ep.ip),
                    10.5,
                    if idx == 0 { p.accent } else { p.text_primary },
                ));
            }
        }
        if let Some(mac) = sec.bt_mac {
            ui.label(mono(format!("Bluetooth MAC: {mac}"), 10.5, p.text_secondary));
        }
        if sec.missing_cert_sans {
            ui.add_space(4.0);
            ui.label(RichText::new("New network IP(s) detected not yet in TLS cert SANs — click Rotate TLS Certificate to update.").size(11.5).color(p.warning));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(semibold("Certificate SHA-256 fingerprint (pin on phone)", 12.0, p.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, "Copy", p).clicked() {
                    let _ = platform::set_clipboard_text(sec.cert_fingerprint);
                    actions.toast = Some(("Copied fingerprint".into(), "SHA-256 certificate pin copied.".into()));
                }
            });
        });
        ui.add(egui::Label::new(mono(sec.cert_fingerprint, 10.5, p.text_primary)).wrap());
        ui.add_space(8.0);
        ui.label(semibold("Storage encryption", 12.0, p.text_secondary));
        ui.label(RichText::new(sec.encryption_status).size(12.0).color(p.text_primary));
        ui.add(egui::Label::new(mono(sec.db_path, 10.5, p.text_muted)).wrap());
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            if secondary_button(ui, "Refresh Network Endpoints", p).clicked() {
                actions.refresh_endpoints = true;
            }
            if secondary_button(ui, "Rotate TLS Certificate", p).clicked() {
                actions.rotate_tls_cert = true;
            }
            if ui
                .add(
                    egui::Button::new(semibold("Revoke All Paired Devices", 13.0, p.danger))
                        .fill(p.bg_surface)
                        .stroke(egui::Stroke::new(1.0, p.danger))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(egui::vec2(0.0, crate::theme::CONTROL_H)),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.revoke_all_devices = true;
            }
            if secondary_button(ui, "Export Redacted Diagnostics", p).clicked() {
                actions.export_diagnostics = true;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let lbl = if *sec.show_audit_log {
                format!("Hide security audit log ({} events)", sec.audit_count)
            } else {
                format!("Show security audit log ({} events)", sec.audit_count)
            };
            if secondary_button(ui, lbl, p).clicked() {
                *sec.show_audit_log = !*sec.show_audit_log;
                if *sec.show_audit_log {
                    actions.refresh_audit_log = true;
                }
            }
        });
        if *sec.show_audit_log {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(p.bg_window)
                .stroke(egui::Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if sec.recent_audit.is_empty() {
                        ui.label(mono("No audit events recorded yet.", 10.5, p.text_muted));
                    } else {
                        for entry in sec.recent_audit.iter().take(20) {
                            let ts = entry.timestamp.get(..19).unwrap_or(&entry.timestamp).replace('T', " ");
                            ui.label(mono(
                                format!("{ts}  [{}]  {}", entry.event_type, entry.detail),
                                10.5,
                                p.text_secondary,
                            ));
                        }
                    }
                });
        }
    });
}

fn render_features(
    ui: &mut Ui,
    s: &mut AppSettings,
    ftab: &mut FeatureSettingsTab,
    app_search: &mut String,
    win_toast_block_reason: Option<&str>,
    camera_backup_count: usize,
    camera_backup_status: &str,
    actions: &mut SettingsActions,
    p: Palette,
) -> bool {
    let mut dirty = false;
    ui.label(heading("Features", 24.0, p.text_primary));
    ui.add_space(6.0);

    // Single-line Features tab bar with crisp vertical `|` separators
    let tabs = [
        (FeatureSettingsTab::Messages, "Messages"),
        (FeatureSettingsTab::Calls, "Calls"),
        (FeatureSettingsTab::Notifications, "Notifications"),
        (FeatureSettingsTab::Photos, "Photos"),
        (FeatureSettingsTab::Contacts, "Contacts"),
        (FeatureSettingsTab::AppsAndScreen, "Apps"),
        (FeatureSettingsTab::AudioPlayer, "Audio player"),
        (FeatureSettingsTab::CrossDevice, "Cross-device & Files"),
        (FeatureSettingsTab::InstantHotspot, "Instant Hotspot"),
    ];
    egui::ScrollArea::horizontal()
        .id_salt("feature_tabs_bar")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (idx, (tab, lbl)) in tabs.iter().enumerate() {
                    if idx > 0 {
                        let (sep_r, _) = ui.allocate_exact_size(egui::vec2(1.0, 14.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [egui::pos2(sep_r.center().x, sep_r.top()), egui::pos2(sep_r.center().x, sep_r.bottom())],
                            egui::Stroke::new(1.0, p.text_muted),
                        );
                    }
                    let active = *ftab == *tab;
                    let fill = if active { p.bg_card_hover } else { Color32::TRANSPARENT };
                    let fg = if active { p.accent } else { p.text_primary };
                    let btn = egui::Button::new(
                        RichText::new(*lbl).size(11.5).strong().color(fg),
                    )
                    .fill(fill)
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(CornerRadius::same(7))
                    .min_size(egui::vec2(0.0, 26.0));
                    let resp = ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        *ftab = *tab;
                    }
                }
            });
        });
    ui.separator();
    ui.add_space(6.0);

    match *ftab {
        FeatureSettingsTab::Messages => {
            dirty |= setting_toggle_row(ui, "Allow RustLink to show text messages from my mobile device", "", &mut s.messages_enabled, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Allow RustLink to send MMS attachments", "", &mut s.messages_send_mms, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Allow RustLink to receive MMS attachments", "", &mut s.messages_receive_mms, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Automatically download MMS attachments", "", &mut s.messages_auto_download_mms, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Show messages to group chats in individual conversations",
                "When group chat routing is ambiguous, display messages in the individual contact thread.",
                &mut s.messages_hybrid_group_chat,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Show replies from group chats as individual messages",
                "Replies go to that individual contact only.",
                &mut s.messages_group_replies_individual,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Display badges on my contacts for their birthdays", "", &mut s.messages_birthday_badges, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Show notification banners", "", &mut s.messages_banners, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Show badge on taskbar", "", &mut s.messages_taskbar_badge, p);
        }
        FeatureSettingsTab::Calls => {
            dirty |= setting_toggle_row(ui, "Allow RustLink to make and manage calls from my mobile device", "", &mut s.calls_enabled, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Show badge on taskbar", "", &mut s.calls_taskbar_badge, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Show a notification on my PC when I'm in an active call on my mobile device", "", &mut s.calls_active_call_toast, p);
            ui.add_space(6.0);
            card_frame(p).show(ui, |ui| {
                ui.label(RichText::new("Emergency calling").strong().color(p.text_primary));
                ui.label(RichText::new("Always use your mobile device directly to place emergency calls.").size(12.0).color(p.text_secondary));
            });
        }
        FeatureSettingsTab::Notifications => {
            if let Some(reason) = win_toast_block_reason {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(p.warning.r(), p.warning.g(), p.warning.b(), 24))
                    .stroke(egui::Stroke::new(1.0, p.warning))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(semibold("Windows desktop notifications are turned off", 14.0, p.warning));
                        ui.label(RichText::new(reason).size(12.5).color(p.text_secondary));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if secondary_button(ui, "Open Windows Notification settings", p).clicked() {
                                platform::open_path_or_url("ms-settings:notifications");
                            }
                            if secondary_button(ui, "Re-check", p).clicked() {
                                actions.recheck_win_notifications = true;
                            }
                        });
                    });
                ui.add_space(8.0);
            }
            card_frame(p).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(semibold("Test laptop notification", 13.5, p.text_primary));
                        ui.label(RichText::new("Sends a Windows Action Center toast banner (RustLink AUMID registered).").size(12.0).color(p.text_secondary));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, "Send test notification", p).clicked() {
                            actions.test_notification = true;
                        }
                    });
                });
            });
            ui.add_space(8.0);
            dirty |= setting_toggle_row(ui, "Show notifications for all my apps", "", &mut s.notifications_enabled, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Show badge on taskbar", "", &mut s.notifications_taskbar_badge, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Allow my notifications to launch my default browser", "", &mut s.notifications_open_in_browser, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Allow notifications to launch as desktop apps when available", "", &mut s.notifications_launch_desktop_app, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Show notifications when my battery is low", "", &mut s.notifications_low_battery_toast, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Pause banners from apps when notifications are frequent", "", &mut s.notifications_throttle_frequent, p);
            ui.add_space(6.0);
            card_frame(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Open notification banners in").strong().color(p.text_primary));
                ui.horizontal(|ui| {
                    for tgt in [
                        ToastLaunchTarget::RustLink,
                        ToastLaunchTarget::DefaultBrowser,
                        ToastLaunchTarget::DesktopAppWhenAvailable,
                    ] {
                        if ui.selectable_label(s.notifications_toast_launch_target == tgt, tgt.label()).clicked() {
                            s.notifications_toast_launch_target = tgt;
                            dirty = true;
                        }
                    }
                });
            });
            ui.add_space(10.0);
            section_header(ui, "Choose how each app shows notifications", p);
            ui.allocate_ui(egui::vec2(280.0, 32.0), |ui| {
                search_input(ui, app_search, "Search apps...", p);
            });
            ui.add_space(6.0);
            let q = app_search.to_lowercase();
            let app_keys: Vec<String> = s.notifications_per_app.keys().cloned().collect();
            for app in app_keys {
                if !q.is_empty() && !app.to_lowercase().contains(&q) {
                    continue;
                }
                if let Some(mode) = s.notifications_per_app.get_mut(&app) {
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&app).size(13.5).strong().color(p.text_primary));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                for m in [
                                    AppNotificationMode::Disabled,
                                    AppNotificationMode::FeedsOnly,
                                    AppNotificationMode::FeedsAndBanners,
                                ] {
                                    if ui.selectable_label(*mode == m, m.label()).clicked() {
                                        *mode = m;
                                        dirty = true;
                                    }
                                }
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
            }
        }
        FeatureSettingsTab::Photos => {
            dirty |= setting_toggle_row(ui, "Allow RustLink to show photos from my mobile device", "", &mut s.photos_enabled, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Allow RustLink to delete photos from my mobile device",
                "Require confirmation before removing any photo.",
                &mut s.photos_allow_delete,
                p,
            );
            ui.add_space(10.0);
            section_header(ui, "Wi-Fi Camera Roll Auto-Backup", p);
            let before_en = s.camera_backup_enabled;
            let before_wifi = s.camera_backup_wifi_only;
            dirty |= setting_toggle_row(
                ui,
                "Incrementally back up new phone photos to this PC",
                "Deduplicates by SHA-256 and organizes files into YYYY-MM subfolders.",
                &mut s.camera_backup_enabled,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Only back up over Wi-Fi",
                "Skips automatic camera backup while on cellular data.",
                &mut s.camera_backup_wifi_only,
                p,
            );
            if s.camera_backup_enabled != before_en || s.camera_backup_wifi_only != before_wifi {
                actions.camera_backup_config_changed = true;
            }
            ui.add_space(6.0);
            card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Backup folder: {}", s.camera_backup_folder)).size(12.0).color(p.text_secondary));
                ui.label(RichText::new(format!("{camera_backup_count} photo(s) backed up locally")).size(12.0).color(p.text_primary));
                if !camera_backup_status.is_empty() {
                    ui.label(RichText::new(camera_backup_status).size(11.5).color(p.accent));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if secondary_button(ui, "Choose folder", p).clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        s.camera_backup_folder = dir.to_string_lossy().to_string();
                        actions.update_camera_backup_dir = true;
                        dirty = true;
                    }
                    if secondary_button(ui, "Back up now", p).clicked() {
                        actions.camera_backup_now = true;
                    }
                    if secondary_button(ui, "Open folder", p).clicked() {
                        let _ = std::fs::create_dir_all(&s.camera_backup_folder);
                        platform::open_path_or_url(&s.camera_backup_folder);
                    }
                });
            });
        }
        FeatureSettingsTab::Contacts => {
            dirty |= setting_toggle_row(ui, "Allow RustLink to display and manage the contact list from my mobile device", "", &mut s.contacts_enabled, p);
        }
        FeatureSettingsTab::AppsAndScreen => {
            dirty |= setting_toggle_row(ui, "Use apps from my mobile device", "", &mut s.apps_enabled, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Hide my mobile screen while it's connected to my PC",
                "If turned off, your mobile device may be visible to others nearby.",
                &mut s.mirror_hide_mobile_screen,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Optimize app window sizing on my PC", "", &mut s.mirror_optimize_window_sizing, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Enable free-form window size on my PC for Apps", "", &mut s.mirror_freeform_windows, p);
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "High-quality streaming",
                "Use a higher frame rate and screen resolution when mirroring Phone Screen and streaming Apps.",
                &mut s.mirror_high_quality_streaming,
                p,
            );
            ui.add_space(6.0);
            card_frame(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Hear audio from").strong().color(p.text_primary));
                ui.horizontal(|ui| {
                    for out in [AudioOutputTarget::Computer, AudioOutputTarget::MobileDevice] {
                        if ui.selectable_label(s.mirror_audio_output == out, out.label()).clicked() {
                            s.mirror_audio_output = out;
                            dirty = true;
                        }
                    }
                });
            });
            ui.add_space(6.0);
            dirty |= setting_toggle_row(ui, "Accessibility support", "Enable enhanced screen-reader focus shortcuts while mirroring.", &mut s.mirror_accessibility_support, p);
        }
        FeatureSettingsTab::AudioPlayer => {
            dirty |= setting_toggle_row(
                ui,
                "Show audio currently playing from my device",
                "Requires Notifications setup on your mobile device.",
                &mut s.audio_player_enabled,
                p,
            );
        }
        FeatureSettingsTab::CrossDevice => {
            dirty |= setting_toggle_row(
                ui,
                "Cross-device copy and paste",
                "Share copied text between your PC and paired phone over your local Wi-Fi.",
                &mut s.cross_device_copy_paste,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Smart OTP / 2FA code copy (local only)",
                "Detects 4–8 digit verification codes in incoming SMS/alerts for 1-click copy with 45s clipboard auto-clear.",
                &mut s.otp_smart_copy,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Allow phone to control PC media, volume & slides",
                "Lets your paired Android app send Play/Pause, Next/Prev, Volume, Mute, and presentation arrow keys.",
                &mut s.allow_remote_pc_control,
                p,
            );
            ui.add_space(6.0);
            dirty |= setting_toggle_row(
                ui,
                "Allow phone to lock or sleep this PC",
                "Enables Lock PC and Sleep PC (with confirmation prompt on phone).",
                &mut s.allow_remote_power_actions,
                p,
            );
            ui.add_space(6.0);
            card_frame(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Transferred files will save to").strong().color(p.text_primary));
                ui.label(RichText::new(&s.file_transfer_folder).size(12.5).color(p.text_secondary));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if secondary_button(ui, "Change Folder", p).clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            s.file_transfer_folder = dir.to_string_lossy().to_string();
                            dirty = true;
                            actions.update_download_dir = true;
                        }
                    }
                    if secondary_button(ui, "Open folder", p).clicked() {
                        let _ = std::fs::create_dir_all(&s.file_transfer_folder);
                        platform::open_path_or_url(&s.file_transfer_folder);
                    }
                });
            });
        }
        FeatureSettingsTab::InstantHotspot => {
            dirty |= setting_toggle_row(
                ui,
                "Add mobile hotspot to Wi-Fi menu",
                "Mobile data charges may apply when using your phone's hotspot.",
                &mut s.instant_hotspot_enabled,
                p,
            );
            ui.add_space(6.0);
            card_frame(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Quick setup").strong().color(p.text_primary));
                ui.label(RichText::new("Enable Personal Hotspot on your phone or manage Windows Mobile devices settings below.").size(12.0).color(p.text_secondary));
                ui.add_space(6.0);
                if secondary_button(ui, "Open Windows Mobile devices settings", p).clicked() {
                    platform::open_path_or_url("ms-settings:mobile-devices");
                }
            });
        }
    }

    dirty
}

fn render_help(ui: &mut Ui, s: &mut AppSettings, actions: &mut SettingsActions, dirty: &mut bool, p: Palette) {
    ui.label(heading("Help & learning", 24.0, p.text_primary));
    ui.add_space(8.0);
    for (title, detail) in [
        ("Troubleshooting for Messages", "Verify your phone is paired over Wi-Fi or ADB and Messages is enabled."),
        ("Troubleshooting for Calls", "Ensure Bluetooth or ADB USB debugging is active for dialer handoff."),
        ("Troubleshooting for Notifications", "Check per-app notification rules under Features → Notifications."),
        ("Troubleshooting for Photos", "Confirm your phone is on the same Wi-Fi network as this PC."),
        ("Troubleshooting for Apps & Phone screen", "Use Ask phone to cast for wireless MediaProjection screen mirroring (no USB needed). Enable RustLink Remote Control in phone Accessibility settings for touch, typing, and 1-click screenshots."),
        ("Troubleshooting for Pairing", "If QR scanning fails, ensure Windows Firewall allows the companion server port shown under My devices on Private networks."),
    ] {
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(14.0).strong().color(p.text_primary));
            ui.label(RichText::new(detail).size(12.0).color(p.text_secondary));
        });
        ui.add_space(6.0);
    }
    ui.add_space(8.0);
    *dirty |= setting_toggle_row(ui, "Skip feedback tutorial", "Jump directly to local diagnostics export.", &mut s.skip_feedback_tutorial, p);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if secondary_button(ui, "Copy settings path", p).clicked() {
            let path = AppSettings::settings_path().to_string_lossy().to_string();
            let _ = platform::set_clipboard_text(&path);
            actions.toast = Some(("Copied path".into(), path));
        }
        if secondary_button(ui, "Open config folder", p).clicked() {
            let dir = AppSettings::config_dir();
            let _ = std::fs::create_dir_all(&dir);
            platform::open_path_or_url(&dir.to_string_lossy());
        }
    });
}

fn render_updates_about(
    ui: &mut Ui,
    s: &mut AppSettings,
    sec: SecurityInfo<'_>,
    actions: &mut SettingsActions,
    dirty: &mut bool,
    p: Palette,
) {
    ui.label(heading("Updates & About", 24.0, p.text_primary));
    ui.add_space(8.0);
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let cur_ver = env!("CARGO_PKG_VERSION");
        ui.label(RichText::new(format!("RustLink {cur_ver}")).size(16.0).strong().color(p.text_primary));
        ui.label(RichText::new("Clean-room Rust companion desktop application built with egui/eframe, Tokio, Axum, rustls (TLS 1.2/1.3), AES-256-GCM, Windows DPAPI, and SQLite.").size(12.5).color(p.text_secondary));
        if !sec.bt_status_detail.is_empty() {
            ui.add_space(4.0);
            let bt_clean = sec
                .bt_status_detail
                .strip_prefix("Bluetooth ")
                .unwrap_or(sec.bt_status_detail);
            ui.label(mono(format!("Bluetooth: {bt_clean}"), 11.0, p.text_muted));
        }
        if !sec.update_status.is_empty() {
            ui.add_space(6.0);
            let col = if sec.update_download_url.is_some() { p.accent } else { p.text_secondary };
            ui.label(RichText::new(sec.update_status).size(12.5).color(col));
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            let btn_lbl = if sec.update_checking { "Checking…" } else { "Check for updates" };
            let chk_btn = egui::Button::new(semibold(btn_lbl, 13.0, p.text_primary))
                .fill(p.bg_card)
                .stroke(egui::Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(8))
                .min_size(egui::vec2(0.0, crate::theme::CONTROL_H));
            if ui
                .add_enabled(!sec.update_checking && !sec.update_downloading, chk_btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.check_updates = true;
            }
            if sec.update_can_install {
                let lbl = if sec.update_downloading {
                    "Installing…"
                } else {
                    "Install update"
                };
                if ui
                    .add_enabled(
                        !sec.update_downloading,
                        egui::Button::new(semibold(lbl, 13.0, p.text_on_accent))
                            .fill(p.accent)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(egui::vec2(0.0, crate::theme::CONTROL_H)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.install_update = true;
                }
            }
            if let Some(url) = sec.update_download_url {
                if secondary_button(ui, "Open release", p).clicked() {
                    platform::open_path_or_url(url);
                }
            }
            if secondary_button(ui, "Export diagnostics JSON", p).clicked() {
                actions.export_diagnostics = true;
            }
        });
    });
    ui.add_space(6.0);
    *dirty |= setting_toggle_row(
        ui,
        "Join Preview features",
        "Try experimental local companion features early.",
        &mut s.preview_channel,
        p,
    );
    ui.add_space(8.0);
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Security & Encryption Summary").strong().color(p.text_primary));
        ui.label(mono(format!("Transport: HTTPS/WSS (TLS 1.2/1.3) • {}", sec.cert_fingerprint.chars().take(23).collect::<String>()), 11.0, p.success));
        ui.label(RichText::new(format!("Storage: {}", sec.encryption_status)).size(12.0).color(p.text_secondary));
        ui.label(RichText::new("Device tokens are stored only as SHA-256 hashes and verified in constant time. Pairing PINs expire after 5 minutes, rotate on use, and rate-limit at 5 failed attempts/minute.").size(12.0).color(p.text_secondary));
    });
    ui.add_space(8.0);
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Privacy & Third-Party Notices").strong().color(p.text_primary));
        ui.label(
            RichText::new("All data stays strictly on your local machine and local Wi-Fi network. Zero telemetry, zero cloud relay, zero Microsoft proprietary assets or endpoints.")
                .size(12.0)
                .color(p.text_secondary),
        );
    });
}

fn section_header(ui: &mut Ui, text: &str, p: Palette) {
    ui.label(RichText::new(text).size(13.5).strong().color(p.text_secondary));
    ui.add_space(4.0);
}

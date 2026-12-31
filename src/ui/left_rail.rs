use crate::icons::{self, icon_text};
use crate::server::DesktopCommand;
use crate::settings::{AppNotificationMode, AppSettings};
use crate::state::{bt_unavailable_reason, relative_time, AppData, MainTab, PhonePermissionReport, RingerMode};
use crate::theme::{card_frame, muted_badge_pill, primary_button, secondary_button, semibold, Palette};
use egui::{Align, Color32, CornerRadius, Layout, RichText, Stroke, Ui};

pub struct LeftRailActions {
    pub open_pairing: bool,
    pub open_settings_notifications: bool,
    pub open_settings_audio: bool,
    pub open_file_transfer: bool,
    pub open_browser_history: bool,
    pub open_health_panel: bool,
    pub refresh_connection: bool,
    pub save_device_state: bool,
    pub removed_notif_id: Option<String>,
    pub cleared_unpinned_notifs: bool,
    pub updated_notif_id: Option<String>,
    pub send_command: Vec<DesktopCommand>,
    pub toast_msg: Option<(String, String, String)>,
}

pub fn render_left_rail(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &mut AppSettings,
    notif_search: &mut String,
    notif_expanded: &mut bool,
    active_tab: &mut MainTab,
    compact_mode: bool,
    win_toast_block_reason: Option<&str>,
    bt_rfcomm_active: bool,
    bt_status_detail: &str,
    phone_perms: Option<&PhonePermissionReport>,
    has_icons: bool,
    p: Palette,
) -> LeftRailActions {
    let mut actions = LeftRailActions {
        open_pairing: false,
        open_settings_notifications: false,
        open_settings_audio: false,
        open_file_transfer: false,
        open_browser_history: false,
        open_health_panel: false,
        refresh_connection: false,
        save_device_state: false,
        removed_notif_id: None,
        cleared_unpinned_notifs: false,
        updated_notif_id: None,
        send_command: Vec::new(),
        toast_msg: None,
    };

    // Compact Obsidian Device Card
    let active_dev = data.active_device(settings.primary_device_id.as_deref()).cloned();
    card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        if let Some(dev) = active_dev {
            ui.horizontal(|ui| {
                // Minimalist rounded phone badge
                let (pr, _) = ui.allocate_exact_size(egui::vec2(34.0, 40.0), egui::Sense::hover());
                ui.painter().rect(
                    pr,
                    CornerRadius::same(9),
                    p.bg_card_hover,
                    Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
                let inner = egui::Rect::from_center_size(pr.center(), egui::vec2(13.0, 21.0));
                ui.painter().rect_stroke(inner, CornerRadius::same(3), Stroke::new(1.3, p.accent), egui::StrokeKind::Inside);

                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let status_col = if dev.connected { p.success } else { p.danger };
                        let (dot_r, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_r.center(), 3.5, status_col);
                        let raw_name = dev.name.replace(" (Sample)", "");
                        let short_name = if raw_name.chars().count() > 18 {
                            format!("{}…", raw_name.chars().take(18).collect::<String>())
                        } else {
                            raw_name
                        };
                        ui.label(semibold(short_name, 14.5, p.text_primary));
                    });
                    let sub = if dev.is_live_lan {
                        if dev.connected {
                            format!("Wi-Fi • {}%", dev.battery_percent)
                        } else {
                            "Offline — reconnecting…".into()
                        }
                    } else if dev.is_adb {
                        format!("ADB • {}%", dev.battery_percent)
                    } else if dev.connected {
                        format!("Connected • {}%", dev.battery_percent)
                    } else {
                        "Disconnected".into()
                    };
                    ui.label(RichText::new(sub).size(12.5).color(if dev.connected { p.text_secondary } else { p.warning }));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let bt_col = if dev.bluetooth_connected { p.accent } else { p.text_muted };
                    let bt_tip = if dev.bluetooth_connected {
                        "Bluetooth RFCOMM IP discovery ready".to_string()
                    } else {
                        bt_unavailable_reason(bt_rfcomm_active, bt_status_detail, phone_perms)
                    };
                    ui.label(icon_text(icons::BLUETOOTH, 13.0, bt_col, has_icons))
                        .on_hover_text(bt_tip);
                    let wifi_col = if dev.wifi_connected { p.text_secondary } else { p.danger };
                    let wifi_tip = if dev.wifi_connected { "Wi-Fi / network active" } else { "Network offline — check Wi-Fi or Tailscale" };
                    ui.label(icon_text(icons::WIFI, 13.0, wifi_col, has_icons))
                        .on_hover_text(wifi_tip);
                });
            });

            // Explicit actionable offline / error status strip
            if !dev.connected {
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(p.warning.r(), p.warning.g(), p.warning.b(), 26))
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(p.warning.r(), p.warning.g(), p.warning.b(), 120)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(semibold("Phone offline", 12.0, p.warning));
                        ui.label(RichText::new("Keep RustLink open on your phone on the same Wi-Fi or Tailscale network, then tap Refresh connection.").size(11.5).color(p.text_secondary));
                    });
            } else if !dev.bluetooth_connected {
                ui.add_space(6.0);
                let bt_lbl = ui
                    .add(
                        egui::Label::new(
                            RichText::new(bt_unavailable_reason(bt_rfcomm_active, bt_status_detail, phone_perms))
                                .size(11.5)
                                .color(p.text_muted),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click to open Health & phone permissions");
                if bt_lbl.clicked() {
                    actions.open_health_panel = true;
                }
            }
            if dev.connected
                && let Some(rep) = phone_perms
            {
                let missing = rep.missing_labels();
                if !missing.is_empty() {
                    ui.add_space(4.0);
                    let short = if missing.len() <= 2 {
                        format!("Missing on phone: {}", missing.join(", "))
                    } else {
                        format!("Missing on phone: {}, {} +{} more", missing[0], missing[1], missing.len() - 2)
                    };
                    let perm_lbl = ui
                        .add(
                            egui::Label::new(RichText::new(short).size(11.0).color(p.warning))
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!(
                            "Click to open Health & permissions:\n• {}",
                            missing.join("\n• ")
                        ));
                    if perm_lbl.clicked() {
                        actions.open_health_panel = true;
                    }
                }
            }
            if dev.connected {
                ui.add_space(3.0);
                let hp_link = ui
                    .add(
                        egui::Label::new(RichText::new("Health & permissions").size(11.0).color(p.accent))
                            .sense(egui::Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if hp_link.clicked() {
                    actions.open_health_panel = true;
                }
            }

            if !compact_mode {
                ui.add_space(10.0);
                // 3 clean quick toggle tiles
                ui.horizontal(|ui| {
                    let avail = ui.available_width();
                    let btn_w = ((avail - 12.0) / 3.0).max(58.0);
                    ui.spacing_mut().item_spacing.x = 6.0;

                    if quick_toggle_tile(
                        ui,
                        btn_w,
                        icons::DND,
                        "DND",
                        dev.dnd_enabled,
                        has_icons,
                        p,
                        "Do not disturb (Ctrl+Shift+D)",
                    ) {
                        if let Some(d) = data.active_device_mut(settings.primary_device_id.as_deref()) {
                            d.dnd_enabled = !d.dnd_enabled;
                            actions.save_device_state = true;
                            actions.send_command.push(DesktopCommand::SetDnd { enabled: d.dnd_enabled });
                            actions.toast_msg = Some((
                                "Do not disturb".into(),
                                if d.dnd_enabled { "Turned on" } else { "Turned off" }.into(),
                                "Device".into(),
                            ));
                        }
                    }

                    let (r_icon, r_lbl) = match dev.ringer_mode {
                        RingerMode::Sound => (icons::VOLUME_ON, "Ring"),
                        RingerMode::Vibrate => (icons::VIBRATE, "Vibrate"),
                        RingerMode::Silent => (icons::VOLUME_MUTE, "Silent"),
                    };
                    if quick_toggle_tile(
                        ui,
                        btn_w,
                        r_icon,
                        r_lbl,
                        dev.ringer_mode == RingerMode::Sound,
                        has_icons,
                        p,
                        &format!("{} — click to cycle (Ctrl+Shift+V)", dev.ringer_mode.label()),
                    ) {
                        if let Some(d) = data.active_device_mut(settings.primary_device_id.as_deref()) {
                            d.ringer_mode = d.ringer_mode.next();
                            actions.save_device_state = true;
                            actions.send_command.push(DesktopCommand::SetRinger {
                                mode: format!("{:?}", d.ringer_mode),
                            });
                        }
                    }

                    if quick_toggle_tile(
                        ui,
                        btn_w,
                        icons::VOLUME_MUTE,
                        "Audio",
                        !settings.audio_player_enabled,
                        has_icons,
                        p,
                        "Audio player on/off (Ctrl+Shift+A)",
                    ) {
                        settings.audio_player_enabled = !settings.audio_player_enabled;
                        let _ = settings.save();
                    }
                });
            }

            ui.add_space(6.0);
            let avail_row = ui.available_width();
            ui.horizontal(|ui| {
                let half = (avail_row - 6.0) * 0.5;
                ui.spacing_mut().item_spacing.x = 6.0;
                if device_action_btn(
                    ui,
                    half,
                    icons::UPLOAD,
                    "Send file",
                    "↑",
                    p.bg_card,
                    p.border,
                    p.text_primary,
                    has_icons,
                    p,
                ) {
                    actions.open_file_transfer = true;
                }
                if device_action_btn(
                    ui,
                    half,
                    icons::QR,
                    "Pair device",
                    "+",
                    p.bg_card,
                    p.border,
                    p.text_primary,
                    has_icons,
                    p,
                ) {
                    actions.open_pairing = true;
                }
            });

            if !dev.connected {
                ui.add_space(6.0);
                if device_action_btn(
                    ui,
                    avail_row,
                    icons::REFRESH,
                    "Refresh connection",
                    "↻",
                    p.bg_card_hover,
                    p.accent,
                    p.accent,
                    has_icons,
                    p,
                ) {
                    actions.refresh_connection = true;
                }
            }
        } else {
            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                ui.label(icon_text(icons::MOBILE, 28.0, p.text_muted, has_icons));
                ui.add_space(4.0);
                ui.label(semibold("No device linked", 14.0, p.text_primary));
                ui.label(RichText::new("Scan QR code or connect via ADB.").size(12.0).color(p.text_secondary));
                ui.add_space(8.0);
                if primary_button(ui, "Link a device", p).clicked() {
                    actions.open_pairing = true;
                }
            });
        }
    });

    if compact_mode {
        return actions;
    }

    // Compact inline Audio Mini-Player (only shown when real/active audio is playing)
    if settings.audio_player_enabled && data.audio.active {
        ui.add_space(12.0);
        card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (art, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
                ui.painter().rect_filled(art, CornerRadius::same(8), Color32::from_rgba_unmultiplied(34, 197, 94, 34));
                let mg = ui.painter().layout_no_wrap(
                    if has_icons { icons::MUSIC.into() } else { "M".into() },
                    if has_icons {
                        egui::FontId::new(14.0, egui::FontFamily::Name("icons".into()))
                    } else {
                        egui::FontId::proportional(13.0)
                    },
                    p.success,
                );
                ui.painter().galley(art.center() - mg.size() * 0.5, mg, p.success);

                ui.vertical(|ui| {
                    ui.set_max_width(126.0);
                    ui.label(semibold(&data.audio.title, 13.5, p.text_primary));
                    let sub = format!("{} • {}", data.audio.artist, data.audio.source_app);
                    let short = if sub.chars().count() > 18 {
                        format!("{}…", sub.chars().take(18).collect::<String>())
                    } else {
                        sub
                    };
                    ui.label(RichText::new(short).size(11.5).color(p.text_secondary));
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui.add_sized([22.0, 22.0], egui::Button::new(icon_text(icons::NEXT, 10.5, p.text_secondary, has_icons)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Next track").clicked() {
                        data.audio.position_ms = 0;
                        data.audio.progress = 0.0;
                        data.audio.position_updated_at = Some(std::time::Instant::now());
                        actions.send_command.push(DesktopCommand::AudioControl {
                            action: "next".into(),
                            position_ms: None,
                            delta_ms: None,
                        });
                    }
                    let (pp_r, pp_resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                    ui.painter().circle_filled(pp_r.center(), 13.0, if pp_resp.hovered() { p.bg_card_active } else { p.bg_card_hover });
                    let pg = ui.painter().layout_no_wrap(
                        if data.audio.playing { icons::PAUSE } else { icons::PLAY }.into(),
                        egui::FontId::new(10.5, egui::FontFamily::Name("icons".into())),
                        p.text_primary,
                    );
                    ui.painter().galley(pp_r.center() - pg.size() * 0.5, pg, p.text_primary);
                    if pp_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        let frozen = data.audio.live_position_ms();
                        data.audio.position_ms = frozen;
                        data.audio.position_updated_at = Some(std::time::Instant::now());
                        data.audio.playing = !data.audio.playing;
                        actions.send_command.push(DesktopCommand::AudioControl {
                            action: if data.audio.playing { "play" } else { "pause" }.into(),
                            position_ms: None,
                            delta_ms: None,
                        });
                    }
                    if ui.add_sized([22.0, 22.0], egui::Button::new(icon_text(icons::PREV, 10.5, p.text_secondary, has_icons)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Previous track").clicked() {
                        data.audio.position_ms = 0;
                        data.audio.progress = 0.0;
                        data.audio.position_updated_at = Some(std::time::Instant::now());
                        actions.send_command.push(DesktopCommand::AudioControl {
                            action: "previous".into(),
                            position_ms: None,
                            delta_ms: None,
                        });
                    }
                });
            });
            ui.add_space(6.0);
            let live_pos = data.audio.live_position_ms();
            let live_prog = data.audio.live_progress();
            let (hit_r, seek_resp) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 14.0),
                egui::Sense::click_and_drag(),
            );
            let track_h = 4.0;
            let track_r = egui::Rect::from_center_size(hit_r.center(), egui::vec2(hit_r.width(), track_h));
            ui.painter().rect_filled(track_r, CornerRadius::same(2), p.border);
            let fw = track_r.width() * live_prog;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(track_r.min, egui::vec2(fw, track_h)),
                CornerRadius::same(2),
                p.accent,
            );
            if seek_resp.hovered() || seek_resp.dragged() {
                ui.painter().circle_filled(
                    egui::pos2(track_r.left() + fw, track_r.center().y),
                    5.5,
                    p.accent,
                );
            }
            let can_seek = data.audio.duration_ms > 0;
            let seek_resp = if can_seek {
                seek_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click or drag to seek")
            } else {
                seek_resp
            };
            if can_seek
                && (seek_resp.clicked() || seek_resp.drag_stopped())
                && let Some(pos) = seek_resp.interact_pointer_pos()
            {
                let frac = ((pos.x - track_r.left()) / track_r.width().max(1.0)).clamp(0.0, 1.0);
                let target_ms = (frac as f64 * data.audio.duration_ms as f64).round() as u64;
                data.audio.position_ms = target_ms;
                data.audio.progress = frac;
                data.audio.position_updated_at = Some(std::time::Instant::now());
                actions.send_command.push(DesktopCommand::AudioControl {
                    action: "seek".into(),
                    position_ms: Some(target_ms),
                    delta_ms: None,
                });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(crate::theme::mono(crate::state::format_mm_ss(live_pos), 11.5, p.text_secondary));
                ui.add_space(4.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("−10s").size(10.5).color(p.accent))
                            .fill(p.bg_card_hover)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(5))
                            .min_size(egui::vec2(0.0, 18.0)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Seek back 10 seconds")
                    .clicked()
                {
                    let next = live_pos.saturating_sub(10_000);
                    data.audio.position_ms = next;
                    data.audio.position_updated_at = Some(std::time::Instant::now());
                    actions.send_command.push(DesktopCommand::AudioControl {
                        action: "seek_rel".into(),
                        position_ms: None,
                        delta_ms: Some(-10_000),
                    });
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("+10s").size(10.5).color(p.accent))
                            .fill(p.bg_card_hover)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(5))
                            .min_size(egui::vec2(0.0, 18.0)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Seek forward 10 seconds")
                    .clicked()
                {
                    let next = if data.audio.duration_ms > 0 {
                        live_pos.saturating_add(10_000).min(data.audio.duration_ms)
                    } else {
                        live_pos.saturating_add(10_000)
                    };
                    data.audio.position_ms = next;
                    data.audio.position_updated_at = Some(std::time::Instant::now());
                    actions.send_command.push(DesktopCommand::AudioControl {
                        action: "seek_rel".into(),
                        position_ms: None,
                        delta_ms: Some(10_000),
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if data.audio.duration_ms > 0 {
                        ui.label(crate::theme::mono(crate::state::format_mm_ss(data.audio.duration_ms), 11.5, p.text_secondary));
                    }
                });
            });
        });
    }

    // Notifications Section
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let unread_n = data.notifications.iter().filter(|n| n.unread).count() as u32;
        if ui
            .add(egui::Label::new(semibold("Notifications", 15.0, p.text_primary)).selectable(false).sense(egui::Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            *notif_expanded = !*notif_expanded;
        }
        muted_badge_pill(ui, unread_n, p);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !data.notifications.is_empty()
                && ui
                    .add(egui::Label::new(RichText::new("Clear all").size(12.5).color(p.text_secondary)).selectable(false).sense(egui::Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                data.notifications.retain(|n| n.pinned);
                actions.cleared_unpinned_notifs = true;
                data.recalc_unread();
            }
        });
    });

    if !*notif_expanded {
        return actions;
    }

    if !settings.notifications_enabled {
        ui.add_space(8.0);
        card_frame(p).show(ui, |ui| {
            ui.label(semibold("Notifications are off", 13.0, p.text_primary));
            ui.add_space(4.0);
            if secondary_button(ui, "Open settings", p).clicked() {
                actions.open_settings_notifications = true;
            }
        });
        return actions;
    }

    if settings.show_notification_banners
        && let Some(reason) = win_toast_block_reason
    {
        ui.add_space(8.0);
        egui::Frame::new()
            .fill(Color32::from_rgba_unmultiplied(p.warning.r(), p.warning.g(), p.warning.b(), 24))
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(p.warning.r(), p.warning.g(), p.warning.b(), 120)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(11, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(semibold("Laptop pop-ups are off", 12.0, p.warning));
                ui.label(RichText::new(reason).size(11.5).color(p.text_secondary));
                ui.add_space(6.0);
                if secondary_button(ui, "Open Windows settings", p).clicked() {
                    crate::platform::open_path_or_url("ms-settings:notifications");
                }
            });
    }

    ui.add_space(8.0);
    let q = notif_search.to_lowercase();
    let mut remove_id: Option<String> = None;
    let mut mute_app: Option<String> = None;
    let mut replied: Option<(String, String)> = None;

    egui::ScrollArea::vertical()
        .id_salt("notif_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut idxs: Vec<usize> = (0..data.notifications.len()).collect();
            idxs.sort_by_key(|&i| !data.notifications[i].pinned);

            let mut shown = 0usize;
            for i in idxs {
                let app_mode = settings
                    .notifications_per_app
                    .get(&data.notifications[i].app_name)
                    .copied()
                    .unwrap_or(AppNotificationMode::FeedsAndBanners);
                if app_mode == AppNotificationMode::Disabled {
                    continue;
                }
                let n = &mut data.notifications[i];
                if !q.is_empty()
                    && !n.app_name.to_lowercase().contains(&q)
                    && !n.title.to_lowercase().contains(&q)
                    && !n.body.to_lowercase().contains(&q)
                {
                    continue;
                }
                shown += 1;

                card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            dot.center(),
                            3.5,
                            Color32::from_rgb(n.accent[0], n.accent[1], n.accent[2]),
                        );
                        ui.label(semibold(&n.app_name, 12.5, p.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(icon_text(icons::CLOSE, 11.0, p.text_secondary, has_icons)).frame(false))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Dismiss notification")
                                .clicked()
                            {
                                remove_id = Some(n.id.clone());
                            }
                            ui.label(crate::theme::mono(relative_time(n.timestamp), 11.5, p.text_muted));
                        });
                    });
                    ui.add_space(3.0);
                    if ui
                        .add(egui::Label::new(semibold(&n.title, 13.5, p.text_primary)).selectable(false).sense(egui::Sense::click()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        n.unread = false;
                        actions.updated_notif_id = Some(n.id.clone());
                        if n.app_name == "WhatsApp" || n.app_name == "Messages" {
                            *active_tab = MainTab::Messages;
                        }
                    }
                    ui.label(RichText::new(&n.body).size(12.5).color(p.text_secondary));
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        if n.supports_reply {
                            let icon_txt = if has_icons { icons::REPLY } else { "↩" };
                            let ig = ui.painter().layout_no_wrap(
                                icon_txt.to_string(),
                                if has_icons {
                                    egui::FontId::new(11.5, egui::FontFamily::Name("icons".into()))
                                } else {
                                    egui::FontId::proportional(11.5)
                                },
                                p.text_primary,
                            );
                            let tg = ui.painter().layout_no_wrap(
                                "Reply".into(),
                                egui::FontId::new(11.5, egui::FontFamily::Name("semibold".into())),
                                p.text_primary,
                            );
                            let gap = 5.0;
                            let inner_w = ig.size().x + gap + tg.size().x;
                            let (rr, rresp) = ui.allocate_exact_size(egui::vec2(inner_w + 18.0, 26.0), egui::Sense::click());
                            ui.painter().rect_filled(
                                rr,
                                CornerRadius::same(6),
                                if rresp.hovered() { p.bg_card_active } else { p.bg_card_hover },
                            );
                            let sx = rr.center().x - inner_w * 0.5;
                            let iw = ig.size().x;
                            ui.painter().galley(egui::pos2(sx, rr.center().y - ig.rect.center().y), ig, p.text_primary);
                            ui.painter().galley(egui::pos2(sx + iw + gap, rr.center().y - tg.rect.center().y), tg, p.text_primary);
                            if rresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                n.reply_expanded = !n.reply_expanded;
                                n.unread = false;
                            }
                        } else {
                            let dbtn = egui::Button::new(semibold("Dismiss", 11.5, p.text_primary))
                                .fill(p.bg_card_hover)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(6))
                                .min_size(egui::vec2(0.0, 26.0));
                            if ui.add(dbtn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                remove_id = Some(n.id.clone());
                            }
                        }
                        ui.add_space(4.0);
                        if ui
                            .add(egui::Label::new(RichText::new("Mute").size(12.0).color(p.text_muted)).selectable(false).sense(egui::Sense::click()))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            mute_app = Some(n.app_name.clone());
                        }
                    });

                    if n.reply_expanded {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let edit_w = (ui.available_width() - 62.0).max(96.0);
                            let resp = ui.add_sized(
                                [edit_w, 28.0],
                                egui::TextEdit::singleline(&mut n.quick_reply_draft)
                                    .hint_text("Type a reply...")
                                    .align(egui::Align2::LEFT_CENTER),
                            );
                            let enter = resp.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                            let send_btn = egui::Button::new(semibold("Send", 12.0, p.text_on_accent))
                                .fill(p.accent)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(egui::vec2(54.0, 28.0));
                            if (ui.add(send_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || enter)
                                && !n.quick_reply_draft.trim().is_empty()
                            {
                                let text = n.quick_reply_draft.trim().to_string();
                                n.quick_reply_draft.clear();
                                n.reply_expanded = false;
                                n.unread = false;
                                replied = Some((n.id.clone(), text));
                            }
                        });
                    }
                });
                ui.add_space(8.0);
            }

            if shown == 0 {
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    ui.label(icon_text(icons::BELL, 26.0, p.text_muted, has_icons));
                    ui.add_space(6.0);
                    ui.label(semibold("All caught up", 13.5, p.text_primary));
                    ui.label(
                        RichText::new("Enable Notification Access in the phone app to mirror alerts here.")
                            .size(12.0)
                            .color(p.text_secondary),
                    );
                });
            }
        });

    if let Some(id) = remove_id {
        data.notifications.retain(|n| n.id != id);
        actions.removed_notif_id = Some(id);
        data.recalc_unread();
    }
    if let Some(app) = mute_app {
        settings.notifications_per_app.insert(app.clone(), AppNotificationMode::Disabled);
        let _ = settings.save();
        actions.toast_msg = Some((
            format!("Muted {app}"),
            "Re-enable anytime in Settings → Notifications.".into(),
            "Notifications".into(),
        ));
    }
    if let Some((id, body)) = replied {
        actions.updated_notif_id = Some(id.clone());
        actions.send_command.push(DesktopCommand::ReplyNotification { id, body: body.clone() });
        actions.toast_msg = Some(("Sending reply…".into(), body, "Notifications".into()));
        data.recalc_unread();
    }

    let _ = notif_search;
    actions
}

#[allow(clippy::too_many_arguments)]
fn device_action_btn(
    ui: &mut Ui,
    width: f32,
    glyph: &str,
    label: &str,
    fallback: &str,
    bg: Color32,
    border_col: Color32,
    fg: Color32,
    has_icons: bool,
    p: Palette,
) -> bool {
    let desired = egui::vec2(width.max(70.0), crate::theme::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let fill = if resp.hovered() { p.bg_card_hover } else { bg };
    let stroke_col = if resp.hovered() { p.text_muted } else { border_col };
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0, stroke_col),
        egui::StrokeKind::Inside,
    );
    let icon_txt = if has_icons { glyph } else { fallback };
    let icon_g = ui.painter().layout_no_wrap(
        icon_txt.to_string(),
        if has_icons {
            egui::FontId::new(12.5, egui::FontFamily::Name("icons".into()))
        } else {
            egui::FontId::proportional(12.0)
        },
        fg,
    );
    let text_g = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::new(12.5, egui::FontFamily::Name("semibold".into())),
        fg,
    );
    let gap = 6.0;
    let total_w = icon_g.size().x + gap + text_g.size().x;
    let start_x = rect.center().x - total_w * 0.5;
    ui.painter().galley(
        egui::pos2(start_x, rect.center().y - icon_g.rect.center().y),
        icon_g.clone(),
        fg,
    );
    ui.painter().galley(
        egui::pos2(start_x + icon_g.size().x + gap, rect.center().y - text_g.rect.center().y),
        text_g,
        fg,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn quick_toggle_tile(
    ui: &mut Ui,
    width: f32,
    glyph: &str,
    label: &str,
    active: bool,
    has_icons: bool,
    p: Palette,
    tooltip: &str,
) -> bool {
    let desired = egui::vec2(width, 48.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let bg = if active {
        if resp.hovered() { p.accent_hover } else { p.accent }
    } else if resp.hovered() {
        p.bg_card_hover
    } else {
        p.bg_card
    };
    let fg = if active { p.text_on_accent } else { p.text_secondary };
    let border = if active { Stroke::NONE } else { Stroke::new(1.0, p.border) };
    ui.painter().rect(rect, CornerRadius::same(10), bg, border, egui::StrokeKind::Inside);

    let icon_galley = ui.painter().layout_no_wrap(
        if has_icons { glyph.to_string() } else { label.chars().take(1).collect() },
        if has_icons {
            egui::FontId::new(13.5, egui::FontFamily::Name("icons".into()))
        } else {
            egui::FontId::proportional(12.0)
        },
        fg,
    );
    let text_galley = ui.painter().layout_no_wrap(
        label.to_string(),
        egui::FontId::new(12.0, egui::FontFamily::Name("semibold".into())),
        fg,
    );
    let start_y = rect.center().y - (icon_galley.size().y + text_galley.size().y + 2.0) * 0.5;
    ui.painter().galley(
        egui::pos2(rect.center().x - icon_galley.size().x * 0.5, start_y),
        icon_galley,
        fg,
    );
    ui.painter().galley(
        egui::pos2(rect.center().x - text_galley.size().x * 0.5, start_y + 17.0),
        text_galley,
        fg,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip).clicked()
}

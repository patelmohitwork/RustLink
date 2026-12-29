use crate::icons::{self, icon_text};
use crate::platform;
use crate::settings::{AppSettings, BannerPreviewMode};
use crate::state::{format_bytes, relative_time, ActiveCall, AppData, FileTransferItem, ToastBanner};
use crate::theme::{card_frame, primary_button, secondary_button, semibold, Palette};
use chrono::Local;
use egui::{Align, Align2, Color32, CornerRadius, Layout, RichText, Stroke, Ui};
use uuid::Uuid;

pub fn render_shortcuts_dialog(ctx: &egui::Context, open: &mut bool, p: Palette) {
    if !*open {
        return;
    }
    let mut is_open = *open;
    egui::Window::new("Keyboard shortcuts")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .default_width(380.0)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let rows = [
                ("Ctrl + 1", "Open Messages"),
                ("Ctrl + 2", "Open Calls"),
                ("Ctrl + 3", "Open Photos"),
                ("Ctrl + 4", "Open Apps"),
                ("Ctrl + 5", "Open Contacts"),
                ("Ctrl + ,", "Open Settings"),
                ("Ctrl + P", "Open Phone Screen"),
                ("Ctrl + Shift + D", "Do not disturb on/off"),
                ("Ctrl + Shift + V", "Cycle Volume / Vibrate / Silent"),
                ("Ctrl + Shift + A", "Audio player on/off"),
                ("Ctrl + H", "Share / Send file"),
                ("Esc", "Close active dialog or lightbox"),
            ];
            for (k, desc) in rows {
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.set_min_width(120.0);
                            ui.label(RichText::new(k).size(12.0).strong().color(p.accent));
                        });
                    ui.label(RichText::new(desc).size(12.5).color(p.text_primary));
                });
                ui.add_space(4.0);
            }
        });
    *open = is_open;
}

pub struct FileTransferActions {
    pub queued_files: Vec<(FileTransferItem, String)>,
    pub errors: Vec<String>,
}

fn same_canonical_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => {
            #[cfg(target_os = "windows")]
            {
                ca.to_string_lossy().eq_ignore_ascii_case(&cb.to_string_lossy())
            }
            #[cfg(not(target_os = "windows"))]
            {
                ca == cb
            }
        }
        _ => a == b,
    }
}

pub fn pick_unique_dest(dir: &std::path::Path, safe_name: &str) -> std::path::PathBuf {
    let candidate = dir.join(safe_name);
    if !candidate.exists() {
        return candidate;
    }
    let p = std::path::Path::new(safe_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    for idx in 1..1000 {
        let next_name = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let next = dir.join(next_name);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}-{safe_name}", &Uuid::new_v4().simple().to_string()[..6]))
}

pub fn stage_outgoing_file(
    folder: &str,
    src: &std::path::Path,
) -> Result<(FileTransferItem, String), String> {
    let dir = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create transfer folder: {e}"))?;
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    let safe_name = name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    let default_dest = dir.join(&safe_name);

    let dest = if default_dest.exists() && same_canonical_path(src, &default_dest) {
        default_dest
    } else if default_dest.exists() {
        // Reuse existing copy when contents are identical; otherwise avoid clobbering.
        let src_sha = platform::sha256_file_hex(src);
        let dst_sha = platform::sha256_file_hex(&default_dest);
        if src_sha.is_some() && src_sha == dst_sha {
            default_dest
        } else {
            let unique = pick_unique_dest(&dir, &safe_name);
            std::fs::copy(src, &unique).map_err(|e| format!("Copy failed for {safe_name}: {e}"))?;
            unique
        }
    } else {
        std::fs::copy(src, &default_dest).map_err(|e| format!("Copy failed for {safe_name}: {e}"))?;
        default_dest
    };

    let final_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or(safe_name);
    let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    let digest = platform::sha256_file_hex(&dest).unwrap_or_default();
    let item = FileTransferItem {
        id: Uuid::new_v4().simple().to_string(),
        filename: final_name,
        size_bytes: size,
        outgoing: true,
        progress: 1.0,
        status: "Ready for phone (HTTPS)".into(),
        timestamp: Local::now(),
        saved_path: Some(dest.to_string_lossy().to_string()),
        sha256: if digest.is_empty() { None } else { Some(digest.clone()) },
        bytes_done: 0,
        speed_bps: 0,
    };
    Ok((item, digest))
}

pub fn render_file_transfer_window(
    ctx: &egui::Context,
    open: &mut bool,
    data: &mut AppData,
    settings: &AppSettings,
    has_icons: bool,
    p: Palette,
) -> FileTransferActions {
    let mut actions = FileTransferActions {
        queued_files: Vec::new(),
        errors: Vec::new(),
    };
    if !*open {
        return actions;
    }
    let mut is_open = *open;
    egui::Window::new("Send & receive files")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(480.0)
        .show(ctx, |ui| {
            ui.set_width(444.0);
            ui.label(RichText::new(format!("Save folder: {}", settings.file_transfer_folder)).size(12.0).color(p.text_secondary));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if secondary_button(ui, format!("{}  Select files to send", if has_icons { icons::UPLOAD } else { "↑" }), p).clicked() {
                    if let Some(files) = rfd::FileDialog::new().pick_files() {
                        for path in files {
                            match stage_outgoing_file(&settings.file_transfer_folder, &path) {
                                Ok((item, digest)) => {
                                    actions.queued_files.push((item.clone(), digest));
                                    data.transfers.insert(0, item);
                                }
                                Err(err) => actions.errors.push(err),
                            }
                        }
                    }
                }
                if secondary_button(ui, format!("{}  Open folder", if has_icons { icons::FOLDER } else { "Dir" }), p).clicked() {
                    let _ = std::fs::create_dir_all(&settings.file_transfer_folder);
                    platform::open_path_or_url(&settings.file_transfer_folder);
                }
            });
            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            if data.transfers.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(20.0);
                    ui.label(semibold("No file transfers yet", 14.0, p.text_primary));
                    ui.label(RichText::new("Select files above to send to your phone over encrypted HTTPS, or share from the phone app.").size(12.5).color(p.text_secondary));
                    ui.add_space(12.0);
                });
            } else {
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    for tr in &data.transfers {
                        card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                ui.label(icon_text(if tr.outgoing { icons::UPLOAD } else { icons::DOWNLOAD }, 15.0, p.accent, has_icons));
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(semibold(&tr.filename, 13.0, p.text_primary)).truncate());
                                    let speed_part = if tr.speed_bps > 0 && tr.progress < 1.0 {
                                        let eta = crate::state::format_eta(tr.bytes_done, tr.size_bytes, tr.speed_bps);
                                        if eta.is_empty() {
                                            format!(" • {}/s", format_bytes(tr.speed_bps))
                                        } else {
                                            format!(" • {}/s • {eta}", format_bytes(tr.speed_bps))
                                        }
                                    } else {
                                        String::new()
                                    };
                                    ui.label(
                                        RichText::new(format!(
                                            "{} • {}{} • {}",
                                            format_bytes(tr.size_bytes),
                                            tr.status,
                                            speed_part,
                                            relative_time(tr.timestamp)
                                        ))
                                        .size(11.5)
                                        .color(p.text_secondary),
                                    );
                                    if tr.progress > 0.0 && tr.progress < 1.0 {
                                        ui.add_space(4.0);
                                        let pct = (tr.progress * 100.0).clamp(0.0, 100.0);
                                        ui.add(
                                            egui::ProgressBar::new(tr.progress.clamp(0.0, 1.0))
                                                .desired_height(6.0)
                                                .fill(p.accent)
                                                .text(format!("{pct:.0}%")),
                                        );
                                    }
                                    if let Some(ref h) = tr.sha256 {
                                        let short: String = h.chars().take(16).collect();
                                        ui.label(crate::theme::mono(format!("SHA-256: {short}…"), 10.5, p.success));
                                    }
                                });
                            });
                        });
                        ui.add_space(8.0);
                    }
                });
            }
        });
    *open = is_open;
    actions
}

pub struct ClipboardPoolActions {
    pub push_pc: bool,
    pub copy_text: Option<String>,
    pub send_text: Option<String>,
    pub toggle_auto_sync: bool,
}

pub fn render_clipboard_pool_window(
    ctx: &egui::Context,
    open: &mut bool,
    data: &AppData,
    auto_sync: bool,
    p: Palette,
) -> ClipboardPoolActions {
    let mut actions = ClipboardPoolActions {
        push_pc: false,
        copy_text: None,
        send_text: None,
        toggle_auto_sync: false,
    };
    if !*open {
        return actions;
    }
    let mut is_open = *open;
    egui::Window::new("Shared clipboard pool")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(460.0)
        .show(ctx, |ui| {
            ui.set_width(424.0);
            ui.horizontal(|ui| {
                if primary_button(ui, "Push PC clipboard", p).clicked() {
                    actions.push_pc = true;
                }
                if !data.clipboard_last_synced.is_empty()
                    && secondary_button(ui, "Copy latest", p).clicked()
                {
                    actions.copy_text = Some(data.clipboard_last_synced.clone());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lbl = if auto_sync { "Auto sync: On" } else { "Auto sync: Off" };
                    let fill = if auto_sync { p.accent_soft } else { p.bg_surface };
                    let text_col = if auto_sync { p.accent } else { p.text_secondary };
                    let stroke_col = if auto_sync { p.accent } else { p.border };
                    let resp = ui
                        .add(
                            egui::Button::new(semibold(lbl, 12.0, text_col))
                                .fill(fill)
                                .stroke(Stroke::new(1.0, stroke_col))
                                .corner_radius(CornerRadius::same(8))
                                .min_size(egui::vec2(0.0, 32.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        actions.toggle_auto_sync = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new("PC copies sync live. Android 10–16 shares phone copies on app open, Push mine, or Share.")
                    .size(11.0)
                    .color(p.text_muted),
            );
            ui.add_space(10.0);

            if data.clipboard_history.is_empty() {
                card_frame(p).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("No clipboard items synced yet. Copy text on your PC or push from your phone.")
                            .size(12.5)
                            .color(p.text_secondary),
                    );
                });
            } else {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for item in &data.clipboard_history {
                            let is_phone = item.source == "phone";
                            let src_lbl = if is_phone { "Phone" } else { "PC" };
                            let src_col = if is_phone { p.success } else { p.accent };
                            let preview: String = item.text.lines().take(2).collect::<Vec<_>>().join(" ");
                            let preview = if preview.chars().count() > 140 {
                                let cut: String = preview.chars().take(140).collect();
                                format!("{cut}…")
                            } else {
                                preview
                            };
                            card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    egui::Frame::new()
                                        .fill(Color32::from_rgba_unmultiplied(src_col.r(), src_col.g(), src_col.b(), 34))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(semibold(src_lbl, 11.0, src_col));
                                        });
                                    ui.label(
                                        RichText::new(relative_time(item.timestamp))
                                            .size(11.0)
                                            .color(p.text_muted),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if secondary_button(ui, "Send", p).clicked() {
                                            actions.send_text = Some(item.text.clone());
                                        }
                                        if secondary_button(ui, "Copy", p).clicked() {
                                            actions.copy_text = Some(item.text.clone());
                                        }
                                    });
                                });
                                ui.add_space(5.0);
                                ui.label(RichText::new(preview).size(12.5).color(p.text_primary));
                            });
                            ui.add_space(8.0);
                        }
                    });
            }
        });
    *open = is_open;
    actions
}

pub fn render_browser_history_window(ctx: &egui::Context, open: &mut bool, data: &AppData, p: Palette) {
    if !*open {
        return;
    }
    let mut is_open = *open;
    egui::Window::new("Recent websites (Continuity)")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(440.0)
        .show(ctx, |ui| {
            ui.set_width(404.0);
            if data.browser_history.is_empty() {
                ui.label(RichText::new("No recent websites shared from your device.").color(p.text_secondary));
            } else {
                for item in &data.browser_history {
                    card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(semibold(&item.title, 13.0, p.text_primary));
                                ui.label(RichText::new(&item.url).size(11.5).color(p.accent));
                                ui.label(RichText::new(format!("{} • {}", item.device_name, relative_time(item.visited_at))).size(11.0).color(p.text_muted));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if secondary_button(ui, "Open", p).clicked() {
                                    platform::open_path_or_url(&item.url);
                                }
                            });
                        });
                    });
                    ui.add_space(8.0);
                }
            }
        });
    *open = is_open;
}

pub fn render_active_call_overlay(
    ctx: &egui::Context,
    active_call: &mut Option<ActiveCall>,
    has_icons: bool,
    p: Palette,
) -> bool {
    let Some(call) = active_call.as_mut() else {
        return false;
    };
    let mut hangup = false;
    let elapsed = Local::now().signed_duration_since(call.started_at).num_seconds().max(0);
    let timer = format!("{:02}:{:02}", elapsed / 60, elapsed % 60);
    let accent = if call.is_live { p.success } else { p.warning };
    let status_line = if call.is_live {
        format!("{} • {timer}", call.status)
    } else {
        call.status.clone()
    };

    egui::Area::new(egui::Id::unique("active_call_area"))
        .fade_in(false)
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -18.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.2, accent))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(280.0);
                    ui.horizontal(|ui| {
                        ui.label(icon_text(icons::PHONE, 18.0, accent, has_icons));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&call.name).size(15.0).strong().color(p.text_primary));
                            ui.label(RichText::new(status_line).size(12.0).color(accent));
                        });
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mute_lbl = if call.muted { "Unmute" } else { "Mute" };
                        if secondary_button(ui, mute_lbl, p).clicked() {
                            call.muted = !call.muted;
                        }
                        let audio_lbl = if call.on_pc { "To phone" } else { "To PC" };
                        if secondary_button(ui, audio_lbl, p).clicked() {
                            call.on_pc = !call.on_pc;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(semibold("End", 12.5, Color32::WHITE))
                                        .fill(p.danger)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(egui::vec2(64.0, 32.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                hangup = true;
                            }
                        });
                    });
                });
        });

    if hangup {
        *active_call = None;
    }
    ctx.request_repaint_after(std::time::Duration::from_secs(1));
    hangup
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    #[test]
    fn stage_outgoing_file_handles_same_file_and_name_collision() {
        let root = std::env::temp_dir().join(format!("rl_stage_test_{}", Uuid::new_v4().simple()));
        let transfer_dir = root.join("transfer");
        let src_dir = root.join("src");
        std::fs::create_dir_all(&transfer_dir).unwrap();
        std::fs::create_dir_all(&src_dir).unwrap();

        let f1 = src_dir.join("note.txt");
        std::fs::write(&f1, b"first version").unwrap();
        let (item1, sha1) = stage_outgoing_file(&transfer_dir.to_string_lossy(), &f1).unwrap();
        assert_eq!(item1.filename, "note.txt");
        assert_eq!(item1.size_bytes, 13);

        // Staging the already-staged file itself must NOT truncate or rename it.
        let staged = transfer_dir.join("note.txt");
        let (item_same, sha_same) = stage_outgoing_file(&transfer_dir.to_string_lossy(), &staged).unwrap();
        assert_eq!(item_same.filename, "note.txt");
        assert_eq!(sha_same, sha1);
        assert_eq!(std::fs::read(&staged).unwrap(), b"first version");

        // Staging a different file with the same name must keep both files safely.
        let f2 = src_dir.join("note.txt");
        std::fs::write(&f2, b"second version!").unwrap();
        let (item2, sha2) = stage_outgoing_file(&transfer_dir.to_string_lossy(), &f2).unwrap();
        assert_eq!(item2.filename, "note (1).txt");
        assert_ne!(sha2, sha1);
        assert_eq!(std::fs::read(&staged).unwrap(), b"first version");
        assert_eq!(std::fs::read(transfer_dir.join("note (1).txt")).unwrap(), b"second version!");

        let _ = std::fs::remove_dir_all(&root);
    }
}

pub fn render_ring_pc_overlay(
    ctx: &egui::Context,
    alert: &mut Option<(String, std::time::Instant)>,
    has_icons: bool,
    p: Palette,
) -> bool {
    let Some((device_name, started)) = alert.as_ref() else {
        return false;
    };
    let pulse = (started.elapsed().as_secs_f32() * 6.0).sin().abs();
    let ring_col = crate::theme::blend(p.accent, p.warning, pulse * 0.65);
    let mut stop = false;
    let subtitle = if device_name.trim().is_empty() {
        "Find PC triggered from your paired phone".to_string()
    } else {
        format!("Triggered from {device_name}")
    };

    egui::Area::new(egui::Id::unique("ring_pc_alert_overlay"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.bg_surface)
                .stroke(Stroke::new(2.0, ring_col))
                .corner_radius(CornerRadius::same(16))
                .inner_margin(egui::Margin::same(24))
                .shadow(egui::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: p.shadow_color,
                })
                .show(ui, |ui| {
                    ui.set_width(320.0);
                    ui.vertical_centered(|ui| {
                        ui.label(icon_text(icons::VOLUME_ON, 32.0, ring_col, has_icons));
                        ui.add_space(12.0);
                        ui.label(crate::theme::heading("Ringing this PC", 22.0, p.text_primary));
                        ui.add_space(4.0);
                        ui.label(RichText::new(subtitle).size(12.5).color(p.text_secondary));
                        ui.add_space(16.0);
                        if ui
                            .add(
                                egui::Button::new(semibold("Stop ringing", 13.0, Color32::WHITE))
                                    .fill(p.danger)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(10))
                                    .min_size(egui::vec2(180.0, 38.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            stop = true;
                        }
                    });
                });
        });

    if stop {
        *alert = None;
    }
    stop
}

pub fn render_toasts(
    ui: &mut Ui,
    toasts: &mut Vec<ToastBanner>,
    settings: &AppSettings,
    has_active_call: bool,
    p: Palette,
) -> Option<(String, bool)> {
    if !settings.show_notification_banners || toasts.is_empty() {
        toasts.clear();
        return None;
    }
    let now = Local::now();
    toasts.retain(|t| {
        let ttl = if t.action_copy_text.is_some() { 15 } else { 5 };
        now.signed_duration_since(t.created_at).num_seconds() < ttl
    });
    if toasts.len() > 3 {
        let drop_n = toasts.len() - 3;
        toasts.drain(0..drop_n);
    }
    if toasts.is_empty() {
        return None;
    }

    let bottom_offset = if has_active_call { -156.0 } else { -76.0 };
    let mut dismiss_idx: Option<usize> = None;
    let mut copied_action: Option<(String, bool)> = None;

    egui::Area::new(egui::Id::unique("toast_banners"))
        .fade_in(false)
        .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-20.0, bottom_offset))
        .show(ui.ctx(), |ui| {
            for (idx, t) in toasts.iter().enumerate() {
                let (title, body) = match settings.banner_preview_mode {
                    BannerPreviewMode::HideAllContent => (format!("1 new {} item", t.source.to_lowercase()), String::new()),
                    BannerPreviewMode::SenderOnly => (t.title.clone(), String::new()),
                    BannerPreviewMode::ShowPreviews => (t.title.clone(), t.body.clone()),
                };
                let toast_border = if title.to_lowercase().contains("error")
                    || title.to_lowercase().contains("failed")
                    || title.to_lowercase().contains("denied")
                    || title.to_lowercase().contains("offline")
                    || title.to_lowercase().contains("timed out")
                    || title.to_lowercase().contains("disconnected")
                {
                    p.danger
                } else if title.to_lowercase().contains("live") {
                    p.success
                } else {
                    p.accent
                };
                egui::Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.2, toast_border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 20,
                        spread: 0,
                        color: p.shadow_color,
                    })
                    .show(ui, |ui| {
                        ui.set_width(296.0);
                        ui.horizontal(|ui| {
                            ui.label(semibold(&title, 13.5, p.text_primary));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(RichText::new("×").size(16.0).color(p.text_secondary))
                                            .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Dismiss alert")
                                    .clicked()
                                {
                                    dismiss_idx = Some(idx);
                                }
                            });
                        });
                        if !body.is_empty() {
                            ui.add_space(3.0);
                            ui.label(RichText::new(body).size(12.5).color(p.text_secondary));
                        }
                        if let (Some(lbl), Some(copy_val)) = (&t.action_label, &t.action_copy_text) {
                            ui.add_space(8.0);
                            if primary_button(ui, lbl.clone(), p)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                copied_action = Some((copy_val.clone(), t.is_otp));
                                dismiss_idx = Some(idx);
                            }
                        }
                    });
                ui.add_space(8.0);
            }
        });

    if let Some(i) = dismiss_idx
        && i < toasts.len()
    {
        toasts.remove(i);
    }
    copied_action
}

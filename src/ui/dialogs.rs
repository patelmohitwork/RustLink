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
                ("Ctrl + Shift + S", "Capture phone screenshot"),
                ("Ctrl + H", "Share / Send file"),
                ("Esc", "Close active dialog or lightbox"),
            ];
            for (k, desc) in rows {
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(118.0, 18.0),
                                Layout::centered_and_justified(egui::Direction::LeftToRight),
                                |ui| {
                                    ui.label(RichText::new(k).size(12.0).strong().color(p.accent));
                                },
                            );
                        });
                    ui.add_space(4.0);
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
    pub open_guest_share: bool,
    pub open_phone_files: bool,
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
        open_guest_share: false,
        open_phone_files: false,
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
                if crate::theme::secondary_icon_button(ui, icons::UPLOAD, "↑", "Select files to send", has_icons, p).clicked() {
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
                if crate::theme::secondary_icon_button(ui, icons::FOLDER, "Dir", "Open folder", has_icons, p).clicked() {
                    let _ = std::fs::create_dir_all(&settings.file_transfer_folder);
                    platform::open_path_or_url(&settings.file_transfer_folder);
                }
                if secondary_button(ui, "Guest link", p)
                    .on_hover_text("Create a temporary Wi-Fi QR/URL so anyone without RustLink can share files")
                    .clicked()
                {
                    actions.open_guest_share = true;
                }
                if secondary_button(ui, "Phone files", p)
                    .on_hover_text("Browse Downloads, DCIM, Pictures, Documents & Music on your phone")
                    .clicked()
                {
                    actions.open_phone_files = true;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallOverlayAction {
    Answer,
    SetMute(bool),
    SetAudioToPc(bool),
    End,
}

pub fn render_active_call_overlay(
    ctx: &egui::Context,
    active_call: &mut Option<ActiveCall>,
    has_icons: bool,
    p: Palette,
) -> Option<CallOverlayAction> {
    let Some(call) = active_call.as_mut() else {
        return None;
    };
    let mut action: Option<CallOverlayAction> = None;
    let elapsed = Local::now().signed_duration_since(call.started_at).num_seconds().max(0);
    let timer = format!("{:02}:{:02}", elapsed / 60, elapsed % 60);
    let accent = if call.is_live { p.success } else { p.warning };
    let mut status_parts = Vec::new();
    if call.is_live {
        status_parts.push(format!("{} • {timer}", call.status));
    } else {
        status_parts.push(call.status.clone());
    }
    if call.muted {
        status_parts.push(if call.ringing && !call.is_live { "Ringer muted".into() } else { "Muted".into() });
    }
    if call.on_pc {
        status_parts.push("Audio on PC".into());
    }
    let status_line = status_parts.join(" • ");
    let is_ringing = call.ringing && !call.is_live;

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
                    ui.set_width(320.0);
                    ui.horizontal(|ui| {
                        ui.label(icon_text(icons::PHONE, 18.0, accent, has_icons));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&call.name).size(15.0).strong().color(p.text_primary));
                            ui.label(RichText::new(status_line).size(12.0).color(accent));
                        });
                    });
                    ui.add_space(12.0);
                    if is_ringing {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui
                                .add(
                                    egui::Button::new(semibold("Answer", 12.5, Color32::WHITE))
                                        .fill(p.success)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(8))
                                        .min_size(egui::vec2(84.0, 32.0)),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                action = Some(CallOverlayAction::Answer);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(semibold("Decline", 12.5, Color32::WHITE))
                                            .fill(p.danger)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(8))
                                            .min_size(egui::vec2(78.0, 32.0)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    action = Some(CallOverlayAction::End);
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mute_lbl = if is_ringing {
                            if call.muted { "Unmute ringer" } else { "Mute ringer" }
                        } else if call.muted {
                            "Unmute"
                        } else {
                            "Mute"
                        };
                        let mute_clicked = if call.muted {
                            primary_button(ui, mute_lbl, p).clicked()
                        } else {
                            secondary_button(ui, mute_lbl, p).clicked()
                        };
                        if mute_clicked {
                            let next = !call.muted;
                            call.muted = next;
                            action = Some(CallOverlayAction::SetMute(next));
                        }
                        let audio_lbl = if call.on_pc { "To phone" } else { "To PC" };
                        let audio_clicked = if call.on_pc {
                            primary_button(ui, audio_lbl, p).clicked()
                        } else {
                            secondary_button(ui, audio_lbl, p).clicked()
                        };
                        if audio_clicked {
                            let next = !call.on_pc;
                            action = Some(CallOverlayAction::SetAudioToPc(next));
                        }
                        if !is_ringing {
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
                                    action = Some(CallOverlayAction::End);
                                }
                            });
                        }
                    });
                });
        });

    if action == Some(CallOverlayAction::End) {
        *active_call = None;
    }
    ctx.request_repaint_after(std::time::Duration::from_secs(1));
    action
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

// ============================================================================
// #1 — Guest "Web Send" Modal (Temporary LAN URL + QR Code)
// ============================================================================
pub struct GuestShareUiActions {
    pub start: bool,
    pub stop: bool,
    pub add_files: Vec<std::path::PathBuf>,
    pub remove_file_id: Option<String>,
    pub toggle_allow_upload: Option<bool>,
    pub copy_url: Option<String>,
}

pub fn render_guest_share_window(
    ctx: &egui::Context,
    open: &mut bool,
    status: &crate::guest_share::GuestSessionStatus,
    host_ip: &str,
    duration_mins: &mut i64,
    allow_upload: &mut bool,
    p: Palette,
) -> GuestShareUiActions {
    let mut act = GuestShareUiActions {
        start: false,
        stop: false,
        add_files: Vec::new(),
        remove_file_id: None,
        toggle_allow_upload: None,
        copy_url: None,
    };
    if !*open {
        return act;
    }
    let mut is_open = *open;
    egui::Window::new("Guest Web Send")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_width(470.0)
        .show(ctx, |ui| {
            ui.set_width(436.0);
            ui.label(
                RichText::new("Share files over local Wi-Fi with any phone, iPad, Mac, or PC — no app install needed.")
                    .size(12.5)
                    .color(p.text_secondary),
            );
            ui.add_space(10.0);

            if let Some(ref err) = status.error {
                ui.label(RichText::new(err).size(12.0).color(p.danger));
                ui.add_space(6.0);
            }

            ui.horizontal(|ui| {
                ui.label(semibold("Link expiry:", 12.5, p.text_primary));
                for (mins, lbl) in [(15i64, "15 min"), (30, "30 min"), (60, "1 hr")] {
                    if ui.selectable_label(*duration_mins == mins, lbl).clicked() {
                        *duration_mins = mins;
                    }
                }
            });
            let mut ul = *allow_upload;
            if ui.checkbox(&mut ul, "Allow guest browser to upload files to Downloads\\RustLink\\Guest").changed() {
                *allow_upload = ul;
                act.toggle_allow_upload = Some(ul);
            }
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if status.active {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Stop link").strong().color(Color32::WHITE))
                                .fill(p.danger)
                                .corner_radius(CornerRadius::same(8))
                                .min_size(egui::vec2(96.0, 32.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        act.stop = true;
                    }
                } else if primary_button(ui, "Start guest link", p).clicked() {
                    act.start = true;
                }
                if secondary_button(ui, "+ Add files", p).clicked()
                    && let Some(picked) = rfd::FileDialog::new().pick_files()
                {
                    act.add_files = picked;
                }
            });

            if status.active {
                let url = status.url(host_ip);
                let rem = status.remaining_secs();
                ui.add_space(10.0);
                card_frame(p).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // Crisp QR rendered directly on canvas using existing qrcode crate
                        if let Ok(code) = qrcode::QrCode::new(url.as_bytes()) {
                            let width = code.width();
                            let module = (132.0 / (width as f32 + 4.0)).max(2.0);
                            let total = module * (width as f32 + 4.0);
                            let (qr_r, _) = ui.allocate_exact_size(egui::vec2(total, total), egui::Sense::hover());
                            ui.painter().rect_filled(qr_r, CornerRadius::same(8), Color32::WHITE);
                            for y in 0..width {
                                for x in 0..width {
                                    if code[(x, y)] == qrcode::Color::Dark {
                                        let mr = egui::Rect::from_min_size(
                                            egui::pos2(
                                                qr_r.left() + (x as f32 + 2.0) * module,
                                                qr_r.top() + (y as f32 + 2.0) * module,
                                            ),
                                            egui::vec2(module + 0.3, module + 0.3),
                                        );
                                        ui.painter().rect_filled(mr, CornerRadius::ZERO, Color32::BLACK);
                                    }
                                }
                            }
                        }
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.label(semibold(format!("Live • expires in {}m {:02}s", rem / 60, rem % 60), 12.5, p.success));
                            ui.add_space(4.0);
                            ui.label(RichText::new(&url).size(11.5).monospace().color(p.text_primary));
                            ui.add_space(6.0);
                            if secondary_button(ui, "Copy link", p).clicked() {
                                act.copy_url = Some(url.clone());
                            }
                            if status.uploaded_count > 0 {
                                ui.add_space(4.0);
                                ui.label(RichText::new(format!("{} file(s) received from guest", status.uploaded_count)).size(11.5).color(p.accent));
                            }
                        });
                    });
                });
            }

            ui.add_space(10.0);
            ui.label(semibold(format!("Shared PC files ({})", status.files.len()), 12.5, p.text_primary));
            if status.files.is_empty() {
                ui.label(RichText::new("No files added yet — guests can still upload if enabled.").size(12.0).color(p.text_muted));
            } else {
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    for f in &status.files {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&f.filename).size(12.5).color(p.text_primary));
                            ui.label(RichText::new(format_bytes(f.size_bytes)).size(11.5).color(p.text_secondary));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if secondary_button(ui, "Remove", p)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    act.remove_file_id = Some(f.id.clone());
                                }
                            });
                        });
                    }
                });
            }
        });
    *open = is_open;
    act
}

// ============================================================================
// #3 — Remote Phone File Browser Modal (MediaStore)
// ============================================================================
pub struct PhoneBrowserState {
    pub folder: String,
    pub search: String,
    pub loading: bool,
    pub error: Option<String>,
    pub files: Vec<crate::server::PhoneFileEntry>,
    pub confirm_delete_uri: Option<String>,
}

impl Default for PhoneBrowserState {
    fn default() -> Self {
        Self {
            folder: "downloads".into(),
            search: String::new(),
            loading: false,
            error: None,
            files: Vec::new(),
            confirm_delete_uri: None,
        }
    }
}

pub struct PhoneBrowserActions {
    pub refresh_folder: Option<String>,
    pub download: Option<crate::server::PhoneFileEntry>,
    pub delete: Option<(String, String)>,
}

pub fn render_phone_files_window(
    ctx: &egui::Context,
    open: &mut bool,
    st: &mut PhoneBrowserState,
    p: Palette,
) -> PhoneBrowserActions {
    let mut act = PhoneBrowserActions {
        refresh_folder: None,
        download: None,
        delete: None,
    };
    if !*open {
        return act;
    }
    let mut is_open = *open;
    egui::Window::new("Phone files")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(true)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .default_size([620.0, 460.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (key, lbl) in [
                    ("downloads", "Downloads"),
                    ("dcim", "DCIM"),
                    ("pictures", "Pictures"),
                    ("documents", "Documents"),
                    ("music", "Music"),
                ] {
                    if ui.selectable_label(st.folder == key, lbl).clicked() && st.folder != key {
                        st.folder = key.to_string();
                        st.loading = true;
                        st.error = None;
                        st.confirm_delete_uri = None;
                        act.refresh_folder = Some(key.to_string());
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary_button(ui, "Refresh", p).clicked() {
                        st.loading = true;
                        st.error = None;
                        act.refresh_folder = Some(st.folder.clone());
                    }
                });
            });
            ui.add_space(6.0);
            crate::theme::search_input(ui, &mut st.search, "Filter files by name…", p);
            ui.add_space(6.0);
            if let Some(ref err) = st.error {
                ui.label(RichText::new(err).size(12.0).color(p.danger));
                ui.add_space(4.0);
            }
            if st.loading {
                ui.label(RichText::new("Loading files from phone…").size(12.5).color(p.text_secondary));
            } else if st.files.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(semibold("No files found in this folder", 13.5, p.text_primary));
                    ui.label(RichText::new("Make sure your phone is connected and has media/storage permissions granted.").size(12.0).color(p.text_secondary));
                });
            } else {
                let q = st.search.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                    for f in &st.files {
                        if !q.is_empty() && !f.name.to_ascii_lowercase().contains(&q) {
                            continue;
                        }
                        card_frame(p).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let total_w = ui.available_width();
                            let btns_w = if st.confirm_delete_uri.as_deref() == Some(&f.uri) {
                                156.0
                            } else {
                                162.0
                            };
                            let left_w = (total_w - btns_w - 10.0).max(80.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(left_w, 36.0),
                                    Layout::top_down(Align::LEFT),
                                    |ui| {
                                        ui.set_width(left_w);
                                        ui.add(
                                            egui::Label::new(semibold(&f.name, 12.5, p.text_primary))
                                                .truncate(),
                                        );
                                        let dt = if f.modified_ms > 0 {
                                            chrono::DateTime::from_timestamp_millis(f.modified_ms)
                                                .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
                                                .unwrap_or_default()
                                        } else {
                                            String::new()
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("{}  •  {}", format_bytes(f.size_bytes), dt))
                                                    .size(11.0)
                                                    .color(p.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if st.confirm_delete_uri.as_deref() == Some(&f.uri) {
                                        if secondary_button(ui, "Cancel", p)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            st.confirm_delete_uri = None;
                                        }
                                        let confirm_btn = egui::Button::new(semibold("Confirm", 13.0, Color32::WHITE))
                                            .fill(p.danger)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(8))
                                            .min_size(egui::vec2(0.0, crate::theme::CONTROL_H));
                                        let c_resp = ui
                                            .add(confirm_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        c_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Confirm delete"));
                                        if c_resp.clicked() {
                                            act.delete = Some((f.uri.clone(), f.name.clone()));
                                            st.confirm_delete_uri = None;
                                        }
                                    } else {
                                        let del_btn = egui::Button::new(semibold("Delete", 13.0, p.danger))
                                            .fill(p.bg_card)
                                            .stroke(Stroke::new(1.0, p.border))
                                            .corner_radius(CornerRadius::same(8))
                                            .min_size(egui::vec2(0.0, crate::theme::CONTROL_H));
                                        let d_resp = ui
                                            .add(del_btn)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        d_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Delete file"));
                                        if d_resp.clicked() {
                                            st.confirm_delete_uri = Some(f.uri.clone());
                                        }
                                        if secondary_button(ui, "Download", p)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            act.download = Some(f.clone());
                                        }
                                    }
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }
                });
            }
        });
    *open = is_open;
    act
}

#[derive(Default)]
pub struct HealthPanelActions {
    pub refresh: bool,
    pub prompt_phone: bool,
    pub copy_diagnostics: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_health_panel_window(
    ctx: &egui::Context,
    open: &mut bool,
    device_name: &str,
    connected: bool,
    lan_ip: &str,
    port: u16,
    cert_fp: &str,
    endpoints: &[crate::network::NetworkEndpoint],
    bt_rfcomm_active: bool,
    bt_status_detail: &str,
    phone_perms: Option<&crate::state::PhonePermissionReport>,
    p: Palette,
) -> HealthPanelActions {
    let mut act = HealthPanelActions::default();
    if !*open {
        return act;
    }
    let mut is_open = *open;
    egui::Window::new("Health & phone permissions")
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .default_width(470.0)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(446.0);
            card_frame(p).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let dot_col = if connected { p.success } else { p.warning };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, dot_col);
                    ui.label(semibold(
                        if connected {
                            format!("{device_name} — Connected")
                        } else {
                            format!("{device_name} — Offline")
                        },
                        13.5,
                        p.text_primary,
                    ));
                    if let Some(rep) = phone_perms {
                        if !rep.app_version.is_empty() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("v{} • API {}", rep.app_version, rep.android_sdk))
                                        .size(11.5)
                                        .color(p.text_muted),
                                );
                            });
                        }
                    }
                });
                ui.add_space(4.0);
                let ep_text = if endpoints.is_empty() {
                    format!("{lan_ip}:{port}")
                } else {
                    endpoints
                        .iter()
                        .map(|e| format!("{} ({}:{})", e.label, e.ip, port))
                        .collect::<Vec<_>>()
                        .join("  •  ")
                };
                ui.label(RichText::new(format!("Endpoints: {ep_text}")).size(12.0).color(p.text_secondary));
                let short_fp: String = cert_fp.chars().take(23).collect();
                ui.label(RichText::new(format!("TLS SHA-256: {short_fp}… (allow Private networks on TCP {port})")).size(11.5).color(p.text_muted));
                let bt_msg = if bt_rfcomm_active && phone_perms.is_some_and(|r| r.bluetooth_state == "ready") {
                    "Bluetooth RFCOMM: Ready for auto-IP recovery".to_string()
                } else {
                    crate::state::bt_unavailable_reason(bt_rfcomm_active, bt_status_detail, phone_perms)
                };
                let bt_col = if bt_rfcomm_active && phone_perms.is_some_and(|r| r.bluetooth_state == "ready") {
                    p.success
                } else {
                    p.warning
                };
                ui.label(RichText::new(bt_msg).size(12.0).color(bt_col));
            });

            ui.add_space(10.0);
            ui.label(semibold("Phone permissions (live from hello packet)", 13.0, p.text_primary));
            ui.add_space(4.0);

            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                if let Some(rep) = phone_perms {
                    let rows: [(&str, &str, Option<bool>); 12] = [
                        ("Nearby devices", "Bluetooth auto-IP discovery when networks change", rep.nearby_devices),
                        ("Notification access", "Mirror phone alerts, quick reply, and media controls", rep.notification_listener),
                        ("Post notifications", "Show transfer progress bars and PC text alerts on phone", rep.notifications_post),
                        ("SMS", "Sync threads and enrich redacted Android 15 alerts", rep.sms_read),
                        ("Contacts", "Match phone numbers to names across messages & calls", rep.contacts_read),
                        ("Call log", "Show recent incoming, outgoing, and missed calls", rep.call_log_read),
                        ("Phone state", "Detect live incoming/active call state", rep.phone_state),
                        ("Answer / end calls", "Control active calls directly from your PC", rep.answer_calls),
                        ("Photos & media", "Sync camera roll previews and Wi-Fi auto-backup", rep.photos_read),
                        ("Camera", "Scan pairing QR codes and documents", rep.camera),
                        ("Accessibility", "Optional wireless cast touch & one-click screenshot", rep.accessibility),
                        ("Unrestricted battery", "Keep background sync running reliably", rep.battery_unrestricted),
                    ];
                    for (name, desc, state) in rows {
                        card_frame(p).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (badge, col) = match state {
                                    Some(true) => ("OK", p.success),
                                    Some(false) => ("Missing", p.warning),
                                    None => ("—", p.text_muted),
                                };
                                ui.vertical(|ui| {
                                    ui.label(semibold(name, 12.5, p.text_primary));
                                    ui.label(RichText::new(desc).size(11.0).color(p.text_muted));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(semibold(badge, 11.5, col));
                                });
                            });
                        });
                        ui.add_space(3.0);
                    }
                } else {
                    card_frame(p).inner_margin(egui::Margin::symmetric(12, 12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("No hello permission report received yet. Connect RustLink v0.4.2+ on your phone, then click Refresh status.")
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    });
                }
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if primary_button(ui, "Refresh status", p).clicked() {
                    act.refresh = true;
                }
                if secondary_button(ui, "Send prompt to phone", p).clicked() {
                    act.prompt_phone = true;
                }
                if secondary_button(ui, "Copy diagnostics", p).clicked() {
                    act.copy_diagnostics = true;
                }
            });
        });
    *open = is_open;
    act
}

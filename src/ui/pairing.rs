use crate::platform;
use crate::state::{AppData, DeviceKind, PairingSession, PairingTab};
use crate::theme::{card_frame, secondary_button, Palette};
use egui::{Color32, CornerRadius, RichText, Stroke};

pub struct PairingActions {
    pub refresh_code: bool,
    pub refresh_endpoints: bool,
    pub rescan_adb: bool,
    pub toast: Option<(String, String)>,
}

pub fn render_pairing_modal(
    ctx: &egui::Context,
    pairing: &mut PairingSession,
    data: &AppData,
    p: Palette,
) -> PairingActions {
    let mut actions = PairingActions {
        refresh_code: false,
        refresh_endpoints: false,
        rescan_adb: false,
        toast: None,
    };
    if !pairing.open {
        return actions;
    }

    let mut open = pairing.open;
    egui::Window::new("Link your mobile device")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(crate::theme::modal_frame(p))
        .default_width(500.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut pairing.target_kind, DeviceKind::Android, "Android");
                ui.selectable_value(&mut pairing.target_kind, DeviceKind::Ios, "iPhone");
                ui.separator();
                ui.selectable_value(&mut pairing.tab, PairingTab::QrCode, "QR Code");
                ui.selectable_value(&mut pairing.tab, PairingTab::ManualPin, "Manual PIN");
                ui.selectable_value(&mut pairing.tab, PairingTab::AdbUsb, "ADB USB");
            });
            ui.separator();
            ui.add_space(6.0);

            match pairing.tab {
                PairingTab::QrCode => {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Scan this QR code with your phone's camera").size(16.0).strong().color(p.text_primary));
                        ui.label(RichText::new("Make sure your phone and PC are on the same Wi-Fi network.").size(12.0).color(p.text_secondary));
                        ui.add_space(10.0);

                        // Render crisp QR code matrix
                        let n = pairing.qr_matrix.len();
                        if n > 0 {
                            let cell = (232.0 / n as f32).floor().max(3.0);
                            let quiet = 10.0;
                            let total = n as f32 * cell + quiet * 2.0;
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(total, total), egui::Sense::hover());
                            ui.painter().rect_filled(rect, CornerRadius::same(10), Color32::WHITE);
                            for (y, row) in pairing.qr_matrix.iter().enumerate() {
                                for (x, &dark) in row.iter().enumerate() {
                                    if dark {
                                        let r = egui::Rect::from_min_size(
                                            rect.min + egui::vec2(quiet + x as f32 * cell, quiet + y as f32 * cell),
                                            egui::vec2(cell, cell),
                                        );
                                        ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
                                    }
                                }
                            }
                        }
                        ui.add_space(8.0);
                        let secs = pairing.seconds_remaining();
                        let expiry_text = if secs > 0 {
                            format!("Expires in {}m {:02}s (one-time use)", secs / 60, secs % 60)
                        } else {
                            "PIN expired — click Refresh QR code".into()
                        };
                        let expiry_color = if secs > 30 { p.text_secondary } else { p.danger };
                        ui.label(RichText::new(format!("PIN: {}", pairing.pin_code)).size(15.0).strong().color(p.accent));
                        ui.label(RichText::new(expiry_text).size(11.5).color(expiry_color));
                        if !pairing.cert_fingerprint.is_empty() {
                            let short_fp: String = pairing.cert_fingerprint.chars().take(35).collect();
                            ui.add_space(2.0);
                            ui.label(crate::theme::mono(format!("TLS SHA-256: {short_fp}…"), 10.0, p.success));
                        }
                        ui.add_space(6.0);
                        card_frame(p).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                ui.label(crate::theme::semibold("Probe order encoded in QR", 11.0, p.text_secondary));
                                if pairing.endpoints.is_empty() {
                                    ui.label(crate::theme::mono("No active real IPv4 found", 10.5, p.danger));
                                } else {
                                    for (i, ep) in pairing.endpoints.iter().enumerate() {
                                        ui.label(crate::theme::mono(
                                            format!("{}. {} ({}) — {}", i + 1, ep.kind.display_name(), ep.label, ep.ip),
                                            10.5,
                                            if i == 0 { p.accent } else { p.text_primary },
                                        ));
                                    }
                                }
                                if let Some(ref mac) = pairing.bt_mac {
                                    ui.label(crate::theme::mono(format!("BT MAC: {mac}"), 10.5, p.text_secondary));
                                }
                            });
                        });
                        ui.add_space(8.0);
                        let half_w = ((ui.available_width() - 8.0) * 0.5).max(120.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui
                                .add(egui::Button::new("Copy URL").min_size(egui::vec2(half_w, 30.0)))
                                .clicked()
                            {
                                let _ = platform::set_clipboard_text(&pairing.pair_url);
                                actions.toast = Some(("Copied hybrid URL".into(), "Contains all IPs, BT MAC & TLS pin.".into()));
                            }
                            if ui
                                .add(egui::Button::new("Copy payload JSON").min_size(egui::vec2(half_w, 30.0)))
                                .clicked()
                            {
                                let _ = platform::set_clipboard_text(&pairing.payload_json);
                                actions.toast = Some(("Copied payload JSON".into(), "Ready for inspection or Android app.".into()));
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui
                                .add(egui::Button::new("Refresh endpoints").min_size(egui::vec2(half_w, 30.0)))
                                .clicked()
                            {
                                actions.refresh_endpoints = true;
                            }
                            if ui
                                .add(egui::Button::new("Refresh QR code").min_size(egui::vec2(half_w, 30.0)))
                                .clicked()
                            {
                                actions.refresh_code = true;
                            }
                        });
                    });
                }
                PairingTab::ManualPin => {
                    card_frame(p).show(ui, |ui| {
                        let secs = pairing.seconds_remaining();
                        ui.label(RichText::new("Step 1").strong().color(p.accent));
                        ui.label("Open your mobile browser and navigate to (accept the local self-signed TLS cert on first visit):");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let base_url = pairing.base_url();
                            ui.label(RichText::new(&base_url).strong().color(p.text_primary));
                            if secondary_button(ui, "Copy", p)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                let _ = platform::set_clipboard_text(&base_url);
                            }
                        });
                        if !pairing.endpoints.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Fallback addresses (in probe order):").size(11.0).color(p.text_secondary));
                            for (i, ep) in pairing.endpoints.iter().enumerate() {
                                ui.label(crate::theme::mono(
                                    format!("{}. {} — https://{}:{}/", i + 1, ep.kind.display_name(), ep.ip, pairing.port),
                                    10.5,
                                    p.text_primary,
                                ));
                            }
                        }
                        if let Some(ref mac) = pairing.bt_mac {
                            ui.label(crate::theme::mono(format!("Bluetooth MAC: {mac}"), 10.5, p.text_secondary));
                        }
                        ui.add_space(8.0);
                        ui.label(RichText::new("Step 2").strong().color(p.accent));
                        ui.label("Enter this 6-digit verification code on your phone:");
                        ui.label(RichText::new(&pairing.pin_code).size(28.0).strong().color(p.accent));
                        let expiry_text = if secs > 0 {
                            format!("Expires in {}m {:02}s • Rate-limited (5 attempts/min)", secs / 60, secs % 60)
                        } else {
                            "PIN expired — generate a new PIN below".into()
                        };
                        ui.label(RichText::new(expiry_text).size(11.5).color(if secs > 30 { p.text_secondary } else { p.danger }));
                        if !pairing.cert_fingerprint.is_empty() {
                            let short_fp: String = pairing.cert_fingerprint.chars().take(47).collect();
                            ui.add_space(4.0);
                            ui.label(crate::theme::mono(format!("SHA-256: {short_fp}…"), 10.0, p.success));
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui.button("Generate new PIN").clicked() {
                                actions.refresh_code = true;
                            }
                            if ui.button("Refresh endpoints").clicked() {
                                actions.refresh_endpoints = true;
                            }
                        });
                    });
                }
                PairingTab::AdbUsb => {
                    card_frame(p).show(ui, |ui| {
                        ui.label(RichText::new("Connect Android via ADB (USB or Wireless)").size(14.5).strong().color(p.text_primary));
                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("Status: {}", data.adb_status)).size(12.5).color(p.text_secondary));
                        if let Some(path) = &data.adb_path {
                            ui.label(RichText::new(format!("adb: {path}")).size(11.0).color(p.text_muted));
                        }
                        ui.add_space(8.0);
                        if data.adb_devices.is_empty() {
                            ui.label(RichText::new("Enable Developer options → USB debugging on your Android phone, plug it in, and press Scan again.").size(12.0).color(p.text_secondary));
                        } else {
                            for d in &data.adb_devices {
                                ui.label(RichText::new(format!("• Connected: {d}")).color(p.success));
                            }
                        }
                        ui.add_space(8.0);
                        if ui.button("Scan ADB devices").clicked() {
                            actions.rescan_adb = true;
                        }
                    });
                }
            }

            ui.add_space(8.0);
            ui.label(RichText::new(&pairing.status_message).size(11.5).color(p.text_muted));
            let _ = Stroke::NONE;
        });

    pairing.open = open;
    actions
}

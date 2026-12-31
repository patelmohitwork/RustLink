use crate::adb;
use crate::icons::{self, icon_text};
use crate::settings::AppSettings;
use crate::state::{format_duration, relative_time, ActiveCall, AppData, CallDirection, CallFilter, CallRecord};
use crate::theme::{
    avatar_circle, card_frame, contact_avatar_colors, heading, icon_square_btn, initials_for,
    mono, search_input, segmented_pill, semibold, Palette,
};
use chrono::Local;
use egui::{Align, CornerRadius, Layout, RichText, Stroke, Ui};
use uuid::Uuid;

pub struct CallsUiState {
    pub filter: CallFilter,
    pub search_query: String,
    pub dial_input: String,
}

impl Default for CallsUiState {
    fn default() -> Self {
        Self {
            filter: CallFilter::All,
            search_query: String::new(),
            dial_input: String::new(),
        }
    }
}

pub struct CallsActions {
    pub start_call: Option<(String, String)>,
    pub message_contact: Option<String>,
    pub toast: Option<(String, String)>,
}

pub fn render_calls(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &AppSettings,
    st: &mut CallsUiState,
    has_icons: bool,
    p: Palette,
) -> CallsActions {
    let mut actions = CallsActions {
        start_call: None,
        message_contact: None,
        toast: None,
    };

    if !settings.calls_enabled {
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.label(icon_text(icons::PHONE, 40.0, p.text_muted, has_icons));
            ui.add_space(8.0);
            ui.label(heading("Calls are turned off", 22.0, p.text_primary));
            ui.label(RichText::new("Enable Calls in Settings → Features → Calls.").color(p.text_secondary));
        });
        return actions;
    }

    let total_h = ui.available_height();
    let total_w = ui.available_width();
    let dialer_w = 290.0_f32.min(total_w * 0.36);
    let hist_w = (total_w - dialer_w - 1.0).max(280.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Recent calls column
        ui.allocate_ui_with_layout(egui::vec2(hist_w, total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(24, 20))
                .show(ui, |ui| {
                    if hist_w >= 540.0 {
                        ui.horizontal(|ui| {
                            ui.label(heading("Recent calls", 24.0, p.text_primary));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                segmented_pill(
                                    ui,
                                    &mut st.filter,
                                    &[
                                        (CallFilter::All, "All"),
                                        (CallFilter::Missed, "Missed"),
                                        (CallFilter::Incoming, "Incoming"),
                                        (CallFilter::Outgoing, "Outgoing"),
                                    ],
                                    p,
                                );
                            });
                        });
                    } else {
                        ui.label(heading("Recent calls", 24.0, p.text_primary));
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            segmented_pill(
                                ui,
                                &mut st.filter,
                                &[
                                    (CallFilter::All, "All"),
                                    (CallFilter::Missed, "Missed"),
                                    (CallFilter::Incoming, "Incoming"),
                                    (CallFilter::Outgoing, "Outgoing"),
                                ],
                                p,
                            );
                        });
                    }
                    ui.add_space(12.0);
                    search_input(ui, &mut st.search_query, "Search call history...", p);
                    ui.add_space(12.0);

                    let q = st.search_query.to_lowercase();
                    let call_indices: Vec<usize> = (0..data.calls.len())
                        .filter(|&i| {
                            let c = &data.calls[i];
                            if st.filter == CallFilter::Missed && c.direction != CallDirection::Missed {
                                return false;
                            }
                            if st.filter == CallFilter::Incoming && c.direction != CallDirection::Incoming {
                                return false;
                            }
                            if st.filter == CallFilter::Outgoing && c.direction != CallDirection::Outgoing {
                                return false;
                            }
                            q.is_empty()
                                || c.name.to_lowercase().contains(&q)
                                || c.number.to_lowercase().contains(&q)
                        })
                        .collect();
                    egui::ScrollArea::vertical()
                        .id_salt("calls_history")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if call_indices.is_empty() {
                                ui.add_space(48.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(icon_text(icons::PHONE, 34.0, p.text_muted, has_icons));
                                    ui.add_space(8.0);
                                    if !data.calls.is_empty() {
                                        ui.label(semibold("No matching calls", 15.0, p.text_primary));
                                        ui.label(RichText::new("Try another filter or clear your search.").size(13.0).color(p.text_secondary));
                                        ui.add_space(10.0);
                                        if crate::theme::secondary_button(ui, "Show all calls", p).clicked() {
                                            st.filter = CallFilter::All;
                                            st.search_query.clear();
                                        }
                                    } else {
                                        ui.label(semibold("No calls synced yet", 15.0, p.text_primary));
                                        ui.label(RichText::new("Grant Call Log & Phone permissions on your phone, then click Sync.").size(13.0).color(p.text_secondary));
                                    }
                                });
                            }
                            for (pos, idx) in call_indices.into_iter().enumerate() {
                                let c = &data.calls[idx];
                                card_frame(p).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (ab, af) = contact_avatar_colors(c.avatar_color, p, pos == 0);
                                        avatar_circle(ui, &initials_for(&c.name), ab, af, 40.0);
                                        ui.add_space(6.0);
                                        ui.vertical(|ui| {
                                            ui.label(semibold(
                                                &c.name,
                                                14.5,
                                                if c.direction == CallDirection::Missed { p.danger } else { p.text_primary },
                                            ));
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                let (icon, lbl, col) = match c.direction {
                                                    CallDirection::Incoming => (icons::CALL_IN, "Incoming", p.success),
                                                    CallDirection::Outgoing => (icons::CALL_OUT, "Outgoing", p.text_secondary),
                                                    CallDirection::Missed => (icons::CALL_MISS, "Missed", p.danger),
                                                };
                                                ui.label(icon_text(icon, 11.5, col, has_icons));
                                                let dur = if c.duration_secs > 0 {
                                                    format!(" • {}", format_duration(c.duration_secs))
                                                } else {
                                                    String::new()
                                                };
                                                ui.label(mono(format!("{lbl} • {}{dur}", relative_time(c.timestamp)), 12.0, p.text_secondary));
                                            });
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            if icon_square_btn(ui, icons::MESSAGE, 34.0, false, has_icons, p, "Message caller") {
                                                actions.message_contact = Some(c.name.clone());
                                            }
                                            if crate::theme::labeled_toolbar_btn(
                                                ui,
                                                icons::PHONE,
                                                "Call",
                                                false,
                                                has_icons,
                                                p,
                                                &format!("Call {}", c.name),
                                            ) {
                                                actions.start_call = Some((c.name.clone(), c.number.clone()));
                                            }
                                        });
                                    });
                                });
                                ui.add_space(8.0);
                            }
                        });
                });
        });

        // 1px vertical hairline divider
        let (div_r, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), egui::Sense::hover());
        ui.painter().rect_filled(div_r, CornerRadius::ZERO, p.border);

        // Keypad panel
        ui.allocate_ui_with_layout(egui::vec2(dialer_w, total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(20, 20))
                .show(ui, |ui| {
                    ui.label(heading("Keypad", 21.0, p.text_primary));
                    ui.add_space(12.0);
                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut st.dial_input)
                                    .frame(egui::Frame::NONE)
                                    .hint_text("Enter number or contact")
                                    .font(egui::FontId::new(15.0, egui::FontFamily::Monospace))
                                    .align(egui::Align2::LEFT_CENTER)
                                    .desired_width(f32::INFINITY),
                            );
                        });

                    if !st.dial_input.trim().is_empty() {
                        let q = st.dial_input.to_lowercase();
                        if let Some(ct) = data.contacts.iter().find(|c| {
                            c.name.to_lowercase().contains(&q)
                                || c.phone_numbers.iter().any(|(_, n)| n.replace([' ', '-', '(', ')'], "").contains(&q))
                        }) {
                            ui.add_space(4.0);
                            ui.label(RichText::new(format!("Match: {}", ct.name)).size(12.0).color(p.accent));
                        }
                    }

                    ui.add_space(14.0);
                    let keys = [
                        [("1", ""), ("2", "ABC"), ("3", "DEF")],
                        [("4", "GHI"), ("5", "JKL"), ("6", "MNO")],
                        [("7", "PQRS"), ("8", "TUV"), ("9", "WXYZ")],
                        [("*", ""), ("0", "+"), ("#", "")],
                    ];
                    let btn_w = ((ui.available_width() - 16.0) / 3.0).clamp(58.0, 82.0);
                    for row in keys {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (digit, sub) in row {
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(btn_w, 50.0), egui::Sense::click());
                                let bg = if resp.hovered() { p.bg_card_hover } else { p.bg_card };
                                ui.painter().rect(
                                    rect,
                                    CornerRadius::same(10),
                                    bg,
                                    Stroke::new(1.0, p.border),
                                    egui::StrokeKind::Inside,
                                );
                                let dg = ui.painter().layout_no_wrap(
                                    digit.to_string(),
                                    egui::FontId::new(18.0, egui::FontFamily::Name("semibold".into())),
                                    p.text_primary,
                                );
                                let y_off = if sub.is_empty() { 0.0 } else { -6.0 };
                                ui.painter().galley(
                                    egui::pos2(rect.center().x - dg.size().x * 0.5, rect.center().y - dg.size().y * 0.5 + y_off),
                                    dg,
                                    p.text_primary,
                                );
                                if !sub.is_empty() {
                                    let sg = ui.painter().layout_no_wrap(
                                        sub.to_string(),
                                        egui::FontId::new(9.0, egui::FontFamily::Monospace),
                                        p.text_muted,
                                    );
                                    ui.painter().galley(
                                        egui::pos2(rect.center().x - sg.size().x * 0.5, rect.center().y + 7.0),
                                        sg,
                                        p.text_muted,
                                    );
                                }
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    st.dial_input.push_str(digit);
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }

                    ui.add_space(8.0);
                    let keypad_total_w = btn_w * 3.0 + 16.0;
                    let back_w = 40.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let call_w = (keypad_total_w - back_w - 8.0).max(120.0);
                        let (cr, cresp) = ui.allocate_exact_size(egui::vec2(call_w, 40.0), egui::Sense::click());
                        cresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Place call"));
                        ui.painter().rect_filled(cr, CornerRadius::same(10), p.success);
                        let ig = ui.painter().layout_no_wrap(
                            if has_icons { icons::PHONE } else { "TEL" }.to_string(),
                            if has_icons {
                                egui::FontId::new(14.0, egui::FontFamily::Name("icons".into()))
                            } else {
                                egui::FontId::new(13.5, egui::FontFamily::Name("semibold".into()))
                            },
                            p.on_success,
                        );
                        let tg = ui.painter().layout_no_wrap(
                            "Call".into(),
                            egui::FontId::new(13.5, egui::FontFamily::Name("semibold".into())),
                            p.on_success,
                        );
                        let gap = 7.0;
                        let iw = ig.size().x;
                        let sx = cr.center().x - (iw + gap + tg.size().x) * 0.5;
                        ui.painter().galley(egui::pos2(sx, cr.center().y - ig.rect.center().y), ig, p.on_success);
                        ui.painter().galley(egui::pos2(sx + iw + gap, cr.center().y - tg.rect.center().y), tg, p.on_success);
                        if cresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !st.dial_input.trim().is_empty() {
                            let num = st.dial_input.trim().to_string();
                            let name = data
                                .contacts
                                .iter()
                                .find(|c| c.phone_numbers.iter().any(|(_, n)| n == &num) || c.name.eq_ignore_ascii_case(&num))
                                .map(|c| c.name.clone())
                                .unwrap_or_else(|| num.clone());
                            actions.start_call = Some((name, num));
                        }
                        if icon_square_btn(ui, icons::BACK, 40.0, false, has_icons, p, "Backspace") {
                            st.dial_input.pop();
                        }
                    });

                    ui.add_space(14.0);
                    ui.label(
                        RichText::new("Emergency calling is not supported over RustLink. Use your phone directly for emergency calls.")
                            .size(12.0)
                            .color(p.text_muted),
                    );
                });
        });
    });

    actions
}

pub fn trigger_call(data: &mut AppData, name: String, number: String) -> Option<ActiveCall> {
    let clean_num: String = number
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '+' | '*' | '#'))
        .collect();
    let has_live_lan = data.devices.iter().any(|d| d.is_live_lan);
    let adb_pair = data.adb_path.clone().zip(data.adb_devices.first().cloned());

    if !has_live_lan && adb_pair.is_none() {
        return None;
    }

    // Only insert a local call log row for ADB-only mode; live companion syncs real CallLog entries with duration.
    if !has_live_lan {
        data.calls.insert(
            0,
            CallRecord {
                id: Uuid::new_v4().simple().to_string(),
                name: name.clone(),
                number: number.clone(),
                direction: CallDirection::Outgoing,
                timestamp: Local::now(),
                duration_secs: 0,
                avatar_color: [16, 137, 62],
            },
        );
        if let Some((adb_p, serial)) = adb_pair {
            let num_for_adb = clean_num.clone();
            std::thread::spawn(move || {
                let _ = adb::dial_number(&adb_p, &serial, &num_for_adb);
            });
        }
    }

    Some(ActiveCall {
        name,
        number: if clean_num.is_empty() { number } else { clean_num },
        status: if has_live_lan { "Dialing on phone…".into() } else { "Starting via ADB…".into() },
        is_live: false,
        ringing: false,
        started_at: Local::now(),
        muted: false,
        speaker: false,
        on_pc: false,
        minimized: false,
    })
}

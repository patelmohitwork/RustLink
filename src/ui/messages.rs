use crate::icons::{self, icon_text};
use crate::server::DesktopCommand;
use crate::settings::AppSettings;
use crate::state::{relative_time, AppData, ChatMessage, MessageThread};
use crate::theme::{
    avatar_circle, badge_pill, contact_avatar_colors, heading, initials_for,
    mono, primary_button, search_input, semibold, Palette,
};
use chrono::Local;
use egui::{Align, Color32, CornerRadius, Layout, RichText, Stroke, Ui};
use uuid::Uuid;

pub struct MessagesUiState {
    pub selected_thread_id: Option<String>,
    pub search_query: String,
    pub composer_text: String,
    pub show_info_panel: bool,
    pub show_emoji_picker: bool,
    pub show_new_chat: bool,
    pub new_chat_target: String,
    pub pending_attachment: Option<String>,
    pub last_auto_read_id: Option<String>,
}

impl Default for MessagesUiState {
    fn default() -> Self {
        Self {
            selected_thread_id: None,
            search_query: String::new(),
            composer_text: String::new(),
            show_info_panel: false,
            show_emoji_picker: false,
            show_new_chat: false,
            new_chat_target: String::new(),
            pending_attachment: None,
            last_auto_read_id: None,
        }
    }
}

pub struct MessagesActions {
    pub send_command: Vec<DesktopCommand>,
    pub start_call: Option<(String, String)>,
    pub upsert_thread_id: Option<String>,
    pub append_message: Option<(String, ChatMessage)>,
    pub delete_thread_id: Option<String>,
    pub mark_read_targets: Vec<(String, String)>,
    pub toast: Option<(String, String)>,
}

pub fn render_messages(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &AppSettings,
    st: &mut MessagesUiState,
    has_icons: bool,
    p: Palette,
) -> MessagesActions {
    let mut actions = MessagesActions {
        send_command: Vec::new(),
        start_call: None,
        upsert_thread_id: None,
        append_message: None,
        delete_thread_id: None,
        mark_read_targets: Vec::new(),
        toast: None,
    };

    if !settings.messages_enabled {
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.label(icon_text(icons::MESSAGE, 40.0, p.text_muted, has_icons));
            ui.add_space(8.0);
            ui.label(heading("Messages are turned off", 22.0, p.text_primary));
            ui.label(RichText::new("Enable Messages in Settings → Features → Messages.").color(p.text_secondary));
        });
        return actions;
    }

    if st.selected_thread_id.is_none() || !data.threads.iter().any(|t| Some(&t.id) == st.selected_thread_id.as_ref()) {
        st.selected_thread_id = data.threads.first().map(|t| t.id.clone());
    }

    // Automatically mark the currently opened/displayed conversation as read on PC & notify phone.
    if let Some(open_id) = st.selected_thread_id.clone() {
        let should_clear = data
            .threads
            .iter()
            .find(|t| t.id == open_id)
            .is_some_and(|t| t.unread_count > 0);
        if should_clear || st.last_auto_read_id.as_deref() != Some(open_id.as_str()) {
            st.last_auto_read_id = Some(open_id.clone());
            if let Some(t) = data.threads.iter_mut().find(|x| x.id == open_id) {
                if t.unread_count > 0 {
                    t.unread_count = 0;
                    actions.upsert_thread_id = Some(open_id.clone());
                    actions.mark_read_targets.push((t.phone_number.clone(), t.title.clone()));
                    actions.send_command.push(DesktopCommand::MarkRead {
                        thread_id: t.id.clone(),
                        phone_number: t.phone_number.clone(),
                        contact_name: t.title.clone(),
                    });
                    data.recalc_unread();
                }
            }
        }
    }

    let total_h = ui.available_height();
    let total_w = ui.available_width();
    let list_w = (total_w * 0.30).clamp(245.0, 310.0);
    let info_w = if st.show_info_panel { 230.0 } else { 0.0 };

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Column 1: Conversations List (calm, hairline right divider)
        ui.allocate_ui_with_layout(egui::vec2(list_w, total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(16, 16))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(heading("Messages", 22.0, p.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if crate::theme::labeled_toolbar_btn(ui, icons::ADD, "New", st.show_new_chat, has_icons, p, "Start a new message") {
                                st.show_new_chat = !st.show_new_chat;
                            }
                        });
                    });

                    if st.show_new_chat {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                egui::vec2((ui.available_width() - 62.0).max(90.0), crate::theme::CONTROL_H),
                                egui::TextEdit::singleline(&mut st.new_chat_target)
                                    .hint_text("Name or number...")
                                    .align(egui::Align2::LEFT_CENTER),
                            );
                            if primary_button(ui, "Start", p).clicked() && !st.new_chat_target.trim().is_empty() {
                                let tgt = st.new_chat_target.trim().to_string();
                                let new_id = Uuid::new_v4().simple().to_string()[..8].to_string();
                                data.threads.insert(
                                    0,
                                    MessageThread {
                                        id: new_id.clone(),
                                        title: tgt.clone(),
                                        participants: vec![tgt.clone()],
                                        phone_number: tgt,
                                        is_group: false,
                                        pinned: false,
                                        muted: false,
                                        unread_count: 0,
                                        birthday_today: false,
                                        avatar_color: [0, 120, 212],
                                        messages: Vec::new(),
                                    },
                                );
                                st.selected_thread_id = Some(new_id.clone());
                                actions.upsert_thread_id = Some(new_id);
                                st.new_chat_target.clear();
                                st.show_new_chat = false;
                            }
                        });
                    }

                    ui.add_space(10.0);
                    search_input(ui, &mut st.search_query, "Search conversations...", p);
                    ui.add_space(10.0);

                    let q = st.search_query.to_lowercase();
                    let mut indices: Vec<usize> = (0..data.threads.len()).collect();
                    indices.sort_by_key(|&i| !data.threads[i].pinned);

                    let mut select_id: Option<String> = None;
                    let mut delete_id: Option<String> = None;

                    egui::ScrollArea::vertical()
                        .id_salt("thread_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for i in indices {
                                let th = &mut data.threads[i];
                                if !q.is_empty()
                                    && !th.title.to_lowercase().contains(&q)
                                    && !th.messages.iter().any(|m| m.body.to_lowercase().contains(&q))
                                {
                                    continue;
                                }
                                let is_sel = st.selected_thread_id.as_deref() == Some(th.id.as_str());
                                let bg = if is_sel { p.bg_card_hover } else { Color32::TRANSPARENT };
                                let border = if is_sel { Stroke::new(1.0, p.border) } else { Stroke::NONE };

                                let resp = egui::Frame::new()
                                    .fill(bg)
                                    .stroke(border)
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(egui::Margin::symmetric(12, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let (av_bg, av_fg) = contact_avatar_colors(th.avatar_color, p, is_sel);
                                            avatar_circle(ui, &initials_for(&th.title), av_bg, av_fg, 38.0);
                                            ui.add_space(2.0);
                                            ui.vertical(|ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    ui.label(semibold(&th.title, 14.0, p.text_primary));
                                                    if th.birthday_today && settings.messages_birthday_badges {
                                                        ui.label(semibold("BDAY", 10.5, p.warning));
                                                    }
                                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                        if let Some(last) = th.messages.last() {
                                                            let t_lbl = if th.unread_count > 0 {
                                                                last.timestamp.format("%H:%M").to_string()
                                                            } else {
                                                                relative_time(last.timestamp)
                                                            };
                                                            ui.label(mono(t_lbl, 11.5, p.text_muted));
                                                        }
                                                    });
                                                });
                                                ui.horizontal(|ui| {
                                                    let preview = th
                                                        .messages
                                                        .last()
                                                        .map(|m| {
                                                            let s = if m.from_me {
                                                                format!("You: {}", m.body)
                                                            } else {
                                                                m.body.clone()
                                                            };
                                                            if s.chars().count() > 26 {
                                                                format!("{}…", s.chars().take(26).collect::<String>())
                                                            } else {
                                                                s
                                                            }
                                                        })
                                                        .unwrap_or_else(|| "No messages yet".into());
                                                    ui.label(RichText::new(preview).size(12.5).color(p.text_secondary));
                                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                        if th.unread_count > 0 {
                                                            badge_pill(ui, th.unread_count, p);
                                                        }
                                                    });
                                                });
                                            });
                                        });
                                    })
                                    .response;

                                if resp.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    select_id = Some(th.id.clone());
                                }
                                resp.context_menu(|ui| {
                                    if ui.button(if th.pinned { "Unpin conversation" } else { "Pin conversation" }).clicked() {
                                        th.pinned = !th.pinned;
                                        actions.upsert_thread_id = Some(th.id.clone());
                                        ui.close();
                                    }
                                    if ui.button(if th.muted { "Unmute" } else { "Mute" }).clicked() {
                                        th.muted = !th.muted;
                                        actions.upsert_thread_id = Some(th.id.clone());
                                        ui.close();
                                    }
                                    if ui.button("Mark as read").clicked() {
                                        th.unread_count = 0;
                                        actions.upsert_thread_id = Some(th.id.clone());
                                        actions.mark_read_targets.push((th.phone_number.clone(), th.title.clone()));
                                        actions.send_command.push(DesktopCommand::MarkRead {
                                            thread_id: th.id.clone(),
                                            phone_number: th.phone_number.clone(),
                                            contact_name: th.title.clone(),
                                        });
                                        ui.close();
                                    }
                                    if ui.button("Delete conversation").clicked() {
                                        delete_id = Some(th.id.clone());
                                        ui.close();
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        });

                    if let Some(id) = select_id {
                        st.selected_thread_id = Some(id.clone());
                        st.last_auto_read_id = Some(id.clone());
                        if let Some(t) = data.threads.iter_mut().find(|x| x.id == id) {
                            if t.unread_count > 0 {
                                t.unread_count = 0;
                                actions.upsert_thread_id = Some(id.clone());
                                actions.mark_read_targets.push((t.phone_number.clone(), t.title.clone()));
                                actions.send_command.push(DesktopCommand::MarkRead {
                                    thread_id: t.id.clone(),
                                    phone_number: t.phone_number.clone(),
                                    contact_name: t.title.clone(),
                                });
                            }
                        }
                        data.recalc_unread();
                    }
                    if let Some(id) = delete_id {
                        data.threads.retain(|t| t.id != id);
                        actions.delete_thread_id = Some(id.clone());
                        if st.selected_thread_id.as_deref() == Some(&id) {
                            st.selected_thread_id = data.threads.first().map(|t| t.id.clone());
                        }
                        data.recalc_unread();
                    }
                });
        });

        // Crisp 1px vertical hairline divider
        let (div_r, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), egui::Sense::hover());
        ui.painter().rect_filled(div_r, CornerRadius::ZERO, p.border);

        // Column 2: Chat Canvas (calm obsidian black)
        let chat_w = (ui.available_width() - if st.show_info_panel { info_w + 1.0 } else { 0.0 }).max(260.0);
        ui.allocate_ui_with_layout(egui::vec2(chat_w, total_h), Layout::top_down(Align::LEFT), |ui| {
            let Some(sel_id) = st.selected_thread_id.clone() else {
                ui.vertical_centered(|ui| {
                    ui.add_space(100.0);
                    ui.label(icon_text(icons::MESSAGE, 36.0, p.text_muted, has_icons));
                    ui.add_space(8.0);
                    if data.threads.is_empty() {
                        ui.label(heading("No messages synced yet", 20.0, p.text_primary));
                        ui.label(RichText::new("Grant SMS permission on your phone, then click Sync in the top bar.").size(13.5).color(p.text_secondary));
                    } else {
                        ui.label(heading("Select a conversation", 20.0, p.text_primary));
                        ui.label(RichText::new("Choose a thread on the left to read and reply.").size(13.5).color(p.text_secondary));
                    }
                });
                return;
            };
            let Some(th_idx) = data.threads.iter().position(|t| t.id == sel_id) else {
                return;
            };

            let header_title = data.threads[th_idx].title.clone();
            let header_num = data.threads[th_idx].phone_number.clone();
            let header_col = data.threads[th_idx].avatar_color;
            let is_group = data.threads[th_idx].is_group;

            // Header bar with hairline bottom divider
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(20, 12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (av_bg, av_fg) = contact_avatar_colors(header_col, p, true);
                        avatar_circle(ui, &initials_for(&header_title), av_bg, av_fg, 36.0);
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(semibold(&header_title, 15.0, p.text_primary));
                            ui.label(mono(&header_num, 11.5, p.text_secondary));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if crate::theme::labeled_toolbar_btn(ui, icons::INFO, "Info", st.show_info_panel, has_icons, p, "Toggle conversation info panel") {
                                st.show_info_panel = !st.show_info_panel;
                            }
                            if !is_group
                                && crate::theme::labeled_toolbar_btn(ui, icons::PHONE, "Call", false, has_icons, p, &format!("Call {}", header_title))
                            {
                                actions.start_call = Some((header_title.clone(), header_num.clone()));
                            }
                        });
                    });
                });
            let (hd_div, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().rect_filled(hd_div, CornerRadius::ZERO, p.border);

            // Messages area
            let composer_h = if st.composer_text.contains('\n') { 72.0 } else { 58.0 };
            let attach_reserve = if st.pending_attachment.is_some() { 26.0 } else { 0.0 };
            let emoji_reserve = if st.show_emoji_picker { 38.0 } else { 0.0 };
            let composer_reserve = composer_h + attach_reserve + emoji_reserve + 18.0;
            let scroll_h = (ui.available_height() - composer_reserve).max(120.0);
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(20, 16))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("chat_scroll", &sel_id))
                        .max_height(scroll_h - 16.0)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let max_bubble_w = (ui.available_width() * 0.68).max(200.0);
                            for msg in &data.threads[th_idx].messages {
                                let align = if msg.from_me { Align::Max } else { Align::Min };
                                ui.with_layout(Layout::top_down(align), |ui| {
                                    let bg = if msg.from_me { p.bubble_out } else { p.bubble_in };
                                    let fg = if msg.from_me { p.text_on_bubble_out } else { p.text_primary };
                                    let border = if msg.from_me { Stroke::NONE } else { Stroke::new(1.0, p.border) };
                                    egui::Frame::new()
                                        .fill(bg)
                                        .stroke(border)
                                        .corner_radius(CornerRadius::same(14))
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.set_max_width(max_bubble_w);
                                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                                if is_group && !msg.from_me {
                                                    ui.label(semibold(&msg.sender, 11.0, p.accent));
                                                }
                                                ui.add(egui::Label::new(RichText::new(&msg.body).size(14.0).color(fg)).selectable(true));
                                                if let Some(att) = &msg.attachment_name {
                                                    ui.add_space(3.0);
                                                    ui.label(RichText::new(format!("{} {att}", icons::ATTACH)).size(12.0).color(fg));
                                                }
                                            });
                                        });
                                    ui.add_space(2.0);
                                    ui.label(mono(msg.timestamp.format("%H:%M").to_string(), 11.5, p.text_muted));
                                });
                                ui.add_space(12.0);
                            }
                        });
                });

            // Compact, aligned bottom composer bar matching the text field height
            let composer_id = egui::Id::unique("msg_composer_input");
            let composer_focused = ui.ctx().memory(|m| m.focused() == Some(composer_id));
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin { left: 20, right: 20, top: 6, bottom: 12 })
                .show(ui, |ui| {
                    if let Some(att) = st.pending_attachment.clone() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{} {att}", if has_icons { icons::ATTACH } else { "File:" })).size(11.5).color(p.accent));
                            if ui.small_button("Remove").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                st.pending_attachment = None;
                            }
                        });
                        ui.add_space(4.0);
                    }
                    if st.show_emoji_picker {
                        egui::Frame::new()
                            .fill(p.bg_surface)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for em in ["👍", "❤️", "😂", "🎉", "🙏", "🔥", "👌", "😊", "🚀", "☕"] {
                                        if ui
                                            .add(egui::Button::new(RichText::new(em).size(15.0)).frame(false).min_size(egui::vec2(28.0, 26.0)))
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            st.composer_text.push_str(em);
                                            ui.ctx().memory_mut(|m| m.request_focus(composer_id));
                                        }
                                    }
                                });
                            });
                        ui.add_space(6.0);
                    }

                    let stroke_col = if composer_focused { p.accent } else { p.border };
                    let stroke_w = if composer_focused { 1.4 } else { 1.0 };
                    let can_send = !st.composer_text.trim().is_empty() || st.pending_attachment.is_some();
                    let row_h = if st.composer_text.contains('\n') { 52.0 } else { 36.0 };

                    egui::Frame::new()
                        .fill(p.bg_surface)
                        .stroke(Stroke::new(stroke_w, stroke_col))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut trigger_send = false;
                            let total_row_w = ui.available_width();
                            let icon_sz = 30.0;
                            let send_w = 78.0;
                            let gap = 6.0;
                            let input_w = (total_row_w - icon_sz * 2.0 - send_w - gap * 4.0 - 4.0).max(100.0);

                            ui.horizontal_centered(|ui| {
                                ui.set_min_height(row_h);
                                ui.spacing_mut().item_spacing.x = gap;

                                // Left subtle borderless icon actions (Attach + Emoji)
                                for (glyph, tip, is_attach, active) in [
                                    (icons::ATTACH, "Attach file (MMS)", true, false),
                                    (icons::EMOJI, "Insert emoji", false, st.show_emoji_picker),
                                ] {
                                    let (r, resp) = ui.allocate_exact_size(egui::vec2(icon_sz, icon_sz), egui::Sense::click());
                                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                                    if active || resp.hovered() {
                                        let bg = if active { p.accent_soft } else { p.bg_card_hover };
                                        ui.painter().rect_filled(r, CornerRadius::same(8), bg);
                                    }
                                    let fg = if active { p.accent } else if resp.hovered() { p.text_primary } else { p.text_secondary };
                                    let g = ui.painter().layout_no_wrap(
                                        if has_icons { glyph.to_string() } else if is_attach { "+".into() } else { ":)".into() },
                                        if has_icons {
                                            egui::FontId::new(15.0, egui::FontFamily::Name("icons".into()))
                                        } else {
                                            egui::FontId::proportional(13.0)
                                        },
                                        fg,
                                    );
                                    ui.painter().galley(r.center() - g.size() * 0.5, g, fg);
                                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                                        if is_attach {
                                            if settings.messages_send_mms {
                                                if let Some(path) = rfd::FileDialog::new().pick_file() {
                                                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                                                    st.pending_attachment = Some(name);
                                                }
                                            } else {
                                                actions.toast = Some(("MMS disabled".into(), "Turn on 'Send MMS attachments' in Settings → Messages.".into()));
                                            }
                                        } else {
                                            st.show_emoji_picker = !st.show_emoji_picker;
                                        }
                                    }
                                }

                                // Subtle vertical divider separating tools from the text field
                                let (sep_r, _) = ui.allocate_exact_size(egui::vec2(1.0, 20.0), egui::Sense::hover());
                                ui.painter().rect_filled(sep_r, CornerRadius::ZERO, p.border);

                                // Full-width aligned message input (Enter sends, Shift+Enter newline)
                                let enter_plain = composer_focused
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(input_w, row_h),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        let te = egui::TextEdit::multiline(&mut st.composer_text)
                                            .id(composer_id)
                                            .frame(egui::Frame::NONE)
                                            .desired_rows(1)
                                            .desired_width(input_w)
                                            .margin(egui::Margin::symmetric(2, 6))
                                            .font(egui::FontId::proportional(13.5))
                                            .hint_text(RichText::new("Type a message...").size(13.5).color(p.text_muted));
                                        let resp = ui.add(te);
                                        if enter_plain {
                                            // Strip the trailing newline inserted by multiline TextEdit
                                            if st.composer_text.ends_with('\n') {
                                                st.composer_text.pop();
                                            }
                                            trigger_send = true;
                                            resp.request_focus();
                                        }
                                    },
                                );

                                // Right-aligned crisp Send button with independently centered icon & text
                                let send_fill = if can_send { p.accent } else { p.bg_card_hover };
                                let send_fg = if can_send { p.text_on_accent } else { p.text_muted };
                                let (sr, send_resp) = ui.allocate_exact_size(egui::vec2(send_w, 32.0), egui::Sense::click());
                                send_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_send, "Send message"));
                                ui.painter().rect(
                                    sr,
                                    CornerRadius::same(8),
                                    if can_send && send_resp.hovered() { p.accent_hover } else { send_fill },
                                    if can_send { Stroke::NONE } else { Stroke::new(1.0, p.border) },
                                    egui::StrokeKind::Inside,
                                );
                                let ig = ui.painter().layout_no_wrap(
                                    if has_icons { icons::SEND } else { ">" }.to_string(),
                                    if has_icons {
                                        egui::FontId::new(13.0, egui::FontFamily::Name("icons".into()))
                                    } else {
                                        egui::FontId::new(12.5, egui::FontFamily::Name("semibold".into()))
                                    },
                                    send_fg,
                                );
                                let tg = ui.painter().layout_no_wrap(
                                    "Send".into(),
                                    egui::FontId::new(12.5, egui::FontFamily::Name("semibold".into())),
                                    send_fg,
                                );
                                let gap = 6.0;
                                let iw = ig.size().x;
                                let sx = sr.center().x - (iw + gap + tg.size().x) * 0.5;
                                ui.painter().galley(egui::pos2(sx, sr.center().y - ig.rect.center().y), ig, send_fg);
                                ui.painter().galley(egui::pos2(sx + iw + gap, sr.center().y - tg.rect.center().y), tg, send_fg);
                                if send_resp.on_hover_cursor(if can_send { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).clicked() && can_send {
                                    trigger_send = true;
                                }
                            });

                            if trigger_send && can_send {
                                let body = st.composer_text.trim().to_string();
                                let att = st.pending_attachment.take();
                                let msg = ChatMessage {
                                    id: Uuid::new_v4().simple().to_string(),
                                    sender: "You".into(),
                                    body: if body.is_empty() { "[Attachment]".into() } else { body.clone() },
                                    timestamp: Local::now(),
                                    from_me: true,
                                    attachment_name: att,
                                    attachment_kind: Some("file".into()),
                                };
                                actions.append_message = Some((sel_id.clone(), msg.clone()));
                                data.threads[th_idx].messages.push(msg);
                                actions.send_command.push(DesktopCommand::SendMessage {
                                    to: header_num.clone(),
                                    body,
                                });
                                st.composer_text.clear();
                                ui.ctx().memory_mut(|m| m.request_focus(composer_id));
                            }
                        });
                });
        });

        // Optional Column 3: Contact Info Drawer
        if st.show_info_panel {
            let (div_r2, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), egui::Sense::hover());
            ui.painter().rect_filled(div_r2, CornerRadius::ZERO, p.border);
            ui.allocate_ui_with_layout(egui::vec2(info_w, total_h), Layout::top_down(Align::LEFT), |ui| {
                egui::Frame::new()
                    .fill(p.bg_window)
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        if let Some(th) = data.threads.iter().find(|t| Some(&t.id) == st.selected_thread_id.as_ref()) {
                            ui.vertical_centered(|ui| {
                                let (ab, af) = contact_avatar_colors(th.avatar_color, p, true);
                                avatar_circle(ui, &initials_for(&th.title), ab, af, 68.0);
                                ui.add_space(10.0);
                                ui.label(heading(&th.title, 20.0, p.text_primary));
                                ui.label(mono(&th.phone_number, 11.5, p.text_secondary));
                            });
                            ui.add_space(16.0);
                            ui.label(semibold("Participants", 12.0, p.text_muted));
                            ui.add_space(4.0);
                            for part in &th.participants {
                                ui.label(RichText::new(format!("• {part}")).size(13.0).color(p.text_primary));
                            }
                            ui.add_space(12.0);
                            ui.label(mono(format!("Messages: {}", th.messages.len()), 11.5, p.text_muted));
                        }
                    });
            });
        }
    });

    actions
}

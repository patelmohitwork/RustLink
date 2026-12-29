use crate::icons::{self, icon_text};
use crate::settings::AppSettings;
use crate::state::{AppData, ContactSort};
use crate::theme::{
    avatar_circle, card_frame, contact_avatar_colors, heading, initials_for,
    mono, primary_button, search_input, secondary_button, semibold, sort_combo, Palette, CONTROL_H,
};
use egui::{Align, Color32, CornerRadius, Layout, RichText, Stroke, Ui};

pub struct ContactsUiState {
    pub selected_contact_id: Option<String>,
    pub search_query: String,
    pub favorites_only: bool,
    pub sort: ContactSort,
}

impl Default for ContactsUiState {
    fn default() -> Self {
        Self {
            selected_contact_id: None,
            search_query: String::new(),
            favorites_only: false,
            sort: ContactSort::FavoritesFirst,
        }
    }
}

pub struct ContactsActions {
    pub start_call: Option<(String, String)>,
    pub message_contact: Option<String>,
    pub upsert_contact_id: Option<String>,
}

pub fn render_contacts(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &AppSettings,
    st: &mut ContactsUiState,
    has_icons: bool,
    p: Palette,
) -> ContactsActions {
    let mut actions = ContactsActions {
        start_call: None,
        message_contact: None,
        upsert_contact_id: None,
    };

    if !settings.contacts_enabled {
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.label(icon_text(icons::CONTACT, 40.0, p.text_muted, has_icons));
            ui.add_space(8.0);
            ui.label(heading("Contacts are turned off", 22.0, p.text_primary));
            ui.label(RichText::new("Enable Contacts in Settings → Features → Contacts.").color(p.text_secondary));
        });
        return actions;
    }

    if st.selected_contact_id.is_none() || !data.contacts.iter().any(|c| Some(&c.id) == st.selected_contact_id.as_ref()) {
        st.selected_contact_id = data.contacts.first().map(|c| c.id.clone());
    }

    let total_h = ui.available_height();
    let total_w = ui.available_width();
    let list_w = (total_w * 0.30).clamp(245.0, 310.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // Left directory list
        ui.allocate_ui_with_layout(egui::vec2(list_w, total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(16, 16))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(heading("Contacts", 21.0, p.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Label::new(semibold("Favorites", 12.0, if st.favorites_only { p.accent } else { p.text_secondary }))
                                        .selectable(false)
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                st.favorites_only = !st.favorites_only;
                            }
                        });
                    });
                    ui.add_space(10.0);
                    search_input(ui, &mut st.search_query, "Search contacts...", p);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(CONTROL_H);
                        ui.label(semibold("Sort:", 14.0, p.text_primary));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let w = ui.available_width().max(120.0);
                            sort_combo(
                                ui,
                                "contacts_sort_combo",
                                &mut st.sort,
                                &ContactSort::ALL,
                                ContactSort::label,
                                w,
                                p,
                            );
                        });
                    });
                    ui.add_space(8.0);

                    let q = st.search_query.to_lowercase();
                    let mut contact_indices: Vec<usize> = (0..data.contacts.len())
                        .filter(|&i| {
                            let ct = &data.contacts[i];
                            if st.favorites_only && !ct.favorite {
                                return false;
                            }
                            q.is_empty()
                                || ct.name.to_lowercase().contains(&q)
                                || ct.phone_numbers.iter().any(|(_, n)| n.contains(&q))
                        })
                        .collect();
                    contact_indices.sort_by(|&a, &b| {
                        let ca = &data.contacts[a];
                        let cb = &data.contacts[b];
                        match st.sort {
                            ContactSort::FavoritesFirst => cb
                                .favorite
                                .cmp(&ca.favorite)
                                .then_with(|| ca.name.to_lowercase().cmp(&cb.name.to_lowercase())),
                            ContactSort::NameAsc => ca.name.to_lowercase().cmp(&cb.name.to_lowercase()),
                            ContactSort::NameDesc => cb.name.to_lowercase().cmp(&ca.name.to_lowercase()),
                        }
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("contacts_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if contact_indices.is_empty() {
                                ui.add_space(36.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(semibold(
                                        if data.contacts.is_empty() { "No contacts synced" } else { "No matching contacts" },
                                        14.0,
                                        p.text_primary,
                                    ));
                                    ui.label(
                                        RichText::new(if data.contacts.is_empty() {
                                            "Grant Contacts permission on your phone, then click Sync."
                                        } else {
                                            "Clear search or turn off Favorites filter."
                                        })
                                        .size(12.5)
                                        .color(p.text_secondary),
                                    );
                                });
                            }
                            for idx in contact_indices {
                                let ct = &data.contacts[idx];
                                let is_sel = st.selected_contact_id.as_deref() == Some(ct.id.as_str());
                                let resp = egui::Frame::new()
                                    .fill(if is_sel { p.bg_card_hover } else { Color32::TRANSPARENT })
                                    .stroke(if is_sel { Stroke::new(1.0, p.border) } else { Stroke::NONE })
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(egui::Margin::symmetric(12, 9))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let (ab, af) = contact_avatar_colors(ct.avatar_color, p, is_sel);
                                            avatar_circle(ui, &initials_for(&ct.name), ab, af, 38.0);
                                            ui.add_space(4.0);
                                            ui.vertical(|ui| {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    ui.add(egui::Label::new(semibold(&ct.name, 14.0, p.text_primary)).truncate());
                                                    if ct.favorite {
                                                        ui.label(icon_text(icons::STAR_FILL, 11.0, p.warning, has_icons));
                                                    }
                                                    if ct.birthday_today && settings.messages_birthday_badges {
                                                        ui.label(semibold("BDAY", 10.5, p.warning));
                                                    }
                                                });
                                                if let Some((_, num)) = ct.phone_numbers.first() {
                                                    ui.label(mono(num, 12.0, p.text_secondary));
                                                }
                                            });
                                        });
                                    })
                                    .response;
                                if resp.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    st.selected_contact_id = Some(ct.id.clone());
                                }
                                ui.add_space(4.0);
                            }
                        });
                });
        });

        let (div_r, _) = ui.allocate_exact_size(egui::vec2(1.0, total_h), egui::Sense::hover());
        ui.painter().rect_filled(div_r, CornerRadius::ZERO, p.border);

        // Right contact details canvas
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), total_h), Layout::top_down(Align::LEFT), |ui| {
            egui::Frame::new()
                .fill(p.bg_window)
                .inner_margin(egui::Margin::symmetric(24, 24))
                .show(ui, |ui| {
                    let Some(sel_id) = st.selected_contact_id.clone() else {
                        ui.label(RichText::new("Select a contact").color(p.text_secondary));
                        return;
                    };
                    let Some(idx) = data.contacts.iter().position(|c| c.id == sel_id) else {
                        return;
                    };
                    let name = data.contacts[idx].name.clone();
                    let color = data.contacts[idx].avatar_color;
                    let company = data.contacts[idx].company.clone();
                    let email = data.contacts[idx].email.clone();
                    let numbers = data.contacts[idx].phone_numbers.clone();
                    let fav = data.contacts[idx].favorite;

                    ui.horizontal(|ui| {
                        let (ab, af) = contact_avatar_colors(color, p, true);
                        avatar_circle(ui, &initials_for(&name), ab, af, 72.0);
                        ui.add_space(16.0);
                        ui.vertical(|ui| {
                            ui.label(heading(&name, 26.0, p.text_primary));
                            if let Some(comp) = company {
                                ui.label(RichText::new(comp).size(13.0).color(p.text_secondary));
                            }
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if let Some((_, first_num)) = numbers.first() {
                                    if primary_button(ui, format!("{}  Call", if has_icons { icons::PHONE } else { "TEL" }), p).clicked() {
                                        actions.start_call = Some((name.clone(), first_num.clone()));
                                    }
                                }
                                if secondary_button(ui, format!("{}  Message", if has_icons { icons::MESSAGE } else { "MSG" }), p).clicked() {
                                    actions.message_contact = Some(name.clone());
                                }
                                if secondary_button(ui, if fav { "Unfavorite" } else { "Favorite" }, p).clicked() {
                                    data.contacts[idx].favorite = !data.contacts[idx].favorite;
                                    actions.upsert_contact_id = Some(data.contacts[idx].id.clone());
                                }
                            });
                        });
                    });

                    ui.add_space(28.0);
                    ui.label(semibold("Phone numbers", 12.5, p.text_secondary));
                    ui.add_space(8.0);
                    for (lbl, num) in numbers {
                        card_frame(p).inner_margin(egui::Margin::symmetric(16, 13)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(mono(num.clone(), 13.5, p.text_primary));
                                    ui.label(RichText::new(lbl).size(11.5).color(p.text_secondary));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if crate::theme::labeled_toolbar_btn(ui, icons::PHONE, "Call", false, has_icons, p, &format!("Call {num}")) {
                                        actions.start_call = Some((name.clone(), num));
                                    }
                                });
                            });
                        });
                        ui.add_space(8.0);
                    }

                    if let Some(em) = email {
                        ui.add_space(16.0);
                        ui.label(semibold("Email", 12.5, p.text_secondary));
                        ui.add_space(8.0);
                        card_frame(p).inner_margin(egui::Margin::symmetric(16, 13)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(em).size(13.5).color(p.text_primary));
                        });
                    }
                });
        });
    });

    actions
}

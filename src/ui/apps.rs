use crate::adb;
use crate::icons::{self, icon_text};
use crate::settings::AppSettings;
use crate::state::{AppData, AppSort};
use crate::theme::{
    blend, card_frame, heading, search_input_sized, secondary_button,
    semibold, sort_combo, Palette, CONTROL_H,
};
use egui::{
    Align, Color32, ColorImage, CornerRadius, Layout, RichText, Stroke, TextureHandle,
    TextureOptions, Ui,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct AppsUiState {
    pub search_query: String,
    pub sort: AppSort,
    pub screen_tex: Option<TextureHandle>,
    pub last_screen_seq: u64,
    pub icon_textures: HashMap<String, TextureHandle>,
    pub missing_icons: HashSet<String>,
    pub icon_epoch: u64,
}

impl Default for AppsUiState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            sort: AppSort::NameAsc,
            screen_tex: None,
            last_screen_seq: 0,
            icon_textures: HashMap::new(),
            missing_icons: HashSet::new(),
            icon_epoch: 0,
        }
    }
}

impl AppsUiState {
    pub fn invalidate_icon_cache(&mut self) {
        self.icon_textures.clear();
        self.missing_icons.clear();
        self.icon_epoch += 1;
    }

    pub fn release_textures(&mut self) {
        self.icon_textures.clear();
        self.screen_tex = None;
        self.last_screen_seq = 0;
    }
}

pub struct AppsActions {
    pub open_file_transfer: bool,
    pub refresh_adb_screen: bool,
    pub open_control_window: bool,
    pub request_screen_cast: bool,
    pub cancel_screen_cast: bool,
    pub launch_package: Option<String>,
    pub toast: Option<(String, String)>,
}

pub fn sanitize_pkg_filename(pkg: &str) -> String {
    pkg.chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
        .collect()
}

pub fn render_apps(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &AppSettings,
    st: &mut AppsUiState,
    app_icons_dir: &Path,
    screen_seq: u64,
    cast_state: &crate::server::CastState,
    cast_detail: &str,
    has_icons: bool,
    p: Palette,
) -> AppsActions {
    let mut actions = AppsActions {
        open_file_transfer: false,
        refresh_adb_screen: false,
        open_control_window: false,
        request_screen_cast: false,
        cancel_screen_cast: false,
        launch_package: None,
        toast: None,
    };

    if !settings.apps_enabled {
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.label(icon_text(icons::APPS, 40.0, p.text_muted, has_icons));
            ui.add_space(8.0);
            ui.label(heading("Apps are turned off", 22.0, p.text_primary));
            ui.label(RichText::new("Enable Apps in Settings → Features → Apps.").color(p.text_secondary));
        });
        return actions;
    }

    if let Some((w, h, ref bytes)) = data.adb_screen_preview {
        if screen_seq != st.last_screen_seq || st.screen_tex.is_none() {
            let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], bytes);
            if let Some(tex) = st.screen_tex.as_mut() {
                tex.set(img, TextureOptions::LINEAR);
            } else {
                st.screen_tex = Some(ui.ctx().load_texture("adb_screen", img, TextureOptions::LINEAR));
            }
            st.last_screen_seq = screen_seq;
        }
    }

    egui::Frame::new().fill(p.bg_window).inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(CONTROL_H);
                ui.label(heading("Apps", 24.0, p.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if crate::theme::secondary_icon_button(ui, icons::UPLOAD, "↑", "Send files", has_icons, p).clicked() {
                        actions.open_file_transfer = true;
                    }
                    search_input_sized(ui, &mut st.search_query, "Search apps...", 200.0, p);
                    sort_combo(
                        ui,
                        "apps_sort_combo",
                        &mut st.sort,
                        &AppSort::ALL,
                        AppSort::label,
                        136.0,
                        p,
                    );
                });
            });
            ui.add_space(16.0);

            egui::ScrollArea::vertical()
                .id_salt("apps_scroll")
                .auto_shrink([false, false])
                .max_height(ui.available_height())
                .show(ui, |ui| {
                    // Calm Phone Screen Hero Card (aspect-fit thumbnail)
                    card_frame(p).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(58.0, 94.0), egui::Sense::click());
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(12),
                                p.bg_card_hover,
                                Stroke::new(1.0, p.border),
                                egui::StrokeKind::Inside,
                            );
                            if let Some(tex) = &st.screen_tex {
                                let inner = fit_rect(rect.shrink(4.0), tex.resolution_vec2().x, tex.resolution_vec2().y);
                                ui.painter().image(
                                    tex.id(),
                                    inner,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                let (tile_lbl, tile_col) = match cast_state {
                                    crate::server::CastState::Live { .. } => ("Live", p.success),
                                    crate::server::CastState::Paused { .. } => ("Paused", p.warning),
                                    crate::server::CastState::Requesting { .. } => ("Wait…", p.accent),
                                    crate::server::CastState::Error { .. } => ("Error", p.danger),
                                    crate::server::CastState::Stopped => ("Idle", p.text_secondary),
                                };
                                let ig = ui.painter().layout_no_wrap(
                                    if has_icons { icons::MOBILE.into() } else { "M".into() },
                                    egui::FontId::new(18.0, egui::FontFamily::Name("icons".into())),
                                    p.accent,
                                );
                                ui.painter().galley(rect.center() - ig.size() * 0.5 - egui::vec2(0.0, 8.0), ig, p.accent);
                                let lg = ui.painter().layout_no_wrap(tile_lbl.into(), egui::FontId::proportional(11.0), tile_col);
                                ui.painter().galley(rect.center() - lg.size() * 0.5 + egui::vec2(0.0, 12.0), lg, tile_col);
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                actions.open_control_window = true;
                            }

                            ui.add_space(16.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(semibold("Phone screen & remote control", 16.5, p.text_primary));
                                    let (pill_col, pill_lbl) = match cast_state {
                                        crate::server::CastState::Live { .. } => (p.success, "Live"),
                                        crate::server::CastState::Paused { .. } => (p.warning, "Paused"),
                                        crate::server::CastState::Requesting { .. } => (p.accent, "Requesting…"),
                                        crate::server::CastState::Error { .. } => (p.danger, "Error"),
                                        crate::server::CastState::Stopped => (p.text_muted, "Stopped"),
                                    };
                                    crate::theme::status_pill(ui, pill_lbl, pill_col);
                                });
                                ui.add_space(3.0);
                                let sub_txt = match cast_state {
                                    crate::server::CastState::Error { message } => message.clone(),
                                    crate::server::CastState::Requesting { .. } => {
                                        "Waiting for approval on your phone. Click Cancel request or close Control screen to abort.".into()
                                    }
                                    crate::server::CastState::Live { .. } => {
                                        "Encrypted wireless screen cast is live. Use Open control screen to tap or Stop cast to end.".into()
                                    }
                                    crate::server::CastState::Paused { .. } => {
                                        "Cast is paused — open Control screen to resume or click Stop cast.".into()
                                    }
                                    crate::server::CastState::Stopped => {
                                        if !cast_detail.is_empty() && cast_detail != "Ready to request screen cast from your phone." {
                                            cast_detail.to_string()
                                        } else {
                                            "Ask your phone to cast directly over encrypted TLS (high FPS, no USB needed).".into()
                                        }
                                    }
                                };
                                ui.label(
                                    RichText::new(sub_txt)
                                        .size(13.0)
                                        .color(if matches!(cast_state, crate::server::CastState::Error { .. }) { p.danger } else { p.text_secondary }),
                                );
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                                    if cast_state.is_requesting() || cast_state.is_active_session() {
                                        let lbl = if cast_state.is_requesting() { "Cancel request" } else { "Stop cast" };
                                        let stop_btn = egui::Button::new(semibold(lbl, 13.0, Color32::WHITE))
                                            .fill(p.danger)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(8))
                                            .min_size(egui::vec2(0.0, CONTROL_H));
                                        if ui.add(stop_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            actions.cancel_screen_cast = true;
                                        }
                                    } else {
                                        let is_retry = matches!(cast_state, crate::server::CastState::Error { .. });
                                        let clicked = if is_retry {
                                            crate::theme::primary_icon_button(ui, icons::REFRESH, "↻", "Retry cast", has_icons, p).clicked()
                                        } else {
                                            crate::theme::primary_icon_button(ui, icons::MOBILE, "", "Ask phone to cast", has_icons, p).clicked()
                                        };
                                        if clicked {
                                            actions.request_screen_cast = true;
                                        }
                                    }
                                    if secondary_button(ui, "Open control screen", p).clicked() {
                                        actions.open_control_window = true;
                                    }
                                    if crate::theme::secondary_icon_button(ui, icons::REFRESH, "↻", "Refresh preview", has_icons, p).clicked() {
                                        actions.refresh_adb_screen = true;
                                    }
                                });
                            });
                        });
                    });

                    ui.add_space(20.0);
                    let q = st.search_query.to_lowercase();

                    let recent: Vec<usize> = data
                        .apps
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| a.recent && (q.is_empty() || a.name.to_lowercase().contains(&q)))
                        .map(|(i, _)| i)
                        .collect();
                    if !recent.is_empty() {
                        ui.label(semibold("Recently used", 14.0, p.text_primary));
                        ui.add_space(10.0);
                        render_app_grid(ui, data, st, app_icons_dir, &recent, 4, &mut actions, has_icons, p);
                        ui.add_space(20.0);
                    }

                    let mut all: Vec<usize> = data
                        .apps
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| q.is_empty() || a.name.to_lowercase().contains(&q) || a.package_name.to_lowercase().contains(&q))
                        .map(|(i, _)| i)
                        .collect();
                    all.sort_by(|&a, &b| match st.sort {
                        AppSort::NameAsc => data.apps[a].name.to_lowercase().cmp(&data.apps[b].name.to_lowercase()),
                        AppSort::NameDesc => data.apps[b].name.to_lowercase().cmp(&data.apps[a].name.to_lowercase()),
                        AppSort::PackageAsc => data.apps[a].package_name.to_lowercase().cmp(&data.apps[b].package_name.to_lowercase()),
                    });
                    ui.label(semibold("All apps", 14.5, p.text_primary));
                    ui.add_space(10.0);
                    if all.is_empty() {
                        ui.add_space(24.0);
                        ui.vertical_centered(|ui| {
                            ui.label(semibold(
                                if data.apps.is_empty() { "No phone apps synced yet" } else { "No apps match your search" },
                                15.0,
                                p.text_primary,
                            ));
                            ui.label(
                                RichText::new(if data.apps.is_empty() {
                                    "Turn on Apps sharing on your phone and click Sync in the top bar."
                                } else {
                                    "Clear the search field to show all apps."
                                })
                                .size(13.0)
                                .color(p.text_secondary),
                            );
                        });
                    } else {
                        render_app_grid(ui, data, st, app_icons_dir, &all, 6, &mut actions, has_icons, p);
                    }
                });
        });
    });

    actions
}

fn fit_rect(bounds: egui::Rect, img_w: f32, img_h: f32) -> egui::Rect {
    let aspect = (img_w / img_h.max(1.0)).max(0.05);
    let bw = bounds.width();
    let bh = bounds.height();
    let (dw, dh) = if bw / aspect <= bh {
        (bw, bw / aspect)
    } else {
        (bh * aspect, bh)
    };
    egui::Rect::from_center_size(bounds.center(), egui::vec2(dw, dh))
}

fn ensure_app_icon<'a>(
    ctx: &egui::Context,
    st: &'a mut AppsUiState,
    app_icons_dir: &Path,
    pkg: &str,
) -> Option<&'a TextureHandle> {
    if st.missing_icons.contains(pkg) {
        return None;
    }
    if !st.icon_textures.contains_key(pkg) {
        let path = app_icons_dir.join(format!("{}.png", sanitize_pkg_filename(pkg)));
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let color = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba.into_raw());
                let tex = ctx.load_texture(
                    format!("appicon_{}_{}", st.icon_epoch, pkg),
                    color,
                    TextureOptions::LINEAR,
                );
                st.icon_textures.insert(pkg.to_string(), tex);
            } else {
                st.missing_icons.insert(pkg.to_string());
                return None;
            }
        } else {
            st.missing_icons.insert(pkg.to_string());
            return None;
        }
    }
    st.icon_textures.get(pkg)
}

fn render_app_grid(
    ui: &mut Ui,
    data: &mut AppData,
    st: &mut AppsUiState,
    app_icons_dir: &Path,
    indices: &[usize],
    cols: usize,
    actions: &mut AppsActions,
    has_icons: bool,
    p: Palette,
) {
    let avail_w = ui.available_width();
    let gap = 12.0;
    let tile_w = (avail_w - gap * (cols as f32 - 1.0)) / cols as f32;

    for row in indices.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &i in row {
                let app_name = data.apps[i].name.clone();
                let pkg = data.apps[i].package_name.clone();
                let accent = data.apps[i].accent;
                let glyph = data.apps[i].glyph.clone();

                let resp = egui::Frame::new()
                    .fill(p.bg_surface)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::symmetric(12, 16))
                    .show(ui, |ui| {
                        ui.set_width((tile_w - 26.0).max(70.0));
                        ui.vertical_centered(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(46.0, 46.0), egui::Sense::hover());
                            if let Some(tex) = ensure_app_icon(ui.ctx(), st, app_icons_dir, &pkg) {
                                let icon_rect = fit_rect(r, tex.resolution_vec2().x, tex.resolution_vec2().y);
                                ui.painter().image(
                                    tex.id(),
                                    icon_rect,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                let c = Color32::from_rgb(accent[0], accent[1], accent[2]);
                                let bg = if p.is_dark { blend(Color32::from_rgb(20, 20, 26), c, 0.25) } else { c };
                                let fg = if p.is_dark { blend(Color32::WHITE, c, 0.35) } else { Color32::WHITE };
                                ui.painter().rect_filled(r, CornerRadius::same(12), bg);
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    glyph,
                                    egui::FontId::new(16.0, egui::FontFamily::Name("semibold".into())),
                                    fg,
                                );
                            }
                            ui.add_space(8.0);
                            let short = if app_name.chars().count() > 14 {
                                format!("{}…", app_name.chars().take(13).collect::<String>())
                            } else {
                                app_name.clone()
                            };
                            ui.label(semibold(short, 13.0, p.text_primary));
                        });
                    })
                    .response;

                if resp
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&app_name)
                    .clicked()
                {
                    actions.launch_package = Some(pkg.clone());
                    if let (Some(adb_p), Some(serial)) = (data.adb_path.clone(), data.adb_devices.first().cloned()) {
                        let pkg_c = pkg.clone();
                        std::thread::spawn(move || {
                            let _ = adb::launch_app(&adb_p, &serial, &pkg_c);
                        });
                        actions.toast = Some((format!("Launching {app_name}"), format!("Sent launch command for {pkg}")));
                    } else if data.devices.iter().any(|d| d.is_live_lan) {
                        actions.toast = Some((format!("Launching {app_name}"), format!("Sent WSS launch for {pkg}")));
                    } else {
                        actions.toast = Some((format!("Opened {app_name} (Preview)"), "Pair your phone or connect ADB to launch on device.".into()));
                    }
                    data.apps[i].recent = true;
                }
            }
        });
        ui.add_space(gap);
    }
    let _ = has_icons;
}

use crate::icons::{self, icon_text};
use crate::platform;
use crate::settings::AppSettings;
use crate::state::{format_bytes, relative_time, AppData, PhotoFilter, PhotoItem, PhotoSort};
use crate::theme::{heading, modal_frame, mono, secondary_button, segmented_pill, semibold, sort_combo, Palette, CONTROL_H};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
use egui::{
    Align, Align2, Color32, ColorImage, CornerRadius, Layout, RichText, Stroke, TextureHandle,
    TextureOptions, Ui,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use uuid::Uuid;

const MAX_THUMB_TEXTURES: usize = 36;
const THUMB_MAX_DIM: u32 = 280;

struct ThumbJob {
    id: String,
    src_path: String,
    thumb_path: PathBuf,
    thumbs_dir: PathBuf,
}

enum PhotoLoadResult {
    Thumb {
        id: String,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
        orig_w: u32,
        orig_h: u32,
    },
    Full {
        id: String,
        rotation_deg: u16,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
    },
    Failed {
        id: String,
        is_full: bool,
    },
}

pub struct PhotosUiState {
    pub filter: PhotoFilter,
    pub sort: PhotoSort,
    pub selected_photo_id: Option<String>,
    pub zoom: f32,
    pub confirm_delete_id: Option<String>,
    /// Bounded LRU cache of lightweight 280px preview textures only.
    pub thumb_textures: HashMap<String, TextureHandle>,
    pub thumb_dims: HashMap<String, (u32, u32)>,
    thumb_order: VecDeque<String>,
    pub thumbs_in_flight: HashSet<String>,
    pub thumbs_failed: HashSet<String>,
    /// Single full-resolution texture loaded lazily ONLY while viewing a photo.
    pub full_tex: Option<(String, u16, u32, u32, TextureHandle)>,
    pub full_loading_id: Option<(String, u16)>,
    /// Dragging a photo card internally out to Send / Attach / Copy Path.
    pub dragging_photo_id: Option<String>,
    load_tx: mpsc::Sender<PhotoLoadResult>,
    load_rx: mpsc::Receiver<PhotoLoadResult>,
    thumb_job_tx: mpsc::Sender<ThumbJob>,
}

impl Default for PhotosUiState {
    fn default() -> Self {
        let (load_tx, load_rx) = mpsc::channel();
        let (thumb_job_tx, thumb_job_rx) = mpsc::channel::<ThumbJob>();
        let worker_tx = load_tx.clone();
        // Single dedicated background thumbnail worker (instead of spawning hundreds of OS threads).
        std::thread::Builder::new()
            .name("rl-thumb-worker".into())
            .stack_size(1024 * 1024)
            .spawn(move || {
                for job in thumb_job_rx {
                    if job.thumb_path.exists() {
                        if let Ok(img) = image::open(&job.thumb_path) {
                            let rgba = img.to_rgba8();
                            let (w, h) = rgba.dimensions();
                            let _ = worker_tx.send(PhotoLoadResult::Thumb {
                                id: job.id,
                                w,
                                h,
                                rgba: rgba.into_raw(),
                                orig_w: 0,
                                orig_h: 0,
                            });
                            continue;
                        }
                    }
                    if let Ok(img) = image::open(&job.src_path) {
                        let (orig_w, orig_h) = (img.width(), img.height());
                        let thumb = img.thumbnail(THUMB_MAX_DIM, THUMB_MAX_DIM);
                        let _ = std::fs::create_dir_all(&job.thumbs_dir);
                        let _ = thumb.to_rgb8().save_with_format(&job.thumb_path, image::ImageFormat::Jpeg);
                        let rgba = thumb.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        let _ = worker_tx.send(PhotoLoadResult::Thumb {
                            id: job.id,
                            w,
                            h,
                            rgba: rgba.into_raw(),
                            orig_w,
                            orig_h,
                        });
                    } else {
                        let _ = worker_tx.send(PhotoLoadResult::Failed { id: job.id, is_full: false });
                    }
                }
            })
            .ok();
        Self {
            filter: PhotoFilter::All,
            sort: PhotoSort::RecentFirst,
            selected_photo_id: None,
            zoom: 1.0,
            confirm_delete_id: None,
            thumb_textures: HashMap::new(),
            thumb_dims: HashMap::new(),
            thumb_order: VecDeque::new(),
            thumbs_in_flight: HashSet::new(),
            thumbs_failed: HashSet::new(),
            full_tex: None,
            full_loading_id: None,
            dragging_photo_id: None,
            load_tx,
            load_rx,
            thumb_job_tx,
        }
    }
}

impl PhotosUiState {
    pub fn close_lightbox(&mut self) {
        self.selected_photo_id = None;
        self.zoom = 1.0;
        self.full_tex = None; // Release full-res GPU texture immediately
        self.full_loading_id = None;
    }

    pub fn invalidate_thumb(&mut self, id: &str) {
        self.thumb_textures.remove(id);
        self.thumb_dims.remove(id);
        self.thumb_order.retain(|x| x != id);
        self.thumbs_in_flight.remove(id);
        self.thumbs_failed.remove(id);
    }

    pub fn release_textures(&mut self) {
        self.thumb_textures.clear();
        self.thumb_dims.clear();
        self.thumb_order.clear();
        self.thumbs_in_flight.clear();
        self.full_tex = None;
        self.full_loading_id = None;
    }
}

pub struct PhotosActions {
    pub toast: Option<(String, String)>,
    pub upsert_photo_ids: Vec<String>,
    pub delete_photo_id: Option<String>,
    pub send_to_phone_paths: Vec<PathBuf>,
    pub attach_to_messages: Option<String>,
}

pub fn render_photos(
    ui: &mut Ui,
    data: &mut AppData,
    settings: &AppSettings,
    st: &mut PhotosUiState,
    thumbs_dir: &Path,
    has_icons: bool,
    p: Palette,
) -> PhotosActions {
    let mut actions = PhotosActions {
        toast: None,
        upsert_photo_ids: Vec::new(),
        delete_photo_id: None,
        send_to_phone_paths: Vec::new(),
        attach_to_messages: None,
    };
    let mut toast = None;

    drain_photo_loads(ui.ctx(), data, st);

    if !settings.photos_enabled {
        ui.vertical_centered(|ui| {
            ui.add_space(90.0);
            ui.label(icon_text(icons::PHOTO, 40.0, p.text_muted, has_icons));
            ui.add_space(8.0);
            ui.label(heading("Photos are turned off", 22.0, p.text_primary));
            ui.label(RichText::new("Enable Photos in Settings → Features → Photos.").color(p.text_secondary));
        });
        return actions;
    }

    // Handle external drag-and-drop of image files from Windows Explorer/Desktop onto Photos
    let dropped_images: Vec<PathBuf> = ui.ctx().input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|path| is_supported_image(path))
            .collect()
    });
    if !dropped_images.is_empty() {
        let count = import_image_paths(&dropped_images, data, st, thumbs_dir, &mut actions, true);
        if count > 0 {
            toast = Some((
                format!("Imported {count} image{}", if count == 1 { "" } else { "s" }),
                "Added to Photos and queued to send to your paired phone.".into(),
            ));
        }
    }

    // Lightbox viewer (loads full-res image on demand ONLY here!)
    if let Some(sel_id) = st.selected_photo_id.clone() {
        if let Some(idx) = data.photos.iter().position(|ph| ph.id == sel_id) {
            let total = data.photos.len();
            let rot_now = data.photos[idx].rotation_deg;
            let local_now = data.photos[idx].local_path.clone();

            // Free stale full-res image if user switched photos or rotated
            if st
                .full_tex
                .as_ref()
                .is_some_and(|(id, rot, _, _, _)| id != &sel_id || *rot != rot_now)
            {
                st.full_tex = None;
            }
            if st.full_tex.is_none() {
                if let Some(src_path) = local_now.clone() {
                    let already_loading = st
                        .full_loading_id
                        .as_ref()
                        .is_some_and(|(id, rot)| id == &sel_id && *rot == rot_now);
                    if !already_loading {
                        st.full_loading_id = Some((sel_id.clone(), rot_now));
                        let tx = st.load_tx.clone();
                        let id_c = sel_id.clone();
                        std::thread::spawn(move || {
                            if let Ok(mut img) = image::open(&src_path) {
                                img = apply_rotation(img, rot_now);
                                // Keep high detail up to GPU-safe 2400px max dimension
                                if img.width() > 2400 || img.height() > 2400 {
                                    img = img.thumbnail(2400, 2400);
                                }
                                let rgba = img.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                let _ = tx.send(PhotoLoadResult::Full {
                                    id: id_c,
                                    rotation_deg: rot_now,
                                    w,
                                    h,
                                    rgba: rgba.into_raw(),
                                });
                            } else {
                                let _ = tx.send(PhotoLoadResult::Failed { id: id_c, is_full: true });
                            }
                        });
                    }
                }
            }

            let mut go_back = false;
            egui::Frame::new().fill(p.bg_window).inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if crate::theme::secondary_icon_button(ui, icons::BACK, "←", "Back to gallery", has_icons, p).clicked() {
                        go_back = true;
                        return;
                    }
                    ui.add_space(6.0);
                    ui.label(mono(&data.photos[idx].filename, 13.0, p.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let del_btn = crate::theme::labeled_toolbar_btn(ui, icons::DELETE, "Delete", false, has_icons, p, "Delete photo");
                        if del_btn {
                            if settings.photos_allow_delete {
                                st.confirm_delete_id = Some(data.photos[idx].id.clone());
                            } else {
                                toast = Some(("Deletion disabled".into(), "Enable 'Allow deleting photos' in Settings → Photos.".into()));
                            }
                        }
                        if crate::theme::labeled_toolbar_btn(ui, icons::UPLOAD, "Send", false, has_icons, p, "Send photo to phone") {
                            if let Some(src) = &data.photos[idx].local_path {
                                actions.send_to_phone_paths.push(PathBuf::from(src));
                                toast = Some(("Queued for phone".into(), data.photos[idx].filename.clone()));
                            }
                        }
                        if crate::theme::labeled_toolbar_btn(ui, icons::SAVE, "Save", false, has_icons, p, "Save copy to PC…") {
                            let ph = &data.photos[idx];
                            if let Some(src) = &ph.local_path {
                                if let Some(dest) = rfd::FileDialog::new().set_file_name(&ph.filename).save_file() {
                                    if std::fs::copy(src, &dest).is_ok() {
                                        toast = Some(("Saved photo".into(), dest.to_string_lossy().to_string()));
                                    }
                                }
                            }
                        }
                        if crate::theme::icon_square_btn(ui, icons::COPY, 34.0, false, has_icons, p, "Copy image to clipboard") {
                            if copy_image_to_clipboard(&data.photos[idx]) {
                                toast = Some(("Copied image".into(), data.photos[idx].filename.clone()));
                            } else {
                                let _ = platform::set_clipboard_text(&data.photos[idx].filename);
                                toast = Some(("Copied filename".into(), data.photos[idx].filename.clone()));
                            }
                        }
                        if crate::theme::icon_square_btn(ui, icons::ROTATE, 34.0, false, has_icons, p, "Rotate 90° clockwise") {
                            data.photos[idx].rotation_deg = (data.photos[idx].rotation_deg + 90) % 360;
                            actions.upsert_photo_ids.push(data.photos[idx].id.clone());
                            st.full_tex = None;
                        }
                        if crate::theme::icon_square_btn(ui, icons::ZOOM_IN, 34.0, false, has_icons, p, "Zoom in") {
                            st.zoom = (st.zoom + 0.2).min(2.5);
                        }
                        if crate::theme::icon_square_btn(ui, icons::ZOOM_OUT, 34.0, false, has_icons, p, "Zoom out") {
                            st.zoom = (st.zoom - 0.2).max(0.5);
                        }
                        let fav_icon = if data.photos[idx].favorite { icons::STAR_FILL } else { icons::STAR };
                        let fav_lbl = if data.photos[idx].favorite { "Unfavorite" } else { "Favorite" };
                        if crate::theme::labeled_toolbar_btn(ui, fav_icon, fav_lbl, data.photos[idx].favorite, has_icons, p, "Toggle favorite") {
                            data.photos[idx].favorite = !data.photos[idx].favorite;
                            actions.upsert_photo_ids.push(data.photos[idx].id.clone());
                        }
                    });
                });
                if go_back {
                    st.close_lightbox();
                    return;
                }
                ui.add_space(10.0);

                let canvas_h = (ui.available_height() - 48.0).max(240.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), canvas_h), egui::Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(14), p.bg_lowest);

                // Compute natural aspect ratio respecting 90/270 rotation (never stretched!)
                let (disp_w, disp_h) = if let Some((_, _, fw, fh, _)) = &st.full_tex {
                    (*fw as f32, *fh as f32)
                } else {
                    let ph = &data.photos[idx];
                    if ph.rotation_deg == 90 || ph.rotation_deg == 270 {
                        (ph.height.max(1) as f32, ph.width.max(1) as f32)
                    } else {
                        (ph.width.max(1) as f32, ph.height.max(1) as f32)
                    }
                };
                let aspect = (disp_w / disp_h.max(1.0)).max(0.05);
                let max_h = canvas_h * 0.90 * st.zoom.min(1.0);
                let max_w = rect.width() * 0.90 * st.zoom.min(1.0);
                let (dw, dh) = if max_w / aspect <= max_h {
                    (max_w, max_w / aspect)
                } else {
                    (max_h * aspect, max_h)
                };
                let img_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(dw, dh));

                if let Some((fid, _, _, _, tex)) = &st.full_tex {
                    if fid == &sel_id {
                        ui.painter().image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                } else if let Some(thumb) = st.thumb_textures.get(&sel_id) {
                    // Show crisp aspect-fit preview thumbnail immediately while full image loads
                    ui.painter().image(
                        thumb.id(),
                        img_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if st.full_loading_id.is_some() {
                        ui.painter().rect_filled(
                            egui::Rect::from_center_size(
                                egui::pos2(rect.center().x, rect.bottom() - 26.0),
                                egui::vec2(170.0, 26.0),
                            ),
                            CornerRadius::same(13),
                            Color32::from_rgba_unmultiplied(15, 20, 30, 190),
                        );
                        ui.painter().text(
                            egui::pos2(rect.center().x, rect.bottom() - 26.0),
                            Align2::CENTER_CENTER,
                            "Loading full resolution…",
                            egui::FontId::proportional(11.5),
                            Color32::WHITE,
                        );
                    }
                } else {
                    paint_atmospheric_photo(ui.painter(), img_rect, &data.photos[idx], CornerRadius::same(12));
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, format!("{} Previous", if has_icons { icons::CHEVRON_LEFT } else { "<" }), p).clicked() {
                        let prev = if idx == 0 { total - 1 } else { idx - 1 };
                        st.full_tex = None;
                        st.full_loading_id = None;
                        st.selected_photo_id = Some(data.photos[prev].id.clone());
                    }
                    let ph = &data.photos[idx];
                    let res_label = if let Some((fid, _, fw, fh, _)) = &st.full_tex {
                        if fid == &sel_id {
                            format!("{fw}×{fh}")
                        } else {
                            "preview".into()
                        }
                    } else {
                        "preview".into()
                    };
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(mono(
                            format!("{res_label}  •  {}  •  {}  •  {}°", format_bytes(ph.size_bytes), relative_time(ph.taken_at), ph.rotation_deg),
                            11.5,
                            p.text_secondary,
                        ))
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, format!("Next {}", if has_icons { icons::CHEVRON_RIGHT } else { ">" }), p).clicked() {
                            let next = (idx + 1) % total;
                            st.full_tex = None;
                            st.full_loading_id = None;
                            st.selected_photo_id = Some(data.photos[next].id.clone());
                        }
                    });
                });
            });

            if let Some(del_id) = st.confirm_delete_id.clone() {
                egui::Window::new("Permanently delete photo?")
                    .collapsible(false)
                    .resizable(false)
                    .fade_in(false)
                    .frame(modal_frame(p))
                    .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                    .show(ui.ctx(), |ui| {
                        ui.label("Deleting this photo removes it from RustLink.");
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let del_btn = egui::Button::new(semibold("Delete photo", 12.5, Color32::WHITE))
                                .fill(p.danger)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(8))
                                .min_size(egui::vec2(108.0, CONTROL_H));
                            if ui.add(del_btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                data.photos.retain(|ph| ph.id != del_id);
                                st.invalidate_thumb(&del_id);
                                let _ = std::fs::remove_file(thumbs_dir.join(format!("{del_id}.jpg")));
                                actions.delete_photo_id = Some(del_id);
                                st.confirm_delete_id = None;
                                st.close_lightbox();
                            }
                            if secondary_button(ui, "Cancel", p).clicked() {
                                st.confirm_delete_id = None;
                            }
                        });
                    });
            }
            actions.toast = toast;
            return actions;
        }
    }

    // Gallery view (3-column grid using ONLY lightweight preview thumbnails + center-crop UV)
    egui::Frame::new().fill(p.bg_window).inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(CONTROL_H);
            ui.label(heading("Photos", 24.0, p.text_primary));
            let show_drop_hint = ui.available_width() >= 900.0;
            ui.add_space(14.0);
            segmented_pill(
                ui,
                &mut st.filter,
                &[
                    (PhotoFilter::All, "All"),
                    (PhotoFilter::Favorites, "Favorites"),
                    (PhotoFilter::Recent, "Recent"),
                ],
                p,
            );
            if show_drop_hint {
                ui.add_space(10.0);
                ui.label(RichText::new("Drag & drop images here to import & send").size(12.0).color(p.text_muted));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if crate::theme::secondary_icon_button(ui, icons::ADD, "+", "Import photo", has_icons, p).clicked() {
                    if let Some(files) = rfd::FileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                        .pick_files()
                    {
                        let n = import_image_paths(&files, data, st, thumbs_dir, &mut actions, false);
                        if n > 0 {
                            toast = Some((format!("Imported {n} image{}", if n == 1 { "" } else { "s" }), "Preview thumbnails generated.".into()));
                        }
                    }
                }
                sort_combo(
                    ui,
                    "photos_sort_combo",
                    &mut st.sort,
                    &PhotoSort::ALL,
                    PhotoSort::label,
                    148.0,
                    p,
                );
            });
        });
        ui.add_space(16.0);

        let now = Local::now();
        let mut filtered: Vec<usize> = data
            .photos
            .iter()
            .enumerate()
            .filter(|(_, ph)| match st.filter {
                PhotoFilter::All => true,
                PhotoFilter::Favorites => ph.favorite,
                PhotoFilter::Recent => now.signed_duration_since(effective_photo_time(ph)).num_days() <= 7,
            })
            .map(|(i, _)| i)
            .collect();
        filtered.sort_by(|&a, &b| {
            let pa = &data.photos[a];
            let pb = &data.photos[b];
            match st.sort {
                PhotoSort::RecentFirst => effective_photo_time(pb)
                    .cmp(&effective_photo_time(pa))
                    .then_with(|| pb.filename.to_lowercase().cmp(&pa.filename.to_lowercase())),
                PhotoSort::OldestFirst => effective_photo_time(pa)
                    .cmp(&effective_photo_time(pb))
                    .then_with(|| pa.filename.to_lowercase().cmp(&pb.filename.to_lowercase())),
                PhotoSort::NameAsc => pa.filename.to_lowercase().cmp(&pb.filename.to_lowercase()),
                PhotoSort::NameDesc => pb.filename.to_lowercase().cmp(&pa.filename.to_lowercase()),
                PhotoSort::SizeDesc => pb.size_bytes.cmp(&pa.size_bytes),
                PhotoSort::SizeAsc => pa.size_bytes.cmp(&pb.size_bytes),
            }
        });
        let filtered_ids: Vec<String> = filtered.into_iter().map(|i| data.photos[i].id.clone()).collect();

        if filtered_ids.is_empty() {
            let empty_rect = ui.available_rect_before_wrap();
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.label(icon_text(icons::PHOTO, 38.0, p.text_muted, has_icons));
                ui.add_space(8.0);
                if !data.photos.is_empty() {
                    ui.label(semibold("No matching photos", 15.5, p.text_primary));
                    ui.label(RichText::new("Switch back to All to see your entire gallery.").size(13.0).color(p.text_secondary));
                    ui.add_space(10.0);
                    if secondary_button(ui, "Show all photos", p).clicked() {
                        st.filter = PhotoFilter::All;
                    }
                } else {
                    ui.label(semibold("No photos synced yet", 15.5, p.text_primary));
                    ui.label(RichText::new("Grant Photos & Media permission on your phone and click Sync, or drop images here.").size(13.0).color(p.text_secondary));
                }
            });
            draw_drop_overlay_if_hovered(ui, empty_rect, p);
            return;
        }

        let avail_w = ui.available_width();
        let cols = if avail_w > 780.0 { 3 } else { 2 };
        let gap = 14.0;
        let card_w = (avail_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let img_h = card_w * 0.66;
        let gallery_rect = ui.available_rect_before_wrap();

        egui::ScrollArea::vertical()
            .id_salt("photos_grid")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for row_ids in filtered_ids.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for pid in row_ids {
                            if let Some(ph) = data.photos.iter_mut().find(|x| &x.id == pid) {
                                let w = (card_w - 2.0).max(160.0);
                                egui::Frame::new()
                                    .fill(p.bg_surface)
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(egui::Margin::ZERO)
                                    .show(ui, |ui| {
                                        ui.set_width(w);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 0.0;
                                            let top_corners = CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 };
                                            let (rect, img_resp) = ui.allocate_exact_size(egui::vec2(w, img_h), egui::Sense::click_and_drag());
                                            if ui.is_rect_visible(rect) {
                                                queue_thumb_if_needed(ph, st, thumbs_dir);
                                            }
                                            if let Some(tex) = st.thumb_textures.get(&ph.id) {
                                                // Compute true center-crop ("cover") UV so image NEVER stretches!
                                                let (tw, th) = st.thumb_dims.get(&ph.id).copied().unwrap_or((ph.width.max(1), ph.height.max(1)));
                                                let uv = cover_uv(tw as f32, th as f32, rect.width(), rect.height());
                                                ui.painter().rect_filled(rect, top_corners, p.bg_lowest);
                                                ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
                                            } else if ph.local_path.is_some() {
                                                ui.painter().rect_filled(rect, top_corners, p.bg_card_hover);
                                                ui.painter().text(
                                                    rect.center(),
                                                    Align2::CENTER_CENTER,
                                                    "Loading preview…",
                                                    egui::FontId::proportional(11.5),
                                                    p.text_muted,
                                                );
                                            } else {
                                                paint_atmospheric_photo(ui.painter(), rect, ph, top_corners);
                                            }

                                            if img_resp.hovered() {
                                                ui.painter().rect_stroke(rect, top_corners, Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
                                            }
                                            if img_resp.drag_started() {
                                                st.dragging_photo_id = Some(ph.id.clone());
                                            }
                                            let img_resp = img_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if img_resp.clicked() {
                                                st.selected_photo_id = Some(ph.id.clone());
                                                st.full_tex = None;
                                                st.full_loading_id = None;
                                                st.zoom = 1.0;
                                            }
                                            img_resp.context_menu(|ui| {
                                                if ui.button("Open full image").clicked() {
                                                    st.selected_photo_id = Some(ph.id.clone());
                                                    st.full_tex = None;
                                                    st.zoom = 1.0;
                                                    ui.close();
                                                }
                                                if ui.button("Send to phone").clicked() {
                                                    if let Some(src) = &ph.local_path {
                                                        actions.send_to_phone_paths.push(PathBuf::from(src));
                                                        toast = Some(("Queued for phone".into(), ph.filename.clone()));
                                                    }
                                                    ui.close();
                                                }
                                                if ui.button("Attach in Messages").clicked() {
                                                    actions.attach_to_messages = Some(ph.filename.clone());
                                                    ui.close();
                                                }
                                                if ui.button("Copy image").clicked() {
                                                    if copy_image_to_clipboard(ph) {
                                                        toast = Some(("Copied image".into(), ph.filename.clone()));
                                                    }
                                                    ui.close();
                                                }
                                                if let Some(src) = &ph.local_path {
                                                    if ui.button("Open file location").clicked() {
                                                        if let Some(dir) = Path::new(src).parent() {
                                                            platform::open_path_or_url(&dir.to_string_lossy());
                                                        }
                                                        ui.close();
                                                    }
                                                }
                                            });

                                            // Footer caption strip
                                            egui::Frame::new()
                                                .inner_margin(egui::Margin::symmetric(12, 8))
                                                .show(ui, |ui| {
                                                    let eff_dt = effective_photo_time(ph);
                                                    ui.horizontal(|ui| {
                                                        let max_chars = ((w - 50.0) / 7.2).floor().max(12.0) as usize;
                                                        let label_text: String = if ph.filename.chars().count() > max_chars {
                                                            format!("{}…", ph.filename.chars().take(max_chars).collect::<String>())
                                                        } else {
                                                            ph.filename.clone()
                                                        };
                                                        ui.label(mono(label_text, 11.5, p.text_primary))
                                                            .on_hover_text(format!("{} • {} • {}", ph.filename, eff_dt.format("%Y-%m-%d %H:%M"), format_bytes(ph.size_bytes)));
                                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                            let star_g = if ph.favorite { icons::STAR_FILL } else { icons::STAR };
                                                            let star_c = if ph.favorite { p.warning } else { p.text_muted };
                                                            if ui.add(egui::Button::new(icon_text(star_g, 12.0, star_c, has_icons)).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                                ph.favorite = !ph.favorite;
                                                                actions.upsert_photo_ids.push(ph.id.clone());
                                                            }
                                                        });
                                                    });
                                                });
                                        });
                                    });
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });

        // External file drop highlight overlay
        draw_drop_overlay_if_hovered(ui, gallery_rect, p);
    });

    // Internal drag-out action bar + floating thumbnail preview
    if let Some(drag_id) = st.dragging_photo_id.clone() {
        let pointer_down = ui.ctx().input(|i| i.pointer.any_down());
        let pointer_pos = ui.ctx().input(|i| i.pointer.interact_pos());

        if let Some(ph) = data.photos.iter().find(|x| x.id == drag_id).cloned() {
            if let Some(pos) = pointer_pos {
                egui::Area::new(egui::Id::unique("photo_drag_ghost"))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .fixed_pos(pos + egui::vec2(14.0, 14.0))
                    .show(ui.ctx(), |ui| {
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.5, p.accent))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if let Some(tex) = st.thumb_textures.get(&drag_id) {
                                        let (tr, _) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::hover());
                                        let uv = cover_uv(tex.resolution_vec2().x, tex.resolution_vec2().y, 42.0, 42.0);
                                        ui.painter().image(tex.id(), tr, uv, Color32::WHITE);
                                    }
                                    ui.label(semibold(&ph.filename, 11.5, p.text_primary));
                                });
                            });
                    });
            }

            let mut dropped_action = None;
            egui::Area::new(egui::Id::unique("photo_drag_targets"))
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -20.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.5, p.accent))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(egui::Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                for (idx, lbl) in [
                                    "Drop: Send to phone",
                                    "Drop: Attach in Messages",
                                    "Drop: Copy image",
                                ]
                                .iter()
                                .enumerate()
                                {
                                    let (zr, _) = ui.allocate_exact_size(egui::vec2(170.0, 40.0), egui::Sense::hover());
                                    let hot = pointer_pos.is_some_and(|pp| zr.contains(pp));
                                    ui.painter().rect(
                                        zr,
                                        CornerRadius::same(10),
                                        if hot { p.accent } else { p.bg_surface },
                                        Stroke::new(1.0, if hot { p.accent } else { p.border }),
                                        egui::StrokeKind::Inside,
                                    );
                                    ui.painter().text(
                                        zr.center(),
                                        Align2::CENTER_CENTER,
                                        *lbl,
                                        egui::FontId::new(12.0, egui::FontFamily::Name("semibold".into())),
                                        if hot { p.text_on_accent } else { p.text_primary },
                                    );
                                    if hot && !pointer_down {
                                        dropped_action = Some(idx);
                                    }
                                }
                            });
                        });
                });

            if !pointer_down {
                match dropped_action {
                    Some(0) => {
                        if let Some(src) = &ph.local_path {
                            actions.send_to_phone_paths.push(PathBuf::from(src));
                            toast = Some(("Queued for phone".into(), ph.filename));
                        }
                    }
                    Some(1) => {
                        actions.attach_to_messages = Some(ph.filename);
                    }
                    Some(2) => {
                        if copy_image_to_clipboard(&ph) {
                            toast = Some(("Copied image".into(), ph.filename));
                        }
                    }
                    _ => {}
                }
                st.dragging_photo_id = None;
            }
        } else {
            st.dragging_photo_id = None;
        }
    }

    actions.toast = toast;
    actions
}

fn draw_drop_overlay_if_hovered(ui: &Ui, rect: egui::Rect, p: Palette) {
    let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    if !hovering_files {
        return;
    }
    ui.painter().rect_filled(rect, CornerRadius::same(16), p.accent_soft.gamma_multiply(0.92));
    ui.painter().rect_stroke(rect.shrink(4.0), CornerRadius::same(14), Stroke::new(2.5, p.accent), egui::StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Drop image(s) to import & send to phone",
        egui::FontId::new(18.0, egui::FontFamily::Name("heading".into())),
        p.accent,
    );
}

fn drain_photo_loads(ctx: &egui::Context, data: &mut AppData, st: &mut PhotosUiState) {
    while let Ok(res) = st.load_rx.try_recv() {
        match res {
            PhotoLoadResult::Thumb { id, w, h, rgba, orig_w, orig_h } => {
                st.thumbs_in_flight.remove(&id);
                let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                let tex = ctx.load_texture(format!("pthumb_{id}"), img, TextureOptions::LINEAR);
                st.thumb_dims.insert(id.clone(), (w, h));
                st.thumb_textures.insert(id.clone(), tex);
                st.thumb_order.retain(|x| x != &id);
                st.thumb_order.push_back(id.clone());
                while st.thumb_order.len() > MAX_THUMB_TEXTURES {
                    if let Some(old_id) = st.thumb_order.pop_front() {
                        st.thumb_textures.remove(&old_id);
                        st.thumb_dims.remove(&old_id);
                    }
                }
                if orig_w > 0 && orig_h > 0 {
                    if let Some(ph) = data.photos.iter_mut().find(|x| x.id == id) {
                        ph.width = orig_w;
                        ph.height = orig_h;
                    }
                }
            }
            PhotoLoadResult::Full { id, rotation_deg, w, h, rgba } => {
                st.full_loading_id = None;
                if st.selected_photo_id.as_deref() == Some(&id) {
                    let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    let tex = ctx.load_texture(format!("pfull_{id}_{rotation_deg}"), img, TextureOptions::LINEAR);
                    st.full_tex = Some((id, rotation_deg, w, h, tex));
                }
            }
            PhotoLoadResult::Failed { id, is_full } => {
                if is_full {
                    st.full_loading_id = None;
                } else {
                    st.thumbs_in_flight.remove(&id);
                    st.thumbs_failed.insert(id);
                }
            }
        }
    }
}

fn queue_thumb_if_needed(ph: &PhotoItem, st: &mut PhotosUiState, thumbs_dir: &Path) {
    if st.thumb_textures.contains_key(&ph.id) {
        return;
    }
    if st.thumbs_in_flight.contains(&ph.id)
        || st.thumbs_failed.contains(&ph.id)
        || st.thumbs_in_flight.len() >= 12
    {
        return;
    }
    let Some(src_path) = ph.local_path.clone() else {
        return;
    };
    st.thumbs_in_flight.insert(ph.id.clone());
    let _ = st.thumb_job_tx.send(ThumbJob {
        id: ph.id.clone(),
        src_path,
        thumb_path: thumbs_dir.join(format!("{}.jpg", ph.id)),
        thumbs_dir: thumbs_dir.to_path_buf(),
    });
}

fn import_image_paths(
    files: &[PathBuf],
    data: &mut AppData,
    st: &mut PhotosUiState,
    thumbs_dir: &Path,
    actions: &mut PhotosActions,
    queue_for_phone: bool,
) -> usize {
    let mut imported = 0usize;
    let _ = std::fs::create_dir_all(thumbs_dir);
    for path in files {
        if let Ok(img) = image::open(path) {
            let (w, h) = (img.width(), img.height());
            let pid_new = Uuid::new_v4().simple().to_string();
            let thumb = img.thumbnail(THUMB_MAX_DIM, THUMB_MAX_DIM);
            let _ = thumb
                .to_rgb8()
                .save_with_format(thumbs_dir.join(format!("{pid_new}.jpg")), image::ImageFormat::Jpeg);
            let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let filename = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "photo.png".into());
            actions.upsert_photo_ids.push(pid_new.clone());
            if queue_for_phone {
                actions.send_to_phone_paths.push(path.clone());
            }
            data.photos.insert(
                0,
                PhotoItem {
                    id: pid_new.clone(),
                    filename,
                    taken_at: Local::now(),
                    width: w,
                    height: h,
                    size_bytes,
                    favorite: false,
                    palette: [[72, 128, 224], [38, 72, 146], [22, 30, 52]],
                    local_path: Some(path.to_string_lossy().to_string()),
                    rgba_cache: None,
                    rotation_deg: 0,
                },
            );
            st.invalidate_thumb(&pid_new);
            imported += 1;
        }
    }
    imported
}

fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"))
        .unwrap_or(false)
}

fn apply_rotation(img: image::DynamicImage, deg: u16) -> image::DynamicImage {
    match deg % 360 {
        90 => img.rotate90(),
        180 => img.rotate180(),
        270 => img.rotate270(),
        _ => img,
    }
}

/// Center-crop ("cover") UV rect so portrait & landscape images fill card boxes with zero stretching.
/// Parses capture timestamps encoded in common Android photo filenames
/// (e.g. `IMG20261223134636.jpg`, `IMG-20261106-WA0007.jpg`, `Screenshot_2026-11-07-23-42-14-43_...jpg`).
pub fn parse_filename_datetime(filename: &str) -> Option<DateTime<Local>> {
    let digits: Vec<char> = filename.chars().collect();
    // Pattern 1: YYYY-MM-DD-HH-MM-SS (Screenshot_2026-11-07-23-42-14...)
    if digits.len() >= 19 {
        for i in 0..=digits.len() - 19 {
            let s: String = digits[i..i + 19].iter().collect();
            if let Ok(naive) = NaiveDateTime::parse_from_str(&s, "%Y-%m-%d-%H-%M-%S") {
                return Local.from_local_datetime(&naive).single();
            }
            if let Ok(naive) = NaiveDateTime::parse_from_str(&s, "%Y-%m-%d_%H-%M-%S") {
                return Local.from_local_datetime(&naive).single();
            }
        }
    }
    // Pattern 2: 14 contiguous digits YYYYMMDDHHMMSS (IMG20261223134636.jpg)
    if digits.len() >= 14 {
        for i in 0..=digits.len() - 14 {
            if digits[i..i + 14].iter().all(|c| c.is_ascii_digit()) {
                let s: String = digits[i..i + 14].iter().collect();
                if s.starts_with("20")
                    && let Ok(naive) = NaiveDateTime::parse_from_str(&s, "%Y%m%d%H%M%S")
                {
                    return Local.from_local_datetime(&naive).single();
                }
            }
        }
    }
    // Pattern 3: 8 contiguous digits YYYYMMDD (IMG-20261106-WA0007.jpg)
    if digits.len() >= 8 {
        for i in 0..=digits.len() - 8 {
            if digits[i..i + 8].iter().all(|c| c.is_ascii_digit()) {
                let s: String = digits[i..i + 8].iter().collect();
                if s.starts_with("20")
                    && let Ok(date) = NaiveDate::parse_from_str(&s, "%Y%m%d")
                {
                    // Use trailing WA sequence number if present as seconds for stable intra-day order
                    let seq: u32 = filename
                        .split("WA")
                        .nth(1)
                        .map(|r| r.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
                        .and_then(|n| n.parse::<u32>().ok())
                        .unwrap_or(0)
                        .min(86_399);
                    if let Some(naive) = date.and_hms_opt(seq / 3600, (seq % 3600) / 60, seq % 60) {
                        return Local.from_local_datetime(&naive).single();
                    }
                }
            }
        }
    }
    None
}

pub fn effective_photo_time(ph: &PhotoItem) -> DateTime<Local> {
    parse_filename_datetime(&ph.filename).unwrap_or(ph.taken_at)
}

fn cover_uv(img_w: f32, img_h: f32, box_w: f32, box_h: f32) -> egui::Rect {
    let img_ar = img_w / img_h.max(1.0);
    let box_ar = box_w / box_h.max(1.0);
    if img_ar > box_ar {
        let keep_w = (box_ar / img_ar).clamp(0.05, 1.0);
        let pad = (1.0 - keep_w) * 0.5;
        egui::Rect::from_min_max(egui::pos2(pad, 0.0), egui::pos2(1.0 - pad, 1.0))
    } else {
        let keep_h = (img_ar / box_ar).clamp(0.05, 1.0);
        let pad = (1.0 - keep_h) * 0.5;
        egui::Rect::from_min_max(egui::pos2(0.0, pad), egui::pos2(1.0, 1.0 - pad))
    }
}

fn copy_image_to_clipboard(ph: &PhotoItem) -> bool {
    let Some(path) = &ph.local_path else { return false };
    let Ok(img) = image::open(path) else { return false };
    let rgba = apply_rotation(img, ph.rotation_deg).to_rgba8();
    let (w, h) = rgba.dimensions();
    let Ok(mut cb) = arboard::Clipboard::new() else { return false };
    cb.set_image(arboard::ImageData {
        width: w as usize,
        height: h as usize,
        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
    })
    .is_ok()
}

fn paint_atmospheric_photo(painter: &egui::Painter, rect: egui::Rect, ph: &PhotoItem, radius: CornerRadius) {
    let c0 = Color32::from_rgb(ph.palette[0][0], ph.palette[0][1], ph.palette[0][2]);
    let c1 = Color32::from_rgb(ph.palette[1][0], ph.palette[1][1], ph.palette[1][2]);
    let c2 = Color32::from_rgb(ph.palette[2][0], ph.palette[2][1], ph.palette[2][2]);

    painter.rect_filled(rect, radius, c2);
    let band1 = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.62));
    painter.rect_filled(band1, radius, c0);
    let band2 = egui::Rect::from_min_max(
        egui::pos2(rect.min.x, rect.min.y + rect.height() * 0.30),
        egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.68),
    );
    painter.rect_filled(band2, CornerRadius::ZERO, c1);
    let glow_center = egui::pos2(rect.left() + rect.width() * 0.66, rect.top() + rect.height() * 0.34);
    painter.circle_filled(glow_center, rect.height() * 0.22, Color32::from_rgba_unmultiplied(255, 244, 214, 38));
    painter.circle_filled(glow_center, rect.height() * 0.11, Color32::from_rgba_unmultiplied(255, 248, 232, 130));
    let ridge_far = vec![
        egui::pos2(rect.left(), rect.bottom()),
        egui::pos2(rect.left(), rect.top() + rect.height() * 0.62),
        egui::pos2(rect.left() + rect.width() * 0.22, rect.top() + rect.height() * 0.48),
        egui::pos2(rect.left() + rect.width() * 0.46, rect.top() + rect.height() * 0.60),
        egui::pos2(rect.left() + rect.width() * 0.72, rect.top() + rect.height() * 0.44),
        egui::pos2(rect.right(), rect.top() + rect.height() * 0.58),
        egui::pos2(rect.right(), rect.bottom()),
    ];
    painter.add(egui::Shape::convex_polygon(ridge_far, c1.gamma_multiply(0.55), Stroke::NONE));
    let ridge_near = vec![
        egui::pos2(rect.left(), rect.bottom()),
        egui::pos2(rect.left(), rect.top() + rect.height() * 0.76),
        egui::pos2(rect.left() + rect.width() * 0.34, rect.top() + rect.height() * 0.56),
        egui::pos2(rect.left() + rect.width() * 0.62, rect.top() + rect.height() * 0.72),
        egui::pos2(rect.right(), rect.top() + rect.height() * 0.60),
        egui::pos2(rect.right(), rect.bottom()),
    ];
    painter.add(egui::Shape::convex_polygon(ridge_near, c2.gamma_multiply(0.82), Stroke::NONE));
}

#[cfg(test)]
mod sort_tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn parses_common_android_photo_filename_dates() {
        let s1 = parse_filename_datetime("Screenshot_2026-11-07-23-42-14-43_fd1e8ef594.jpg").unwrap();
        assert_eq!((s1.year(), s1.month(), s1.day()), (2026, 11, 7));

        let s2 = parse_filename_datetime("IMG20261223134636.jpg").unwrap();
        assert_eq!((s2.year(), s2.month(), s2.day()), (2026, 12, 23));

        let s3 = parse_filename_datetime("IMG-20261106-WA0007.jpg").unwrap();
        let s4 = parse_filename_datetime("IMG-20261106-WA0008.jpg").unwrap();
        assert_eq!((s3.year(), s3.month(), s3.day()), (2026, 11, 6));
        assert!(s4 > s3);

        assert!(s2 > s1 && s1 > s4);
        assert!(parse_filename_datetime("wallpaper.png").is_none());
    }
}

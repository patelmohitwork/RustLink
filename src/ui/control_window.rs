use crate::adb::{AdbInputCmd, PhoneScreenFrame};
use crate::theme::Palette;
use egui::{
    Align2, Color32, ColorImage, CornerRadius, Key, Stroke, TextureHandle, TextureOptions, Ui,
    ViewportBuilder, ViewportCommand, ViewportId,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

pub struct ControlWindowShared {
    pub open: AtomicBool,
    pub live_enabled: AtomicBool,
    pub control_enabled: AtomicBool,
    pub latest_frame: Arc<Mutex<Option<PhoneScreenFrame>>>,
    pub frame_seq: Arc<AtomicU64>,
    pub fps: Arc<Mutex<f32>>,
    pub backend: Arc<Mutex<String>>,
    pub adb_target: Mutex<Option<(String, String)>>,
    pub palette: Mutex<Palette>,
    pub input_tx: mpsc::Sender<(String, String, AdbInputCmd)>,
    render_state: Mutex<ControlRenderState>,
}

#[derive(Default)]
struct ControlRenderState {
    tex: Option<TextureHandle>,
    last_seq: u64,
    phone_size: (u32, u32),
    drag_start: Option<egui::Pos2>,
    drag_curr: Option<egui::Pos2>,
    last_move_sent: Option<(egui::Pos2, Instant)>,
    tap_ripple: Option<(egui::Pos2, Instant)>,
    last_input_debug: Option<(String, Instant)>,
    scroll_accum: f32,
    scroll_last_sent: Option<Instant>,
}

impl ControlWindowShared {
    pub fn new(input_tx: mpsc::Sender<(String, String, AdbInputCmd)>, palette: Palette) -> Arc<Self> {
        Arc::new(Self {
            open: AtomicBool::new(false),
            live_enabled: AtomicBool::new(true),
            control_enabled: AtomicBool::new(true),
            latest_frame: Arc::new(Mutex::new(None)),
            frame_seq: Arc::new(AtomicU64::new(0)),
            fps: Arc::new(Mutex::new(0.0)),
            backend: Arc::new(Mutex::new("H.264".into())),
            adb_target: Mutex::new(None),
            palette: Mutex::new(palette),
            input_tx,
            render_state: Mutex::new(ControlRenderState::default()),
        })
    }

    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("rustlink_control_screen_window")
    }

    pub fn send_input(&self, cmd: AdbInputCmd) {
        if let Ok(guard) = self.adb_target.lock()
            && let Some((adb_p, serial)) = guard.as_ref()
        {
            let _ = self.input_tx.send((adb_p.clone(), serial.clone(), cmd));
        }
    }
}

pub fn show_control_viewport(ctx: &egui::Context, shared: Arc<ControlWindowShared>, icon: egui::IconData) {
    let builder = ViewportBuilder::default()
        .with_title("Control screen")
        .with_inner_size([452.0, 816.0])
        .with_min_inner_size([320.0, 560.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(true)
        .with_icon(icon);

    ctx.show_viewport_deferred(ControlWindowShared::viewport_id(), builder, move |ui, _class| {
        render_control_window(ui, &shared);
    });
}

fn render_control_window(ui: &mut Ui, shared: &ControlWindowShared) {
    let ctx = ui.ctx().clone();
    if ctx.input(|i| i.viewport().close_requested()) {
        shared.open.store(false, Ordering::SeqCst);
        return;
    }

    let p = shared.palette.lock().map(|g| *g).unwrap_or_else(|_| Palette::for_mode(true, None));
    let has_adb = shared.adb_target.lock().map(|g| g.is_some()).unwrap_or(false);
    let control_on = shared.control_enabled.load(Ordering::Relaxed);
    let live_on = shared.live_enabled.load(Ordering::Relaxed);
    let fps_val = shared.fps.lock().map(|g| *g).unwrap_or(0.0);
    let backend = shared.backend.lock().map(|g| g.clone()).unwrap_or_else(|_| "H.264".into());

    // Keep outer transparent canvas completely clear so side & bottom pills truly float.
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
        .show(ui, |ui| {
            let full = ui.available_rect_before_wrap().shrink(6.0);
            let side_w = 40.0;
            let side_gap = 8.0;
            let frame_rect = egui::Rect::from_min_max(
                egui::pos2(full.left() + side_w + side_gap, full.top()),
                egui::pos2(full.right() - side_w - side_gap, full.bottom()),
            );

            // Upload latest decoded frame in-place (zero texture churn at 30-60 fps!)
            let seq = shared.frame_seq.load(Ordering::Acquire);
            let mut rs = match shared.render_state.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            if seq != rs.last_seq
                && let Ok(slot) = shared.latest_frame.lock()
                && let Some(frame) = slot.as_ref()
            {
                let img = ColorImage::from_rgba_unmultiplied(
                    [frame.preview_w as usize, frame.preview_h as usize],
                    &frame.rgba,
                );
                if let Some(tex) = rs.tex.as_mut() {
                    tex.set(img, TextureOptions::LINEAR);
                } else {
                    rs.tex = Some(ctx.load_texture("ctrl_live_screen", img, TextureOptions::LINEAR));
                }
                rs.phone_size = (frame.phone_w.max(1), frame.phone_h.max(1));
                rs.last_seq = seq;
            }

            let float_bg = if p.is_dark {
                Color32::from_rgba_unmultiplied(20, 21, 27, 232)
            } else {
                Color32::from_rgba_unmultiplied(248, 250, 255, 240)
            };
            let chassis_bg = if p.is_dark {
                Color32::from_rgb(11, 12, 16)
            } else {
                Color32::from_rgb(240, 243, 250)
            };
            let fg_icon = if p.is_dark { Color32::from_rgb(232, 236, 245) } else { p.text_primary };

            // --- FLOATING LEFT SIDE VOLUME ROCKER (+ / -) ---
            let vol_h = 104.0;
            let vol_y = frame_rect.top() + (frame_rect.height() * 0.23).clamp(80.0, 220.0);
            let vol_rect = egui::Rect::from_min_size(
                egui::pos2(frame_rect.left() - side_gap - side_w, vol_y),
                egui::vec2(side_w, vol_h),
            );
            ui.painter().rect(
                vol_rect,
                CornerRadius::same(20),
                float_bg,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
            let vol_up_r = egui::Rect::from_min_size(vol_rect.min, egui::vec2(side_w, vol_h * 0.5));
            let vol_dn_r = egui::Rect::from_min_size(
                egui::pos2(vol_rect.left(), vol_rect.center().y),
                egui::vec2(side_w, vol_h * 0.5),
            );
            ui.painter().line_segment(
                [egui::pos2(vol_rect.left() + 8.0, vol_rect.center().y), egui::pos2(vol_rect.right() - 8.0, vol_rect.center().y)],
                Stroke::new(1.0, p.border),
            );
            if floating_circle_btn(ui, vol_up_r, "ctrl_vol_up", has_adb, "Volume Up", p, |pt, r, col| {
                let c = r.center();
                pt.line_segment([c - egui::vec2(6.5, 0.0), c + egui::vec2(6.5, 0.0)], Stroke::new(2.0, col));
                pt.line_segment([c - egui::vec2(0.0, 6.5), c + egui::vec2(0.0, 6.5)], Stroke::new(2.0, col));
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 24 });
            }
            if floating_circle_btn(ui, vol_dn_r, "ctrl_vol_dn", has_adb, "Volume Down", p, |pt, r, col| {
                let c = r.center();
                pt.line_segment([c - egui::vec2(6.5, 0.0), c + egui::vec2(6.5, 0.0)], Stroke::new(2.0, col));
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 25 });
            }

            // --- FLOATING RIGHT SIDE POWER BUTTON (⏻) ---
            let pwr_sz = 40.0;
            let pwr_y = frame_rect.top() + (frame_rect.height() * 0.25).clamp(90.0, 235.0);
            let pwr_rect = egui::Rect::from_min_size(
                egui::pos2(frame_rect.right() + side_gap, pwr_y),
                egui::vec2(side_w, pwr_sz + 14.0),
            );
            ui.painter().rect(
                pwr_rect,
                CornerRadius::same(20),
                float_bg,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
            if floating_circle_btn(ui, pwr_rect, "ctrl_power", has_adb, "Power (Wake / Sleep)", p, |pt, r, col| {
                draw_power_icon(pt, r.center(), 7.5, col);
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 26 });
            }

            // --- CENTER PHONE CHASSIS ---
            ui.painter().rect(
                frame_rect,
                CornerRadius::same(20),
                chassis_bg,
                Stroke::new(1.2, p.border),
                egui::StrokeKind::Inside,
            );

            // Top bar ("Control screen" on left, FPS + toggle + X on right)
            let top_h = 36.0;
            let top_rect = egui::Rect::from_min_size(frame_rect.min, egui::vec2(frame_rect.width(), top_h));
            ui.painter().rect_filled(
                top_rect,
                CornerRadius { nw: 20, ne: 20, sw: 0, se: 0 },
                float_bg,
            );
            ui.painter().line_segment(
                [egui::pos2(top_rect.left(), top_rect.bottom()), egui::pos2(top_rect.right(), top_rect.bottom())],
                Stroke::new(1.0, p.border),
            );

            // Drag region to move the separate window
            let drag_rect = egui::Rect::from_min_max(top_rect.min, egui::pos2(top_rect.right() - 102.0, top_rect.bottom()));
            let drag_resp = ui.interact(drag_rect, egui::Id::unique("ctrl_win_drag"), egui::Sense::drag());
            if drag_resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            ui.painter().text(
                egui::pos2(top_rect.left() + 14.0, top_rect.center().y),
                Align2::LEFT_CENTER,
                "Control screen",
                egui::FontId::new(13.0, egui::FontFamily::Name("semibold".into())),
                p.text_primary,
            );

            // FPS pill + Pause/Play + Close X on the right side of the top bar
            let close_r = egui::Rect::from_center_size(
                egui::pos2(top_rect.right() - 19.0, top_rect.center().y),
                egui::vec2(26.0, 26.0),
            );
            if floating_circle_btn(ui, close_r, "ctrl_close_x", true, "Close Control screen", p, |pt, r, col| {
                let c = r.center();
                pt.line_segment([c - egui::vec2(5.0, 5.0), c + egui::vec2(5.0, 5.0)], Stroke::new(1.8, col));
                pt.line_segment([c + egui::vec2(5.0, -5.0), c + egui::vec2(-5.0, 5.0)], Stroke::new(1.8, col));
            }, p.text_primary) {
                shared.open.store(false, Ordering::SeqCst);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }

            let play_r = egui::Rect::from_center_size(
                egui::pos2(close_r.left() - 17.0, top_rect.center().y),
                egui::vec2(24.0, 24.0),
            );
            if floating_circle_btn(ui, play_r, "ctrl_live_toggle", has_adb, if live_on { "Pause stream" } else { "Resume stream" }, p, |pt, r, col| {
                let c = r.center();
                if live_on {
                    pt.rect_filled(egui::Rect::from_center_size(c - egui::vec2(3.0, 0.0), egui::vec2(2.6, 10.0)), CornerRadius::same(1), col);
                    pt.rect_filled(egui::Rect::from_center_size(c + egui::vec2(3.0, 0.0), egui::vec2(2.6, 10.0)), CornerRadius::same(1), col);
                } else {
                    pt.add(egui::Shape::convex_polygon(
                        vec![c + egui::vec2(-3.5, -5.5), c + egui::vec2(5.0, 0.0), c + egui::vec2(-3.5, 5.5)],
                        col,
                        Stroke::NONE,
                    ));
                }
            }, if live_on { p.success } else { p.text_muted }) {
                shared.live_enabled.store(!live_on, Ordering::SeqCst);
            }

            let recent_input = rs
                .last_input_debug
                .as_ref()
                .filter(|(_, t)| t.elapsed().as_secs_f32() < 0.9)
                .map(|(s, _)| s.clone());
            let fps_txt = if !has_adb {
                "No ADB".into()
            } else if let Some(lbl) = recent_input {
                lbl
            } else if !live_on {
                "Paused".into()
            } else if fps_val >= 1.0 {
                if backend == "H.264" {
                    format!("{fps_val:.0} fps")
                } else {
                    format!("{backend} · {fps_val:.0} fps")
                }
            } else {
                backend
            };
            ui.painter().text(
                egui::pos2(play_r.left() - 8.0, top_rect.center().y),
                Align2::RIGHT_CENTER,
                fps_txt,
                egui::FontId::new(10.5, egui::FontFamily::Monospace),
                if fps_val >= 20.0 { p.success } else { p.text_secondary },
            );

            // Live phone screen canvas (floating bottom bar overlays bottom cleanly!)
            let nav_reserve = 56.0;
            let screen_bounds = egui::Rect::from_min_max(
                egui::pos2(frame_rect.left() + 8.0, top_rect.bottom() + 8.0),
                egui::pos2(frame_rect.right() - 8.0, frame_rect.bottom() - nav_reserve - 6.0),
            );

            if let Some(tex) = &rs.tex {
                let disp_rect = fit_rect(screen_bounds, rs.phone_size.0 as f32, rs.phone_size.1 as f32);
                let touch_resp = ui.interact(
                    disp_rect,
                    egui::Id::unique("ctrl_touch_surface"),
                    egui::Sense::hover(),
                );
                ui.painter().image(
                    tex.id(),
                    disp_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().rect_stroke(disp_rect, CornerRadius::same(6), Stroke::new(1.0, p.border), egui::StrokeKind::Inside);

                if has_adb && control_on {
                    let phone_sz = rs.phone_size;
                    let _ = touch_resp.on_hover_cursor(egui::CursorIcon::Crosshair);
                    let to_phone = |pos: egui::Pos2| -> (i32, i32) {
                        let nx = ((pos.x - disp_rect.left()) / disp_rect.width()).clamp(0.0, 1.0);
                        let ny = ((pos.y - disp_rect.top()) / disp_rect.height()).clamp(0.0, 1.0);
                        (
                            (nx * phone_sz.0 as f32).round() as i32,
                            (ny * phone_sz.1 as f32).round() as i32,
                        )
                    };

                    // Direct pointer-event state machine: handles fast 0ms clicks, trackpad
                    // tap-to-click, double-taps, tiny jiggle taps, unfocused clicks, and drags
                    // reliably without egui drag/click hysteresis ever dropping a tap.
                    let ptr_events: Vec<(bool, egui::Pos2)> = ctx.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|ev| match ev {
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    ..
                                } => Some((*pressed, *pos)),
                                _ => None,
                            })
                            .collect()
                    });
                    let latest_ptr = ctx.input(|i| i.pointer.latest_pos());

                    for (pressed, pos) in ptr_events {
                        if pressed {
                            if disp_rect.contains(pos) {
                                let (x, y) = to_phone(pos);
                                shared.send_input(AdbInputCmd::TouchDown { x, y });
                                rs.drag_start = Some(pos);
                                rs.drag_curr = Some(pos);
                                rs.last_move_sent = Some((pos, Instant::now()));
                            }
                        } else if let Some(p0) = rs.drag_start.take() {
                            let (x, y) = to_phone(pos);
                            shared.send_input(AdbInputCmd::TouchUp { x, y });
                            rs.drag_curr = None;
                            rs.last_move_sent = None;
                            if p0.distance(pos) < 14.0 {
                                rs.tap_ripple = Some((p0, Instant::now()));
                                rs.last_input_debug = Some((format!("Tap {x},{y}"), Instant::now()));
                            } else {
                                rs.last_input_debug = Some(("Drag".into(), Instant::now()));
                            }
                        }
                    }

                    // Stream live MOVE events while dragging (throttled ~35 Hz, >= 4px delta)
                    if rs.drag_start.is_some()
                        && let Some(pos) = latest_ptr
                    {
                        rs.drag_curr = Some(pos);
                        let should_send = match rs.last_move_sent {
                            Some((prev_p, prev_t)) => {
                                prev_p.distance(pos) >= 4.0 && prev_t.elapsed().as_millis() >= 26
                            }
                            None => true,
                        };
                        if should_send {
                            let (x, y) = to_phone(pos);
                            shared.send_input(AdbInputCmd::TouchMove { x, y });
                            rs.last_move_sent = Some((pos, Instant::now()));
                        }
                    }
                    // Safety release if pointer was released outside event queue
                    if rs.drag_start.is_some() && !ctx.input(|i| i.pointer.primary_down()) {
                        let p0 = rs.drag_start.take().unwrap();
                        let p1 = rs.drag_curr.take().or(latest_ptr).unwrap_or(p0);
                        rs.last_move_sent = None;
                        let (x, y) = to_phone(p1);
                        shared.send_input(AdbInputCmd::TouchUp { x, y });
                        if p0.distance(p1) < 14.0 {
                            rs.tap_ripple = Some((p0, Instant::now()));
                            rs.last_input_debug = Some((format!("Tap {x},{y}"), Instant::now()));
                        }
                    }

                    if let (Some(p0), Some(p1)) = (rs.drag_start, rs.drag_curr) {
                        if p0.distance(p1) >= 6.0 {
                            ui.painter().line_segment([p0, p1], Stroke::new(2.5, p.accent));
                            ui.painter().circle_filled(p0, 4.5, p.accent.gamma_multiply(0.75));
                            ui.painter().circle_filled(p1, 5.5, p.accent);
                        } else {
                            ui.painter().circle_filled(p0, 9.0, p.accent.gamma_multiply(0.35));
                            ui.painter().circle_stroke(p0, 9.0, Stroke::new(1.5, p.accent));
                        }
                    }

                    // Brief visual tap ripple confirming touch registration
                    if let Some((rp, rt)) = rs.tap_ripple {
                        let age = rt.elapsed().as_secs_f32();
                        if age < 0.28 {
                            let t = age / 0.28;
                            let radius = 8.0 + t * 18.0;
                            let alpha = ((1.0 - t) * 190.0) as u8;
                            let c = Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), alpha);
                            ui.painter().circle_stroke(rp, radius, Stroke::new(2.0, c));
                            ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        } else {
                            rs.tap_ripple = None;
                        }
                    }

                    // Gentle, throttled mouse-wheel / trackpad scroll using raw_scroll_delta
                    // (smooth_scroll_delta smears 1 tick over many frames and over-scrolls Android!).
                    if let Some(hover_p) = latest_ptr
                        && disp_rect.contains(hover_p)
                    {
                        let raw_sy: f32 = ctx.input(|i| {
                            i.events
                                .iter()
                                .filter_map(|ev| match ev {
                                    egui::Event::MouseWheel { unit, delta, .. } => {
                                        let mult = match unit {
                                            egui::MouseWheelUnit::Point => 1.0,
                                            egui::MouseWheelUnit::Line => 40.0,
                                            egui::MouseWheelUnit::Page => 200.0,
                                        };
                                        Some(delta.y * mult)
                                    }
                                    _ => None,
                                })
                                .sum()
                        });
                        if raw_sy.abs() > 0.1 {
                            // Reset accumulator if scroll direction reversed
                            if rs.scroll_accum != 0.0 && rs.scroll_accum.signum() != raw_sy.signum() {
                                rs.scroll_accum = 0.0;
                            }
                            rs.scroll_accum += raw_sy;
                        }
                        let cooldown_ok = rs
                            .scroll_last_sent
                            .is_none_or(|t| t.elapsed().as_millis() >= 115);
                        if cooldown_ok && rs.scroll_accum.abs() >= 36.0 {
                            let delta = rs.scroll_accum;
                            rs.scroll_accum = 0.0;
                            rs.scroll_last_sent = Some(Instant::now());
                            let (sx, sy_anchor) = to_phone(hover_p);
                            let h = phone_sz.1 as i32;
                            let span_px = ((h as f32) * (0.08 + (delta.abs() / 520.0) * 0.12).clamp(0.08, 0.20)) as i32;
                            let y_mid = sy_anchor.clamp(h / 5, (h * 4) / 5);
                            let (y1, y2) = if delta > 0.0 {
                                // Wheel up -> scroll up (finger drags down)
                                ((y_mid - span_px / 2).max(10), (y_mid + span_px / 2).min(h - 10))
                            } else {
                                // Wheel down -> scroll down (finger drags up)
                                ((y_mid + span_px / 2).min(h - 10), (y_mid - span_px / 2).max(10))
                            };
                            shared.send_input(AdbInputCmd::Swipe {
                                x1: sx,
                                y1,
                                x2: sx,
                                y2,
                                duration_ms: 110,
                            });
                        }
                    } else if rs.scroll_accum != 0.0 {
                        rs.scroll_accum = 0.0;
                    }
                }
            } else {
                ui.painter().text(
                    screen_bounds.center() - egui::vec2(0.0, 12.0),
                    Align2::CENTER_CENTER,
                    if has_adb { "Starting live screen…" } else { "Connect Android via ADB" },
                    egui::FontId::new(15.0, egui::FontFamily::Name("heading".into())),
                    p.text_primary,
                );
                ui.painter().text(
                    screen_bounds.center() + egui::vec2(0.0, 12.0),
                    Align2::CENTER_CENTER,
                    if has_adb { "Auto-selecting H.264 or fast PNG" } else { "Enable USB or Wireless Debugging" },
                    egui::FontId::proportional(11.5),
                    p.text_secondary,
                );
            }

            // --- FLOATING BOTTOM NAVIGATION PILL: □ (Recents)  ○ (Home)  ◁ (Back) ---
            let nav_w = (frame_rect.width() - 28.0).clamp(210.0, 316.0);
            let nav_rect = egui::Rect::from_center_size(
                egui::pos2(frame_rect.center().x, frame_rect.bottom() - 28.0),
                egui::vec2(nav_w, 42.0),
            );
            ui.painter().rect(
                nav_rect,
                CornerRadius::same(21),
                float_bg,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
            let seg = nav_rect.width() / 3.0;
            let recents_r = egui::Rect::from_min_size(nav_rect.min, egui::vec2(seg, nav_rect.height()));
            let home_r = egui::Rect::from_min_size(egui::pos2(nav_rect.left() + seg, nav_rect.top()), egui::vec2(seg, nav_rect.height()));
            let back_r = egui::Rect::from_min_size(egui::pos2(nav_rect.left() + seg * 2.0, nav_rect.top()), egui::vec2(seg, nav_rect.height()));

            // □ Recents
            if floating_circle_btn(ui, recents_r, "ctrl_recents", has_adb, "Recents (App switcher)", p, |pt, r, col| {
                pt.rect_stroke(
                    egui::Rect::from_center_size(r.center(), egui::vec2(14.0, 14.0)),
                    CornerRadius::same(3),
                    Stroke::new(2.0, col),
                    egui::StrokeKind::Inside,
                );
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 187 });
            }
            // ○ Home
            if floating_circle_btn(ui, home_r, "ctrl_home", has_adb, "Home", p, |pt, r, col| {
                pt.circle_stroke(r.center(), 7.5, Stroke::new(2.0, col));
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 3 });
            }
            // ◁ Back
            if floating_circle_btn(ui, back_r, "ctrl_back", has_adb, "Back (Esc)", p, |pt, r, col| {
                let c = r.center();
                let pts = vec![
                    c + egui::vec2(-6.5, 0.0),
                    c + egui::vec2(5.5, -7.2),
                    c + egui::vec2(5.5, 7.2),
                ];
                pt.add(egui::Shape::closed_line(pts, Stroke::new(2.0, col)));
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 4 });
            }

            // Forward keyboard events when Control screen window is focused
            if has_adb && control_on {
                let events = ctx.input(|i| i.events.clone());
                for ev in events {
                    match ev {
                        egui::Event::Text(t) if !t.is_empty() => {
                            shared.send_input(AdbInputCmd::Text { text: t });
                        }
                        egui::Event::Key { key, pressed: true, modifiers, .. }
                            if !modifiers.ctrl && !modifiers.alt && !modifiers.command =>
                        {
                            let kc = match key {
                                Key::Enter => Some(66),
                                Key::Backspace => Some(67),
                                Key::Delete => Some(112),
                                Key::Tab => Some(61),
                                Key::Escape => Some(4),
                                Key::ArrowUp => Some(19),
                                Key::ArrowDown => Some(20),
                                Key::ArrowLeft => Some(21),
                                Key::ArrowRight => Some(22),
                                _ => None,
                            };
                            if let Some(keycode) = kc {
                                shared.send_input(AdbInputCmd::KeyEvent { keycode });
                            }
                        }
                        _ => {}
                    }
                }
            }

        });
}

#[allow(clippy::too_many_arguments)]
fn floating_circle_btn(
    ui: &mut Ui,
    rect: egui::Rect,
    id: &str,
    enabled: bool,
    tooltip: &str,
    p: Palette,
    draw_icon: impl FnOnce(&egui::Painter, egui::Rect, Color32),
    base_color: Color32,
) -> bool {
    let resp = ui.interact(
        rect,
        egui::Id::unique(id),
        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
    );
    if enabled && resp.hovered() {
        let hover_r = rect.shrink(4.0);
        let rad = (hover_r.width().min(hover_r.height()) * 0.5).clamp(6.0, 20.0) as u8;
        ui.painter().rect_filled(hover_r, CornerRadius::same(rad), p.bg_card_hover);
    }
    let col = if !enabled {
        p.text_muted
    } else if resp.hovered() {
        p.accent
    } else {
        base_color
    };
    draw_icon(ui.painter(), rect, col);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip).clicked()
    } else {
        false
    }
}

fn draw_power_icon(painter: &egui::Painter, center: egui::Pos2, radius: f32, color: Color32) {
    let segments = 22;
    let start_ang = -std::f32::consts::FRAC_PI_2 + 0.58;
    let end_ang = start_ang + (std::f32::consts::TAU - 1.16);
    let pts: Vec<egui::Pos2> = (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let a = start_ang + (end_ang - start_ang) * t;
            egui::pos2(center.x + a.cos() * radius, center.y + a.sin() * radius)
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, color)));
    painter.line_segment(
        [egui::pos2(center.x, center.y - radius - 1.5), egui::pos2(center.x, center.y - 0.5)],
        Stroke::new(2.0, color),
    );
}

fn fit_rect(bounds: egui::Rect, img_w: f32, img_h: f32) -> egui::Rect {
    let aspect = (img_w / img_h.max(1.0)).max(0.05);
    let bw = bounds.width();
    let bh = bounds.height();
    let (dw, dh) = if bw / aspect <= bh { (bw, bw / aspect) } else { (bh * aspect, bh) };
    egui::Rect::from_center_size(bounds.center(), egui::vec2(dw, dh))
}

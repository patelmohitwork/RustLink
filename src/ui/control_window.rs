use crate::adb::{AdbInputCmd, PhoneScreenFrame};
use crate::server::{CastCoordinator, CastState, DesktopCommand, ServerHandle};
use crate::theme::Palette;
use egui::{
    Align2, Color32, ColorImage, CornerRadius, Key, Stroke, TextureHandle, TextureOptions, Ui,
    ViewportBuilder, ViewportCommand, ViewportId, WidgetInfo, Role,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const CAST_REQUEST_TIMEOUT: Duration = Duration::from_secs(45);

pub struct ControlWindowShared {
    pub open: AtomicBool,
    pub live_enabled: AtomicBool,
    pub control_enabled: AtomicBool,
    pub cast_active: Arc<AtomicBool>,
    pub cast_coordinator: Arc<Mutex<CastCoordinator>>,
    pub latest_frame: Arc<Mutex<Option<PhoneScreenFrame>>>,
    pub frame_seq: Arc<AtomicU64>,
    pub fps: Arc<Mutex<f32>>,
    pub backend: Arc<Mutex<String>>,
    pub adb_target: Mutex<Option<(String, String)>>,
    pub palette: Mutex<Palette>,
    pub input_tx: mpsc::Sender<(String, String, AdbInputCmd)>,
    server_handle: Mutex<Option<ServerHandle>>,
    render_state: Mutex<ControlRenderState>,
}

#[derive(Default)]
struct ControlRenderState {
    tex: Option<TextureHandle>,
    last_seq: u64,
    phone_size: (u32, u32),
    drag_start: Option<egui::Pos2>,
    drag_start_at: Option<Instant>,
    drag_curr: Option<egui::Pos2>,
    last_move_sent: Option<(egui::Pos2, Instant)>,
    tap_ripple: Option<(egui::Pos2, Instant)>,
    last_input_debug: Option<(String, Instant)>,
    scroll_accum: f32,
    scroll_last_sent: Option<Instant>,
    remote_text_draft: String,
}

impl ControlWindowShared {
    pub fn new(input_tx: mpsc::Sender<(String, String, AdbInputCmd)>, palette: Palette) -> Arc<Self> {
        Arc::new(Self {
            open: AtomicBool::new(false),
            live_enabled: AtomicBool::new(true),
            control_enabled: AtomicBool::new(true),
            cast_active: Arc::new(AtomicBool::new(false)),
            cast_coordinator: Arc::new(Mutex::new(CastCoordinator::default())),
            latest_frame: Arc::new(Mutex::new(None)),
            frame_seq: Arc::new(AtomicU64::new(0)),
            fps: Arc::new(Mutex::new(0.0)),
            backend: Arc::new(Mutex::new("Cast required".into())),
            adb_target: Mutex::new(None),
            palette: Mutex::new(palette),
            input_tx,
            server_handle: Mutex::new(None),
            render_state: Mutex::new(ControlRenderState::default()),
        })
    }

    pub fn set_server_handle(&self, handle: ServerHandle) {
        if let Ok(mut g) = self.server_handle.lock() {
            *g = Some(handle);
        }
    }

    fn clear_frame_buffers(&self) {
        if let Ok(mut slot) = self.latest_frame.lock() {
            *slot = None;
        }
        if let Ok(mut f) = self.fps.lock() {
            *f = 0.0;
        }
        self.frame_seq.fetch_add(1, Ordering::Release);
    }

    /// Starts a new screen-cast request with a unique ID and returns `Ok(request_id)` if sent,
    /// or `Err(message)` if the phone is offline.
    pub fn request_screen_cast(&self) -> Result<String, String> {
        let request_id = Uuid::new_v4().simple().to_string()[..12].to_string();
        let srv = self
            .server_handle
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| "Server is not ready yet. Please try again.".to_string())?;

        let prev = self
            .cast_coordinator
            .lock()
            .ok()
            .and_then(|mut c| c.begin_request(request_id.clone()));
        if let Some(old_id) = prev {
            srv.send_command(DesktopCommand::StopScreenCast {
                request_id: Some(old_id),
            });
        }
        self.cast_active.store(false, Ordering::SeqCst);
        self.live_enabled.store(true, Ordering::SeqCst);
        self.open.store(true, Ordering::SeqCst);
        self.clear_frame_buffers();
        if let Ok(mut b) = self.backend.lock() {
            *b = "Requesting".into();
        }

        let sent = srv.send_command(DesktopCommand::StartScreenCast {
            request_id: request_id.clone(),
        });
        if sent {
            Ok(request_id)
        } else {
            let msg = "Phone is offline. Reconnect your phone and click Retry cast.".to_string();
            if let Ok(mut c) = self.cast_coordinator.lock() {
                c.set_error(msg.clone());
            }
            if let Ok(mut b) = self.backend.lock() {
                *b = "Error".into();
            }
            Err(msg)
        }
    }

    pub fn stop_screen_cast(&self, detail: &str) {
        let canceled_id = self
            .cast_coordinator
            .lock()
            .ok()
            .and_then(|mut c| c.cancel_active(detail));
        self.cast_active.store(false, Ordering::SeqCst);
        self.clear_frame_buffers();
        if let Ok(mut b) = self.backend.lock() {
            *b = "Stopped".into();
        }
        if let Ok(g) = self.server_handle.lock()
            && let Some(ref srv) = *g
            && canceled_id.is_some()
        {
            srv.send_command(DesktopCommand::StopScreenCast {
                request_id: canceled_id,
            });
        }
    }

    pub fn close_and_cancel(&self) {
        self.open.store(false, Ordering::SeqCst);
        if let Ok(mut c) = self.cast_coordinator.lock() {
            c.window_open = false;
        }
        self.stop_screen_cast("Cast canceled when Control screen window closed.");
    }

    pub fn mark_opened(&self) {
        self.open.store(true, Ordering::SeqCst);
        self.live_enabled.store(true, Ordering::SeqCst);
        if let Ok(mut c) = self.cast_coordinator.lock() {
            c.window_open = true;
        }
    }

    pub fn toggle_pause(&self) {
        let paused = self
            .cast_coordinator
            .lock()
            .ok()
            .and_then(|mut c| c.toggle_pause());
        if let Some(is_paused) = paused {
            self.live_enabled.store(!is_paused, Ordering::SeqCst);
        } else {
            let next = !self.live_enabled.load(Ordering::Relaxed);
            self.live_enabled.store(next, Ordering::SeqCst);
        }
    }

    pub fn check_timeout(&self) -> Option<String> {
        let expired = self
            .cast_coordinator
            .lock()
            .ok()
            .and_then(|mut c| c.check_timeout(CAST_REQUEST_TIMEOUT));
        if let Some((req_id, msg)) = expired {
            self.cast_active.store(false, Ordering::SeqCst);
            if let Ok(mut b) = self.backend.lock() {
                *b = "Error".into();
            }
            if let Ok(g) = self.server_handle.lock()
                && let Some(ref srv) = *g
            {
                srv.send_command(DesktopCommand::StopScreenCast {
                    request_id: Some(req_id),
                });
            }
            return Some(msg);
        }
        None
    }

    pub fn send_notification(&self, text: String) -> Result<(), String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("Enter text first.".into());
        }
        let srv = self
            .server_handle
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| "Server is not ready yet.".to_string())?;
        if srv.send_command(DesktopCommand::SendNotification {
            text: trimmed.to_string(),
        }) {
            Ok(())
        } else {
            Err("Phone is offline.".into())
        }
    }

    pub fn request_screenshot(&self) -> Result<(), String> {
        let srv = self
            .server_handle
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| "Server is not ready yet.".to_string())?;
        let req_id = Uuid::new_v4().simple().to_string()[..10].to_string();
        if srv.send_command(DesktopCommand::TakeScreenshot { req_id }) {
            Ok(())
        } else {
            Err("Phone is offline.".into())
        }
    }

    pub fn current_cast_state(&self) -> (CastState, String) {
        self.cast_coordinator
            .lock()
            .map(|c| (c.state.clone(), c.status_detail.clone()))
            .unwrap_or((CastState::Stopped, "Ready".into()))
    }

    pub fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("rustlink_control_screen_window")
    }

    pub fn send_input(&self, cmd: AdbInputCmd) {
        // Prefer ADB input if attached (ultra-low latency), else route wirelessly via
        // AccessibilityService over pinned WSS (zero USB/ADB required!).
        if let Ok(guard) = self.adb_target.lock()
            && let Some((adb_p, serial)) = guard.as_ref()
        {
            let _ = self.input_tx.send((adb_p.clone(), serial.clone(), cmd));
            return;
        }
        if let Ok(g) = self.server_handle.lock()
            && let Some(ref srv) = *g
        {
            let msg = match cmd {
                AdbInputCmd::Tap { x, y } => DesktopCommand::RemoteInput {
                    kind: "tap".into(),
                    x: Some(x),
                    y: Some(y),
                    x2: None,
                    y2: None,
                    duration_ms: None,
                    keycode: None,
                    text: None,
                },
                AdbInputCmd::Swipe { x1, y1, x2, y2, duration_ms } => DesktopCommand::RemoteInput {
                    kind: "swipe".into(),
                    x: Some(x1),
                    y: Some(y1),
                    x2: Some(x2),
                    y2: Some(y2),
                    duration_ms: Some(duration_ms),
                    keycode: None,
                    text: None,
                },
                AdbInputCmd::KeyEvent { keycode } => DesktopCommand::RemoteInput {
                    kind: "key".into(),
                    x: None,
                    y: None,
                    x2: None,
                    y2: None,
                    duration_ms: None,
                    keycode: Some(keycode),
                    text: None,
                },
                AdbInputCmd::Text { text } => DesktopCommand::RemoteInput {
                    kind: "text".into(),
                    x: None,
                    y: None,
                    x2: None,
                    y2: None,
                    duration_ms: None,
                    keycode: None,
                    text: Some(text),
                },
                _ => {
                    // For raw TouchDown/Move/Up when using ADB + Cast simultaneously, still send via ADB if present
                    if let Ok(guard) = self.adb_target.lock()
                        && let Some((adb_p, serial)) = guard.as_ref()
                    {
                        let _ = self.input_tx.send((adb_p.clone(), serial.clone(), cmd));
                    }
                    return;
                }
            };
            srv.send_command(msg);
        }
    }
}

pub fn show_control_viewport(ctx: &egui::Context, shared: Arc<ControlWindowShared>, icon: egui::IconData) {
    let builder = ViewportBuilder::default()
        .with_title("Control screen")
        .with_inner_size([504.0, 840.0])
        .with_min_inner_size([380.0, 580.0])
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
        shared.close_and_cancel();
        return;
    }

    let _ = shared.check_timeout();
    let p = shared.palette.lock().map(|g| *g).unwrap_or_else(|_| Palette::for_mode(true, None));
    let has_adb_raw = shared.adb_target.lock().map(|g| g.is_some()).unwrap_or(false);
    let (cast_state, cast_detail) = shared.current_cast_state();
    let cast_on = cast_state.is_active_session();
    let cast_live = cast_state.is_live();
    let cast_paused = cast_state.is_paused();
    let cast_requesting = cast_state.is_requesting();
    let has_input = has_adb_raw || cast_on;
    let control_on = shared.control_enabled.load(Ordering::Relaxed);
    let live_on = if cast_on {
        cast_live
    } else {
        shared.live_enabled.load(Ordering::Relaxed)
    };
    let fps_val = shared.fps.lock().map(|g| *g).unwrap_or(0.0);
    let backend = shared.backend.lock().map(|g| g.clone()).unwrap_or_else(|_| "Cast required".into());
    if cast_requesting {
        ctx.request_repaint_after(Duration::from_millis(250));
    }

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
            {
                if let Some(frame) = slot.as_ref() {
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
                } else {
                    rs.tex = None;
                }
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
            if floating_circle_btn(ui, vol_up_r, "ctrl_vol_up", has_input, "Volume Up", p, |pt, r, col| {
                let c = r.center();
                pt.line_segment([c - egui::vec2(6.5, 0.0), c + egui::vec2(6.5, 0.0)], Stroke::new(2.0, col));
                pt.line_segment([c - egui::vec2(0.0, 6.5), c + egui::vec2(0.0, 6.5)], Stroke::new(2.0, col));
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 24 });
            }
            if floating_circle_btn(ui, vol_dn_r, "ctrl_vol_dn", has_input, "Volume Down", p, |pt, r, col| {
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
            if floating_circle_btn(ui, pwr_rect, "ctrl_power", has_input, "Power (Wake / Sleep)", p, |pt, r, col| {
                draw_power_icon(pt, r.center(), 7.5, col);
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 26 });
            }

            // --- CENTER PHONE CHASSIS ---
            let chassis_stroke_col = match cast_state {
                CastState::Live { .. } => p.success,
                CastState::Paused { .. } => p.warning,
                CastState::Requesting { .. } => p.accent,
                CastState::Error { .. } => p.danger,
                CastState::Stopped => p.border,
            };
            ui.painter().rect(
                frame_rect,
                CornerRadius::same(20),
                chassis_bg,
                Stroke::new(1.3, chassis_stroke_col),
                egui::StrokeKind::Inside,
            );

            // Top bar ("Control screen" + explicit status badge + labeled controls + Close)
            let top_h = 44.0;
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

            // Drag handle area behind left title
            let drag_rect = egui::Rect::from_min_max(top_rect.min, egui::pos2(top_rect.left() + 135.0, top_rect.bottom()));
            let drag_resp = ui.interact(drag_rect, egui::Id::unique("ctrl_win_drag"), egui::Sense::drag());
            if drag_resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            ui.painter().text(
                egui::pos2(top_rect.left() + 14.0, top_rect.center().y),
                Align2::LEFT_CENTER,
                "Control",
                egui::FontId::new(14.0, egui::FontFamily::Name("semibold".into())),
                p.text_primary,
            );

            // Status pill right next to title
            let recent_input = rs
                .last_input_debug
                .as_ref()
                .filter(|(_, t)| t.elapsed().as_secs_f32() < 0.9)
                .map(|(s, _)| s.clone());
            let (badge_col, badge_txt) = if let Some(lbl) = recent_input {
                (p.accent, lbl)
            } else {
                match &cast_state {
                    CastState::Live { .. } if fps_val >= 1.0 => (p.success, format!("Live · {fps_val:.0} fps")),
                    CastState::Live { .. } => (p.success, "Live".into()),
                    CastState::Paused { .. } => (p.warning, "Paused".into()),
                    CastState::Requesting { started_at, .. } => {
                        (p.accent, format!("Waiting… {}s", started_at.elapsed().as_secs()))
                    }
                    CastState::Error { .. } => (p.danger, "Error".into()),
                    CastState::Stopped if has_adb_raw && backend == "H.264" => {
                        if !live_on {
                            (p.warning, "Paused".into())
                        } else if fps_val >= 1.0 {
                            (p.success, format!("H.264 · {fps_val:.0} fps"))
                        } else {
                            (p.accent, "H.264".into())
                        }
                    }
                    CastState::Stopped => (p.text_secondary, "Stopped".into()),
                }
            };
            let badge_font = egui::FontId::new(11.5, egui::FontFamily::Name("semibold".into()));
            let badge_g = ui.painter().layout_no_wrap(badge_txt.clone(), badge_font, badge_col);
            let badge_w = badge_g.size().x + 22.0;
            let badge_rect = egui::Rect::from_min_size(
                egui::pos2(top_rect.left() + 74.0, top_rect.center().y - 11.5),
                egui::vec2(badge_w, 23.0),
            );
            ui.painter().rect(
                badge_rect,
                CornerRadius::same(11),
                Color32::from_rgba_unmultiplied(badge_col.r(), badge_col.g(), badge_col.b(), 30),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(badge_col.r(), badge_col.g(), badge_col.b(), 120)),
                egui::StrokeKind::Inside,
            );
            ui.painter().circle_filled(egui::pos2(badge_rect.left() + 9.0, badge_rect.center().y), 3.5, badge_col);
            ui.painter().galley(
                egui::pos2(badge_rect.left() + 16.0, badge_rect.center().y - badge_g.size().y * 0.5),
                badge_g,
                badge_col,
            );

            // Right-aligned explicit labeled controls inside top bar
            let close_r = egui::Rect::from_center_size(
                egui::pos2(top_rect.right() - 20.0, top_rect.center().y),
                egui::vec2(26.0, 26.0),
            );
            if floating_circle_btn(ui, close_r, "ctrl_close_x", true, "Close window (cancels cast)", p, |pt, r, col| {
                let c = r.center();
                pt.line_segment([c - egui::vec2(5.0, 5.0), c + egui::vec2(5.0, 5.0)], Stroke::new(1.8, col));
                pt.line_segment([c + egui::vec2(5.0, -5.0), c + egui::vec2(-5.0, 5.0)], Stroke::new(1.8, col));
            }, p.text_primary) {
                shared.close_and_cancel();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }

            let mut right_edge = close_r.left() - 6.0;
            if cast_on || cast_requesting {
                let stop_lbl = if cast_requesting { "Cancel" } else { "Stop" };
                let stop_w = if cast_requesting { 56.0 } else { 48.0 };
                let stop_r = egui::Rect::from_min_size(
                    egui::pos2(right_edge - stop_w, top_rect.center().y - 13.0),
                    egui::vec2(stop_w, 26.0),
                );
                if top_pill_btn(
                    ui,
                    stop_r,
                    "ctrl_stop_cast_top",
                    stop_lbl,
                    p.danger,
                    Color32::WHITE,
                    p.danger,
                    if cast_requesting { "Cancel pending screen cast request" } else { "Stop active screen cast" },
                ) {
                    shared.stop_screen_cast(if cast_requesting {
                        "Cast request canceled."
                    } else {
                        "Screen cast stopped."
                    });
                }
                right_edge = stop_r.left() - 6.0;
            }
            if cast_on || (has_adb_raw && backend == "H.264") {
                let pp_lbl = if live_on { "Pause" } else { "Resume" };
                let pp_w = if live_on { 50.0 } else { 60.0 };
                let pp_r = egui::Rect::from_min_size(
                    egui::pos2(right_edge - pp_w, top_rect.center().y - 13.0),
                    egui::vec2(pp_w, 26.0),
                );
                let (bg, fg, br) = if live_on {
                    (p.bg_card, p.text_primary, p.border)
                } else {
                    (p.warning, Color32::from_rgb(20, 14, 4), p.warning)
                };
                if top_pill_btn(
                    ui,
                    pp_r,
                    "ctrl_pause_cast_top",
                    pp_lbl,
                    bg,
                    fg,
                    br,
                    if live_on { "Pause screen updates" } else { "Resume live screen updates" },
                ) {
                    shared.toggle_pause();
                }
                right_edge = pp_r.left() - 6.0;
            }
            // One-click Phone Screenshot -> PC (#17)
            let shot_r = egui::Rect::from_min_size(
                egui::pos2(right_edge - 48.0, top_rect.center().y - 13.0),
                egui::vec2(48.0, 26.0),
            );
            if top_pill_btn(
                ui,
                shot_r,
                "ctrl_take_screenshot",
                "Shot",
                p.bg_card,
                p.text_primary,
                p.border,
                "Capture phone screenshot to PC & clipboard (Ctrl+Shift+S)",
            ) {
                match shared.request_screenshot() {
                    Ok(()) => {
                        rs.last_input_debug = Some(("Shot requested".into(), Instant::now()));
                    }
                    Err(err) => {
                        rs.last_input_debug = Some((err, Instant::now()));
                    }
                }
            }

            // Live phone screen canvas (floating bottom bar + Remote Write bar overlay cleanly)
            let nav_reserve = if has_input && control_on { 96.0 } else { 56.0 };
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

                if has_input && control_on && !cast_paused {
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
                                if !cast_on || has_adb_raw {
                                    shared.send_input(AdbInputCmd::TouchDown { x, y });
                                }
                                rs.drag_start = Some(pos);
                                rs.drag_start_at = Some(Instant::now());
                                rs.drag_curr = Some(pos);
                                rs.last_move_sent = Some((pos, Instant::now()));
                            }
                        } else if let Some(p0) = rs.drag_start.take() {
                            let held_ms = rs.drag_start_at.take().map(|t| t.elapsed().as_millis() as u32).unwrap_or(100);
                            let (x1, y1) = to_phone(p0);
                            let (x, y) = to_phone(pos);
                            if cast_on && !has_adb_raw {
                                if p0.distance(pos) < 14.0 {
                                    shared.send_input(AdbInputCmd::Tap { x, y });
                                } else {
                                    shared.send_input(AdbInputCmd::Swipe {
                                        x1,
                                        y1,
                                        x2: x,
                                        y2: y,
                                        duration_ms: held_ms.clamp(80, 1200),
                                    });
                                }
                            } else {
                                shared.send_input(AdbInputCmd::TouchUp { x, y });
                            }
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
                if cast_paused {
                    let banner_r = egui::Rect::from_center_size(
                        disp_rect.center(),
                        egui::vec2((disp_rect.width() - 28.0).clamp(180.0, 290.0), 116.0),
                    );
                    ui.painter().rect(
                        banner_r,
                        CornerRadius::same(14),
                        Color32::from_rgba_unmultiplied(16, 16, 20, 232),
                        Stroke::new(1.2, p.warning),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        banner_r.center() - egui::vec2(0.0, 24.0),
                        Align2::CENTER_CENTER,
                        "Cast paused",
                        egui::FontId::new(16.0, egui::FontFamily::Name("heading".into())),
                        p.warning,
                    );
                    ui.painter().text(
                        banner_r.center() - egui::vec2(0.0, 3.0),
                        Align2::CENTER_CENTER,
                        "Frames frozen — remote input paused",
                        egui::FontId::proportional(11.5),
                        p.text_secondary,
                    );
                    let res_r = egui::Rect::from_center_size(banner_r.center() + egui::vec2(-52.0, 28.0), egui::vec2(92.0, 30.0));
                    if top_pill_btn(ui, res_r, "ctrl_resume_overlay", "Resume", p.accent, p.text_on_accent, p.accent, "Resume live cast") {
                        shared.toggle_pause();
                    }
                    let stp_r = egui::Rect::from_center_size(banner_r.center() + egui::vec2(52.0, 28.0), egui::vec2(92.0, 30.0));
                    if top_pill_btn(ui, stp_r, "ctrl_stop_overlay", "Stop cast", p.danger, Color32::WHITE, p.danger, "Stop active screen cast") {
                        shared.stop_screen_cast("Screen cast stopped.");
                    }
                }
            } else {
                let (state_col, state_title, state_sub, primary_lbl, is_cancel_action) = match &cast_state {
                    CastState::Requesting { started_at, .. } => {
                        let secs = started_at.elapsed().as_secs();
                        let remain = CAST_REQUEST_TIMEOUT.as_secs().saturating_sub(secs);
                        (
                            p.accent,
                            "Waiting for phone approval…".to_string(),
                            format!("Tap 'Allow screen cast to PC?' on your phone ({remain}s left)"),
                            "Cancel request",
                            true,
                        )
                    }
                    CastState::Live { .. } => (
                        p.success,
                        "Connected — waiting for first frame…".to_string(),
                        "Keep your phone screen awake to receive frames.".to_string(),
                        "Stop cast",
                        true,
                    ),
                    CastState::Paused { .. } => (
                        p.warning,
                        "Cast paused".to_string(),
                        "Tap Resume in the top bar or stop the session.".to_string(),
                        "Stop cast",
                        true,
                    ),
                    CastState::Error { message } => (
                        p.danger,
                        "Screen cast unavailable".to_string(),
                        message.clone(),
                        "Retry cast",
                        false,
                    ),
                    CastState::Stopped => (
                        p.text_primary,
                        "Wireless Screen Cast".to_string(),
                        if has_adb_raw && backend == "Cast required" {
                            "ADB H.264 is blocked on this phone ROM.\nUse encrypted MediaProjection cast instead.".to_string()
                        } else if !cast_detail.is_empty() && cast_detail != "Ready to request screen cast from your phone." {
                            cast_detail.clone()
                        } else {
                            "High-FPS cast over encrypted TLS (no USB needed).".to_string()
                        },
                        "Ask phone to cast",
                        false,
                    ),
                };

                // Status indicator dot
                ui.painter().circle_filled(screen_bounds.center() - egui::vec2(0.0, 56.0), 8.0, state_col);
                if cast_requesting {
                    let pulse = (ctx.input(|i| i.time) * 3.5).sin().abs() as f32;
                    ui.painter().circle_stroke(
                        screen_bounds.center() - egui::vec2(0.0, 56.0),
                        11.0 + pulse * 8.0,
                        Stroke::new(1.5, Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), (180.0 * (1.0 - pulse)) as u8)),
                    );
                }

                ui.painter().text(
                    screen_bounds.center() - egui::vec2(0.0, 26.0),
                    Align2::CENTER_CENTER,
                    state_title,
                    egui::FontId::new(16.5, egui::FontFamily::Name("heading".into())),
                    if matches!(cast_state, CastState::Error { .. }) { p.danger } else { p.text_primary },
                );
                let sub_galley = ui.painter().layout(
                    state_sub,
                    egui::FontId::proportional(12.5),
                    p.text_secondary,
                    (screen_bounds.width() - 40.0).max(180.0),
                );
                ui.painter().galley(
                    egui::pos2(screen_bounds.center().x - sub_galley.size().x * 0.5, screen_bounds.center().y - 4.0),
                    sub_galley,
                    p.text_secondary,
                );
                let btn_rect = egui::Rect::from_center_size(
                    screen_bounds.center() + egui::vec2(0.0, 56.0),
                    egui::vec2(186.0, 36.0),
                );
                let (btn_bg, btn_fg) = if is_cancel_action {
                    (p.danger, Color32::WHITE)
                } else {
                    (p.accent, p.text_on_accent)
                };
                if top_pill_btn(
                    ui,
                    btn_rect,
                    "ctrl_primary_cast_btn",
                    primary_lbl,
                    btn_bg,
                    btn_fg,
                    btn_bg,
                    primary_lbl,
                ) {
                    if is_cancel_action {
                        shared.stop_screen_cast(if cast_requesting {
                            "Cast request canceled."
                        } else {
                            "Screen cast stopped."
                        });
                    } else {
                        let _ = shared.request_screen_cast();
                    }
                }
            }

            // --- SEND TEXT AS PHONE NOTIFICATION BAR ---
            if has_input && control_on {
                let bar_w = (frame_rect.width() - 28.0).clamp(240.0, 440.0);
                let bar_rect = egui::Rect::from_center_size(
                    egui::pos2(frame_rect.center().x, frame_rect.bottom() - 74.0),
                    egui::vec2(bar_w, 34.0),
                );
                ui.painter().rect(
                    bar_rect,
                    CornerRadius::same(10),
                    float_bg,
                    Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
                let inner = bar_rect.shrink2(egui::vec2(8.0, 3.0));
                let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                bar_ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let edit_w = (ui.available_width() - 60.0).max(100.0);
                    let resp = ui.add_sized(
                        egui::vec2(edit_w, 26.0),
                        egui::TextEdit::singleline(&mut rs.remote_text_draft)
                            .hint_text("Send text as phone notification…")
                            .frame(egui::Frame::NONE)
                            .text_color(p.text_primary)
                            .align(Align2::LEFT_CENTER),
                    );
                    let enter_pressed = resp.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
                    let send_clicked = ui
                        .add(
                            egui::Button::new(egui::RichText::new("Send").size(12.0).strong().color(p.text_on_accent))
                                .fill(p.accent)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(7))
                                .min_size(egui::vec2(52.0, 26.0)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Send this text to your phone as a notification (tap on phone to copy)")
                        .clicked();
                    if (enter_pressed || send_clicked) && !rs.remote_text_draft.trim().is_empty() {
                        let txt = std::mem::take(&mut rs.remote_text_draft);
                        match shared.send_notification(txt) {
                            Ok(()) => {
                                rs.last_input_debug = Some(("Notification sent".into(), Instant::now()));
                            }
                            Err(e) => {
                                rs.last_input_debug = Some((e, Instant::now()));
                            }
                        }
                        if enter_pressed {
                            resp.request_focus();
                        }
                    }
                });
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
            if floating_circle_btn(ui, recents_r, "ctrl_recents", has_input, "Recents (App switcher)", p, |pt, r, col| {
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
            if floating_circle_btn(ui, home_r, "ctrl_home", has_input, "Home", p, |pt, r, col| {
                pt.circle_stroke(r.center(), 7.5, Stroke::new(2.0, col));
            }, fg_icon) {
                shared.send_input(AdbInputCmd::KeyEvent { keycode: 3 });
            }
            // ◁ Back
            if floating_circle_btn(ui, back_r, "ctrl_back", has_input, "Back (Esc)", p, |pt, r, col| {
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
        });
}

#[allow(clippy::too_many_arguments)]
fn top_pill_btn(
    ui: &mut Ui,
    rect: egui::Rect,
    id: &str,
    label: &str,
    bg: Color32,
    fg: Color32,
    border: Color32,
    tooltip: &str,
) -> bool {
    let resp = ui.interact(rect, egui::Id::unique(id), egui::Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tooltip));
    let fill = if resp.hovered() {
        Color32::from_rgb(
            bg.r().saturating_add(16),
            bg.g().saturating_add(16),
            bg.b().saturating_add(16),
        )
    } else {
        bg
    };
    ui.painter().rect(rect, CornerRadius::same(8), fill, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        egui::FontId::new(11.5, egui::FontFamily::Name("semibold".into())),
        fg,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip).clicked()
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
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tooltip));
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

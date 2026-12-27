use crate::platform::hidden_command;
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

static BROKEN_H264_SERIALS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn broken_h264_set() -> &'static Mutex<HashSet<String>> {
    BROKEN_H264_SERIALS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn should_skip_screenrecord(adb_path: &str, serial: &str) -> bool {
    if let Ok(set) = broken_h264_set().lock()
        && set.contains(serial)
    {
        return true;
    }
    // ColorOS 16+ (Oppo/OnePlus/Realme Android 16) blocks /system/bin/screenrecord under shell SELinux,
    // hanging indefinitely on hwservicemanager.ready and leaving unkillable zombie processes.
    if let Some(oplus) = run_shell(adb_path, serial, &["getprop", "ro.build.version.oplusrom"]) {
        let trimmed = oplus.trim();
        let digits: String = trimmed.trim_start_matches(['V', 'v']).chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(major) = digits.parse::<u32>()
            && major >= 16
        {
            if let Ok(mut set) = broken_h264_set().lock() {
                set.insert(serial.to_string());
            }
            return true;
        }
    }
    false
}

pub struct AdbDeviceSnapshot {
    pub serial: String,
    pub model: String,
    pub android_version: String,
    pub battery_percent: u8,
    pub charging: bool,
    #[allow(dead_code)]
    pub packages: Vec<String>,
}

#[derive(Clone)]
pub struct PhoneScreenFrame {
    pub phone_w: u32,
    pub phone_h: u32,
    pub preview_w: u32,
    pub preview_h: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum AdbInputCmd {
    #[allow(dead_code)]
    Tap { x: i32, y: i32 },
    TouchDown { x: i32, y: i32 },
    TouchMove { x: i32, y: i32 },
    TouchUp { x: i32, y: i32 },
    Swipe { x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u32 },
    KeyEvent { keycode: i32 },
    Text { text: String },
}

pub fn find_adb() -> Option<String> {
    if let Ok(out) = hidden_command("where").arg("adb").output() {
        if out.status.success() {
            if let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let p = line.trim();
                if !p.is_empty() {
                    return Some(p.to_string());
                }
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Android").join("Sdk").join("platform-tools").join("adb.exe");
        if p.exists() {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}

pub fn find_ffmpeg() -> Option<String> {
    if let Ok(out) = hidden_command("where").arg("ffmpeg").output() {
        if out.status.success() {
            if let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let p = line.trim();
                if !p.is_empty() {
                    return Some(p.to_string());
                }
            }
        }
    }
    None
}

pub fn list_devices(adb_path: &str) -> Vec<String> {
    let Ok(out) = hidden_command(adb_path).arg("devices").output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?;
            let status = parts.next()?;
            if status == "device" {
                Some(serial.to_string())
            } else {
                None
            }
        })
        .collect()
}

pub fn inspect_device(adb_path: &str, serial: &str) -> Option<AdbDeviceSnapshot> {
    let model = run_shell(adb_path, serial, &["getprop", "ro.product.model"])
        .unwrap_or_else(|| "Android Device".into());
    let android_ver = run_shell(adb_path, serial, &["getprop", "ro.build.version.release"])
        .unwrap_or_else(|| "Unknown".into());
    let battery_raw = run_shell(adb_path, serial, &["dumpsys", "battery"]).unwrap_or_default();
    let mut battery_percent = 100u8;
    let mut charging = false;
    for line in battery_raw.lines() {
        let l = line.trim();
        if let Some(v) = l.strip_prefix("level:") {
            if let Ok(n) = v.trim().parse::<u8>() {
                battery_percent = n.min(100);
            }
        }
        if l.starts_with("AC powered: true")
            || l.starts_with("USB powered: true")
            || l.starts_with("Wireless powered: true")
        {
            charging = true;
        }
    }
    let pkg_raw = run_shell(adb_path, serial, &["pm", "list", "packages", "-3"]).unwrap_or_default();
    let packages: Vec<String> = pkg_raw
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:").map(|s| s.to_string()))
        .take(40)
        .collect();

    Some(AdbDeviceSnapshot {
        serial: serial.to_string(),
        model: model.trim().to_string(),
        android_version: format!("Android {}", android_ver.trim()),
        battery_percent,
        charging,
        packages,
    })
}

pub fn query_screen_size(adb_path: &str, serial: &str) -> Option<(u32, u32)> {
    let out = run_shell(adb_path, serial, &["wm", "size"])?;
    let mut physical = None;
    let mut override_sz = None;
    for line in out.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Override size:") {
            override_sz = parse_wh(rest.trim());
        } else if let Some(rest) = trimmed.strip_prefix("Physical size:") {
            physical = parse_wh(rest.trim());
        }
    }
    override_sz.or(physical)
}

fn parse_wh(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    let w = w.trim().parse::<u32>().ok()?;
    let h = h.trim().parse::<u32>().ok()?;
    if w > 0 && h > 0 { Some((w, h)) } else { None }
}

/// Computes encoder dimensions divisible by 16 (required by Android AVC codecs like c2.android.avc.encoder)
/// and even output preview dimensions preserving exact display aspect ratio.
fn stream_dimensions(phone_w: u32, phone_h: u32) -> (u32, u32, u32, u32) {
    let target_enc_w = 544.0_f32;
    let ar = (phone_h as f32 / phone_w.max(1) as f32).clamp(0.4, 3.0);
    let round16 = |v: f32| -> u32 { (((v / 16.0).round() as u32).max(16 / 16)) * 16 };
    let enc_w = round16(target_enc_w).clamp(320, 720);
    let enc_h = round16(enc_w as f32 * ar).clamp(320, 1440);

    let out_w = 368u32;
    let out_h = (((out_w as f32 * (enc_h as f32 / enc_w as f32)) / 2.0).round() as u32 * 2).max(240);
    (enc_w, enc_h, out_w, out_h)
}

/// Live H.264 stream handle (`adb exec-out screenrecord --output-format=h264` -> `ffmpeg` RGBA pipe)
/// delivering 30-60 fps motion updates with an instant initial `screencap` frame and automatic
/// `screencap` fallback if `ffmpeg` is not installed.
pub struct LiveScreenStream {
    stop: Arc<AtomicBool>,
    children: Arc<Mutex<Vec<Child>>>,
}

impl LiveScreenStream {
    pub fn start(
        adb_path: String,
        serial: String,
        latest_frame: Arc<Mutex<Option<PhoneScreenFrame>>>,
        frame_seq: Arc<AtomicU64>,
        fps_out: Arc<Mutex<f32>>,
        backend_out: Arc<Mutex<String>>,
        ctx: egui::Context,
        viewport_id: egui::ViewportId,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let children: Arc<Mutex<Vec<Child>>> = Arc::new(Mutex::new(Vec::new()));

        let stop_c = stop.clone();
        let children_c = children.clone();
        std::thread::spawn(move || {
            // Grab one fast initial frame so the window shows the phone immediately while H.264 warms up.
            if let Ok(first) = capture_screen_fast(&adb_path, &serial) {
                if stop_c.load(Ordering::Relaxed) {
                    return;
                }
                if let Ok(mut slot) = latest_frame.lock() {
                    *slot = Some(first);
                }
                frame_seq.fetch_add(1, Ordering::Release);
                ctx.request_repaint_of(viewport_id);
            }

            let Some(ffmpeg_path) = find_ffmpeg() else {
                if let Ok(mut b) = backend_out.lock() {
                    *b = "PNG".into();
                }
                run_screencap_loop(&adb_path, &serial, &stop_c, &latest_frame, &frame_seq, &fps_out, &ctx, viewport_id);
                return;
            };

            if should_skip_screenrecord(&adb_path, &serial) {
                if let Ok(mut b) = backend_out.lock() {
                    *b = "PNG".into();
                }
                run_screencap_loop(&adb_path, &serial, &stop_c, &latest_frame, &frame_seq, &fps_out, &ctx, viewport_id);
                return;
            }

            if let Ok(mut b) = backend_out.lock() {
                *b = "H.264".into();
            }

            let mut consecutive_empty = 0u32;
            while !stop_c.load(Ordering::Relaxed) {
                let (phone_w, phone_h) = query_screen_size(&adb_path, &serial).unwrap_or((1080, 2400));
                let (enc_w, enc_h, out_w, out_h) = stream_dimensions(phone_w, phone_h);
                let size_arg = format!("{enc_w}x{enc_h}");
                let scale_arg = format!("scale={out_w}:{out_h}:flags=fast_bilinear");

                let mut sr_cmd = hidden_command(&adb_path);
                sr_cmd
                    .args([
                        "-s",
                        &serial,
                        "exec-out",
                        "screenrecord",
                        "--output-format=h264",
                        "--time-limit=180",
                        "--size",
                        &size_arg,
                        "--bit-rate=2000000",
                        "-",
                    ])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());

                let Ok(mut sr_child) = sr_cmd.spawn() else {
                    break;
                };
                let Some(sr_stdout) = sr_child.stdout.take() else {
                    let _ = sr_child.kill();
                    let _ = sr_child.wait();
                    break;
                };

                let mut ff_cmd = hidden_command(&ffmpeg_path);
                ff_cmd
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-threads",
                        "1",
                        "-probesize",
                        "65536",
                        "-analyzeduration",
                        "0",
                        "-f",
                        "h264",
                        "-i",
                        "pipe:0",
                        "-fps_mode",
                        "passthrough",
                        "-vf",
                        &scale_arg,
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "rgba",
                        "pipe:1",
                    ])
                    .stdin(Stdio::from(sr_stdout))
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());

                let Ok(mut ff_child) = ff_cmd.spawn() else {
                    let _ = sr_child.kill();
                    let _ = sr_child.wait();
                    break;
                };
                let Some(mut ff_stdout) = ff_child.stdout.take() else {
                    let _ = ff_child.kill();
                    let _ = sr_child.kill();
                    break;
                };

                if let Ok(mut vec) = children_c.lock() {
                    vec.clear();
                    vec.push(sr_child);
                    vec.push(ff_child);
                }

                // First-frame watchdog: never hang forever if OEM screenrecord emits 0 bytes.
                let frame_bytes = (out_w as usize) * (out_h as usize) * 4;
                let (first_tx, first_rx) = mpsc::channel::<Option<(Vec<u8>, std::process::ChildStdout)>>();
                let mut first_buf = vec![0u8; frame_bytes];
                std::thread::spawn(move || {
                    if ff_stdout.read_exact(&mut first_buf).is_ok() {
                        let _ = first_tx.send(Some((first_buf, ff_stdout)));
                    } else {
                        let _ = first_tx.send(None);
                    }
                });

                let Ok(Some((mut frame_buf, mut ff_stdout))) = first_rx.recv_timeout(Duration::from_millis(2500)) else {
                    kill_children(&children_c);
                    consecutive_empty += 1;
                    if consecutive_empty >= 1 {
                        if let Ok(mut set) = broken_h264_set().lock() {
                            set.insert(serial.clone());
                        }
                        if let Ok(mut b) = backend_out.lock() {
                            *b = "PNG".into();
                        }
                        run_screencap_loop(&adb_path, &serial, &stop_c, &latest_frame, &frame_seq, &fps_out, &ctx, viewport_id);
                        return;
                    }
                    continue;
                };

                consecutive_empty = 0;
                let mut spare_buf = vec![0u8; frame_bytes];
                let mut times: VecDeque<Instant> = VecDeque::with_capacity(90);
                let mut have_pending_first = true;

                while !stop_c.load(Ordering::Relaxed) {
                    if !have_pending_first && ff_stdout.read_exact(&mut frame_buf).is_err() {
                        break;
                    }
                    have_pending_first = false;
                    let now = Instant::now();
                    times.push_back(now);
                    while let Some(&front) = times.front() {
                        if now.duration_since(front) > Duration::from_secs(1) {
                            times.pop_front();
                        } else {
                            break;
                        }
                    }
                    if let Ok(mut fps) = fps_out.lock() {
                        *fps = times.len() as f32;
                    }
                    // Zero-allocation buffer swap with latest_frame slot!
                    if let Ok(mut slot) = latest_frame.lock() {
                        let recycled = slot.take().map(|f| f.rgba).filter(|v| v.len() == frame_bytes);
                        let next_in = std::mem::replace(&mut frame_buf, recycled.unwrap_or_else(|| std::mem::take(&mut spare_buf)));
                        *slot = Some(PhoneScreenFrame {
                            phone_w,
                            phone_h,
                            preview_w: out_w,
                            preview_h: out_h,
                            rgba: next_in,
                        });
                    }
                    if frame_buf.len() != frame_bytes {
                        frame_buf.resize(frame_bytes, 0);
                    }
                    frame_seq.fetch_add(1, Ordering::Release);
                    ctx.request_repaint_of(viewport_id);
                }

                kill_children(&children_c);
                if !stop_c.load(Ordering::Relaxed) {
                    // Brief pause before restarting stream (e.g., Android 180s cap or rotation)
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        });

        Self { stop, children }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        kill_children(&self.children);
    }
}

impl Drop for LiveScreenStream {
    fn drop(&mut self) {
        self.stop();
    }
}

fn kill_children(children: &Arc<Mutex<Vec<Child>>>) {
    if let Ok(mut vec) = children.lock() {
        for mut ch in vec.drain(..) {
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }
}

fn run_screencap_loop(
    adb_path: &str,
    serial: &str,
    stop: &Arc<AtomicBool>,
    latest_frame: &Arc<Mutex<Option<PhoneScreenFrame>>>,
    frame_seq: &Arc<AtomicU64>,
    fps_out: &Arc<Mutex<f32>>,
    ctx: &egui::Context,
    viewport_id: egui::ViewportId,
) {
    let mut last = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if let Ok(frame) = capture_screen_fast(adb_path, serial) {
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32();
            last = now;
            if dt > 0.01 && let Ok(mut f) = fps_out.lock() {
                *f = 1.0 / dt;
            }
            if let Ok(mut slot) = latest_frame.lock() {
                *slot = Some(frame);
            }
            frame_seq.fetch_add(1, Ordering::Release);
            ctx.request_repaint_of(viewport_id);
        } else {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

/// Fast single-frame capture preferring compressed `screencap -p` (~265 KB, ~380 ms on
/// high-res phones vs ~14 MB / ~1400 ms raw), with raw uncompressed fallback.
pub fn capture_screen_fast(adb_path: &str, serial: &str) -> Result<PhoneScreenFrame, String> {
    if let Ok(frame) = capture_screen_png(adb_path, serial) {
        return Ok(frame);
    }
    if let Ok(out) = hidden_command(adb_path)
        .args(["-s", serial, "exec-out", "screencap"])
        .output()
        && out.status.success()
        && out.stdout.len() >= 16
        && let Some(frame) = decode_raw_screencap(&out.stdout, 432, 960)
    {
        return Ok(frame);
    }
    Err("ADB screencap returned empty output.".into())
}

fn decode_raw_screencap(buf: &[u8], max_w: u32, max_h: u32) -> Option<PhoneScreenFrame> {
    let w = u32::from_le_bytes(buf[0..4].try_into().ok()?);
    let h = u32::from_le_bytes(buf[4..8].try_into().ok()?);
    let fmt = u32::from_le_bytes(buf[8..12].try_into().ok()?);
    if fmt != 1 || w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let pixel_bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let header_len = if buf.len() == pixel_bytes + 16 {
        16
    } else if buf.len() == pixel_bytes + 12 {
        12
    } else {
        return None;
    };
    let src = &buf[header_len..];
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let pw = ((w as f32 * scale).round() as u32).max(1);
    let ph = ((h as f32 * scale).round() as u32).max(1);

    let mut rgba = Vec::with_capacity((pw as usize) * (ph as usize) * 4);
    for dy in 0..ph {
        let sy = ((dy as u64 * h as u64) / ph as u64).min((h - 1) as u64) as usize;
        let row_off = sy * (w as usize) * 4;
        for dx in 0..pw {
            let sx = ((dx as u64 * w as u64) / pw as u64).min((w - 1) as u64) as usize;
            let off = row_off + sx * 4;
            rgba.push(src[off]);
            rgba.push(src[off + 1]);
            rgba.push(src[off + 2]);
            rgba.push(255);
        }
    }
    Some(PhoneScreenFrame {
        phone_w: w,
        phone_h: h,
        preview_w: pw,
        preview_h: ph,
        rgba,
    })
}

fn capture_screen_png(adb_path: &str, serial: &str) -> Result<PhoneScreenFrame, String> {
    let out = hidden_command(adb_path)
        .args(["-s", serial, "exec-out", "screencap", "-p"])
        .output()
        .map_err(|e| format!("ADB screencap failed: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("ADB screencap returned empty output.".into());
    }
    let img = image::load_from_memory(&out.stdout)
        .map_err(|e| format!("Failed to decode screencap PNG: {e}"))?;
    let phone_w = img.width();
    let phone_h = img.height();
    let resized = img.thumbnail(432, 960).to_rgba8();
    let (preview_w, preview_h) = resized.dimensions();
    Ok(PhoneScreenFrame {
        phone_w,
        phone_h,
        preview_w,
        preview_h,
        rgba: resized.into_raw(),
    })
}

/// Persistent FIFO `adb shell` input worker with smart coalescing for TouchMove and scroll Swipes
/// so gestures stay 1:1 live with zero backlog lag.
pub fn spawn_input_worker() -> mpsc::Sender<(String, String, AdbInputCmd)> {
    let (tx, rx) = mpsc::channel::<(String, String, AdbInputCmd)>();
    std::thread::spawn(move || {
        let mut session: Option<(String, String, Child, std::process::ChildStdin)> = None;
        let mut pending: VecDeque<(String, String, AdbInputCmd)> = VecDeque::new();
        loop {
            let item = if let Some(p) = pending.pop_front() {
                p
            } else {
                match rx.recv() {
                    Ok(v) => v,
                    Err(_) => break,
                }
            };
            // Coalesce stale TouchMove / Swipe events already waiting behind the last command.
            let (mut adb_path, mut serial, mut cmd) = item;
            if matches!(cmd, AdbInputCmd::TouchMove { .. } | AdbInputCmd::Swipe { .. }) {
                let is_move = matches!(cmd, AdbInputCmd::TouchMove { .. });
                for next in rx.try_iter() {
                    let same_kind = (is_move && matches!(next.2, AdbInputCmd::TouchMove { .. }))
                        || (!is_move && matches!(next.2, AdbInputCmd::Swipe { .. }));
                    if same_kind && next.0 == adb_path && next.1 == serial {
                        cmd = next.2;
                    } else {
                        pending.push_back(next);
                        break;
                    }
                }
                let _ = (&mut adb_path, &mut serial);
            }

            let line = match cmd {
                AdbInputCmd::Tap { x, y } => format!("input tap {} {}\n", x.max(0), y.max(0)),
                AdbInputCmd::TouchDown { x, y } => {
                    format!("input motionevent DOWN {} {}\n", x.max(0), y.max(0))
                }
                AdbInputCmd::TouchMove { x, y } => {
                    format!("input motionevent MOVE {} {}\n", x.max(0), y.max(0))
                }
                AdbInputCmd::TouchUp { x, y } => {
                    format!("input motionevent UP {} {}\n", x.max(0), y.max(0))
                }
                AdbInputCmd::Swipe { x1, y1, x2, y2, duration_ms } => {
                    format!(
                        "input swipe {} {} {} {} {}\n",
                        x1.max(0),
                        y1.max(0),
                        x2.max(0),
                        y2.max(0),
                        duration_ms.clamp(60, 450)
                    )
                }
                AdbInputCmd::KeyEvent { keycode } => format!("input keyevent {keycode}\n"),
                AdbInputCmd::Text { text } => {
                    let Some(escaped) = escape_adb_text(&text) else {
                        continue;
                    };
                    format!("input text {escaped}\n")
                }
            };

            let need_respawn = match session.as_mut() {
                None => true,
                Some((p, s, ch, _)) => {
                    p != &adb_path || s != &serial || ch.try_wait().ok().flatten().is_some()
                }
            };
            if need_respawn {
                if let Some((_, _, mut old, old_in)) = session.take() {
                    drop(old_in);
                    let _ = old.kill();
                    let _ = old.wait();
                }
                if let Ok(mut ch) = hidden_command(&adb_path)
                    .args(["-s", &serial, "shell"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
                    && let Some(stdin) = ch.stdin.take()
                {
                    if let Some(stderr) = ch.stderr.take() {
                        std::thread::spawn(move || {
                            let reader = BufReader::new(stderr);
                            for line in reader.lines().map_while(Result::ok) {
                                if line.contains("SecurityException")
                                    || line.contains("INJECT_EVENTS")
                                    || line.contains("Permission denied")
                                {
                                    eprintln!("[RustLink input blocked] {line}");
                                }
                            }
                        });
                    }
                    session = Some((adb_path.clone(), serial.clone(), ch, stdin));
                }
            }

            let wrote_ok = if let Some((_, _, _, ref mut stdin)) = session {
                stdin.write_all(line.as_bytes()).is_ok() && stdin.flush().is_ok()
            } else {
                false
            };
            if !wrote_ok {
                if let Some((_, _, mut old, old_in)) = session.take() {
                    drop(old_in);
                    let _ = old.kill();
                    let _ = old.wait();
                }
                // One-shot retry in case the shell session exited cleanly
                if let Ok(mut ch) = hidden_command(&adb_path)
                    .args(["-s", &serial, "shell"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    && let Some(mut stdin) = ch.stdin.take()
                    && stdin.write_all(line.as_bytes()).is_ok()
                    && stdin.flush().is_ok()
                {
                    session = Some((adb_path, serial, ch, stdin));
                }
            }
        }
        if let Some((_, _, mut old, old_in)) = session.take() {
            drop(old_in);
            let _ = old.kill();
            let _ = old.wait();
        }
    });
    tx
}

pub fn escape_adb_text(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len() * 2);
    for ch in raw.chars() {
        if !ch.is_ascii() || ch.is_ascii_control() {
            continue;
        }
        match ch {
            ' ' => out.push_str("%s"),
            '\\' | '\'' | '"' | '`' | '$' | '&' | '|' | ';' | '(' | ')' | '<' | '>' | '*' | '?' | '[' | ']' | '{' | '}' | '!' | '#' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn launch_app(adb_path: &str, serial: &str, package: &str) -> Result<(), String> {
    let status = hidden_command(adb_path)
        .args([
            "-s",
            serial,
            "shell",
            "monkey",
            "-p",
            package,
            "-c",
            "android.intent.category.LAUNCHER",
            "1",
        ])
        .status()
        .map_err(|e| format!("ADB launch failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("Failed to launch {package}"))
    }
}

pub fn dial_number(adb_path: &str, serial: &str, number: &str) -> Result<(), String> {
    let uri = format!("tel:{number}");
    let status = hidden_command(adb_path)
        .args(["-s", serial, "shell", "am", "start", "-a", "android.intent.action.CALL", "-d", &uri])
        .status()
        .map_err(|e| format!("ADB call failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("Failed to place call on Android device.".into())
    }
}

fn run_shell(adb_path: &str, serial: &str, args: &[&str]) -> Option<String> {
    let mut cmd = hidden_command(adb_path);
    cmd.args(["-s", serial, "shell"]);
    cmd.args(args);
    let out = cmd.output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

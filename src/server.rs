use crate::crypto::{constant_time_eq_str, random_token_hex, sha256_hex};
use crate::db::EncryptedDb;
use crate::network::HostEndpoints;
use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, DefaultBodyLimit, Multipart, Path as AxumPath, Query, Request, State,
    },
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Duration, Local};
use futures_util::{SinkExt, StreamExt};
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ConnBuilder;
use hyper_util::service::TowerToHyperService;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc};
use tokio_rustls::TlsAcceptor;
use uuid::Uuid;

const MOBILE_HTML: &str = include_str!("mobile_page.html");
const MAX_UPLOAD_BYTES: usize = 500 * 1024 * 1024;
const MAX_FAILED_PAIR_ATTEMPTS: usize = 5;
const RATE_WINDOW_SECS: i64 = 60;
const PIN_TTL_SECS: i64 = 300; // 5 minutes

#[derive(Debug, Clone, Deserialize)]
pub struct SyncMessageItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sender: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub timestamp_ms: i64,
    #[serde(default)]
    pub from_me: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncThreadItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub phone_number: String,
    #[serde(default)]
    pub unread_count: u32,
    #[serde(default)]
    pub messages: Vec<SyncMessageItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncContactItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncCallItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub timestamp_ms: i64,
    #[serde(default)]
    pub duration_secs: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncAppItem {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub package_name: String,
    #[serde(default)]
    pub icon_b64: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ServerEvent {
    DevicePaired {
        device_id: String,
        token: String,
        name: String,
        model: String,
        os_version: String,
        battery_percent: u8,
        charging: bool,
    },
    WsConnectionChanged {
        device_id: String,
        connected: bool,
    },
    StatusUpdate {
        device_id: String,
        battery_percent: u8,
        charging: bool,
        wifi_connected: bool,
        bluetooth_ready: Option<bool>,
    },
    IncomingMessage {
        sender: String,
        body: String,
    },
    SyncMessages {
        threads: Vec<SyncThreadItem>,
    },
    SyncContacts {
        contacts: Vec<SyncContactItem>,
        append: bool,
    },
    SyncCalls {
        calls: Vec<SyncCallItem>,
    },
    SyncApps {
        apps: Vec<SyncAppItem>,
        append: bool,
    },
    PhotoPreviewReceived {
        filename: String,
        size_bytes: u64,
        saved_path: String,
        taken_at_ms: i64,
    },
    IncomingNotification {
        app_name: String,
        title: String,
        body: String,
    },
    RingPc {
        device_name: String,
    },
    PcControl {
        action: String,
    },
    IncomingClipboard {
        text: String,
        ts_ms: i64,
    },
    IncomingCallEvent {
        name: String,
        number: String,
        direction: String,
        duration_secs: u32,
    },
    CallStateUpdate {
        state: String,
        number: String,
        reason: String,
    },
    IncomingBrowserUrl {
        title: String,
        url: String,
        device_name: String,
    },
    AudioUpdate {
        active: bool,
        playing: bool,
        source_app: String,
        title: String,
        artist: String,
        position_ms: u64,
        duration_ms: u64,
        playback_speed: f32,
    },
    FileReceived {
        transfer_id: Option<String>,
        filename: String,
        size_bytes: u64,
        saved_path: String,
        sha256: String,
        is_image: bool,
    },
    TransferProgress {
        id: String,
        filename: String,
        total_bytes: u64,
        bytes_done: u64,
        speed_bps: u64,
        outgoing: bool,
        status: String,
    },
    TransferCanceled {
        id: String,
    },
    FileDownloadedByPhone {
        id: String,
        filename: String,
    },
    ServerReady {
        port: u16,
    },
    ServerError {
        message: String,
    },
    BluetoothStatus {
        active: bool,
        detail: String,
    },
    ScreenCastStatus {
        kind: CastEventKind,
        request_id: String,
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastEventKind {
    Live,
    Stopped,
    Error,
    Denied,
    IgnoredLate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastState {
    Stopped,
    Requesting {
        request_id: String,
        started_at: std::time::Instant,
    },
    Live {
        request_id: String,
        session_id: u64,
    },
    Paused {
        request_id: String,
        session_id: u64,
    },
    Error {
        message: String,
    },
}

impl CastState {
    pub fn is_live(&self) -> bool {
        matches!(self, CastState::Live { .. })
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, CastState::Paused { .. })
    }

    pub fn is_active_session(&self) -> bool {
        matches!(self, CastState::Live { .. } | CastState::Paused { .. })
    }

    pub fn is_requesting(&self) -> bool {
        matches!(self, CastState::Requesting { .. })
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            CastState::Requesting { request_id, .. }
            | CastState::Live { request_id, .. }
            | CastState::Paused { request_id, .. } => Some(request_id.as_str()),
            _ => None,
        }
    }
}

pub struct CastCoordinator {
    pub state: CastState,
    pub window_open: bool,
    pub status_detail: String,
    canceled_ids: std::collections::HashSet<String>,
    canceled_order: std::collections::VecDeque<String>,
    ws_cancel_tx: Option<tokio::sync::oneshot::Sender<()>>,
    next_session_id: u64,
}

impl Default for CastCoordinator {
    fn default() -> Self {
        Self {
            state: CastState::Stopped,
            window_open: false,
            status_detail: "Ready to request screen cast from your phone.".into(),
            canceled_ids: std::collections::HashSet::new(),
            canceled_order: std::collections::VecDeque::new(),
            ws_cancel_tx: None,
            next_session_id: 1,
        }
    }
}

impl CastCoordinator {
    fn mark_canceled(&mut self, id: String) {
        if id.is_empty() {
            return;
        }
        if self.canceled_ids.insert(id.clone()) {
            self.canceled_order.push_back(id);
            while self.canceled_order.len() > 64 {
                if let Some(old) = self.canceled_order.pop_front() {
                    self.canceled_ids.remove(&old);
                }
            }
        }
    }

    pub fn is_canceled(&self, id: &str) -> bool {
        !id.is_empty() && self.canceled_ids.contains(id)
    }

    fn fire_ws_cancel(&mut self) {
        if let Some(tx) = self.ws_cancel_tx.take() {
            let _ = tx.send(());
        }
    }

    /// Starts a new cast request. Returns any superseded request ID that should be canceled on the phone.
    pub fn begin_request(&mut self, request_id: String) -> Option<String> {
        let prev = self.state.request_id().map(|s| s.to_string());
        if let Some(ref p) = prev {
            self.mark_canceled(p.clone());
        }
        self.fire_ws_cancel();
        self.window_open = true;
        self.canceled_ids.remove(&request_id);
        self.state = CastState::Requesting {
            request_id,
            started_at: std::time::Instant::now(),
        };
        self.status_detail = "Waiting for approval on phone…".into();
        prev
    }

    /// Cancels any pending or active cast session and returns its request ID.
    pub fn cancel_active(&mut self, detail: &str) -> Option<String> {
        let prev = self.state.request_id().map(|s| s.to_string());
        if let Some(ref p) = prev {
            self.mark_canceled(p.clone());
        }
        self.fire_ws_cancel();
        self.state = CastState::Stopped;
        self.status_detail = detail.to_string();
        prev
    }

    /// Transitions to Error, canceling any active request/socket. Returns canceled request ID if any.
    pub fn set_error(&mut self, message: impl Into<String>) -> Option<String> {
        let prev = self.state.request_id().map(|s| s.to_string());
        if let Some(ref p) = prev {
            self.mark_canceled(p.clone());
        }
        self.fire_ws_cancel();
        let msg = message.into();
        self.status_detail = msg.clone();
        self.state = CastState::Error { message: msg };
        prev
    }

    /// Toggles pause when a cast session is Live or Paused. Returns new paused flag.
    pub fn toggle_pause(&mut self) -> Option<bool> {
        match self.state.clone() {
            CastState::Live { request_id, session_id } => {
                self.state = CastState::Paused { request_id, session_id };
                self.status_detail = "Cast paused — frames frozen.".into();
                Some(true)
            }
            CastState::Paused { request_id, session_id } => {
                self.state = CastState::Live { request_id, session_id };
                self.status_detail = "Live wireless screen cast".into();
                Some(false)
            }
            _ => None,
        }
    }

    /// Authorizes an incoming `/ws/screen` connection. Rejects late, canceled, or unsolicited sockets.
    pub fn try_accept_ws(
        &mut self,
        request_id: &str,
        cancel_tx: tokio::sync::oneshot::Sender<()>,
    ) -> Option<u64> {
        if !self.window_open || request_id.is_empty() || self.is_canceled(request_id) {
            return None;
        }
        match &self.state {
            CastState::Requesting { request_id: active_id, .. } if active_id == request_id => {
                let session_id = self.next_session_id;
                self.next_session_id = self.next_session_id.wrapping_add(1).max(1);
                self.fire_ws_cancel();
                self.ws_cancel_tx = Some(cancel_tx);
                self.state = CastState::Live {
                    request_id: request_id.to_string(),
                    session_id,
                };
                self.status_detail = "Live wireless screen cast connected".into();
                Some(session_id)
            }
            _ => None,
        }
    }

    /// Handles `/ws/screen` teardown for `session_id`; ignores stale sockets.
    pub fn on_ws_closed(&mut self, session_id: u64) -> Option<(CastEventKind, String, String)> {
        match &self.state {
            CastState::Live { request_id, session_id: cur }
            | CastState::Paused { request_id, session_id: cur }
                if *cur == session_id =>
            {
                let req_id = request_id.clone();
                self.ws_cancel_tx = None;
                let msg = "Screen cast disconnected. Reconnect your phone or click Retry cast.".to_string();
                self.state = CastState::Error { message: msg.clone() };
                self.status_detail = msg.clone();
                Some((CastEventKind::Error, req_id, msg))
            }
            _ => None,
        }
    }

    /// Handles Android `cast_status` messages (denied / error / canceled / waiting).
    pub fn on_phone_cast_status(
        &mut self,
        request_id: &str,
        status: &str,
        reason: &str,
    ) -> Option<(CastEventKind, String)> {
        if request_id.is_empty() || self.is_canceled(request_id) {
            return None;
        }
        if self.state.request_id() != Some(request_id) {
            return None;
        }
        match status {
            "denied" => {
                self.mark_canceled(request_id.to_string());
                self.fire_ws_cancel();
                let msg = if reason.trim().is_empty() {
                    "Screen cast permission was denied on your phone.".to_string()
                } else {
                    reason.trim().to_string()
                };
                self.state = CastState::Error { message: msg.clone() };
                self.status_detail = msg.clone();
                Some((CastEventKind::Denied, msg))
            }
            "error" => {
                self.mark_canceled(request_id.to_string());
                self.fire_ws_cancel();
                let msg = if reason.trim().is_empty() {
                    "Phone failed to start screen casting.".to_string()
                } else {
                    reason.trim().to_string()
                };
                self.state = CastState::Error { message: msg.clone() };
                self.status_detail = msg.clone();
                Some((CastEventKind::Error, msg))
            }
            "canceled" => {
                self.mark_canceled(request_id.to_string());
                self.fire_ws_cancel();
                let msg = "Screen cast canceled on phone.".to_string();
                self.state = CastState::Stopped;
                self.status_detail = msg.clone();
                Some((CastEventKind::Stopped, msg))
            }
            "waiting" => {
                if matches!(self.state, CastState::Requesting { .. }) {
                    self.status_detail = if reason.trim().is_empty() {
                        "Prompt sent to phone — tap the notification to approve.".to_string()
                    } else {
                        reason.trim().to_string()
                    };
                }
                None
            }
            _ => None,
        }
    }

    /// Cancels any pending request or marks live cast disconnected when the main WSS drops.
    pub fn on_phone_disconnected(&mut self) -> Option<(CastEventKind, String, String)> {
        let req_id = self.state.request_id().map(|s| s.to_string())?;
        self.mark_canceled(req_id.clone());
        self.fire_ws_cancel();
        let msg = if self.state.is_requesting() {
            "Phone disconnected before screen cast started. Reconnect and try again.".to_string()
        } else {
            "Phone disconnected during screen cast. Reconnect and click Retry cast.".to_string()
        };
        self.state = CastState::Error { message: msg.clone() };
        self.status_detail = msg.clone();
        Some((CastEventKind::Error, req_id, msg))
    }

    /// Auto-expires a pending `Requesting` session after `max_wait`.
    pub fn check_timeout(&mut self, max_wait: std::time::Duration) -> Option<(String, String)> {
        let (req_id, elapsed) = match &self.state {
            CastState::Requesting { request_id, started_at } => (request_id.clone(), started_at.elapsed()),
            _ => return None,
        };
        if elapsed >= max_wait {
            self.mark_canceled(req_id.clone());
            self.fire_ws_cancel();
            let msg = format!(
                "Cast request timed out after {}s. Check your phone notifications and click Retry cast.",
                max_wait.as_secs()
            );
            self.state = CastState::Error { message: msg.clone() };
            self.status_detail = msg.clone();
            Some((req_id, msg))
        } else {
            None
        }
    }
}

#[derive(Clone)]
pub struct ScreenCastSink {
    pub frame: Arc<Mutex<Option<crate::adb::PhoneScreenFrame>>>,
    pub seq: Arc<std::sync::atomic::AtomicU64>,
    pub fps: Arc<Mutex<f32>>,
    pub backend: Arc<Mutex<String>>,
    pub active: Arc<std::sync::atomic::AtomicBool>,
    pub coordinator: Arc<Mutex<CastCoordinator>>,
    pub viewport_id: egui::ViewportId,
}

pub fn parse_rlsc_packet(bytes: &[u8]) -> Option<(u32, u32, &[u8])> {
    if bytes.len() < 12 || &bytes[0..4] != b"RLSC" {
        return None;
    }
    let phone_w = u16::from_be_bytes([bytes[4], bytes[5]]) as u32;
    let phone_h = u16::from_be_bytes([bytes[6], bytes[7]]) as u32;
    if phone_w == 0 || phone_h == 0 {
        return None;
    }
    Some((phone_w, phone_h, &bytes[8..]))
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DesktopCommand {
    SendMessage { to: String, body: String },
    ReplyNotification { id: String, body: String },
    SetDnd { enabled: bool },
    SetRinger { mode: String },
    AudioControl {
        action: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        position_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        delta_ms: Option<i64>,
    },
    Clipboard {
        text: String,
        ts_ms: i64,
        source: String,
    },
    FileAvailable {
        id: String,
        filename: String,
        size_bytes: u64,
        sha256: String,
    },
    Dial { number: String },
    EndCall,
    LaunchApp { package_name: String },
    MarkRead {
        thread_id: String,
        phone_number: String,
        contact_name: String,
    },
    StartScreenCast {
        request_id: String,
    },
    StopScreenCast {
        #[serde(skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
    RemoteInput {
        kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        x: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x2: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y2: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        keycode: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    SyncNow,
}

#[derive(Clone)]
struct SharedServer {
    expected_pin: Arc<Mutex<String>>,
    expected_token: Arc<Mutex<String>>,
    pin_expires_at: Arc<Mutex<DateTime<Local>>>,
    failed_pairs: Arc<Mutex<HashMap<String, Vec<DateTime<Local>>>>>,
    cert_fingerprint: Arc<Mutex<String>>,
    cert_fingerprint_hex: Arc<Mutex<String>>,
    host_endpoints: Arc<Mutex<HostEndpoints>>,
    download_dir: Arc<Mutex<PathBuf>>,
    photo_previews_dir: PathBuf,
    db: EncryptedDb,
    tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
    cmd_tx: broadcast::Sender<DesktopCommand>,
    ctx: egui::Context,
    bound_port: Arc<Mutex<u16>>,
    active_ws: Arc<Mutex<HashMap<String, usize>>>,
    cast_sink: Option<ScreenCastSink>,
}

#[derive(Clone)]
pub struct ServerHandle {
    expected_pin: Arc<Mutex<String>>,
    expected_token: Arc<Mutex<String>>,
    pin_expires_at: Arc<Mutex<DateTime<Local>>>,
    download_dir: Arc<Mutex<PathBuf>>,
    cert_fingerprint: Arc<Mutex<String>>,
    cert_fingerprint_hex: Arc<Mutex<String>>,
    host_endpoints: Arc<Mutex<HostEndpoints>>,
    tls_config: Arc<Mutex<Arc<rustls::ServerConfig>>>,
    cmd_tx: broadcast::Sender<DesktopCommand>,
}

impl ServerHandle {
    pub fn update_pairing(&self, pin: &str, token: &str) {
        if let Ok(mut p) = self.expected_pin.lock() {
            *p = pin.to_string();
        }
        if let Ok(mut t) = self.expected_token.lock() {
            *t = token.to_string();
        }
        if let Ok(mut exp) = self.pin_expires_at.lock() {
            *exp = Local::now() + Duration::seconds(PIN_TTL_SECS);
        }
    }

    pub fn update_download_dir(&self, dir: PathBuf) {
        if let Ok(mut d) = self.download_dir.lock() {
            *d = dir;
        }
    }

    pub fn update_tls(
        &self,
        new_cfg: Arc<rustls::ServerConfig>,
        new_fp_colon: String,
        new_fp_hex: String,
    ) {
        if let Ok(mut cfg) = self.tls_config.lock() {
            *cfg = new_cfg;
        }
        if let Ok(mut fp) = self.cert_fingerprint.lock() {
            *fp = new_fp_colon;
        }
        if let Ok(mut fh) = self.cert_fingerprint_hex.lock() {
            *fh = new_fp_hex;
        }
    }

    pub fn update_endpoints(&self, endpoints: HostEndpoints) {
        if let Ok(mut ep) = self.host_endpoints.lock() {
            *ep = endpoints;
        }
    }

    pub fn send_command(&self, cmd: DesktopCommand) -> bool {
        self.cmd_tx.send(cmd).is_ok()
    }
}

const CHUNK_SIZE_BYTES: usize = 4 * 1024 * 1024;
const STREAM_BUF_BYTES: usize = 64 * 1024;
const MAX_RESUMABLE_BYTES: u64 = 16 * 1024 * 1024 * 1024; // 16 GiB safety cap

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ResumableUploadMeta {
    transfer_id: String,
    filename: String,
    total_bytes: u64,
    expected_sha256: Option<String>,
    created_ms: i64,
}

#[derive(Debug, Deserialize)]
struct UploadInitRequest {
    #[serde(default)]
    transfer_id: Option<String>,
    filename: String,
    total_bytes: u64,
    #[serde(default)]
    sha256: Option<String>,
}

pub fn sanitize_transfer_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if (8..=64).contains(&trimmed.len())
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Parses a single HTTP `Range: bytes=start-end` header against `total_len`.
/// Returns `Ok(Some((start, end_inclusive)))`, `Ok(None)` if absent/unsupported,
/// or `Err(())` if unsatisfiable (`416 Range Not Satisfiable`).
pub fn parse_http_range(header_val: &str, total_len: u64) -> Result<Option<(u64, u64)>, ()> {
    let s = header_val.trim();
    let Some(spec) = s.strip_prefix("bytes=") else {
        return Ok(None);
    };
    if total_len == 0 || spec.contains(',') {
        return Err(());
    }
    let Some((start_s, end_s)) = spec.split_once('-') else {
        return Err(());
    };
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        // Suffix range: bytes=-N
        let suffix: u64 = end_s.parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = total_len.saturating_sub(suffix);
        return Ok(Some((start, total_len - 1)));
    }
    let start: u64 = start_s.parse().map_err(|_| ())?;
    if start >= total_len {
        return Err(());
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        let parsed: u64 = end_s.parse().map_err(|_| ())?;
        if parsed < start {
            return Err(());
        }
        parsed.min(total_len - 1)
    };
    Ok(Some((start, end)))
}

fn sha256_file_streaming(path: &std::path::Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| format!("Open for hash failed: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; STREAM_BUF_BYTES];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("Read for hash failed: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn partial_dir(download_dir: &std::path::Path) -> PathBuf {
    download_dir.join(".rustlink_partial")
}

fn build_router(shared: SharedServer) -> Router {
    let protected = Router::new()
        .route("/api/upload", post(api_upload))
        .route("/api/transfers/upload/init", post(api_resumable_init))
        .route(
            "/api/transfers/upload/{id}",
            get(api_resumable_status).delete(api_resumable_cancel),
        )
        .route(
            "/api/transfers/upload/{id}/chunk",
            post(api_resumable_chunk).layer(DefaultBodyLimit::max(CHUNK_SIZE_BYTES * 2)),
        )
        .route("/api/transfers/upload/{id}/complete", post(api_resumable_complete))
        .route("/api/files", get(api_list_files))
        .route("/api/files/{id}", get(api_download_file))
        .route("/api/state", get(api_state))
        .route("/ws", get(ws_handler))
        .route("/ws/screen", get(ws_screen_handler))
        // Auth middleware runs BEFORE Multipart / WebSocketUpgrade extractors!
        .route_layer(middleware::from_fn_with_state(shared.clone(), require_token));

    Router::new()
        .route("/", get(serve_index))
        .route("/api/info", get(api_info))
        .route("/api/pair", post(api_pair))
        .merge(protected)
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .layer(middleware::from_fn(security_headers))
        .with_state(shared)
}

pub fn spawn_companion_server(
    rt: &tokio::runtime::Runtime,
    port: u16,
    pin: String,
    token: String,
    download_dir: PathBuf,
    photo_previews_dir: PathBuf,
    tls_cfg: Arc<rustls::ServerConfig>,
    cert_fingerprint_colon: String,
    cert_fingerprint_hex: String,
    host_endpoints: HostEndpoints,
    db: EncryptedDb,
    tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
    ctx: egui::Context,
    cast_sink: Option<ScreenCastSink>,
) -> ServerHandle {
    let (cmd_tx, _) = broadcast::channel::<DesktopCommand>(128);
    let expected_pin = Arc::new(Mutex::new(pin));
    let expected_token = Arc::new(Mutex::new(token));
    let pin_expires_at = Arc::new(Mutex::new(Local::now() + Duration::seconds(PIN_TTL_SECS)));
    let failed_pairs = Arc::new(Mutex::new(HashMap::new()));
    let cert_fp_arc = Arc::new(Mutex::new(cert_fingerprint_colon));
    let cert_fp_hex_arc = Arc::new(Mutex::new(cert_fingerprint_hex));
    let host_ep_arc = Arc::new(Mutex::new(host_endpoints));
    let download_dir_arc = Arc::new(Mutex::new(download_dir));
    let bound_port = Arc::new(Mutex::new(port));
    let tls_cfg_arc = Arc::new(Mutex::new(tls_cfg));
    let active_ws = Arc::new(Mutex::new(HashMap::new()));

    let shared = SharedServer {
        expected_pin: expected_pin.clone(),
        expected_token: expected_token.clone(),
        pin_expires_at: pin_expires_at.clone(),
        failed_pairs,
        cert_fingerprint: cert_fp_arc.clone(),
        cert_fingerprint_hex: cert_fp_hex_arc.clone(),
        host_endpoints: host_ep_arc.clone(),
        download_dir: download_dir_arc.clone(),
        photo_previews_dir,
        db: db.clone(),
        tx_to_ui: tx_to_ui.clone(),
        cmd_tx: cmd_tx.clone(),
        ctx: ctx.clone(),
        bound_port: bound_port.clone(),
        active_ws,
        cast_sink,
    };

    let tls_for_loop = tls_cfg_arc.clone();
    let disc_fp_hex = cert_fp_hex_arc.clone();
    let disc_endpoints = host_ep_arc.clone();

    rt.spawn(async move {
        let app = build_router(shared);

        let addr = format!("0.0.0.0:{port}");
        let listener = match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => l,
            Err(first_err) => match tokio::net::TcpListener::bind("0.0.0.0:0").await {
                Ok(l) => l,
                Err(e) => {
                    db.log_audit("server_error", &format!("Bind failed: {first_err} / {e}"));
                    let _ = tx_to_ui.send(ServerEvent::ServerError {
                        message: format!("Could not bind {addr} ({first_err}) or fallback ({e})"),
                    });
                    ctx.request_repaint();
                    return;
                }
            },
        };
        let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
        if let Ok(mut bp) = bound_port.lock() {
            *bp = actual_port;
        }
        db.log_audit("server_start", &format!("HTTPS/WSS listening on 0.0.0.0:{actual_port}"));
        let _ = tx_to_ui.send(ServerEvent::ServerReady { port: actual_port });
        ctx.request_repaint();

        // Lightweight LAN discovery responder on UDP port+1 (37843) for seamless reconnect
        // after PC DHCP IP changes. Reveals no tokens or private data; phone still enforces
        // full constant-time SHA-256 leaf TLS pinning on HTTPS/WSS.
        let disc_port = actual_port.saturating_add(1);
        let disc_fp_hex = disc_fp_hex.clone();
        let disc_endpoints = disc_endpoints.clone();
        // Optional Bluetooth RFCOMM responder for IP-change discovery when network changes
        crate::bt_discovery::spawn_bt_ip_responder(
            actual_port,
            disc_fp_hex.clone(),
            disc_endpoints.clone(),
            tx_to_ui.clone(),
            ctx.clone(),
        );
        tokio::spawn(async move {
            let Ok(udp) = tokio::net::UdpSocket::bind(("0.0.0.0", disc_port)).await else {
                return;
            };
            let mut buf = [0u8; 512];
            while let Ok((len, peer)) = udp.recv_from(&mut buf).await {
                let Ok(msg) = std::str::from_utf8(&buf[..len]) else {
                    continue;
                };
                let msg = msg.trim();
                let Some(prefix) = msg.strip_prefix("RUSTLINK_DISCOVER_V2:") else {
                    continue;
                };
                let fp_hex = disc_fp_hex.lock().map(|s| s.clone()).unwrap_or_default();
                let want = prefix.trim().to_ascii_lowercase();
                if !want.is_empty() && !fp_hex.to_ascii_lowercase().starts_with(&want) {
                    continue;
                }
                let ep = disc_endpoints.lock().map(|e| e.clone()).unwrap_or_default();
                let reply = serde_json::json!({
                    "app": "RustLink",
                    "port": actual_port,
                    "cert_fingerprint_hex": fp_hex,
                    "bt_mac": ep.bt_mac,
                    "endpoints": ep.endpoints,
                });
                if let Ok(bytes) = serde_json::to_vec(&reply) {
                    let _ = udp.send_to(&bytes, peer).await;
                }
            }
        });

        loop {
            let Ok((tcp, peer_addr)) = listener.accept().await else {
                continue;
            };
            let tls_cfg_now = tls_for_loop.lock().map(|g| g.clone());
            let Ok(cfg) = tls_cfg_now else {
                continue;
            };
            let acceptor = TlsAcceptor::from(cfg);
            let app_svc = app.clone();
            tokio::spawn(async move {
                let Ok(tls_stream) = acceptor.accept(tcp).await else {
                    return;
                };
                let io = TokioIo::new(tls_stream);
                let svc = hyper::service::service_fn(move |mut req: hyper::Request<Incoming>| {
                    req.extensions_mut().insert(ConnectInfo(peer_addr));
                    let svc_clone = TowerToHyperService::new(app_svc.clone());
                    hyper::service::Service::call(&svc_clone, req)
                });
                let _ = ConnBuilder::new(TokioExecutor::new())
                    .serve_connection_with_upgrades(io, svc)
                    .await;
            });
        }
    });

    ServerHandle {
        expected_pin,
        expected_token,
        pin_expires_at,
        download_dir: download_dir_arc,
        cert_fingerprint: cert_fp_arc,
        cert_fingerprint_hex: cert_fp_hex_arc,
        host_endpoints: host_ep_arc,
        tls_config: tls_cfg_arc,
        cmd_tx,
    }
}

async fn security_headers(req: Request, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/");
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    if is_api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    resp
}

fn extract_token(req: &Request) -> Option<String> {
    if let Some(auth) = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(tok) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
            if !tok.trim().is_empty() {
                return Some(tok.trim().to_string());
            }
        }
    }
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some(v) = pair.strip_prefix("token=") {
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

async fn require_token(
    State(state): State<SharedServer>,
    req: Request,
    next: Next,
) -> Response {
    let Some(token) = extract_token(&req) else {
        state.db.log_audit("auth_missing", req.uri().path());
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Missing bearer or query token" })),
        )
            .into_response();
    };
    if !state.db.verify_device_token(&token) {
        state.db.log_audit("auth_rejected", req.uri().path());
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid or revoked device token" })),
        )
            .into_response();
    }
    next.run(req).await
}

async fn serve_index() -> Html<&'static str> {
    Html(MOBILE_HTML)
}

async fn api_info(State(state): State<SharedServer>) -> Response {
    let fp = state.cert_fingerprint.lock().map(|f| f.clone()).unwrap_or_default();
    let fp_hex = state.cert_fingerprint_hex.lock().map(|f| f.clone()).unwrap_or_default();
    let ep = state.host_endpoints.lock().map(|e| e.clone()).unwrap_or_default();
    let port = state.bound_port.lock().map(|p| *p).unwrap_or(0);
    let primary_ip = ep.primary_ip();
    let mut resp = Json(serde_json::json!({
        "app": "RustLink",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": "2",
        "transport": "HTTPS/WSS (TLS 1.2/1.3)",
        "storage_encryption": "AES-256-GCM (DPAPI key)",
        "cert_fingerprint_sha256": fp,
        "cert_fingerprint_hex": fp_hex,
        "bt_mac": ep.bt_mac,
        "endpoints": ep.endpoints,
        "lan_ip": primary_ip,
        "port": port,
    }))
    .into_response();
    // Allow cross-origin probing of non-sensitive /api/info across candidate PC IPs
    resp.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    resp
}

#[derive(Deserialize)]
struct PairRequest {
    #[serde(default)]
    pin: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    os_version: String,
    #[serde(default = "default_bat")]
    battery_percent: u8,
    #[serde(default)]
    charging: bool,
}

fn default_bat() -> u8 {
    85
}

struct PeerAddr(Option<SocketAddr>);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for PeerAddr {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(PeerAddr(
            parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0),
        ))
    }
}

async fn api_pair(
    State(state): State<SharedServer>,
    PeerAddr(peer): PeerAddr,
    Json(req): Json<PairRequest>,
) -> impl IntoResponse {
    let peer_ip = peer
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|| "unknown".into());
    let now = Local::now();

    // Rate-limit failed pairing attempts per source IP
    if let Ok(mut map) = state.failed_pairs.lock() {
        let entry = map.entry(peer_ip.clone()).or_default();
        entry.retain(|ts| now.signed_duration_since(*ts).num_seconds() < RATE_WINDOW_SECS);
        if entry.len() >= MAX_FAILED_PAIR_ATTEMPTS {
            state.db.log_audit("pair_rate_limited", &peer_ip);
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "Too many failed pairing attempts. Try again in 60 seconds." })),
            );
        }
    }

    let expired = state
        .pin_expires_at
        .lock()
        .map(|exp| now > *exp)
        .unwrap_or(true);
    if expired {
        state.db.log_audit("pair_expired", &peer_ip);
        return (
            StatusCode::GONE,
            Json(serde_json::json!({ "error": "Pairing PIN expired. Refresh QR code in RustLink." })),
        );
    }

    let pin_ok = !req.pin.trim().is_empty()
        && state
            .expected_pin
            .lock()
            .map(|p| constant_time_eq_str(&p, req.pin.trim()))
            .unwrap_or(false);
    let token_ok = !req.token.trim().is_empty()
        && state
            .expected_token
            .lock()
            .map(|t| constant_time_eq_str(&t, req.token.trim()))
            .unwrap_or(false);

    if !pin_ok && !token_ok {
        if let Ok(mut map) = state.failed_pairs.lock() {
            map.entry(peer_ip.clone()).or_default().push(now);
        }
        state.db.log_audit("pair_failed", &peer_ip);
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid PIN or pairing code" })),
        );
    }

    // Clear failed counter on success
    if let Ok(mut map) = state.failed_pairs.lock() {
        map.remove(&peer_ip);
    }

    let device_token = random_token_hex();
    let device_id = format!("lan-{}", &Uuid::new_v4().simple().to_string()[..10]);
    let name = if req.name.trim().is_empty() { "Paired Phone".into() } else { req.name.trim().into() };
    let model = if req.model.trim().is_empty() { "Smartphone".into() } else { req.model.trim().into() };
    let os_version = if req.os_version.trim().is_empty() { "Android".into() } else { req.os_version.trim().into() };
    let fp = state.cert_fingerprint.lock().map(|f| f.clone()).unwrap_or_default();

    // Rotate pairing code immediately (one-time use)
    if let Ok(mut p) = state.expected_pin.lock() {
        *p = crate::crypto::random_pin_6();
    }
    if let Ok(mut t) = state.expected_token.lock() {
        *t = random_token_hex();
    }

    state.db.log_audit("pair_success", &format!("{name} from {peer_ip}"));
    let _ = state.tx_to_ui.send(ServerEvent::DevicePaired {
        device_id: device_id.clone(),
        token: device_token.clone(),
        name,
        model,
        os_version,
        battery_percent: req.battery_percent.min(100),
        charging: req.charging,
    });
    state.ctx.request_repaint();

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "device_id": device_id,
            "token": device_token,
            "cert_fingerprint_sha256": fp,
            "encryption": "TLS + AES-256-GCM",
        })),
    )
}

async fn api_state(State(state): State<SharedServer>) -> impl IntoResponse {
    let outgoing = state.db.list_outgoing_transfers();
    Json(serde_json::json!({
        "outgoing_files": outgoing,
        "audit_events": state.db.audit_count(),
    }))
}

async fn api_list_files(State(state): State<SharedServer>) -> impl IntoResponse {
    Json(serde_json::json!({ "files": state.db.list_outgoing_transfers() }))
}

async fn api_download_file(
    State(state): State<SharedServer>,
    AxumPath(id): AxumPath<String>,
    req_headers: axum::http::HeaderMap,
) -> Response {
    use std::io::{Read, Seek, SeekFrom};

    let Some(meta) = state.db.get_outgoing_transfer(&id) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File not found" }))).into_response();
    };
    let path = PathBuf::from(&meta.saved_path);
    // Confine download strictly to the configured download folder
    let allowed_root = state
        .download_dir
        .lock()
        .map(|d| d.clone())
        .unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"));
    let Ok(canon_file) = std::fs::canonicalize(&path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File missing on disk" }))).into_response();
    };
    let Ok(canon_root) = std::fs::canonicalize(&allowed_root) else {
        return (StatusCode::FORBIDDEN, Json(serde_json::json!({ "error": "Download folder inaccessible" }))).into_response();
    };
    if !canon_file.starts_with(&canon_root) {
        state.db.log_audit("path_escape_blocked", &meta.filename);
        return (StatusCode::FORBIDDEN, Json(serde_json::json!({ "error": "Path outside transfer folder" }))).into_response();
    }
    let Ok(file_meta) = std::fs::metadata(&canon_file) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "File missing on disk" }))).into_response();
    };
    let total_len = file_meta.len();
    let range_res = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|r| parse_http_range(r, total_len));
    let (start, end, is_partial) = match range_res {
        Some(Ok(Some((s, e)))) => (s, e, true),
        Some(Err(())) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{total_len}"))
                .body(Body::empty())
                .unwrap_or_else(|_| StatusCode::RANGE_NOT_SATISFIABLE.into_response());
        }
        _ => (0, total_len.saturating_sub(1), false),
    };
    let send_len = if total_len == 0 { 0 } else { (end - start) + 1 };

    let Ok(mut file) = std::fs::File::open(&canon_file) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Failed opening file" }))).into_response();
    };
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Failed seeking file" }))).into_response();
    }

    let safe_name = meta.filename.replace(['"', '\r', '\n'], "_");
    let tx = state.tx_to_ui.clone();
    let ctx = state.ctx.clone();
    let db = state.db.clone();
    let tr_id = meta.id.clone();
    let tr_name = meta.filename.clone();
    let started_at = std::time::Instant::now();
    let last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);

    let stream = futures_util::stream::unfold(
        (Some(file), send_len, start, 0u64, last_emit, false),
        move |(file_opt, remaining, base_offset, sent_in_req, mut last_tick, mut done_emitted)| {
            let tx = tx.clone();
            let ctx = ctx.clone();
            let db = db.clone();
            let tr_id = tr_id.clone();
            let tr_name = tr_name.clone();
            async move {
                let mut f = file_opt?;
                if remaining == 0 {
                    if !done_emitted && base_offset + sent_in_req >= total_len {
                        let _ = db.update_transfer_status(&tr_id, "Downloaded by phone", 1.0);
                        db.log_audit("file_sent", &tr_name);
                        let _ = tx.send(ServerEvent::FileDownloadedByPhone {
                            id: tr_id,
                            filename: tr_name,
                        });
                        ctx.request_repaint();
                    }
                    return None;
                }
                let to_read = (remaining as usize).min(STREAM_BUF_BYTES);
                let read_res = tokio::task::spawn_blocking(move || {
                    let mut buf = vec![0u8; to_read];
                    let res = f.read(&mut buf);
                    (f, buf, res)
                })
                .await;
                let Ok((f, mut buf, res)) = read_res else {
                    return None;
                };
                match res {
                    Ok(0) => None,
                    Ok(n) => {
                        buf.truncate(n);
                        let new_rem = remaining - n as u64;
                        let new_sent = sent_in_req + n as u64;
                        let overall_done = base_offset + new_sent;
                        if last_tick.elapsed() >= std::time::Duration::from_millis(200) || new_rem == 0 {
                            last_tick = std::time::Instant::now();
                            let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                            let speed = (new_sent as f64 / elapsed) as u64;
                            let status = if overall_done >= total_len {
                                "Downloaded by phone".to_string()
                            } else {
                                "Sending to phone…".to_string()
                            };
                            let _ = tx.send(ServerEvent::TransferProgress {
                                id: tr_id.clone(),
                                filename: tr_name.clone(),
                                total_bytes: total_len,
                                bytes_done: overall_done,
                                speed_bps: speed,
                                outgoing: true,
                                status,
                            });
                            if overall_done >= total_len && !done_emitted {
                                done_emitted = true;
                                let _ = db.update_transfer_status(&tr_id, "Downloaded by phone", 1.0);
                                db.log_audit("file_sent", &tr_name);
                                let _ = tx.send(ServerEvent::FileDownloadedByPhone {
                                    id: tr_id,
                                    filename: tr_name,
                                });
                            }
                            ctx.request_repaint();
                        }
                        Some((
                            Ok::<Vec<u8>, std::io::Error>(buf),
                            (Some(f), new_rem, base_offset, new_sent, last_tick, done_emitted),
                        ))
                    }
                    Err(e) => Some((Err(e), (None, 0, base_offset, sent_in_req, last_tick, done_emitted))),
                }
            }
        },
    );

    let mut builder = Response::builder()
        .status(if is_partial { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, send_len.to_string())
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe_name}\""),
        )
        .header("X-File-SHA256", meta.sha256);
    if is_partial {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total_len}"),
        );
    }
    builder
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn api_resumable_init(
    State(state): State<SharedServer>,
    Json(req): Json<UploadInitRequest>,
) -> impl IntoResponse {
    if req.total_bytes > MAX_RESUMABLE_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": "File exceeds 16 GiB safety limit" })),
        );
    }
    let base_only = PathBuf::from(&req.filename)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "upload.bin".into());
    let safe_name = base_only.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    let transfer_id = req
        .transfer_id
        .as_deref()
        .and_then(sanitize_transfer_id)
        .unwrap_or_else(|| Uuid::new_v4().simple().to_string());

    let root = state
        .download_dir
        .lock()
        .map(|p| p.clone())
        .unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"));
    let pdir = partial_dir(&root);
    if let Err(e) = std::fs::create_dir_all(&pdir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Cannot create staging dir: {e}") })),
        );
    }
    let meta_path = pdir.join(format!("{transfer_id}.json"));
    let part_path = pdir.join(format!("{transfer_id}.part"));

    let expected_sha = req
        .sha256
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));

    let meta = ResumableUploadMeta {
        transfer_id: transfer_id.clone(),
        filename: safe_name.clone(),
        total_bytes: req.total_bytes,
        expected_sha256: expected_sha,
        created_ms: Local::now().timestamp_millis(),
    };
    if let Ok(existing_raw) = std::fs::read_to_string(&meta_path)
        && let Ok(existing) = serde_json::from_str::<ResumableUploadMeta>(&existing_raw)
        && (existing.total_bytes != req.total_bytes || existing.filename != safe_name)
    {
        let _ = std::fs::remove_file(&part_path);
    }
    let Ok(meta_json) = serde_json::to_string(&meta) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed serializing upload metadata" })),
        );
    };
    if let Err(e) = std::fs::write(&meta_path, meta_json) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Failed writing upload metadata: {e}") })),
        );
    }
    let offset = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0).min(req.total_bytes);
    let _ = state.tx_to_ui.send(ServerEvent::TransferProgress {
        id: transfer_id.clone(),
        filename: safe_name,
        total_bytes: req.total_bytes,
        bytes_done: offset,
        speed_bps: 0,
        outgoing: false,
        status: if offset > 0 { "Resuming upload…".into() } else { "Receiving…".into() },
    });
    state.ctx.request_repaint();

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "transfer_id": transfer_id,
            "offset": offset,
            "chunk_size": CHUNK_SIZE_BYTES,
            "total_bytes": req.total_bytes,
        })),
    )
}

async fn api_resumable_status(
    State(state): State<SharedServer>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(tid) = sanitize_transfer_id(&id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid transfer_id" })));
    };
    let root = state.download_dir.lock().map(|p| p.clone()).unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"));
    let pdir = partial_dir(&root);
    let meta_path = pdir.join(format!("{tid}.json"));
    let part_path = pdir.join(format!("{tid}.part"));
    let Ok(raw) = std::fs::read_to_string(&meta_path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Transfer not found" })));
    };
    let Ok(meta) = serde_json::from_str::<ResumableUploadMeta>(&raw) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Corrupt transfer metadata" })));
    };
    let offset = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "transfer_id": tid,
            "filename": meta.filename,
            "offset": offset,
            "total_bytes": meta.total_bytes,
            "chunk_size": CHUNK_SIZE_BYTES,
        })),
    )
}

async fn api_resumable_chunk(
    State(state): State<SharedServer>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> impl IntoResponse {
    let Some(tid) = sanitize_transfer_id(&id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid transfer_id" })));
    };
    let Some(offset) = q.get("offset").and_then(|s| s.parse::<u64>().ok()) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Missing offset query parameter" })));
    };
    let speed_hint = q.get("speed_bps").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let chunk_sha_hdr = headers
        .get("x-chunk-sha256")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 64);

    if let Some(ref want) = chunk_sha_hdr {
        let got = sha256_hex(&body);
        if !constant_time_eq_str(&got, want) {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({ "error": "Chunk SHA-256 mismatch — retry chunk" })),
            );
        }
    }

    let root = state.download_dir.lock().map(|p| p.clone()).unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"));
    let pdir = partial_dir(&root);
    let meta_path = pdir.join(format!("{tid}.json"));
    let part_path = pdir.join(format!("{tid}.part"));
    let Ok(raw) = std::fs::read_to_string(&meta_path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Transfer not initialized" })));
    };
    let Ok(meta) = serde_json::from_str::<ResumableUploadMeta>(&raw) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Corrupt transfer metadata" })));
    };

    let write_res = tokio::task::spawn_blocking(move || -> Result<(u64, bool), (StatusCode, String)> {
        use std::io::Write;
        let cur_len = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        if offset < cur_len {
            // Already received this offset (safe idempotent retry).
            return Ok((cur_len, false));
        }
        if offset > cur_len {
            return Err((StatusCode::CONFLICT, format!("{cur_len}")));
        }
        if cur_len.saturating_add(body.len() as u64) > meta.total_bytes {
            return Err((StatusCode::BAD_REQUEST, "Chunk exceeds declared total_bytes".into()));
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part_path)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Open partial failed: {e}")))?;
        f.write_all(&body)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Write chunk failed: {e}")))?;
        f.flush()
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Flush chunk failed: {e}")))?;
        Ok((cur_len + body.len() as u64, true))
    })
    .await;

    match write_res {
        Ok(Ok((new_offset, _))) => {
            let _ = state.tx_to_ui.send(ServerEvent::TransferProgress {
                id: tid.clone(),
                filename: meta.filename,
                total_bytes: meta.total_bytes,
                bytes_done: new_offset,
                speed_bps: speed_hint,
                outgoing: false,
                status: "Receiving…".into(),
            });
            state.ctx.request_repaint();
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "transfer_id": tid,
                    "offset": new_offset,
                    "total_bytes": meta.total_bytes,
                    "complete": new_offset >= meta.total_bytes,
                })),
            )
        }
        Ok(Err((StatusCode::CONFLICT, cur_s))) => {
            let cur_off: u64 = cur_s.parse().unwrap_or(0);
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Offset mismatch — resume from server offset",
                    "offset": cur_off,
                })),
            )
        }
        Ok(Err((code, msg))) => (code, Json(serde_json::json!({ "error": msg }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("Chunk task failed: {e}") })),
        ),
    }
}

async fn api_resumable_complete(
    State(state): State<SharedServer>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(tid) = sanitize_transfer_id(&id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid transfer_id" })));
    };
    let root = state.download_dir.lock().map(|p| p.clone()).unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"));
    let pdir = partial_dir(&root);
    let meta_path = pdir.join(format!("{tid}.json"));
    let part_path = pdir.join(format!("{tid}.part"));
    let Ok(raw) = std::fs::read_to_string(&meta_path) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "Transfer not found" })));
    };
    let Ok(meta) = serde_json::from_str::<ResumableUploadMeta>(&raw) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Corrupt metadata" })));
    };
    let actual_len = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if actual_len != meta.total_bytes {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": "Upload incomplete",
                "offset": actual_len,
                "total_bytes": meta.total_bytes,
            })),
        );
    }

    let part_clone = part_path.clone();
    let hash_res = tokio::task::spawn_blocking(move || sha256_file_streaming(&part_clone)).await;
    let Ok(Ok(actual_sha)) = hash_res else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "Failed computing final SHA-256" })),
        );
    };
    if let Some(ref want_sha) = meta.expected_sha256
        && !constant_time_eq_str(&actual_sha, want_sha)
    {
        let _ = std::fs::remove_file(&part_path);
        let _ = std::fs::remove_file(&meta_path);
        let _ = state.tx_to_ui.send(ServerEvent::TransferCanceled { id: tid });
        state.ctx.request_repaint();
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "error": "Final SHA-256 mismatch — discarded file" })),
        );
    }

    let _ = std::fs::create_dir_all(&root);
    let dest = crate::ui::dialogs::pick_unique_dest(&root, &meta.filename);
    let final_name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| meta.filename.clone());
    if std::fs::rename(&part_path, &dest).is_err() {
        if let Err(e) = std::fs::copy(&part_path, &dest) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("Failed moving final file: {e}") })),
            );
        }
        let _ = std::fs::remove_file(&part_path);
    }
    let _ = std::fs::remove_file(&meta_path);

    let ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp");
    state.db.log_audit("file_received_resumable", &format!("{final_name} ({actual_len} B)"));
    let _ = state.tx_to_ui.send(ServerEvent::FileReceived {
        transfer_id: Some(tid.clone()),
        filename: final_name.clone(),
        size_bytes: actual_len,
        saved_path: dest.to_string_lossy().to_string(),
        sha256: actual_sha.clone(),
        is_image,
    });
    state.ctx.request_repaint();

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "transfer_id": tid,
            "filename": final_name,
            "bytes": actual_len,
            "sha256": actual_sha,
            "verified": true,
        })),
    )
}

async fn api_resumable_cancel(
    State(state): State<SharedServer>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let Some(tid) = sanitize_transfer_id(&id) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "Invalid transfer_id" })));
    };
    let root = state.download_dir.lock().map(|p| p.clone()).unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"));
    let pdir = partial_dir(&root);
    let _ = std::fs::remove_file(pdir.join(format!("{tid}.part")));
    let _ = std::fs::remove_file(pdir.join(format!("{tid}.json")));
    let _ = state.tx_to_ui.send(ServerEvent::TransferCanceled { id: tid.clone() });
    state.ctx.request_repaint();
    (StatusCode::OK, Json(serde_json::json!({ "canceled": true, "transfer_id": tid })))
}

async fn api_upload(
    State(state): State<SharedServer>,
    Query(q): Query<HashMap<String, String>>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    let is_photo_preview = q.get("kind").map(|s| s.as_str()) == Some("photo_preview");
    let taken_at_ms = q
        .get("taken_ms")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let dir = if is_photo_preview {
        state.photo_previews_dir.clone()
    } else {
        state
            .download_dir
            .lock()
            .map(|p| p.clone())
            .unwrap_or_else(|_| PathBuf::from("Downloads").join("RustLink"))
    };
    let _ = std::fs::create_dir_all(&dir);

    while let Ok(Some(field)) = multipart.next_field().await {
        let raw_name = field.file_name().unwrap_or("upload.bin").to_string();
        let base_only = PathBuf::from(&raw_name)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "upload.bin".into());
        let safe_name = base_only.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
        let Ok(bytes) = field.bytes().await else {
            continue;
        };
        let digest = sha256_hex(&bytes);
        let default_dest = dir.join(&safe_name);
        let dest = if default_dest.exists() {
            let existing_sha = crate::platform::sha256_file_hex(&default_dest);
            if existing_sha.as_deref() == Some(digest.as_str()) || is_photo_preview {
                default_dest
            } else {
                crate::ui::dialogs::pick_unique_dest(&dir, &safe_name)
            }
        } else {
            default_dest
        };
        let final_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or(safe_name);
        if std::fs::write(&dest, &bytes).is_ok() {
            if is_photo_preview {
                let _ = state.tx_to_ui.send(ServerEvent::PhotoPreviewReceived {
                    filename: final_name.clone(),
                    size_bytes: bytes.len() as u64,
                    saved_path: dest.to_string_lossy().to_string(),
                    taken_at_ms,
                });
            } else {
                let ext = dest
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp");
                state.db.log_audit("file_received", &format!("{final_name} ({} bytes)", bytes.len()));
                let _ = state.tx_to_ui.send(ServerEvent::FileReceived {
                    transfer_id: None,
                    filename: final_name.clone(),
                    size_bytes: bytes.len() as u64,
                    saved_path: dest.to_string_lossy().to_string(),
                    sha256: digest.clone(),
                    is_image,
                });
            }
            state.ctx.request_repaint();
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "filename": final_name,
                    "bytes": bytes.len(),
                    "sha256": digest,
                })),
            );
        }
    }

    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": "No file uploaded" })),
    )
}

async fn ws_screen_handler(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    State(state): State<SharedServer>,
) -> impl IntoResponse {
    let request_id = q.get("request_id").cloned().unwrap_or_default();
    ws.max_message_size(8 * 1024 * 1024)
        .max_frame_size(8 * 1024 * 1024)
        .on_upgrade(move |socket| handle_screen_ws(socket, state, request_id))
}

async fn handle_screen_ws(mut socket: WebSocket, state: SharedServer, request_id: String) {
    use std::sync::atomic::Ordering;

    let Some(sink) = state.cast_sink.clone() else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };

    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    let accepted_session = sink
        .coordinator
        .lock()
        .ok()
        .and_then(|mut c| c.try_accept_ws(&request_id, cancel_tx));

    let Some(session_id) = accepted_session else {
        // Late, canceled, duplicate, or unsolicited cast connection: reject silently without
        // emitting a "Screen cast live" toast or overwriting current UI state!
        let _ = socket
            .send(Message::Close(Some(axum::extract::ws::CloseFrame {
                code: 1000,
                reason: "cast_canceled".into(),
            })))
            .await;
        let _ = state.tx_to_ui.send(ServerEvent::ScreenCastStatus {
            kind: CastEventKind::IgnoredLate,
            request_id,
            detail: "Ignored late screen cast connection for canceled/inactive request".into(),
        });
        return;
    };

    sink.active.store(true, Ordering::SeqCst);
    if let Ok(mut b) = sink.backend.lock() {
        *b = "Cast".into();
    }
    let _ = state.tx_to_ui.send(ServerEvent::ScreenCastStatus {
        kind: CastEventKind::Live,
        request_id: request_id.clone(),
        detail: "Live wireless screen cast connected".into(),
    });
    state.ctx.request_repaint_of(sink.viewport_id);
    state.ctx.request_repaint();

    let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut frames_in_win = 0u32;
    let mut win_start = std::time::Instant::now();

    loop {
        tokio::select! {
            _ = &mut cancel_rx => {
                let _ = socket.send(Message::Close(Some(axum::extract::ws::CloseFrame {
                    code: 1000,
                    reason: "cast_canceled".into(),
                }))).await;
                break;
            }
            maybe = socket.recv() => {
                let Some(Ok(msg)) = maybe else {
                    break;
                };
                match msg {
                    Message::Binary(bin) => {
                        let is_paused = sink
                            .coordinator
                            .lock()
                            .map(|c| c.state.is_paused())
                            .unwrap_or(false);
                        if is_paused {
                            if let Ok(mut f) = sink.fps.lock() {
                                *f = 0.0;
                            }
                            frames_in_win = 0;
                            win_start = std::time::Instant::now();
                            continue;
                        }
                        if busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
                            continue;
                        }
                        let Some((phone_w, phone_h, jpeg_slice)) = parse_rlsc_packet(&bin) else {
                            busy.store(false, Ordering::Release);
                            continue;
                        };
                        let jpeg_owned = jpeg_slice.to_vec();
                        let busy_c = busy.clone();
                        let sink_c = sink.clone();
                        let ctx_c = state.ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let still_live = sink_c
                                .coordinator
                                .lock()
                                .map(|c| matches!(c.state, CastState::Live { session_id: s, .. } if s == session_id))
                                .unwrap_or(false);
                            if still_live
                                && let Ok(img) = image::load_from_memory_with_format(&jpeg_owned, image::ImageFormat::Jpeg)
                            {
                                let rgba = img.to_rgba8();
                                let (pw, ph) = rgba.dimensions();
                                if let Ok(mut slot) = sink_c.frame.lock() {
                                    *slot = Some(crate::adb::PhoneScreenFrame {
                                        phone_w,
                                        phone_h,
                                        preview_w: pw,
                                        preview_h: ph,
                                        rgba: rgba.into_raw(),
                                    });
                                }
                                sink_c.seq.fetch_add(1, Ordering::Release);
                                ctx_c.request_repaint_of(sink_c.viewport_id);
                            }
                            busy_c.store(false, Ordering::Release);
                        });
                        frames_in_win += 1;
                        let elapsed = win_start.elapsed().as_secs_f32();
                        if elapsed >= 0.75 {
                            let cur_fps = frames_in_win as f32 / elapsed;
                            if let Ok(mut f) = sink.fps.lock() {
                                *f = cur_fps;
                            }
                            frames_in_win = 0;
                            win_start = std::time::Instant::now();
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        }
    }

    let closed_ev = sink
        .coordinator
        .lock()
        .ok()
        .and_then(|mut c| c.on_ws_closed(session_id));

    let still_active = sink
        .coordinator
        .lock()
        .map(|c| c.state.is_active_session())
        .unwrap_or(false);
    if !still_active {
        sink.active.store(false, Ordering::SeqCst);
        if let Ok(mut f) = sink.fps.lock() {
            *f = 0.0;
        }
        if let Ok(mut b) = sink.backend.lock() {
            *b = "Cast required".into();
        }
        if let Ok(mut slot) = sink.frame.lock() {
            *slot = None;
        }
        sink.seq.fetch_add(1, Ordering::Release);
    }

    if let Some((kind, req_id, detail)) = closed_ev {
        let _ = state.tx_to_ui.send(ServerEvent::ScreenCastStatus {
            kind,
            request_id: req_id,
            detail,
        });
    }
    state.ctx.request_repaint_of(sink.viewport_id);
    state.ctx.request_repaint();
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<SharedServer>,
    Query(q): Query<HashMap<String, String>>,
    req_headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    let tok = q
        .get("token")
        .cloned()
        .or_else(|| {
            req_headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.strip_prefix("Bearer ").map(|x| x.to_string()))
        })
        .unwrap_or_default();
    let device_id = state.db.device_id_for_token(&tok).unwrap_or_default();
    ws.max_message_size(16 * 1024 * 1024)
        .on_upgrade(move |socket| handle_socket(socket, state, device_id))
}

struct WsConnGuard {
    device_id: String,
    active_ws: Arc<Mutex<HashMap<String, usize>>>,
    tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
    ctx: egui::Context,
}

impl WsConnGuard {
    fn acquire(state: &SharedServer, device_id: String) -> Self {
        let transitioned_online = if !device_id.is_empty() {
            state
                .active_ws
                .lock()
                .map(|mut map| {
                    let count = map.entry(device_id.clone()).or_insert(0);
                    let was_zero = *count == 0;
                    *count += 1;
                    was_zero
                })
                .unwrap_or(false)
        } else {
            false
        };
        if transitioned_online {
            let _ = state.tx_to_ui.send(ServerEvent::WsConnectionChanged {
                device_id: device_id.clone(),
                connected: true,
            });
            state.ctx.request_repaint();
        }
        Self {
            device_id,
            active_ws: state.active_ws.clone(),
            tx_to_ui: state.tx_to_ui.clone(),
            ctx: state.ctx.clone(),
        }
    }
}

impl Drop for WsConnGuard {
    fn drop(&mut self) {
        if self.device_id.is_empty() {
            return;
        }
        let transitioned_offline = self
            .active_ws
            .lock()
            .map(|mut map| {
                if let Some(count) = map.get_mut(&self.device_id) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        map.remove(&self.device_id);
                        return true;
                    }
                }
                false
            })
            .unwrap_or(false);
        if transitioned_offline {
            let _ = self.tx_to_ui.send(ServerEvent::WsConnectionChanged {
                device_id: self.device_id.clone(),
                connected: false,
            });
            self.ctx.request_repaint();
        }
    }
}

async fn handle_socket(socket: WebSocket, state: SharedServer, device_id: String) {
    let _conn_guard = WsConnGuard::acquire(&state, device_id.clone());

    let (mut sender, mut receiver) = socket.split();
    let mut cmd_rx = state.cmd_tx.subscribe();
    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(20));
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // First tick fires immediately; skip it so we send the first ping after 20s.
    ping_interval.tick().await;
    let mut last_seen = tokio::time::Instant::now();
    const IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

    loop {
        tokio::select! {
            cmd_res = cmd_rx.recv() => {
                match cmd_res {
                    Ok(cmd) => {
                        if let Ok(json) = serde_json::to_string(&cmd) {
                            if sender.send(Message::Text(json.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = ping_interval.tick() => {
                if last_seen.elapsed() > IDLE_TIMEOUT {
                    let _ = sender.send(Message::Close(None)).await;
                    break;
                }
                if sender.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            maybe_msg = receiver.next() => {
                match maybe_msg {
                    Some(Ok(Message::Text(txt))) => {
                        last_seen = tokio::time::Instant::now();
                        handle_ws_text_message(&txt, &state, &device_id);
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        last_seen = tokio::time::Instant::now();
                        if sender.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                        last_seen = tokio::time::Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                }
            }
        }
    }
}

fn handle_ws_text_message(txt: &str, state: &SharedServer, device_id: &str) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(txt) {
                let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
                match kind {
                    "ping" => {}
                    "status" => {
                        let battery_percent = v.get("battery_percent").and_then(|x| x.as_u64()).unwrap_or(85) as u8;
                        let charging = v.get("charging").and_then(|x| x.as_bool()).unwrap_or(false);
                        let wifi_connected = v.get("wifi_connected").and_then(|x| x.as_bool()).unwrap_or(true);
                        let bluetooth_ready = v.get("bluetooth_ready").and_then(|x| x.as_bool());
                        let _ = state.tx_to_ui.send(ServerEvent::StatusUpdate {
                            device_id: device_id.to_string(),
                            battery_percent: battery_percent.min(100),
                            charging,
                            wifi_connected,
                            bluetooth_ready,
                        });
                    }
                    "message" => {
                        let sender_name = v.get("sender").and_then(|x| x.as_str()).unwrap_or("Phone").to_string();
                        let body = v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        if !body.is_empty() {
                            let _ = state.tx_to_ui.send(ServerEvent::IncomingMessage { sender: sender_name, body });
                        }
                    }
                    "sync_messages" => {
                        if let Some(arr) = v.get("threads") {
                            if let Ok(threads) = serde_json::from_value::<Vec<SyncThreadItem>>(arr.clone()) {
                                let _ = state.tx_to_ui.send(ServerEvent::SyncMessages { threads });
                            }
                        }
                    }
                    "sync_contacts" => {
                        if let Some(arr) = v.get("contacts") {
                            let append = v.get("append").and_then(|x| x.as_bool()).unwrap_or(false);
                            if let Ok(contacts) = serde_json::from_value::<Vec<SyncContactItem>>(arr.clone()) {
                                let _ = state.tx_to_ui.send(ServerEvent::SyncContacts { contacts, append });
                            }
                        }
                    }
                    "sync_calls" => {
                        if let Some(arr) = v.get("calls") {
                            if let Ok(calls) = serde_json::from_value::<Vec<SyncCallItem>>(arr.clone()) {
                                let _ = state.tx_to_ui.send(ServerEvent::SyncCalls { calls });
                            }
                        }
                    }
                    "sync_apps" => {
                        if let Some(arr) = v.get("apps") {
                            let append = v.get("append").and_then(|x| x.as_bool()).unwrap_or(false);
                            if let Ok(apps) = serde_json::from_value::<Vec<SyncAppItem>>(arr.clone()) {
                                let _ = state.tx_to_ui.send(ServerEvent::SyncApps { apps, append });
                            }
                        }
                    }
                    "ring_pc" => {
                        let device_name = v
                            .get("device_name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Paired phone")
                            .to_string();
                        let _ = state.tx_to_ui.send(ServerEvent::RingPc { device_name });
                    }
                    "pc_control" => {
                        if let Some(action) = v.get("action").and_then(|x| x.as_str()) {
                            let _ = state.tx_to_ui.send(ServerEvent::PcControl {
                                action: action.to_string(),
                            });
                        }
                    }
                    "notification" => {
                        let app_name = v.get("app_name").and_then(|x| x.as_str()).unwrap_or("App").to_string();
                        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("Notification").to_string();
                        let body = v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        if app_name == "RustLink Mobile" && title == "Ring PC" {
                            let _ = state.tx_to_ui.send(ServerEvent::RingPc {
                                device_name: body.clone(),
                            });
                        }
                        let _ = state.tx_to_ui.send(ServerEvent::IncomingNotification { app_name, title, body });
                    }
                    "clipboard" => {
                        if let Some(text) = v.get("text").and_then(|x| x.as_str()) {
                            let ts_ms = v.get("ts_ms").and_then(|x| x.as_i64()).unwrap_or(0);
                            let _ = state.tx_to_ui.send(ServerEvent::IncomingClipboard {
                                text: text.to_string(),
                                ts_ms,
                            });
                        }
                    }
                    "call_event" => {
                        let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("Caller").to_string();
                        let number = v.get("number").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let direction = v.get("direction").and_then(|x| x.as_str()).unwrap_or("Incoming").to_string();
                        let duration_secs = v.get("duration_secs").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let _ = state.tx_to_ui.send(ServerEvent::IncomingCallEvent {
                            name,
                            number,
                            direction,
                            duration_secs,
                        });
                    }
                    "call_state" => {
                        let call_state = v.get("state").and_then(|x| x.as_str()).unwrap_or("idle").to_string();
                        let number = v.get("number").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let reason = v.get("reason").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let _ = state.tx_to_ui.send(ServerEvent::CallStateUpdate {
                            state: call_state,
                            number,
                            reason,
                        });
                    }
                    "cast_status" => {
                        let req_id = v.get("request_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let status = v.get("status").and_then(|x| x.as_str()).unwrap_or("");
                        let reason = v.get("reason").and_then(|x| x.as_str()).unwrap_or("");
                        if let Some(ref sink) = state.cast_sink {
                            let ev = sink
                                .coordinator
                                .lock()
                                .ok()
                                .and_then(|mut c| c.on_phone_cast_status(&req_id, status, reason));
                            if let Some((kind, detail)) = ev {
                                if !matches!(kind, CastEventKind::IgnoredLate) {
                                    sink.active.store(false, std::sync::atomic::Ordering::SeqCst);
                                    if let Ok(mut f) = sink.fps.lock() {
                                        *f = 0.0;
                                    }
                                    if let Ok(mut slot) = sink.frame.lock() {
                                        *slot = None;
                                    }
                                    sink.seq.fetch_add(1, std::sync::atomic::Ordering::Release);
                                }
                                let _ = state.tx_to_ui.send(ServerEvent::ScreenCastStatus {
                                    kind,
                                    request_id: req_id,
                                    detail,
                                });
                                state.ctx.request_repaint_of(sink.viewport_id);
                                state.ctx.request_repaint();
                            }
                        }
                    }
                    "browser_url" => {
                        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("Shared link").to_string();
                        let url = v.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let device_name = v.get("device_name").and_then(|x| x.as_str()).unwrap_or("Paired Phone").to_string();
                        if url.starts_with("https://") || url.starts_with("http://") {
                            let _ = state.tx_to_ui.send(ServerEvent::IncomingBrowserUrl {
                                title,
                                url,
                                device_name,
                            });
                        }
                    }
                    "audio" => {
                        let active = v.get("active").and_then(|x| x.as_bool()).unwrap_or(true);
                        let playing = v.get("playing").and_then(|x| x.as_bool()).unwrap_or(true);
                        let source_app = v.get("source_app").and_then(|x| x.as_str()).unwrap_or("Media").to_string();
                        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("Playing").to_string();
                        let artist = v.get("artist").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let position_ms = v.get("position_ms").and_then(|x| x.as_u64()).unwrap_or(0);
                        let duration_ms = v.get("duration_ms").and_then(|x| x.as_u64()).unwrap_or(0);
                        let playback_speed = v.get("speed").and_then(|x| x.as_f64()).unwrap_or(if playing { 1.0 } else { 0.0 }) as f32;
                        let _ = state.tx_to_ui.send(ServerEvent::AudioUpdate {
                            active,
                            playing,
                            source_app,
                            title,
                            artist,
                            position_ms,
                            duration_ms,
                            playback_speed,
                        });
                    }
                    _ => {}
                }
                state.ctx.request_repaint();
            }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::Vault;
    use tower::ServiceExt;

    fn test_router(pin: &str, token: &str) -> (Router, EncryptedDb, std::path::PathBuf, mpsc::UnboundedReceiver<ServerEvent>) {
        let tmp_db = std::env::temp_dir().join(format!("rustlink_srv_test_{}.db", Uuid::new_v4().simple()));
        let vault = Arc::new(Vault::from_raw_key([7u8; 32]));
        let db = EncryptedDb::open(&tmp_db, vault).unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (cmd_tx, _) = broadcast::channel(8);
        let shared = SharedServer {
            expected_pin: Arc::new(Mutex::new(pin.to_string())),
            expected_token: Arc::new(Mutex::new(token.to_string())),
            pin_expires_at: Arc::new(Mutex::new(Local::now() + Duration::seconds(300))),
            failed_pairs: Arc::new(Mutex::new(HashMap::new())),
            cert_fingerprint: Arc::new(Mutex::new("AA:BB:CC".into())),
            cert_fingerprint_hex: Arc::new(Mutex::new("aabbcc".into())),
            host_endpoints: Arc::new(Mutex::new(HostEndpoints {
                endpoints: vec![crate::network::NetworkEndpoint {
                    kind: crate::network::EndpointKind::Lan,
                    label: "Ethernet".into(),
                    ip: "127.0.0.1".into(),
                }],
                bt_mac: Some("02:00:00:00:00:01".into()),
            })),
            download_dir: Arc::new(Mutex::new(std::env::temp_dir())),
            photo_previews_dir: std::env::temp_dir().join("rl_previews_test"),
            db: db.clone(),
            tx_to_ui: tx,
            cmd_tx,
            ctx: egui::Context::default(),
            bound_port: Arc::new(Mutex::new(37842)),
            active_ws: Arc::new(Mutex::new(HashMap::new())),
            cast_sink: None,
        };
        (build_router(shared), db, tmp_db, rx)
    }

    fn cleanup_db(path: &std::path::Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }

    #[tokio::test]
    async fn auth_middleware_blocks_upload_and_ws_before_extractors() {
        let (app, db, tmp_db, _rx) = test_router("123456", "pairtok");

        let info_resp = app
            .clone()
            .oneshot(axum::http::Request::builder().uri("/api/info").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(info_resp.status(), StatusCode::OK);
        assert_eq!(info_resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff");
        assert_eq!(info_resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN).unwrap(), "*");
        let info_bytes = axum::body::to_bytes(info_resp.into_body(), 16 * 1024).await.unwrap();
        let info_json: serde_json::Value = serde_json::from_slice(&info_bytes).unwrap();
        assert_eq!(info_json["bt_mac"], "02:00:00:00:00:01");
        assert_eq!(info_json["cert_fingerprint_hex"], "aabbcc");
        assert_eq!(info_json["endpoints"][0]["kind"], "lan");

        let upload_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri("/api/upload?token=bad")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(upload_resp.status(), StatusCode::UNAUTHORIZED);

        let ws_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri("/ws?token=bad")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ws_resp.status(), StatusCode::UNAUTHORIZED);

        let files_resp = app
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri("/api/files")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(files_resp.status(), StatusCode::UNAUTHORIZED);

        drop(db);
        cleanup_db(&tmp_db);
    }

    #[tokio::test]
    async fn pairing_rate_limits_and_rotates_pin_on_success() {
        let (app, db, tmp_db, mut rx) = test_router("654321", "tok123");

        // 5 wrong attempts -> 401; 6th -> 429
        for attempt in 1..=6 {
            let mut req = axum::http::Request::builder()
                .method("POST")
                .uri("/api/pair")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"pin":"000000","name":"Test"}"#))
                .unwrap();
            req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 50], 5555))));
            let resp = app.clone().oneshot(req).await.unwrap();
            if attempt <= 5 {
                assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
            } else {
                assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
            }
        }

        // Different IP with valid PIN -> 200 and emits DevicePaired
        let mut ok_req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/pair")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"pin":"654321","name":"Pixel"}"#))
            .unwrap();
        ok_req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 51], 5556))));
        let ok_resp = app.clone().oneshot(ok_req).await.unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK);

        let ev = rx.try_recv().expect("expected DevicePaired event");
        let (dev_id, dev_tok) = match ev {
            ServerEvent::DevicePaired { device_id, token, .. } => (device_id, token),
            _ => panic!("unexpected event"),
        };

        // Reusing the same PIN must fail immediately (one-time rotation)
        let mut reuse_req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/pair")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"pin":"654321","name":"Pixel"}"#))
            .unwrap();
        reuse_req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 52], 5557))));
        let reuse_resp = app.clone().oneshot(reuse_req).await.unwrap();
        assert_eq!(reuse_resp.status(), StatusCode::UNAUTHORIZED);

        // Saving hashed token in DB authorizes /api/files
        let mut dev = crate::state::AppData::with_sample_data().devices.remove(0);
        dev.id = dev_id;
        db.save_device(&dev, Some(&dev_tok)).unwrap();

        let files_ok = app
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri("/api/files")
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(files_ok.status(), StatusCode::OK);

        drop(db);
        cleanup_db(&tmp_db);
    }

    #[tokio::test]
    async fn ws_conn_guard_handles_overlapping_reconnect() {
        let (_app, db, tmp_db, _old_rx) = test_router("123456", "tok123");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let shared = SharedServer {
            expected_pin: Arc::new(Mutex::new("123456".into())),
            expected_token: Arc::new(Mutex::new("tok123".into())),
            pin_expires_at: Arc::new(Mutex::new(Local::now() + Duration::seconds(300))),
            failed_pairs: Arc::new(Mutex::new(HashMap::new())),
            cert_fingerprint: Arc::new(Mutex::new("AA".into())),
            cert_fingerprint_hex: Arc::new(Mutex::new("aa".into())),
            host_endpoints: Arc::new(Mutex::new(HostEndpoints::default())),
            download_dir: Arc::new(Mutex::new(std::env::temp_dir())),
            photo_previews_dir: std::env::temp_dir().join("rl_previews_test"),
            db: db.clone(),
            tx_to_ui: tx,
            cmd_tx: broadcast::channel(4).0,
            ctx: egui::Context::default(),
            bound_port: Arc::new(Mutex::new(37842)),
            active_ws: Arc::new(Mutex::new(HashMap::new())),
            cast_sink: None,
        };

        let g1 = WsConnGuard::acquire(&shared, "dev-1".into());
        assert!(matches!(rx.try_recv().unwrap(), ServerEvent::WsConnectionChanged { connected: true, .. }));

        // Overlapping reconnect opens g2 before g1 finishes closing
        let g2 = WsConnGuard::acquire(&shared, "dev-1".into());
        assert!(rx.try_recv().is_err(), "0->1 only should emit connected:true");

        drop(g1);
        assert!(rx.try_recv().is_err(), "closing stale socket must NOT flip device offline");

        drop(g2);
        assert!(matches!(rx.try_recv().unwrap(), ServerEvent::WsConnectionChanged { connected: false, .. }));

        drop(db);
        cleanup_db(&tmp_db);
    }

    #[test]
    fn sanitize_transfer_id_and_parse_range() {
        assert_eq!(sanitize_transfer_id("tr_abc12345").as_deref(), Some("tr_abc12345"));
        assert_eq!(sanitize_transfer_id("../evil1234"), None);
        assert_eq!(sanitize_transfer_id("short"), None);
        assert_eq!(parse_http_range("bytes=0-99", 500), Ok(Some((0, 99))));
        assert_eq!(parse_http_range("bytes=100-", 500), Ok(Some((100, 499))));
        assert_eq!(parse_http_range("bytes=-50", 500), Ok(Some((450, 499))));
        assert_eq!(parse_http_range("bytes=500-", 500), Err(()));
        assert_eq!(parse_http_range("bytes=200-100", 500), Err(()));
    }

    #[tokio::test]
    async fn resumable_upload_resume_sha256_and_range_download() {
        use axum::body::to_bytes;
        let (app, db, tmp_db, _rx) = test_router("123456", "tok123");
        let dev_tok = "resumable-test-tok";
        let mut dev = crate::state::AppData::with_sample_data().devices.remove(0);
        dev.id = "dev-r".into();
        db.save_device(&dev, Some(dev_tok)).unwrap();

        // Override download dir? test_router uses temp_dir; use unique filename so parallel tests never collide.
        let fname = format!("rl_resume_{}.bin", Uuid::new_v4().simple());
        let data = b"Hello chunked resumable RustLink transfer payload! 0123456789ABCDEF".to_vec();
        let full_sha = sha256_hex(&data);
        let split = 25usize;
        let part1 = &data[..split];
        let part2 = &data[split..];

        // 1. Init
        let init_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri("/api/transfers/upload/init")
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "filename": fname,
                            "total_bytes": data.len(),
                            "sha256": full_sha,
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(init_resp.status(), StatusCode::OK);
        let init_json: serde_json::Value =
            serde_json::from_slice(&to_bytes(init_resp.into_body(), 4096).await.unwrap()).unwrap();
        let tid = init_json["transfer_id"].as_str().unwrap().to_string();
        assert_eq!(init_json["offset"], 0);

        // 2. Upload chunk 1 with X-Chunk-SHA256
        let c1_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(format!("/api/transfers/upload/{tid}/chunk?offset=0"))
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .header("x-chunk-sha256", sha256_hex(part1))
                    .body(Body::from(part1.to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(c1_resp.status(), StatusCode::OK);

        // 3. Gap offset must fail with 409 returning current offset
        let gap_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(format!("/api/transfers/upload/{tid}/chunk?offset=40"))
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .body(Body::from(part2.to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gap_resp.status(), StatusCode::CONFLICT);

        // 4. Resume chunk 2 at exact server offset
        let c2_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(format!("/api/transfers/upload/{tid}/chunk?offset={split}"))
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .body(Body::from(part2.to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(c2_resp.status(), StatusCode::OK);

        // 5. Complete & verify SHA-256
        let done_resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(format!("/api/transfers/upload/{tid}/complete"))
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(done_resp.status(), StatusCode::OK);
        let done_json: serde_json::Value =
            serde_json::from_slice(&to_bytes(done_resp.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(done_json["sha256"].as_str(), Some(full_sha.as_str()));

        // Clean up delivered file & stage as outgoing to test HTTP Range 206 download
        let delivered = std::env::temp_dir().join(done_json["filename"].as_str().unwrap());
        let tr_item = crate::state::FileTransferItem {
            id: tid.clone(),
            filename: fname.clone(),
            size_bytes: data.len() as u64,
            outgoing: true,
            progress: 1.0,
            status: "Ready".into(),
            timestamp: Local::now(),
            saved_path: Some(delivered.to_string_lossy().to_string()),
            sha256: Some(full_sha.clone()),
            bytes_done: 0,
            speed_bps: 0,
        };
        db.save_transfer(&tr_item, Some(&full_sha)).unwrap();

        let range_resp = app
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri(format!("/api/files/{tid}"))
                    .header(header::AUTHORIZATION, format!("Bearer {dev_tok}"))
                    .header(header::RANGE, format!("bytes={split}-"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(range_resp.status(), StatusCode::PARTIAL_CONTENT);
        let range_bytes = to_bytes(range_resp.into_body(), 4096).await.unwrap();
        assert_eq!(&range_bytes[..], part2);

        let _ = std::fs::remove_file(&delivered);
        let _ = std::fs::remove_dir_all(partial_dir(&std::env::temp_dir()));
        drop(db);
        cleanup_db(&tmp_db);
    }

    #[test]
    fn parses_rlsc_screen_cast_packet() {
        let mut pkt = b"RLSC".to_vec();
        pkt.extend_from_slice(&1240u16.to_be_bytes());
        pkt.extend_from_slice(&2772u16.to_be_bytes());
        pkt.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
        let (w, h, jpg) = parse_rlsc_packet(&pkt).expect("valid RLSC packet");
        assert_eq!((w, h), (1240, 2772));
        assert_eq!(jpg, &[0xFF, 0xD8, 0xFF, 0xE0]);
        assert!(parse_rlsc_packet(b"BAD!12345678").is_none());
        assert!(parse_rlsc_packet(b"RLSC\x00\x00\x01\x00\xFF\xD8\xFF\xE0").is_none());
    }

    #[test]
    fn cast_coordinator_cancels_pending_and_ignores_late_ws() {
        let mut c = CastCoordinator::default();
        assert_eq!(c.state, CastState::Stopped);

        // Request 1 started while window open, then canceled by closing window BEFORE WS connects
        assert_eq!(c.begin_request("req-1".into()), None);
        assert!(c.state.is_requesting());
        assert!(c.window_open);

        c.window_open = false;
        assert_eq!(c.cancel_active("Window closed"), Some("req-1".into()));
        assert_eq!(c.state, CastState::Stopped);
        assert!(c.is_canceled("req-1"));

        // Delayed WS for req-1 arrives after close -> MUST be rejected
        let (tx_late, _rx_late) = tokio::sync::oneshot::channel();
        assert!(c.try_accept_ws("req-1", tx_late).is_none());
        assert_eq!(c.state, CastState::Stopped);

        // Even if user reopens window and starts req-2, a late req-1 WS is still rejected
        assert_eq!(c.begin_request("req-2".into()), None);
        let (tx_stale, _rx_stale) = tokio::sync::oneshot::channel();
        assert!(c.try_accept_ws("req-1", tx_stale).is_none());
        assert_eq!(c.state.request_id(), Some("req-2"));

        // Valid req-2 WS connects -> Live
        let (tx2, mut rx2) = tokio::sync::oneshot::channel();
        let s2 = c.try_accept_ws("req-2", tx2).expect("req-2 should be accepted");
        assert!(c.state.is_live());

        // Pause / resume works cleanly
        assert_eq!(c.toggle_pause(), Some(true));
        assert!(c.state.is_paused());
        assert_eq!(c.toggle_pause(), Some(false));
        assert!(c.state.is_live());

        // Explicit Stop cancels socket via oneshot and clears state
        assert_eq!(c.cancel_active("Stopped by user"), Some("req-2".into()));
        assert!(rx2.try_recv().is_ok());
        assert_eq!(c.state, CastState::Stopped);

        // Old socket teardown after stop does NOT turn Stopped into Error
        assert!(c.on_ws_closed(s2).is_none());
        assert_eq!(c.state, CastState::Stopped);
    }

    #[test]
    fn cast_coordinator_handles_timeout_denial_and_disconnect() {
        let mut c = CastCoordinator::default();

        // Phone denies permission
        c.begin_request("req-deny".into());
        let res = c.on_phone_cast_status("req-deny", "denied", "User tapped Cancel");
        assert_eq!(res, Some((CastEventKind::Denied, "User tapped Cancel".into())));
        assert!(matches!(c.state, CastState::Error { .. }));

        // Stale denial for old ID ignored while req-new is active
        c.begin_request("req-new".into());
        assert!(c.on_phone_cast_status("req-deny", "error", "stale").is_none());
        assert_eq!(c.state.request_id(), Some("req-new"));

        // Timeout expires pending request
        let exp = c.check_timeout(std::time::Duration::from_secs(0));
        assert!(exp.is_some());
        assert_eq!(exp.unwrap().0, "req-new");
        assert!(c.is_canceled("req-new"));
        assert!(matches!(c.state, CastState::Error { .. }));

        // Main WSS disconnect while live transitions cleanly to Error and cancels socket
        c.begin_request("req-live".into());
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let _sid = c.try_accept_ws("req-live", tx).unwrap();
        let drop_ev = c.on_phone_disconnected();
        assert!(drop_ev.is_some());
        assert!(rx.try_recv().is_ok());
        assert!(matches!(c.state, CastState::Error { .. }));
    }

    #[tokio::test]
    async fn call_state_and_cast_status_dispatch_safely_with_synthetic_data() {
        let tmp_db = std::env::temp_dir().join(format!("rustlink_srv_evt_{}.db", Uuid::new_v4().simple()));
        let vault = Arc::new(Vault::from_raw_key([9u8; 32]));
        let db = EncryptedDb::open(&tmp_db, vault).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (cmd_tx, _) = broadcast::channel(8);
        let coord = Arc::new(Mutex::new(CastCoordinator::default()));
        coord.lock().unwrap().begin_request("req-test".into());
        let sink = ScreenCastSink {
            frame: Arc::new(Mutex::new(None)),
            seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            fps: Arc::new(Mutex::new(0.0)),
            backend: Arc::new(Mutex::new("Requesting".into())),
            active: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            coordinator: coord.clone(),
            viewport_id: egui::ViewportId::ROOT,
        };
        let shared = SharedServer {
            expected_pin: Arc::new(Mutex::new("123456".into())),
            expected_token: Arc::new(Mutex::new("tok".into())),
            pin_expires_at: Arc::new(Mutex::new(Local::now() + Duration::seconds(300))),
            failed_pairs: Arc::new(Mutex::new(HashMap::new())),
            cert_fingerprint: Arc::new(Mutex::new("AA:BB".into())),
            cert_fingerprint_hex: Arc::new(Mutex::new("aabb".into())),
            host_endpoints: Arc::new(Mutex::new(HostEndpoints { endpoints: vec![], bt_mac: None })),
            download_dir: Arc::new(Mutex::new(std::env::temp_dir())),
            photo_previews_dir: std::env::temp_dir().join("rl_previews_evt"),
            db: db.clone(),
            tx_to_ui: tx,
            cmd_tx,
            ctx: egui::Context::default(),
            bound_port: Arc::new(Mutex::new(0)),
            active_ws: Arc::new(Mutex::new(HashMap::new())),
            cast_sink: Some(sink),
        };

        // Synthetic call_state (555-0199 is RFC reserved fake number)
        handle_ws_text_message(
            r#"{"type":"call_state","state":"dialing","number":"555-0199","reason":""}"#,
            &shared,
            "test-dev",
        );
        match rx.try_recv().unwrap() {
            ServerEvent::CallStateUpdate { state, number, .. } => {
                assert_eq!(state, "dialing");
                assert_eq!(number, "555-0199");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // Denied cast_status transitions coordinator & emits Denied event
        handle_ws_text_message(
            r#"{"type":"cast_status","request_id":"req-test","status":"denied","reason":"Permission denied"}"#,
            &shared,
            "test-dev",
        );
        match rx.try_recv().unwrap() {
            ServerEvent::ScreenCastStatus { kind, request_id, detail } => {
                assert_eq!(kind, CastEventKind::Denied);
                assert_eq!(request_id, "req-test");
                assert_eq!(detail, "Permission denied");
            }
            other => panic!("unexpected event: {other:?}"),
        }
        assert!(matches!(coord.lock().unwrap().state, CastState::Error { .. }));

        // Verify Dial / StartScreenCast / StopScreenCast serialize exact expected JSON schema
        let j_dial = serde_json::to_value(DesktopCommand::Dial { number: "555-0199".into() }).unwrap();
        assert_eq!(j_dial["type"], "dial");
        assert_eq!(j_dial["number"], "555-0199");
        let j_start = serde_json::to_value(DesktopCommand::StartScreenCast { request_id: "abc".into() }).unwrap();
        assert_eq!(j_start["type"], "start_screen_cast");
        assert_eq!(j_start["request_id"], "abc");
        let j_stop = serde_json::to_value(DesktopCommand::StopScreenCast { request_id: Some("abc".into()) }).unwrap();
        assert_eq!(j_stop["type"], "stop_screen_cast");
        assert_eq!(j_stop["request_id"], "abc");

        drop(db);
        cleanup_db(&tmp_db);
    }
}

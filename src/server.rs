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
    },
    FileReceived {
        filename: String,
        size_bytes: u64,
        saved_path: String,
        sha256: String,
        is_image: bool,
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
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DesktopCommand {
    SendMessage { to: String, body: String },
    ReplyNotification { id: String, body: String },
    SetDnd { enabled: bool },
    SetRinger { mode: String },
    AudioControl { action: String },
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

fn build_router(shared: SharedServer) -> Router {
    let protected = Router::new()
        .route("/api/upload", post(api_upload))
        .route("/api/files", get(api_list_files))
        .route("/api/files/{id}", get(api_download_file))
        .route("/api/state", get(api_state))
        .route("/ws", get(ws_handler))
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
) -> Response {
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
    let file_to_read = canon_file.clone();
    let Ok(Ok(bytes)) = tokio::task::spawn_blocking(move || std::fs::read(&file_to_read)).await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "Failed reading file" }))).into_response();
    };
    let _ = state.db.update_transfer_status(&meta.id, "Downloaded by phone", 1.0);
    state.db.log_audit("file_sent", &meta.filename);
    let _ = state.tx_to_ui.send(ServerEvent::FileDownloadedByPhone {
        id: meta.id,
        filename: meta.filename.clone(),
    });
    state.ctx.request_repaint();

    let safe_name = meta.filename.replace(['"', '\r', '\n'], "_");
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe_name}\""),
        )
        .header("X-File-SHA256", meta.sha256)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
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
                        let _ = state.tx_to_ui.send(ServerEvent::AudioUpdate {
                            active,
                            playing,
                            source_app,
                            title,
                            artist,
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
}

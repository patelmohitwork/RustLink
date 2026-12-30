use crate::crypto::{constant_time_eq_str, random_token_hex};
use crate::server::ServerEvent;
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path as AxumPath, State},
    http::{header, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Duration, Local};
use serde::Serialize;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const MAX_GUEST_UPLOAD_BYTES: usize = 250 * 1024 * 1024;
const STREAM_BUF_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct GuestSharedFile {
    pub id: String,
    pub filename: String,
    pub size_bytes: u64,
    #[serde(skip_serializing)]
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct GuestSessionStatus {
    pub active: bool,
    pub port: u16,
    pub token: String,
    pub expires_at: Option<DateTime<Local>>,
    pub allow_upload: bool,
    pub files: Vec<GuestSharedFile>,
    pub uploaded_count: u64,
    pub error: Option<String>,
}

impl Default for GuestSessionStatus {
    fn default() -> Self {
        Self {
            active: false,
            port: 37843,
            token: String::new(),
            expires_at: None,
            allow_upload: true,
            files: Vec::new(),
            uploaded_count: 0,
            error: None,
        }
    }
}

impl GuestSessionStatus {
    pub fn url(&self, host_ip: &str) -> String {
        format!("http://{host_ip}:{}/guest/{}", self.port, self.token)
    }

    pub fn remaining_secs(&self) -> i64 {
        match self.expires_at {
            Some(exp) => (exp - Local::now()).num_seconds().max(0),
            None => 0,
        }
    }
}

struct InnerState {
    token: String,
    expires_at: DateTime<Local>,
    allow_upload: bool,
    files: Vec<GuestSharedFile>,
    upload_dir: PathBuf,
    uploaded_count: u64,
    tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
    ctx: egui::Context,
}

#[derive(Clone)]
struct AppState(Arc<Mutex<InnerState>>);

pub struct GuestShareController {
    pub status: GuestSessionStatus,
    shutdown_tx: Option<oneshot::Sender<()>>,
    inner: Option<Arc<Mutex<InnerState>>>,
}

impl Default for GuestShareController {
    fn default() -> Self {
        Self {
            status: GuestSessionStatus::default(),
            shutdown_tx: None,
            inner: None,
        }
    }
}

impl GuestShareController {
    pub fn start(
        &mut self,
        rt: &tokio::runtime::Runtime,
        base_port: u16,
        duration_mins: i64,
        allow_upload: bool,
        upload_dir: PathBuf,
        files: Vec<PathBuf>,
        tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
        ctx: egui::Context,
    ) {
        self.stop();
        let port = base_port.saturating_add(1);
        let token = random_token_hex()[..24].to_string();
        let expires_at = Local::now() + Duration::minutes(duration_mins.clamp(5, 240));
        let shared_files = build_shared_files(&files);
        let guest_upload_dir = upload_dir.join("Guest");
        let _ = std::fs::create_dir_all(&guest_upload_dir);

        let inner = Arc::new(Mutex::new(InnerState {
            token: token.clone(),
            expires_at,
            allow_upload,
            files: shared_files.clone(),
            upload_dir: guest_upload_dir,
            uploaded_count: 0,
            tx_to_ui,
            ctx,
        }));

        let (tx, rx) = oneshot::channel::<()>();
        let state = AppState(inner.clone());
        let addr = SocketAddr::from(([0, 0, 0, 0], port));

        let bind_res = rt.block_on(async { tokio::net::TcpListener::bind(addr).await });
        match bind_res {
            Ok(listener) => {
                let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
                let router = Router::new()
                    .route("/guest/{token}", get(serve_guest_page))
                    .route("/guest/{token}/files", get(list_guest_files))
                    .route("/guest/{token}/files/{id}", get(download_guest_file))
                    .route(
                        "/guest/{token}/upload",
                        post(upload_guest_file).layer(DefaultBodyLimit::max(MAX_GUEST_UPLOAD_BYTES)),
                    )
                    .with_state(state);

                rt.spawn(async move {
                    let _ = axum::serve(listener, router)
                        .with_graceful_shutdown(async move {
                            let _ = rx.await;
                        })
                        .await;
                });

                self.shutdown_tx = Some(tx);
                self.inner = Some(inner);
                self.status = GuestSessionStatus {
                    active: true,
                    port: actual_port,
                    token,
                    expires_at: Some(expires_at),
                    allow_upload,
                    files: shared_files,
                    uploaded_count: 0,
                    error: None,
                };
            }
            Err(e) => {
                self.status = GuestSessionStatus {
                    active: false,
                    port,
                    error: Some(format!("Could not bind guest port {port}: {e}")),
                    ..Default::default()
                };
            }
        }
    }

    pub fn add_files(&mut self, paths: &[PathBuf]) {
        let mut added = build_shared_files(paths);
        if added.is_empty() {
            return;
        }
        if let Some(ref inner) = self.inner
            && let Ok(mut g) = inner.lock()
        {
            g.files.append(&mut added);
            self.status.files = g.files.clone();
        } else {
            self.status.files.append(&mut added);
        }
    }

    pub fn remove_file(&mut self, id: &str) {
        if let Some(ref inner) = self.inner
            && let Ok(mut g) = inner.lock()
        {
            g.files.retain(|f| f.id != id);
            self.status.files = g.files.clone();
        } else {
            self.status.files.retain(|f| f.id != id);
        }
    }

    pub fn set_allow_upload(&mut self, allow: bool) {
        self.status.allow_upload = allow;
        if let Some(ref inner) = self.inner
            && let Ok(mut g) = inner.lock()
        {
            g.allow_upload = allow;
        }
    }

    pub fn sync_expiry(&mut self) {
        if self.status.active {
            if let Some(exp) = self.status.expires_at
                && Local::now() >= exp
            {
                self.stop();
                return;
            }
            if let Some(ref inner) = self.inner
                && let Ok(g) = inner.lock()
            {
                self.status.uploaded_count = g.uploaded_count;
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.inner = None;
        self.status.active = false;
        self.status.expires_at = None;
        self.status.token.clear();
    }
}

impl Drop for GuestShareController {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_shared_files(paths: &[PathBuf]) -> Vec<GuestSharedFile> {
    paths
        .iter()
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let meta = std::fs::metadata(p).ok()?;
            let filename = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into());
            Some(GuestSharedFile {
                id: Uuid::new_v4().simple().to_string()[..12].to_string(),
                filename,
                size_bytes: meta.len(),
                path: p.clone(),
            })
        })
        .collect()
}

fn verify_token_and_expiry(inner: &InnerState, supplied: &str) -> bool {
    Local::now() < inner.expires_at && constant_time_eq_str(&inner.token, supplied)
}

fn sanitize_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("guest-file");
    let clean: String = base
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = clean.trim_matches(['.', ' ']);
    if trimmed.is_empty() {
        "guest-file".into()
    } else {
        trimmed.chars().take(180).collect()
    }
}

fn nosniff_response(mut resp: Response) -> Response {
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    resp
}

async fn serve_guest_page(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
) -> Response {
    let Ok(g) = state.0.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if !verify_token_and_expiry(&g, &token) {
        return nosniff_response((StatusCode::NOT_FOUND, "Guest link expired or invalid.").into_response());
    }
    let allow_upload = g.allow_upload;
    let html = GUEST_HTML
        .replace("__TOKEN__", &token)
        .replace("__ALLOW_UPLOAD__", if allow_upload { "true" } else { "false" });
    nosniff_response(Html(html).into_response())
}

async fn list_guest_files(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
) -> Response {
    let Ok(g) = state.0.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if !verify_token_and_expiry(&g, &token) {
        return nosniff_response((StatusCode::NOT_FOUND, "Expired").into_response());
    }
    nosniff_response(Json(serde_json::json!({
        "allow_upload": g.allow_upload,
        "remaining_secs": (g.expires_at - Local::now()).num_seconds().max(0),
        "files": g.files,
    })).into_response())
}

async fn download_guest_file(
    State(state): State<AppState>,
    AxumPath((token, id)): AxumPath<(String, String)>,
) -> Response {
    let file_entry = {
        let Ok(g) = state.0.lock() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        if !verify_token_and_expiry(&g, &token) {
            return nosniff_response((StatusCode::NOT_FOUND, "Expired").into_response());
        }
        g.files.iter().find(|f| f.id == id).cloned()
    };
    let Some(entry) = file_entry else {
        return nosniff_response((StatusCode::NOT_FOUND, "File not found").into_response());
    };
    let Ok(file) = std::fs::File::open(&entry.path) else {
        return nosniff_response((StatusCode::NOT_FOUND, "File unavailable").into_response());
    };
    let safe = sanitize_filename(&entry.filename);
    let stream = futures_util::stream::unfold(file, |mut f| async move {
        use std::io::Read;
        let mut buf = vec![0u8; STREAM_BUF_BYTES];
        match f.read(&mut buf) {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<Vec<u8>, std::io::Error>(buf), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    });
    let mut resp = Response::new(Body::from_stream(stream));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{safe}\"")) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd);
    }
    nosniff_response(resp)
}

async fn upload_guest_file(
    State(state): State<AppState>,
    AxumPath(token): AxumPath<String>,
    mut multipart: Multipart,
) -> Response {
    let (upload_dir, tx_to_ui, ctx) = {
        let Ok(g) = state.0.lock() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        if !verify_token_and_expiry(&g, &token) {
            return nosniff_response((StatusCode::NOT_FOUND, "Expired").into_response());
        }
        if !g.allow_upload {
            return nosniff_response((StatusCode::FORBIDDEN, "Uploads disabled").into_response());
        }
        (g.upload_dir.clone(), g.tx_to_ui.clone(), g.ctx.clone())
    };

    let mut saved_names = Vec::new();
    while let Ok(Some(mut field)) = multipart.next_field().await {
        let raw_name = field.file_name().unwrap_or("guest-file").to_string();
        let safe_name = sanitize_filename(&raw_name);
        let dest = crate::ui::dialogs::pick_unique_dest(&upload_dir, &safe_name);
        let Ok(mut out) = std::fs::File::create(&dest) else {
            continue;
        };
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let mut hasher = Sha256::new();
        let mut total: u64 = 0;
        let mut failed = false;
        while let Ok(Some(chunk)) = field.chunk().await {
            total += chunk.len() as u64;
            if total > MAX_GUEST_UPLOAD_BYTES as u64 {
                failed = true;
                break;
            }
            hasher.update(&chunk);
            if out.write_all(&chunk).is_err() {
                failed = true;
                break;
            }
        }
        let _ = out.flush();
        drop(out);
        if failed {
            let _ = std::fs::remove_file(&dest);
            return nosniff_response((StatusCode::PAYLOAD_TOO_LARGE, "File too large").into_response());
        }
        let final_name = dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or(safe_name);
        let digest = hex::encode(hasher.finalize());
        if let Ok(mut g) = state.0.lock() {
            g.uploaded_count += 1;
        }
        let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp");
        let _ = tx_to_ui.send(ServerEvent::FileReceived {
            transfer_id: None,
            filename: final_name.clone(),
            size_bytes: total,
            saved_path: dest.to_string_lossy().to_string(),
            sha256: digest,
            is_image,
        });
        ctx.request_repaint();
        saved_names.push(final_name);
    }

    nosniff_response(Json(serde_json::json!({ "ok": true, "saved": saved_names })).into_response())
}

const GUEST_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>RustLink Guest Share</title>
<style>
  :root { color-scheme: dark; }
  body { margin:0; font-family: system-ui, -apple-system, sans-serif; background:#0d1016; color:#edf1f7; }
  .wrap { max-width:560px; margin:32px auto; padding:0 16px; }
  .card { background:#161b24; border:1px solid #262e3d; border-radius:14px; padding:20px; margin-bottom:14px; }
  h1 { font-size:20px; margin:0 0 6px; }
  .sub { color:#97a3b6; font-size:13px; margin:0; }
  .row { display:flex; align-items:center; justify-content:space-between; gap:10px; padding:10px 0; border-bottom:1px solid #222938; }
  .row:last-child { border-bottom:none; }
  .btn { background:#3b82f6; color:#fff; border:none; border-radius:9px; padding:9px 14px; font-weight:600; font-size:13px; text-decoration:none; cursor:pointer; }
  .drop { border:2px dashed #32405a; border-radius:12px; padding:24px; text-align:center; cursor:pointer; color:#b7c2d4; }
  .drop.drag { border-color:#3b82f6; background:#1a2436; }
  #status { margin-top:10px; font-size:13px; color:#6ee7b7; }
  .meta { color:#8a96aa; font-size:12px; }
</style>
</head>
<body>
<div class="wrap">
  <div class="card">
    <h1>RustLink Guest Share</h1>
    <p class="sub" id="expiry">Direct local Wi-Fi link — no account or app required.</p>
  </div>
  <div class="card" id="dlCard">
    <h2 style="font-size:15px;margin:0 0 10px;">Shared from PC</h2>
    <div id="files"><p class="meta">Loading…</p></div>
  </div>
  <div class="card" id="ulCard" style="display:none;">
    <h2 style="font-size:15px;margin:0 0 10px;">Send files to PC</h2>
    <div class="drop" id="drop">Tap to choose files or drag &amp; drop here</div>
    <input type="file" id="picker" multiple style="display:none;" />
    <div id="status"></div>
  </div>
</div>
<script>
const TOKEN = "__TOKEN__";
const ALLOW_UPLOAD = __ALLOW_UPLOAD__;
if (ALLOW_UPLOAD) document.getElementById("ulCard").style.display = "block";
function fmt(b){if(b<1024)return b+" B";if(b<1048576)return(b/1024).toFixed(1)+" KB";if(b<1073741824)return(b/1048576).toFixed(1)+" MB";return(b/1073741824).toFixed(2)+" GB";}
async function load(){
  const r = await fetch(`/guest/${TOKEN}/files`);
  if(!r.ok){document.getElementById("expiry").textContent="This link has expired.";document.getElementById("dlCard").style.display="none";document.getElementById("ulCard").style.display="none";return;}
  const d = await r.json();
  const mins = Math.max(0, Math.ceil((d.remaining_secs||0)/60));
  document.getElementById("expiry").textContent = `Direct local Wi-Fi link • expires in ~${mins} min`;
  const box = document.getElementById("files");
  if(!d.files || !d.files.length){box.innerHTML='<p class="meta">No files shared from PC right now.</p>';return;}
  box.innerHTML = d.files.map(f=>`<div class="row"><div><div>${escapeHtml(f.filename)}</div><div class="meta">${fmt(f.size_bytes)}</div></div><a class="btn" href="/guest/${TOKEN}/files/${encodeURIComponent(f.id)}">Download</a></div>`).join("");
}
function escapeHtml(s){return String(s).replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));}
const drop = document.getElementById("drop"), picker = document.getElementById("picker"), st = document.getElementById("status");
drop.onclick = ()=>picker.click();
picker.onchange = ()=>{if(picker.files.length)upload(picker.files);};
drop.ondragover = e=>{e.preventDefault();drop.classList.add("drag");};
drop.ondragleave = ()=>drop.classList.remove("drag");
drop.ondrop = e=>{e.preventDefault();drop.classList.remove("drag");if(e.dataTransfer.files.length)upload(e.dataTransfer.files);};
async function upload(files){
  const fd = new FormData();
  for(const f of files) fd.append("file", f, f.name);
  st.textContent = `Uploading ${files.length} file(s)…`;
  const r = await fetch(`/guest/${TOKEN}/upload`, {method:"POST", body:fd});
  if(r.ok){const d = await r.json(); st.textContent = `Sent: ${(d.saved||[]).join(", ")}`;}
  else{st.textContent = `Upload failed (HTTP ${r.status})`;}
}
load();
</script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::{sanitize_filename, verify_token_and_expiry, InnerState};
    use chrono::{Duration, Local};
    use tokio::sync::mpsc;

    #[test]
    fn guest_filename_sanitizes_traversal_and_specials() {
        assert_eq!(sanitize_filename("../../evil:file?.txt"), "evil_file_.txt");
        assert_eq!(sanitize_filename(".."), "guest-file");
        assert_eq!(sanitize_filename("holiday.jpg"), "holiday.jpg");
    }

    #[test]
    fn guest_token_and_expiry_enforced() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let active = InnerState {
            token: "abc123token".into(),
            expires_at: Local::now() + Duration::minutes(5),
            allow_upload: true,
            files: Vec::new(),
            upload_dir: std::env::temp_dir(),
            uploaded_count: 0,
            tx_to_ui: tx.clone(),
            ctx: egui::Context::default(),
        };
        assert!(verify_token_and_expiry(&active, "abc123token"));
        assert!(!verify_token_and_expiry(&active, "wrong"));

        let expired = InnerState {
            expires_at: Local::now() - Duration::seconds(1),
            ..active
        };
        assert!(!verify_token_and_expiry(&expired, "abc123token"));
    }
}

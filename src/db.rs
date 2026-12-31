use crate::crypto::{constant_time_eq_str, sha256_hex, Vault};
use crate::state::{
    AppData, BrowserHistoryItem, CallDirection, CallRecord, ChatMessage, Contact, DeviceInfo,
    DeviceKind, FileTransferItem, MessageThread, NotificationItem, PhotoItem, RingerMode,
};
use chrono::{DateTime, Local};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    pub id: i64,
    pub event_type: String,
    pub detail: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OutgoingFileMeta {
    pub id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub saved_path: String,
    pub status: String,
}

#[derive(Clone)]
pub struct EncryptedDb {
    conn: Arc<Mutex<Connection>>,
    vault: Arc<Vault>,
    pub db_path: PathBuf,
}

impl EncryptedDb {
    pub fn open(db_path: &Path, vault: Arc<Vault>) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating DB directory: {e}"))?;
        }
        let conn = Connection::open(db_path)
            .map_err(|e| format!("Failed opening SQLite DB: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -1024;
             PRAGMA mmap_size = 0;
             PRAGMA temp_store = FILE;",
        )
        .map_err(|e| format!("Failed setting SQLite pragmas: {e}"))?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            vault,
            db_path: db_path.to_path_buf(),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS devices (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                model TEXT NOT NULL,
                os_version TEXT NOT NULL,
                kind TEXT NOT NULL,
                battery_percent INTEGER NOT NULL,
                charging INTEGER NOT NULL,
                power_saver INTEGER NOT NULL,
                wifi_connected INTEGER NOT NULL,
                wifi_name TEXT NOT NULL,
                cellular_bars INTEGER NOT NULL,
                bluetooth_connected INTEGER NOT NULL,
                dnd_enabled INTEGER NOT NULL,
                ringer_mode TEXT NOT NULL,
                is_live_lan INTEGER NOT NULL,
                is_adb INTEGER NOT NULL,
                adb_serial TEXT,
                wallpaper_tint TEXT NOT NULL,
                token_hash TEXT,
                last_updated TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS threads (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                participants_json TEXT NOT NULL,
                phone_number_enc TEXT NOT NULL,
                is_group INTEGER NOT NULL,
                pinned INTEGER NOT NULL,
                muted INTEGER NOT NULL,
                unread_count INTEGER NOT NULL,
                birthday_today INTEGER NOT NULL,
                avatar_color TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
                sender TEXT NOT NULL,
                body_enc TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                from_me INTEGER NOT NULL,
                attachment_name TEXT,
                attachment_kind TEXT
            );
            CREATE TABLE IF NOT EXISTS calls (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                number_enc TEXT NOT NULL,
                direction TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                duration_secs INTEGER NOT NULL,
                avatar_color TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS contacts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                numbers_enc TEXT NOT NULL,
                email_enc TEXT,
                company TEXT,
                favorite INTEGER NOT NULL,
                birthday_today INTEGER NOT NULL,
                avatar_color TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS notifications (
                id TEXT PRIMARY KEY,
                app_name TEXT NOT NULL,
                title_enc TEXT NOT NULL,
                body_enc TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                pinned INTEGER NOT NULL,
                unread INTEGER NOT NULL,
                supports_reply INTEGER NOT NULL,
                accent TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS notification_seen (
                fingerprint TEXT PRIMARY KEY,
                notif_key TEXT NOT NULL,
                seen_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_notification_seen_ts
                ON notification_seen(seen_at_ms);
            CREATE TABLE IF NOT EXISTS photos (
                id TEXT PRIMARY KEY,
                filename TEXT NOT NULL,
                taken_at TEXT NOT NULL,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL,
                favorite INTEGER NOT NULL,
                palette_json TEXT NOT NULL,
                local_path TEXT,
                rotation_deg INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS transfers (
                id TEXT PRIMARY KEY,
                filename TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                outgoing INTEGER NOT NULL,
                progress REAL NOT NULL,
                status TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                saved_path TEXT,
                sha256 TEXT
            );
            CREATE TABLE IF NOT EXISTS browser_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url_enc TEXT NOT NULL,
                device_name TEXT NOT NULL,
                visited_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS clipboard_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                text_enc TEXT NOT NULL,
                direction TEXT NOT NULL,
                timestamp TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_type TEXT NOT NULL,
                detail TEXT NOT NULL,
                timestamp TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS apps (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                package_name TEXT NOT NULL,
                category TEXT NOT NULL,
                favorite INTEGER NOT NULL,
                recent INTEGER NOT NULL,
                accent TEXT NOT NULL,
                glyph TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS camera_backups (
                sha256 TEXT PRIMARY KEY,
                media_id TEXT NOT NULL,
                filename TEXT NOT NULL,
                saved_path TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                backed_up_at TEXT NOT NULL
            );",
        )
        .map_err(|e| format!("Failed creating schema: {e}"))?;
        Ok(())
    }

    pub fn has_camera_backup(&self, sha256: &str) -> bool {
        let Ok(conn) = self.conn.lock() else {
            return false;
        };
        let saved: Option<String> = conn
            .query_row(
                "SELECT saved_path FROM camera_backups WHERE sha256 = ?1",
                params![sha256],
                |r| r.get(0),
            )
            .ok();
        saved.is_some_and(|p| Path::new(&p).exists())
    }

    pub fn record_camera_backup(
        &self,
        sha256: &str,
        media_id: &str,
        filename: &str,
        saved_path: &str,
        size_bytes: u64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO camera_backups(sha256, media_id, filename, saved_path, size_bytes, backed_up_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                sha256,
                media_id,
                filename,
                saved_path,
                size_bytes as i64,
                Local::now().to_rfc3339()
            ],
        )
        .map_err(|e| format!("camera_backups insert failed: {e}"))?;
        Ok(())
    }

    pub fn camera_backup_count(&self) -> usize {
        self.conn
            .lock()
            .ok()
            .and_then(|c| c.query_row("SELECT COUNT(*) FROM camera_backups", [], |r| r.get::<_, i64>(0)).ok())
            .unwrap_or(0) as usize
    }

    pub fn apply_backup_bundle(&self, bundle: &crate::backup::BackupBundle) -> Result<(), String> {
        for c in &bundle.contacts {
            let _ = self.save_contact(c);
        }
        for t in &bundle.threads {
            let _ = self.save_thread(t);
        }
        for call in &bundle.calls {
            let _ = self.save_call(call);
        }
        let _ = self.save_apps(&bundle.apps);
        self.log_audit(
            "backup_restored",
            &format!(
                "Restored {} contacts, {} threads, {} calls, {} apps",
                bundle.contacts.len(),
                bundle.threads.len(),
                bundle.calls.len(),
                bundle.apps.len()
            ),
        );
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        let Ok(conn) = self.conn.lock() else {
            return true;
        };
        let dev_c: i64 = conn.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0)).unwrap_or(0);
        let thr_c: i64 = conn.query_row("SELECT COUNT(*) FROM threads", [], |r| r.get(0)).unwrap_or(0);
        let not_c: i64 = conn.query_row("SELECT COUNT(*) FROM notifications", [], |r| r.get(0)).unwrap_or(0);
        dev_c == 0 && thr_c == 0 && not_c == 0
    }

    pub fn seed_from_app_data(&self, data: &AppData) -> Result<(), String> {
        for d in &data.devices {
            self.save_device(d, None)?;
        }
        for t in &data.threads {
            self.save_thread(t)?;
        }
        for c in &data.calls {
            self.save_call(c)?;
        }
        for ct in &data.contacts {
            self.save_contact(ct)?;
        }
        for n in &data.notifications {
            self.save_notification(n)?;
        }
        for ph in &data.photos {
            self.save_photo(ph)?;
        }
        for b in &data.browser_history {
            self.save_browser_history(b)?;
        }
        Ok(())
    }

    pub fn load_into_app_data(&self, base_sample_apps: &AppData) -> AppData {
        let mut data = AppData::empty();
        data.apps = base_sample_apps.apps.clone();
        data.audio = base_sample_apps.audio.clone();

        let Ok(conn) = self.conn.lock() else {
            return data;
        };

        // Devices
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, name, model, os_version, kind, battery_percent, charging, power_saver,
                    wifi_connected, wifi_name, cellular_bars, bluetooth_connected, dnd_enabled,
                    ringer_mode, is_live_lan, is_adb, adb_serial, wallpaper_tint, token_hash, last_updated
             FROM devices ORDER BY is_live_lan DESC, last_updated DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let kind_s: String = r.get(4)?;
                let ringer_s: String = r.get(13)?;
                let tint_s: String = r.get(17)?;
                let ts_s: String = r.get(19)?;
                let tok_h: Option<String> = r.get(18)?;
                Ok(DeviceInfo {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    model: r.get(2)?,
                    os_version: r.get(3)?,
                    kind: if kind_s == "Ios" { DeviceKind::Ios } else { DeviceKind::Android },
                    battery_percent: r.get::<_, i64>(5)? as u8,
                    charging: r.get::<_, i64>(6)? != 0,
                    power_saver: r.get::<_, i64>(7)? != 0,
                    wifi_connected: r.get::<_, i64>(8)? != 0,
                    wifi_name: r.get(9)?,
                    cellular_bars: r.get::<_, i64>(10)? as u8,
                    bluetooth_connected: r.get::<_, i64>(11)? != 0,
                    dnd_enabled: r.get::<_, i64>(12)? != 0,
                    ringer_mode: match ringer_s.as_str() {
                        "Vibrate" => RingerMode::Vibrate,
                        "Silent" => RingerMode::Silent,
                        _ => RingerMode::Sound,
                    },
                    connected: r.get::<_, i64>(14)? == 0,
                    is_live_lan: r.get::<_, i64>(14)? != 0,
                    is_adb: r.get::<_, i64>(15)? != 0,
                    adb_serial: r.get(16)?,
                    wallpaper_tint: parse_rgb(&tint_s, [36, 98, 212]),
                    last_updated: parse_dt(&ts_s),
                    paired_token: tok_h,
                })
            }) {
                for d in rows.flatten() {
                    data.devices.push(d);
                }
            }
        }

        // Threads + encrypted messages
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, title, participants_json, phone_number_enc, is_group, pinned, muted, unread_count, birthday_today, avatar_color
             FROM threads ORDER BY pinned DESC, rowid ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let id: String = r.get(0)?;
                let parts_json: String = r.get(2)?;
                let num_enc: String = r.get(3)?;
                let col_s: String = r.get(9)?;
                Ok(MessageThread {
                    id,
                    title: r.get(1)?,
                    participants: serde_json::from_str(&parts_json).unwrap_or_default(),
                    phone_number: self.vault.decrypt_str(&num_enc).unwrap_or_default(),
                    is_group: r.get::<_, i64>(4)? != 0,
                    pinned: r.get::<_, i64>(5)? != 0,
                    muted: r.get::<_, i64>(6)? != 0,
                    unread_count: r.get::<_, i64>(7)? as u32,
                    birthday_today: r.get::<_, i64>(8)? != 0,
                    avatar_color: parse_rgb(&col_s, [0, 120, 212]),
                    messages: Vec::new(),
                })
            }) {
                for th in rows.flatten() {
                    data.threads.push(th);
                }
            }
        }
        for th in &mut data.threads {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, sender, body_enc, timestamp, from_me, attachment_name, attachment_kind
                 FROM messages WHERE thread_id = ?1 ORDER BY timestamp ASC",
            ) {
                if let Ok(rows) = stmt.query_map([&th.id], |r| {
                    let body_enc: String = r.get(2)?;
                    let ts_s: String = r.get(3)?;
                    Ok(ChatMessage {
                        id: r.get(0)?,
                        sender: r.get(1)?,
                        body: self.vault.decrypt_str(&body_enc).unwrap_or_else(|_| "[Encrypted / unreadable]".into()),
                        timestamp: parse_dt(&ts_s),
                        from_me: r.get::<_, i64>(4)? != 0,
                        attachment_name: r.get(5)?,
                        attachment_kind: r.get(6)?,
                    })
                }) {
                    for m in rows.flatten() {
                        th.messages.push(m);
                    }
                }
            }
        }

        // Calls
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, name, number_enc, direction, timestamp, duration_secs, avatar_color
             FROM calls ORDER BY timestamp DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let num_enc: String = r.get(2)?;
                let dir_s: String = r.get(3)?;
                let ts_s: String = r.get(4)?;
                let col_s: String = r.get(6)?;
                Ok(CallRecord {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    number: self.vault.decrypt_str(&num_enc).unwrap_or_default(),
                    direction: match dir_s.as_str() {
                        "Incoming" => CallDirection::Incoming,
                        "Missed" => CallDirection::Missed,
                        _ => CallDirection::Outgoing,
                    },
                    timestamp: parse_dt(&ts_s),
                    duration_secs: r.get::<_, i64>(5)? as u32,
                    avatar_color: parse_rgb(&col_s, [0, 120, 212]),
                })
            }) {
                for c in rows.flatten() {
                    data.calls.push(c);
                }
            }
        }

        // Contacts
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, name, numbers_enc, email_enc, company, favorite, birthday_today, avatar_color
             FROM contacts ORDER BY favorite DESC, name ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let nums_enc: String = r.get(2)?;
                let email_enc: Option<String> = r.get(3)?;
                let col_s: String = r.get(7)?;
                let nums_json = self.vault.decrypt_str(&nums_enc).unwrap_or_else(|_| "[]".into());
                Ok(Contact {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    phone_numbers: serde_json::from_str(&nums_json).unwrap_or_default(),
                    email: email_enc.and_then(|e| self.vault.decrypt_str(&e).ok()),
                    company: r.get(4)?,
                    favorite: r.get::<_, i64>(5)? != 0,
                    birthday_today: r.get::<_, i64>(6)? != 0,
                    avatar_color: parse_rgb(&col_s, [0, 120, 212]),
                })
            }) {
                for ct in rows.flatten() {
                    data.contacts.push(ct);
                }
            }
        }

        // Notifications
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, app_name, title_enc, body_enc, timestamp, pinned, unread, supports_reply, accent
             FROM notifications ORDER BY pinned DESC, timestamp DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let t_enc: String = r.get(2)?;
                let b_enc: String = r.get(3)?;
                let ts_s: String = r.get(4)?;
                let acc_s: String = r.get(8)?;
                Ok(NotificationItem {
                    id: r.get(0)?,
                    app_name: r.get(1)?,
                    title: self.vault.decrypt_str(&t_enc).unwrap_or_default(),
                    body: self.vault.decrypt_str(&b_enc).unwrap_or_default(),
                    timestamp: parse_dt(&ts_s),
                    pinned: r.get::<_, i64>(5)? != 0,
                    unread: r.get::<_, i64>(6)? != 0,
                    supports_reply: r.get::<_, i64>(7)? != 0,
                    accent: parse_rgb(&acc_s, [0, 120, 212]),
                    quick_reply_draft: String::new(),
                    reply_expanded: false,
                })
            }) {
                for n in rows.flatten() {
                    data.notifications.push(n);
                }
            }
        }

        // Photos
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, filename, taken_at, width, height, size_bytes, favorite, palette_json, local_path, rotation_deg
             FROM photos ORDER BY taken_at DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let ts_s: String = r.get(2)?;
                let pal_s: String = r.get(7)?;
                let palette: [[u8; 3]; 3] = serde_json::from_str(&pal_s)
                    .unwrap_or([[72, 128, 224], [38, 72, 146], [22, 30, 52]]);
                Ok(PhotoItem {
                    id: r.get(0)?,
                    filename: r.get(1)?,
                    taken_at: parse_dt(&ts_s),
                    width: r.get::<_, i64>(3)? as u32,
                    height: r.get::<_, i64>(4)? as u32,
                    size_bytes: r.get::<_, i64>(5)? as u64,
                    favorite: r.get::<_, i64>(6)? != 0,
                    palette,
                    local_path: r.get(8)?,
                    rgba_cache: None,
                    rotation_deg: r.get::<_, i64>(9)? as u16,
                })
            }) {
                for ph in rows.flatten() {
                    data.photos.push(ph);
                }
            }
        }

        // Transfers
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, filename, size_bytes, outgoing, progress, status, timestamp, saved_path, sha256
             FROM transfers ORDER BY timestamp DESC LIMIT 100",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let ts_s: String = r.get(6)?;
                Ok(FileTransferItem {
                    id: r.get(0)?,
                    filename: r.get(1)?,
                    size_bytes: r.get::<_, i64>(2)? as u64,
                    outgoing: r.get::<_, i64>(3)? != 0,
                    progress: r.get::<_, f64>(4)? as f32,
                    status: r.get(5)?,
                    timestamp: parse_dt(&ts_s),
                    saved_path: r.get(7)?,
                    sha256: r.get(8)?,
                    bytes_done: r.get::<_, i64>(2)? as u64,
                    speed_bps: 0,
                })
            }) {
                for tr in rows.flatten() {
                    data.transfers.push(tr);
                }
            }
        }

        // Browser history
        if let Ok(mut stmt) = conn.prepare(
            "SELECT title, url_enc, device_name, visited_at FROM browser_history ORDER BY visited_at DESC LIMIT 50",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let url_enc: String = r.get(1)?;
                let ts_s: String = r.get(3)?;
                Ok(BrowserHistoryItem {
                    title: r.get(0)?,
                    url: self.vault.decrypt_str(&url_enc).unwrap_or_default(),
                    device_name: r.get(2)?,
                    visited_at: parse_dt(&ts_s),
                })
            }) {
                for b in rows.flatten() {
                    data.browser_history.push(b);
                }
            }
        }

        // Shared clipboard pool history (newest first, up to 20 items)
        data.clipboard_history.clear();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT text_enc, direction, timestamp FROM clipboard_history ORDER BY id DESC LIMIT 20",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (enc, direction, ts_s) in rows.flatten() {
                    if let Ok(txt) = self.vault.decrypt_str(&enc) {
                        let source = if direction == "phone_to_pc" {
                            "phone".to_string()
                        } else {
                            "pc".to_string()
                        };
                        data.clipboard_history.push(crate::state::ClipboardPoolItem {
                            text: txt,
                            source,
                            timestamp: parse_dt(&ts_s),
                        });
                    }
                }
            }
        }
        if let Some(latest) = data.clipboard_history.first() {
            data.clipboard_last_synced = latest.text.clone();
            data.clipboard_last_ts_ms = latest.timestamp.timestamp_millis();
            data.clipboard_last_source = latest.source.clone();
        }

        // Synced installed apps (override base only when DB has rows)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, name, package_name, category, favorite, recent, accent, glyph FROM apps ORDER BY recent DESC, name ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let acc_s: String = r.get(6)?;
                Ok(crate::state::PhoneAppItem {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    package_name: r.get(2)?,
                    category: r.get(3)?,
                    favorite: r.get::<_, i64>(4)? != 0,
                    recent: r.get::<_, i64>(5)? != 0,
                    accent: parse_rgb(&acc_s, [0, 120, 212]),
                    glyph: r.get(7)?,
                })
            }) {
                let loaded_apps: Vec<_> = rows.flatten().collect();
                if !loaded_apps.is_empty() {
                    data.apps = loaded_apps;
                }
            }
        }

        data.recalc_unread();
        data
    }

    pub fn save_device(&self, d: &DeviceInfo, raw_token: Option<&str>) -> Result<(), String> {
        let token_hash = raw_token.map(|t| sha256_hex(t.as_bytes()));
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO devices
             (id, name, model, os_version, kind, battery_percent, charging, power_saver,
              wifi_connected, wifi_name, cellular_bars, bluetooth_connected, dnd_enabled,
              ringer_mode, is_live_lan, is_adb, adb_serial, wallpaper_tint, token_hash, last_updated)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,COALESCE(?19,(SELECT token_hash FROM devices WHERE id=?1)),?20)",
            params![
                d.id,
                d.name,
                d.model,
                d.os_version,
                format!("{:?}", d.kind),
                d.battery_percent as i64,
                d.charging as i64,
                d.power_saver as i64,
                d.wifi_connected as i64,
                d.wifi_name,
                d.cellular_bars as i64,
                d.bluetooth_connected as i64,
                d.dnd_enabled as i64,
                format!("{:?}", d.ringer_mode),
                d.is_live_lan as i64,
                d.is_adb as i64,
                d.adb_serial,
                serde_json::to_string(&d.wallpaper_tint).unwrap_or_else(|_| "[36,98,212]".into()),
                token_hash,
                d.last_updated.to_rfc3339(),
            ],
        )
        .map_err(|e| format!("save_device failed: {e}"))?;
        Ok(())
    }

    pub fn remove_device(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM devices WHERE id = ?1", [id])
            .map_err(|e| format!("remove_device failed: {e}"))?;
        Ok(())
    }

    pub fn revoke_all_paired_tokens(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let n = conn
            .execute("UPDATE devices SET token_hash = NULL, is_live_lan = 0 WHERE token_hash IS NOT NULL", [])
            .map_err(|e| format!("revoke_all_paired_tokens failed: {e}"))?;
        Ok(n)
    }

    pub fn has_paired_devices(&self) -> bool {
        self.conn
            .lock()
            .ok()
            .and_then(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM devices WHERE token_hash IS NOT NULL",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .ok()
            })
            .unwrap_or(0)
            > 0
    }

    pub fn verify_device_token(&self, raw_token: &str) -> bool {
        if raw_token.trim().is_empty() {
            return false;
        }
        let candidate_hash = sha256_hex(raw_token.trim().as_bytes());
        let Ok(conn) = self.conn.lock() else {
            return false;
        };
        let Ok(mut stmt) = conn.prepare("SELECT token_hash FROM devices WHERE token_hash IS NOT NULL") else {
            return false;
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return false;
        };
        let mut matched = false;
        for h in rows.flatten() {
            if constant_time_eq_str(&h, &candidate_hash) {
                matched = true;
            }
        }
        matched
    }

    pub fn device_id_for_token(&self, raw_token: &str) -> Option<String> {
        let candidate_hash = sha256_hex(raw_token.trim().as_bytes());
        let conn = self.conn.lock().ok()?;
        let mut stmt = conn.prepare("SELECT id, token_hash FROM devices WHERE token_hash IS NOT NULL").ok()?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).ok()?;
        for (id, h) in rows.flatten() {
            if constant_time_eq_str(&h, &candidate_hash) {
                return Some(id);
            }
        }
        None
    }

    pub fn save_thread(&self, th: &MessageThread) -> Result<(), String> {
        let num_enc = self.vault.encrypt_str(&th.phone_number)?;
        let parts_json = serde_json::to_string(&th.participants).unwrap_or_else(|_| "[]".into());
        let col_json = serde_json::to_string(&th.avatar_color).unwrap_or_else(|_| "[0,120,212]".into());
        {
            let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
            conn.execute(
                "INSERT OR REPLACE INTO threads
                 (id, title, participants_json, phone_number_enc, is_group, pinned, muted, unread_count, birthday_today, avatar_color)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    th.id,
                    th.title,
                    parts_json,
                    num_enc,
                    th.is_group as i64,
                    th.pinned as i64,
                    th.muted as i64,
                    th.unread_count as i64,
                    th.birthday_today as i64,
                    col_json,
                ],
            )
            .map_err(|e| format!("save_thread failed: {e}"))?;
        }
        for m in &th.messages {
            self.append_message(&th.id, m)?;
        }
        Ok(())
    }

    pub fn append_message(&self, thread_id: &str, m: &ChatMessage) -> Result<(), String> {
        let body_enc = self.vault.encrypt_str(&m.body)?;
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO messages
             (id, thread_id, sender, body_enc, timestamp, from_me, attachment_name, attachment_kind)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                m.id,
                thread_id,
                m.sender,
                body_enc,
                m.timestamp.to_rfc3339(),
                m.from_me as i64,
                m.attachment_name,
                m.attachment_kind,
            ],
        )
        .map_err(|e| format!("append_message failed: {e}"))?;
        Ok(())
    }

    pub fn delete_thread(&self, thread_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM threads WHERE id = ?1", [thread_id])
            .map_err(|e| format!("delete_thread failed: {e}"))?;
        Ok(())
    }

    pub fn save_call(&self, c: &CallRecord) -> Result<(), String> {
        let num_enc = self.vault.encrypt_str(&c.number)?;
        let col_json = serde_json::to_string(&c.avatar_color).unwrap_or_else(|_| "[0,120,212]".into());
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO calls (id, name, number_enc, direction, timestamp, duration_secs, avatar_color)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                c.id,
                c.name,
                num_enc,
                format!("{:?}", c.direction),
                c.timestamp.to_rfc3339(),
                c.duration_secs as i64,
                col_json,
            ],
        )
        .map_err(|e| format!("save_call failed: {e}"))?;
        Ok(())
    }

    pub fn save_contact(&self, ct: &Contact) -> Result<(), String> {
        let nums_json = serde_json::to_string(&ct.phone_numbers).unwrap_or_else(|_| "[]".into());
        let nums_enc = self.vault.encrypt_str(&nums_json)?;
        let email_enc = match &ct.email {
            Some(em) => Some(self.vault.encrypt_str(em)?),
            None => None,
        };
        let col_json = serde_json::to_string(&ct.avatar_color).unwrap_or_else(|_| "[0,120,212]".into());
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO contacts (id, name, numbers_enc, email_enc, company, favorite, birthday_today, avatar_color)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                ct.id,
                ct.name,
                nums_enc,
                email_enc,
                ct.company,
                ct.favorite as i64,
                ct.birthday_today as i64,
                col_json,
            ],
        )
        .map_err(|e| format!("save_contact failed: {e}"))?;
        Ok(())
    }

    pub fn save_notification(&self, n: &NotificationItem) -> Result<(), String> {
        let t_enc = self.vault.encrypt_str(&n.title)?;
        let b_enc = self.vault.encrypt_str(&n.body)?;
        let acc_json = serde_json::to_string(&n.accent).unwrap_or_else(|_| "[0,120,212]".into());
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO notifications
             (id, app_name, title_enc, body_enc, timestamp, pinned, unread, supports_reply, accent)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                n.id,
                n.app_name,
                t_enc,
                b_enc,
                n.timestamp.to_rfc3339(),
                n.pinned as i64,
                n.unread as i64,
                n.supports_reply as i64,
                acc_json,
            ],
        )
        .map_err(|e| format!("save_notification failed: {e}"))?;
        Ok(())
    }

    pub fn delete_notification(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM notifications WHERE id = ?1", [id])
            .map_err(|e| format!("delete_notification failed: {e}"))?;
        Ok(())
    }

    pub fn clear_unpinned_notifications(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM notifications WHERE pinned = 0", [])
            .map_err(|e| format!("clear_unpinned_notifications failed: {e}"))?;
        Ok(())
    }

    /// Computes a privacy-safe SHA-256 fingerprint for an incoming notification (no plaintext stored).
    pub fn notification_fingerprint(app_name: &str, title: &str, body: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(app_name.trim().to_ascii_lowercase().as_bytes());
        h.update(b"\0");
        h.update(title.trim().as_bytes());
        h.update(b"\0");
        h.update(body.trim().as_bytes());
        hex::encode(h.finalize())
    }

    /// Persistent deduplication check against `notification_seen`.
    /// Returns `true` if this notification is new and should be shown; `false` if it is a repeat.
    /// - Same Android `sbn.key` + same content fingerprint: suppressed for 7 days (even if dismissed).
    /// - Different `sbn.key` + identical content fingerprint: suppressed for 60s (blocks OEM double-posts
    ///   while still allowing genuinely new identical replies like "Ok" a minute later).
    /// - Same `sbn.key` + changed title/body: produces a new fingerprint and passes through.
    pub fn check_and_mark_notification_seen(
        &self,
        notif_key: &str,
        app_name: &str,
        title: &str,
        body: &str,
        now_ms: i64,
    ) -> bool {
        const SAME_KEY_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
        const EMPTY_KEY_TTL_MS: i64 = 24 * 60 * 60 * 1000;
        const CONTENT_DUP_WINDOW_MS: i64 = 60 * 1000;
        const MAX_SEEN_ROWS: i64 = 2000;

        let fp = Self::notification_fingerprint(app_name, title, body);
        let Ok(conn) = self.conn.lock() else {
            return true;
        };
        let existing: Option<(String, i64)> = conn
            .query_row(
                "SELECT notif_key, seen_at_ms FROM notification_seen WHERE fingerprint = ?1",
                [fp.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        if let Some((prev_key, prev_ts)) = existing {
            let same_key = !notif_key.is_empty() && prev_key == notif_key;
            let window = if same_key {
                SAME_KEY_TTL_MS
            } else if notif_key.is_empty() {
                EMPTY_KEY_TTL_MS
            } else {
                CONTENT_DUP_WINDOW_MS
            };
            let age = now_ms.saturating_sub(prev_ts);
            if age >= 0 && age < window {
                return false;
            }
        }
        let _ = conn.execute(
            "INSERT OR REPLACE INTO notification_seen (fingerprint, notif_key, seen_at_ms) VALUES (?1,?2,?3)",
            params![fp, notif_key, now_ms],
        );
        let cutoff = now_ms.saturating_sub(SAME_KEY_TTL_MS);
        let _ = conn.execute("DELETE FROM notification_seen WHERE seen_at_ms < ?1", [cutoff]);
        let _ = conn.execute(
            "DELETE FROM notification_seen WHERE fingerprint NOT IN (
                SELECT fingerprint FROM notification_seen ORDER BY seen_at_ms DESC LIMIT ?1
            )",
            [MAX_SEEN_ROWS],
        );
        true
    }

    pub fn save_photo(&self, ph: &PhotoItem) -> Result<(), String> {
        let pal_json = serde_json::to_string(&ph.palette).unwrap_or_else(|_| "[]".into());
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO photos
             (id, filename, taken_at, width, height, size_bytes, favorite, palette_json, local_path, rotation_deg)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                ph.id,
                ph.filename,
                ph.taken_at.to_rfc3339(),
                ph.width as i64,
                ph.height as i64,
                ph.size_bytes as i64,
                ph.favorite as i64,
                pal_json,
                ph.local_path,
                ph.rotation_deg as i64,
            ],
        )
        .map_err(|e| format!("save_photo failed: {e}"))?;
        Ok(())
    }

    pub fn delete_photo(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM photos WHERE id = ?1", [id])
            .map_err(|e| format!("delete_photo failed: {e}"))?;
        Ok(())
    }

    pub fn save_transfer(&self, tr: &FileTransferItem, sha256: Option<&str>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO transfers
             (id, filename, size_bytes, outgoing, progress, status, timestamp, saved_path, sha256)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                tr.id,
                tr.filename,
                tr.size_bytes as i64,
                tr.outgoing as i64,
                tr.progress as f64,
                tr.status,
                tr.timestamp.to_rfc3339(),
                tr.saved_path,
                sha256,
            ],
        )
        .map_err(|e| format!("save_transfer failed: {e}"))?;
        Ok(())
    }

    pub fn update_transfer_status(&self, id: &str, status: &str, progress: f32) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "UPDATE transfers SET status = ?2, progress = ?3 WHERE id = ?1",
            params![id, status, progress as f64],
        )
        .map_err(|e| format!("update_transfer_status failed: {e}"))?;
        Ok(())
    }

    pub fn list_outgoing_transfers(&self) -> Vec<OutgoingFileMeta> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, filename, size_bytes, sha256, saved_path, status
             FROM transfers WHERE outgoing = 1 AND saved_path IS NOT NULL ORDER BY timestamp DESC LIMIT 50",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(OutgoingFileMeta {
                id: r.get(0)?,
                filename: r.get(1)?,
                size_bytes: r.get::<_, i64>(2)? as u64,
                sha256: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                saved_path: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                status: r.get(5)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn get_outgoing_transfer(&self, id: &str) -> Option<OutgoingFileMeta> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT id, filename, size_bytes, sha256, saved_path, status
             FROM transfers WHERE id = ?1 AND outgoing = 1 AND saved_path IS NOT NULL",
            [id],
            |r| {
                Ok(OutgoingFileMeta {
                    id: r.get(0)?,
                    filename: r.get(1)?,
                    size_bytes: r.get::<_, i64>(2)? as u64,
                    sha256: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    saved_path: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    status: r.get(5)?,
                })
            },
        )
        .ok()
    }

    pub fn save_browser_history(&self, item: &BrowserHistoryItem) -> Result<(), String> {
        let url_enc = self.vault.encrypt_str(&item.url)?;
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO browser_history (title, url_enc, device_name, visited_at) VALUES (?1,?2,?3,?4)",
            params![item.title, url_enc, item.device_name, item.visited_at.to_rfc3339()],
        )
        .map_err(|e| format!("save_browser_history failed: {e}"))?;
        Ok(())
    }

    pub fn save_clipboard(&self, text: &str, direction: &str, ts_ms: i64) -> Result<(), String> {
        let enc = self.vault.encrypt_str(text)?;
        let ts = if ts_ms > 0 {
            chrono::DateTime::from_timestamp_millis(ts_ms)
                .map(|d| d.with_timezone(&Local))
                .unwrap_or_else(Local::now)
        } else {
            Local::now()
        };
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute(
            "INSERT INTO clipboard_history (text_enc, direction, timestamp) VALUES (?1,?2,?3)",
            params![enc, direction, ts.to_rfc3339()],
        )
        .map_err(|e| format!("save_clipboard failed: {e}"))?;
        Ok(())
    }

    pub fn log_audit(&self, event_type: &str, detail: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO audit_log (event_type, detail, timestamp) VALUES (?1,?2,?3)",
                params![event_type, detail, Local::now().to_rfc3339()],
            );
        }
    }

    pub fn audit_count(&self) -> usize {
        self.conn
            .lock()
            .ok()
            .and_then(|c| c.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get::<_, i64>(0)).ok())
            .unwrap_or(0) as usize
    }

    pub fn recent_audit_entries(&self, limit: usize) -> Vec<AuditEntry> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, event_type, detail, timestamp FROM audit_log ORDER BY id DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([limit as i64], |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                event_type: r.get(1)?,
                detail: r.get(2)?,
                timestamp: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn save_apps(&self, apps: &[crate::state::PhoneAppItem]) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let _ = conn.execute("DELETE FROM apps", []);
        for a in apps {
            let acc_json = serde_json::to_string(&a.accent).unwrap_or_else(|_| "[0,120,212]".into());
            let _ = conn.execute(
                "INSERT OR REPLACE INTO apps (id, name, package_name, category, favorite, recent, accent, glyph)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    a.id,
                    a.name,
                    a.package_name,
                    a.category,
                    a.favorite as i64,
                    a.recent as i64,
                    acc_json,
                    a.glyph,
                ],
            );
        }
        Ok(())
    }

    pub fn delete_known_sample_rows(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute_batch(
            "DELETE FROM devices WHERE id LIKE 'sample-%';
             DELETE FROM messages WHERE thread_id IN ('t1','t2','t3','t4');
             DELETE FROM threads WHERE id IN ('t1','t2','t3','t4');
             DELETE FROM calls WHERE id IN ('c1','c2','c3','c4');
             DELETE FROM contacts WHERE id IN ('ct1','ct2','ct3','ct4','ct5');
             DELETE FROM notifications WHERE id IN ('n1','n2','n3','n4');
             DELETE FROM photos WHERE local_path IS NULL;
             DELETE FROM browser_history WHERE device_name LIKE '%Sample%';",
        )
        .map_err(|e| format!("delete_known_sample_rows failed: {e}"))?;
        Ok(())
    }

    pub fn clear_sample_data(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute_batch(
            "DELETE FROM devices WHERE id LIKE 'sample-%';
             DELETE FROM messages;
             DELETE FROM threads;
             DELETE FROM calls;
             DELETE FROM contacts;
             DELETE FROM notifications;
             DELETE FROM photos WHERE local_path IS NULL;
             DELETE FROM browser_history;",
        )
        .map_err(|e| format!("clear_sample_data failed: {e}"))?;
        Ok(())
    }

    /// Wipes cached data synced from the previous phone when pairing or switching devices.
    /// Keeps paired device entries, transfer history, and security audit log intact.
    pub fn clear_synced_device_data(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute_batch(
            "DELETE FROM messages;
             DELETE FROM threads;
             DELETE FROM calls;
             DELETE FROM contacts;
             DELETE FROM notifications;
             DELETE FROM notification_seen;
             DELETE FROM apps;
             DELETE FROM photos;
             DELETE FROM clipboard_history;
             DELETE FROM browser_history;",
        )
        .map_err(|e| format!("clear_synced_device_data failed: {e}"))?;
        Ok(())
    }

    pub fn clear_contacts(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM contacts", [])
            .map_err(|e| format!("clear_contacts failed: {e}"))?;
        Ok(())
    }

    pub fn clear_calls(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM calls", [])
            .map_err(|e| format!("clear_calls failed: {e}"))?;
        Ok(())
    }

    pub fn clear_apps(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        conn.execute("DELETE FROM apps", [])
            .map_err(|e| format!("clear_apps failed: {e}"))?;
        Ok(())
    }

    pub fn export_redacted_diagnostics(&self, cert_fp: &str) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let count = |tbl: &str| -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0)).unwrap_or(0)
        };
        let obj = serde_json::json!({
            "app": "RustLink",
            "version": env!("CARGO_PKG_VERSION"),
            "generated_at": Local::now().to_rfc3339(),
            "encryption": {
                "transport": "TLS 1.2/1.3 (ECDSA P-256 self-signed)",
                "cert_fingerprint_sha256": cert_fp,
                "storage": "SQLite + AES-256-GCM (DPAPI-protected master key)",
                "token_storage": "SHA-256 hash with constant-time compare"
            },
            "counts": {
                "devices": count("devices"),
                "threads": count("threads"),
                "messages": count("messages"),
                "calls": count("calls"),
                "contacts": count("contacts"),
                "notifications": count("notifications"),
                "photos": count("photos"),
                "transfers": count("transfers"),
                "audit_events": count("audit_log")
            }
        });
        serde_json::to_string_pretty(&obj).map_err(|e| e.to_string())
    }
}

fn parse_rgb(s: &str, fallback: [u8; 3]) -> [u8; 3] {
    serde_json::from_str(s).unwrap_or(fallback)
}

fn parse_dt(s: &str) -> DateTime<Local> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Local))
        .unwrap_or_else(|_| Local::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_encrypts_message_bodies_at_rest() {
        let tmp = std::env::temp_dir().join(format!("rustlink_test_{}.db", uuid::Uuid::new_v4().simple()));
        let vault = Arc::new(Vault::from_raw_key([9u8; 32]));
        let db = EncryptedDb::open(&tmp, vault).unwrap();

        let th = MessageThread {
            id: "t1".into(),
            title: "Alice".into(),
            participants: vec!["Alice".into()],
            phone_number: "+15551234567".into(),
            is_group: false,
            pinned: false,
            muted: false,
            unread_count: 1,
            birthday_today: false,
            avatar_color: [1, 2, 3],
            messages: vec![ChatMessage {
                id: "m1".into(),
                sender: "Alice".into(),
                body: "TopSecretMessageBody987!".into(),
                timestamp: Local::now(),
                from_me: false,
                attachment_name: None,
                attachment_kind: None,
            }],
        };
        db.save_thread(&th).unwrap();

        // Raw DB bytes must NEVER contain plaintext secret message or phone number
        let raw_row: String = db
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT body_enc FROM messages WHERE id='m1'", [], |r| r.get(0))
            .unwrap();
        assert!(raw_row.starts_with("v1:"));
        assert!(!raw_row.contains("TopSecretMessageBody987"));

        let raw_num: String = db
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT phone_number_enc FROM threads WHERE id='t1'", [], |r| r.get(0))
            .unwrap();
        assert!(raw_num.starts_with("v1:"));
        assert!(!raw_num.contains("5551234567"));

        // Decrypted reload must match exactly
        let reloaded = db.load_into_app_data(&AppData::empty());
        assert_eq!(reloaded.threads.len(), 1);
        assert_eq!(reloaded.threads[0].phone_number, "+15551234567");
        assert_eq!(reloaded.threads[0].messages[0].body, "TopSecretMessageBody987!");

        // Token hashing + constant-time verify
        let mut dev = AppData::with_sample_data().devices.remove(0);
        dev.id = "lan-test".into();
        db.save_device(&dev, Some("super-secret-token")).unwrap();
        assert!(db.verify_device_token("super-secret-token"));
        assert!(!db.verify_device_token("wrong-token"));

        drop(db);
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("db-wal"));
        let _ = std::fs::remove_file(tmp.with_extension("db-shm"));
    }

    #[test]
    fn clear_synced_device_data_wipes_old_phone_rows_and_keeps_devices_and_transfers() {
        let tmp = std::env::temp_dir().join(format!("rustlink_switch_test_{}.db", uuid::Uuid::new_v4().simple()));
        let vault = Arc::new(Vault::from_raw_key([7u8; 32]));
        let db = EncryptedDb::open(&tmp, vault).unwrap();

        let sample = AppData::with_sample_data();
        db.seed_from_app_data(&sample).unwrap();
        let tr = FileTransferItem {
            id: "tr1".into(),
            filename: "keep.txt".into(),
            size_bytes: 12,
            outgoing: true,
            progress: 1.0,
            status: "Downloaded by phone".into(),
            timestamp: Local::now(),
            saved_path: Some("C:\\tmp\\keep.txt".into()),
            sha256: None,
            bytes_done: 12,
            speed_bps: 0,
        };
        db.save_transfer(&tr, None).unwrap();

        db.clear_synced_device_data().unwrap();
        let reloaded = db.load_into_app_data(&AppData::empty());
        assert!(reloaded.threads.is_empty());
        assert!(reloaded.calls.is_empty());
        assert!(reloaded.contacts.is_empty());
        assert!(reloaded.notifications.is_empty());
        assert!(reloaded.photos.is_empty());
        assert!(reloaded.apps.is_empty());
        assert!(!reloaded.devices.is_empty());
        assert_eq!(reloaded.transfers.len(), 1);

        drop(db);
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("db-wal"));
        let _ = std::fs::remove_file(tmp.with_extension("db-shm"));
    }

    #[test]
    fn notification_dedupe_blocks_repeats_and_allows_updates() {
        let tmp = std::env::temp_dir().join(format!("rustlink_notif_dedupe_{}.db", uuid::Uuid::new_v4().simple()));
        let vault = Arc::new(Vault::from_raw_key([9u8; 32]));
        let db = EncryptedDb::open(&tmp, vault).unwrap();
        let t0 = 1_798_700_000_000i64;

        // First arrival allowed; exact repeat with same key suppressed even after deleting card
        assert!(db.check_and_mark_notification_seen("0|wa|1", "WhatsApp", "Mom", "Hi", t0));
        assert!(!db.check_and_mark_notification_seen("0|wa|1", "WhatsApp", "Mom", "Hi", t0 + 5_000));
        assert!(!db.check_and_mark_notification_seen("0|wa|1", "WhatsApp", "Mom", "Hi", t0 + 3_600_000));

        // Same key with updated content passes through
        assert!(db.check_and_mark_notification_seen("0|wa|1", "WhatsApp", "Mom", "Hi, call me", t0 + 6_000));

        // Different key with identical text suppressed within 60s, allowed after 61s
        assert!(!db.check_and_mark_notification_seen("0|wa|2", "WhatsApp", "Mom", "Hi, call me", t0 + 20_000));
        assert!(db.check_and_mark_notification_seen("0|wa|2", "WhatsApp", "Mom", "Hi, call me", t0 + 67_000));

        // Switching phones resets notification_seen
        db.clear_synced_device_data().unwrap();
        assert!(db.check_and_mark_notification_seen("0|wa|1", "WhatsApp", "Mom", "Hi", t0 + 70_000));

        drop(db);
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(tmp.with_extension("db-wal"));
        let _ = std::fs::remove_file(tmp.with_extension("db-shm"));
    }
}

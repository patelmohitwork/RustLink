use std::ffi::OsStr;
use std::process::Command;

/// Creates a `Command` that never flashes a console window on Windows GUI builds.
pub fn hidden_command<S: AsRef<OsStr>>(program: S) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn detect_windows_dark_theme() -> bool {
    #[cfg(target_os = "windows")]
    {
        let out = hidden_command("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                "AppsUseLightTheme",
            ])
            .output();
        if let Ok(output) = out {
            let text = String::from_utf8_lossy(&output.stdout);
            if text.contains("0x0") {
                return true;
            }
            if text.contains("0x1") {
                return false;
            }
        }
        true
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

pub fn format_startup_command(exe_path: &str, open_in_foreground: bool) -> String {
    if open_in_foreground {
        format!("\"{exe_path}\"")
    } else {
        format!("\"{exe_path}\" --background")
    }
}

pub fn is_run_at_startup_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        hidden_command("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "RustLink",
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn set_run_at_startup(enabled: bool, open_in_foreground: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {e}"))?;
            let val = format_startup_command(&exe.to_string_lossy(), open_in_foreground);
            let status = hidden_command("reg")
                .args(["add", key, "/v", "RustLink", "/t", "REG_SZ", "/d", &val, "/f"])
                .status()
                .map_err(|e| format!("reg add failed: {e}"))?;
            if status.success() {
                Ok(())
            } else {
                Err("Windows declined startup registry write.".into())
            }
        } else {
            let _ = hidden_command("reg")
                .args(["delete", key, "/v", "RustLink", "/f"])
                .status();
            Ok(())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (enabled, open_in_foreground);
        Ok(())
    }
}

pub fn share_queue_dir() -> std::path::PathBuf {
    crate::settings::AppSettings::config_dir().join("share_queue")
}

pub fn enqueue_share_paths(paths: &[std::path::PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let dir = share_queue_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create share queue dir: {e}"))?;
    let list: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let json = serde_json::to_string(&list).map_err(|e| format!("Serialize share queue: {e}"))?;
    let file = dir.join(format!("{}.json", uuid::Uuid::new_v4().simple()));
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("Write share queue failed: {e}"))?;
    std::fs::rename(&tmp, &file).map_err(|e| format!("Commit share queue failed: {e}"))
}

pub fn drain_share_queue() -> Vec<std::path::PathBuf> {
    let dir = share_queue_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(&p) {
            if let Ok(items) = serde_json::from_str::<Vec<String>>(&raw) {
                for s in items {
                    let pb = std::path::PathBuf::from(s);
                    if pb.exists() && pb.is_file() {
                        out.push(pb);
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&p);
    }
    out
}

#[cfg(target_os = "windows")]
fn send_to_shortcut_path() -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        std::path::PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("SendTo")
            .join("Share with RustLink.lnk"),
    )
}

pub fn is_share_shortcut_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        let reg_ok = hidden_command("reg")
            .args([
                "query",
                r"HKCU\Software\Classes\*\shell\RustLinkShare",
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let lnk_ok = send_to_shortcut_path().is_some_and(|p| p.exists());
        reg_ok && lnk_ok
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn set_share_shortcut_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let base_key = r"HKCU\Software\Classes\*\shell\RustLinkShare";
        let cmd_key = r"HKCU\Software\Classes\*\shell\RustLinkShare\command";
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("Cannot resolve exe path: {e}"))?;
            let exe_s = exe.to_string_lossy().to_string();
            let icon_val = format!("\"{exe_s}\",0");
            let cmd_val = format!("\"{exe_s}\" --share \"%1\"");

            let s1 = hidden_command("reg")
                .args(["add", base_key, "/ve", "/t", "REG_SZ", "/d", "Share with RustLink", "/f"])
                .status()
                .map_err(|e| format!("reg add shell label failed: {e}"))?;
            let s2 = hidden_command("reg")
                .args(["add", base_key, "/v", "Icon", "/t", "REG_SZ", "/d", &icon_val, "/f"])
                .status()
                .map_err(|e| format!("reg add shell icon failed: {e}"))?;
            let s3 = hidden_command("reg")
                .args(["add", cmd_key, "/ve", "/t", "REG_SZ", "/d", &cmd_val, "/f"])
                .status()
                .map_err(|e| format!("reg add shell command failed: {e}"))?;
            if !(s1.success() && s2.success() && s3.success()) {
                return Err("Windows declined context-menu registry write.".into());
            }

            if let Some(lnk) = send_to_shortcut_path() {
                if let Some(parent) = lnk.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let esc_lnk = lnk.to_string_lossy().replace('\'', "''");
                let esc_exe = exe_s.replace('\'', "''");
                let ps = format!(
                    "$ws = New-Object -ComObject WScript.Shell; \
                     $sc = $ws.CreateShortcut('{esc_lnk}'); \
                     $sc.TargetPath = '{esc_exe}'; \
                     $sc.Arguments = '--share'; \
                     $sc.IconLocation = '{esc_exe},0'; \
                     $sc.Description = 'Share with RustLink'; \
                     $sc.Save();"
                );
                let s4 = hidden_command("powershell")
                    .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                    .status()
                    .map_err(|e| format!("SendTo shortcut failed: {e}"))?;
                if !s4.success() {
                    return Err("Could not create Send to shortcut.".into());
                }
            }
            Ok(())
        } else {
            let _ = hidden_command("reg")
                .args(["delete", base_key, "/f"])
                .status();
            if let Some(lnk) = send_to_shortcut_path() {
                let _ = std::fs::remove_file(lnk);
            }
            Ok(())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enabled;
        Ok(())
    }
}

#[cfg(test)]
mod startup_tests {
    use super::{format_startup_command, sanitize_toast_text, xml_escape};

    #[test]
    fn startup_command_quotes_exe_and_sets_background_flag() {
        assert_eq!(
            format_startup_command(r"C:\Program Files\RustLink\rustlink.exe", false),
            "\"C:\\Program Files\\RustLink\\rustlink.exe\" --background"
        );
        assert_eq!(
            format_startup_command(r"D:\RUSTLINK\target\release\rustlink.exe", true),
            "\"D:\\RUSTLINK\\target\\release\\rustlink.exe\""
        );
    }

    #[test]
    fn toast_text_sanitizes_control_chars_and_truncates() {
        let s = sanitize_toast_text("Hi\r\nfrom\t$env:USER\u{0007}  😊", 50);
        assert_eq!(s, "Hi from $env:USER 😊");
        let long = sanitize_toast_text(&"a".repeat(30), 10);
        assert_eq!(long.chars().count(), 10);
        assert!(long.ends_with('…'));
        assert_eq!(xml_escape("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
        assert_eq!(super::progress_toast_tag("ab-12_cd34ef567890"), "rl_ab12cd34ef56");
        assert_eq!(super::progress_toast_tag("---"), "rl_default");
        let px = super::build_progress_toast_xml("Receiving", "video.mp4", "");
        assert!(px.contains(r#"value="{progressValue}""#));
        assert!(px.contains(r#"valueStringOverride="{progressString}""#));
        assert!(px.contains(r#"status="{progressStatus}""#));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn action_toast_xml_escapes_and_includes_button() {
        let xml = super::build_action_toast_xml("OTP <b>123456</b>", "From Bank", "", "Copy 123456", "copy_otp:123456");
        assert!(xml.contains("&lt;b&gt;123456&lt;/b&gt;"));
        assert!(xml.contains(r#"content="Copy 123456""#));
        assert!(xml.contains(r#"arguments="copy_otp:123456""#));
        assert!(xml.contains(r#"<actions>"#));
    }
}

pub fn open_path_or_url(target: &str) {
    let _ = open::that(target);
}

pub fn get_clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok().and_then(|mut cb| cb.get_text().ok())
}

pub fn set_clipboard_text(text: &str) -> bool {
    arboard::Clipboard::new()
        .ok()
        .map(|mut cb| cb.set_text(text.to_string()).is_ok())
        .unwrap_or(false)
}

pub fn local_lan_ip() -> String {
    local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

pub fn sha256_file_hex(path: &std::path::Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex::encode(hasher.finalize()))
}

/// Marks a directory hidden on Windows (`FILE_ATTRIBUTE_HIDDEN`).
pub fn mark_dir_hidden(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x02;
        const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetFileAttributesW(lp_file_name: *const u16) -> u32;
            fn SetFileAttributesW(lp_file_name: *const u16, dw_file_attributes: u32) -> i32;
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            let cur = GetFileAttributesW(wide.as_ptr());
            if cur != INVALID_FILE_ATTRIBUTES && (cur & FILE_ATTRIBUTE_HIDDEN) == 0 {
                let _ = SetFileAttributesW(wide.as_ptr(), cur | FILE_ATTRIBUTE_HIDDEN);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn sanitize_toast_text(s: &str, max_chars: usize) -> String {
    let cleaned: String = s
        .replace(['\r', '\n', '\t'], " ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > max_chars {
        let cut: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        trimmed
    }
}

#[cfg(target_os = "windows")]
fn toast_logo_path() -> Option<std::path::PathBuf> {
    let dir = crate::settings::AppSettings::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("rustlink_logo.png");
    if !path.exists() {
        const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
        let _ = std::fs::write(&path, LOGO_PNG);
    }
    path.exists().then_some(path)
}

#[cfg(target_os = "windows")]
fn query_reg_dword(key: &str, value_name: &str) -> Option<u32> {
    let out = hidden_command("reg.exe")
        .args(["query", key, "/v", value_name])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    let line = txt.lines().find(|l| l.contains(value_name))?;
    let tok = line.split_whitespace().last()?;
    if let Some(hex) = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        tok.parse::<u32>().ok()
    }
}

/// Registers RustLink's per-user AppUserModelId (`RustLink`) so Windows 10/11 lists RustLink in
/// Settings → System → Notifications and displays the RustLink name and icon on native toast banners.
pub fn ensure_windows_toast_registered() {
    #[cfg(target_os = "windows")]
    {
        let key = r"HKCU\Software\Classes\AppUserModelId\RustLink";
        let _ = hidden_command("reg.exe")
            .args(["add", key, "/v", "DisplayName", "/t", "REG_SZ", "/d", "RustLink", "/f"])
            .output();
        let _ = hidden_command("reg.exe")
            .args(["add", key, "/v", "ShowInSettings", "/t", "REG_DWORD", "/d", "1", "/f"])
            .output();
        if let Some(logo) = toast_logo_path() {
            let logo_str = logo.to_string_lossy().to_string();
            let _ = hidden_command("reg.exe")
                .args(["add", key, "/v", "IconUri", "/t", "REG_SZ", "/d", &logo_str, "/f"])
                .output();
        }
    }
}

/// Returns `Some(reason)` when Windows itself is suppressing desktop toast banners for RustLink.
pub fn windows_toast_block_reason() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        if query_reg_dword(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\PushNotifications",
            "ToastEnabled",
        ) == Some(0)
        {
            return Some(
                "Windows notifications are turned off on this PC (Settings → System → Notifications). Turn them on to see RustLink pop-ups."
                    .into(),
            );
        }
        if query_reg_dword(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\RustLink",
            "Enabled",
        ) == Some(0)
        {
            return Some(
                "Notifications for RustLink are turned off in Windows Settings → System → Notifications."
                    .into(),
            );
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
enum WinrtToastCmd {
    Show {
        title: String,
        body: String,
        otp_code: Option<String>,
    },
    Progress {
        transfer_id: String,
        title: String,
        item_label: String,
        progress: Option<f32>,
        value_text: String,
        status_text: String,
        seq: u32,
        is_initial: bool,
    },
    DismissProgress {
        transfer_id: String,
    },
}

#[cfg(target_os = "windows")]
fn toast_logo_xml() -> String {
    toast_logo_path()
        .map(|p| {
            let u = format!("file:///{}", p.to_string_lossy().replace('\\', "/"));
            format!(r#"<image placement="appLogoOverride" src="{}"/>"#, xml_escape(&u))
        })
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn build_action_toast_xml(
    title: &str,
    body: &str,
    logo_xml: &str,
    action_label: &str,
    action_arg: &str,
) -> String {
    let t = xml_escape(&sanitize_toast_text(title, 100));
    let b = xml_escape(&sanitize_toast_text(body, 220));
    let al = xml_escape(&sanitize_toast_text(action_label, 40));
    let aa = xml_escape(action_arg);
    format!(
        r#"<toast><visual><binding template="ToastGeneric">{logo_xml}<text>{t}</text><text>{b}</text></binding></visual><actions><action content="{al}" arguments="{aa}" activationType="foreground"/></actions></toast>"#
    )
}

#[cfg(target_os = "windows")]
fn winrt_show_toast(title: &str, body: &str, otp_code: Option<&str>) -> Result<(), String> {
    use windows::core::{HSTRING, IInspectable};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    let logo_xml = toast_logo_xml();
    let xml_str = if let Some(code) = otp_code {
        build_action_toast_xml(title, body, &logo_xml, &format!("Copy {code}"), &format!("copy_otp:{code}"))
    } else {
        let t = xml_escape(&sanitize_toast_text(title, 100));
        let b = xml_escape(&sanitize_toast_text(body, 220));
        format!(
            r#"<toast><visual><binding template="ToastGeneric">{logo_xml}<text>{t}</text><text>{b}</text></binding></visual></toast>"#
        )
    };
    let doc = XmlDocument::new().map_err(|e| format!("XmlDocument::new: {e}"))?;
    doc.LoadXml(&HSTRING::from(xml_str))
        .map_err(|e| format!("LoadXml: {e}"))?;
    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| format!("CreateToastNotification: {e}"))?;
    if let Some(code) = otp_code {
        let code_owned = code.to_string();
        let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            let _ = set_clipboard_text(&code_owned);
            Ok(())
        });
        let _ = toast.Activated(&handler);
    }
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("RustLink"))
        .map_err(|e| format!("CreateToastNotifierWithId: {e}"))?;
    notifier.Show(&toast).map_err(|e| format!("Show: {e}"))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn winrt_upsert_progress(
    transfer_id: &str,
    title: &str,
    item_label: &str,
    progress: Option<f32>,
    value_text: &str,
    status_text: &str,
    seq: u32,
    is_initial: bool,
) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{
        NotificationData, ToastNotification, ToastNotificationManager,
    };

    let tag = HSTRING::from(progress_toast_tag(transfer_id));
    let group = HSTRING::from(TOAST_PROGRESS_GROUP);
    let val = match progress {
        Some(p) => format!("{:.3}", p.clamp(0.0, 1.0)),
        None => "indeterminate".to_string(),
    };
    let v_str = sanitize_toast_text(value_text, 40);
    let s_str = sanitize_toast_text(status_text, 80);

    let data = NotificationData::new().map_err(|e| format!("NotificationData::new: {e}"))?;
    let vals = data.Values().map_err(|e| format!("data.Values: {e}"))?;
    vals.Insert(&HSTRING::from("progressValue"), &HSTRING::from(val))
        .map_err(|e| format!("Insert progressValue: {e}"))?;
    vals.Insert(&HSTRING::from("progressString"), &HSTRING::from(v_str))
        .map_err(|e| format!("Insert progressString: {e}"))?;
    vals.Insert(&HSTRING::from("progressStatus"), &HSTRING::from(s_str))
        .map_err(|e| format!("Insert progressStatus: {e}"))?;
    data.SetSequenceNumber(seq)
        .map_err(|e| format!("SetSequenceNumber: {e}"))?;

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("RustLink"))
        .map_err(|e| format!("CreateToastNotifierWithId: {e}"))?;
    if is_initial {
        let xml_str = build_progress_toast_xml(title, item_label, &toast_logo_xml());
        let doc = XmlDocument::new().map_err(|e| format!("XmlDocument::new: {e}"))?;
        doc.LoadXml(&HSTRING::from(xml_str))
            .map_err(|e| format!("LoadXml: {e}"))?;
        let toast = ToastNotification::CreateToastNotification(&doc)
            .map_err(|e| format!("CreateToastNotification: {e}"))?;
        toast.SetTag(&tag).map_err(|e| format!("SetTag: {e}"))?;
        toast.SetGroup(&group).map_err(|e| format!("SetGroup: {e}"))?;
        toast.SetData(&data).map_err(|e| format!("SetData: {e}"))?;
        notifier.Show(&toast).map_err(|e| format!("Show: {e}"))?;
    } else {
        let _ = notifier.UpdateWithTagAndGroup(&data, &tag, &group);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn winrt_dismiss_progress(transfer_id: &str) {
    use windows::core::HSTRING;
    use windows::UI::Notifications::ToastNotificationManager;
    if let Ok(history) = ToastNotificationManager::History() {
        let _ = history.RemoveGroupedTagWithId(
            &HSTRING::from(progress_toast_tag(transfer_id)),
            &HSTRING::from(TOAST_PROGRESS_GROUP),
            &HSTRING::from("RustLink"),
        );
    }
}

#[cfg(target_os = "windows")]
fn winrt_toast_tx() -> &'static std::sync::mpsc::Sender<WinrtToastCmd> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<WinrtToastCmd>> =
        std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<WinrtToastCmd>();
        std::thread::Builder::new()
            .name("rl-winrt-toast".into())
            .spawn(move || {
                use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
                let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        WinrtToastCmd::Show { title, body, otp_code } => {
                            if winrt_show_toast(&title, &body, otp_code.as_deref()).is_err() {
                                crate::tray::show_balloon(&title, &body);
                            }
                        }
                        WinrtToastCmd::Progress {
                            transfer_id,
                            title,
                            item_label,
                            progress,
                            value_text,
                            status_text,
                            seq,
                            is_initial,
                        } => {
                            let _ = winrt_upsert_progress(
                                &transfer_id,
                                &title,
                                &item_label,
                                progress,
                                &value_text,
                                &status_text,
                                seq,
                                is_initial,
                            );
                        }
                        WinrtToastCmd::DismissProgress { transfer_id } => {
                            winrt_dismiss_progress(&transfer_id);
                        }
                    }
                }
                if hr.is_ok() {
                    unsafe { CoUninitialize() };
                }
            })
            .ok();
        tx
    })
}

/// Non-blocking native Windows WinRT Toast notification (zero PowerShell spawn) with instant
/// Win32 tray balloon fallback if WinRT returns an error.
pub fn show_windows_toast(title: &str, body: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = winrt_toast_tx().send(WinrtToastCmd::Show {
            title: sanitize_toast_text(title, 100),
            body: sanitize_toast_text(body, 220),
            otp_code: None,
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body);
    }
}

/// Native Windows WinRT Toast with an interactive **Copy {code}** button wired directly to the
/// Windows clipboard in-process (zero PowerShell spawn).
pub fn show_windows_otp_toast(title: &str, body: &str, otp_code: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = winrt_toast_tx().send(WinrtToastCmd::Show {
            title: sanitize_toast_text(title, 100),
            body: sanitize_toast_text(body, 220),
            otp_code: Some(otp_code.to_string()),
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body, otp_code);
    }
}

const TOAST_PROGRESS_GROUP: &str = "rl_xfer";

/// Builds a short alphanumeric Windows Toast tag (<= 15 chars, compatible with Win10/11).
pub fn progress_toast_tag(transfer_id: &str) -> String {
    let hex: String = transfer_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    if hex.is_empty() {
        "rl_default".to_string()
    } else {
        format!("rl_{hex}")
    }
}

fn build_progress_toast_xml(title: &str, item_label: &str, logo_xml: &str) -> String {
    let t = xml_escape(&sanitize_toast_text(title, 80));
    let item = xml_escape(&sanitize_toast_text(item_label, 120));
    format!(
        r#"<toast><visual><binding template="ToastGeneric">{logo_xml}<text>{t}</text><progress title="{item}" value="{{progressValue}}" valueStringOverride="{{progressString}}" status="{{progressStatus}}"/></binding></visual></toast>"#
    )
}

/// Shows or silently updates a native Windows WinRT Toast `<progress>` bar on a single FIFO
/// worker thread (zero PowerShell spawn) so `Show` always precedes `Update`.
pub fn upsert_windows_progress_toast(
    transfer_id: &str,
    title: &str,
    item_label: &str,
    progress: Option<f32>,
    value_text: &str,
    status_text: &str,
    seq: u32,
    is_initial: bool,
) {
    #[cfg(target_os = "windows")]
    {
        let _ = winrt_toast_tx().send(WinrtToastCmd::Progress {
            transfer_id: transfer_id.to_string(),
            title: title.to_string(),
            item_label: item_label.to_string(),
            progress,
            value_text: value_text.to_string(),
            status_text: status_text.to_string(),
            seq,
            is_initial,
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (transfer_id, title, item_label, progress, value_text, status_text, seq, is_initial);
    }
}

/// Removes an active transfer progress toast from Windows Action Center / banner history.
pub fn dismiss_windows_progress_toast(transfer_id: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = winrt_toast_tx().send(WinrtToastCmd::DismissProgress {
            transfer_id: transfer_id.to_string(),
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = transfer_id;
    }
}

#[cfg(target_os = "windows")]
#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: *mut std::ffi::c_void, fdw_sound: u32) -> i32;
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBeep(u_type: u32) -> i32;
}

/// Plays a native looping Windows ring/alarm WAV via winmm.dll with zero subprocess flash.
pub fn play_ring_alert_sound() {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        const SND_ASYNC: u32 = 0x0001;
        const SND_LOOP: u32 = 0x0008;
        const SND_FILENAME: u32 = 0x0002_0000;
        const SND_NODEFAULT: u32 = 0x0002;
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let candidates = [
            "Ring01.wav",
            "Ring05.wav",
            "Alarm01.wav",
            "Alarm02.wav",
            "Windows Notify System Generic.wav",
        ];
        for name in candidates {
            let path = std::path::Path::new(&windir).join("Media").join(name);
            if path.exists() {
                let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
                wide.push(0);
                // SAFETY: `wide` is NUL-terminated UTF-16 and SND_ASYNC reads it synchronously before returning.
                let ok = unsafe {
                    PlaySoundW(
                        wide.as_ptr(),
                        std::ptr::null_mut(),
                        SND_FILENAME | SND_ASYNC | SND_LOOP | SND_NODEFAULT,
                    )
                };
                if ok != 0 {
                    return;
                }
            }
        }
        unsafe {
            let _ = MessageBeep(0x40);
        }
    }
}

/// Stops any active looping Ring PC alert sound immediately.
pub fn stop_ring_alert_sound() {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: NULL sound pointer stops currently playing async sound per Win32 docs.
        unsafe {
            let _ = PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
        }
    }
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn K32EmptyWorkingSet(h_process: *mut std::ffi::c_void) -> i32;
}

/// Hints Windows to trim cold resident pages when idle/hidden in the system tray.
pub fn trim_working_set() {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: Operates on the current process handle with no external pointers.
        unsafe {
            let _ = K32EmptyWorkingSet(GetCurrentProcess());
        }
    }
}

/// Shows a native Windows error box so GUI-subsystem startup failures are never silent.
pub fn show_error_dialog(title: &str, message: &str) {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, utype: u32) -> i32;
        }
        let t: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let m: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: Both buffers are NUL-terminated UTF-16 slices that outlive the call.
        unsafe {
            MessageBoxW(0, m.as_ptr(), t.as_ptr(), 0x0000_0010);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("{title}: {message}");
    }
}

/// Probes the system OpenGL version via a tiny hidden WGL context (<10 ms).
/// Returns `true` when OpenGL 2.0+ is available (so `glow` can run at ~54 MB RAM),
/// or `false` on Hyper-V / RDP / Basic Display Adapters exposing only OpenGL 1.1.
pub fn supports_opengl_2() -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::{c_char, c_void, CStr};

        #[repr(C)]
        struct PixelFormatDescriptor {
            n_size: u16,
            n_version: u16,
            dw_flags: u32,
            i_pixel_type: u8,
            c_color_bits: u8,
            c_red_bits: u8,
            c_red_shift: u8,
            c_green_bits: u8,
            c_green_shift: u8,
            c_blue_bits: u8,
            c_blue_shift: u8,
            c_alpha_bits: u8,
            c_alpha_shift: u8,
            c_accum_bits: u8,
            c_accum_red_bits: u8,
            c_accum_green_bits: u8,
            c_accum_blue_bits: u8,
            c_accum_alpha_bits: u8,
            c_depth_bits: u8,
            c_stencil_bits: u8,
            c_aux_buffers: u8,
            i_layer_type: u8,
            b_reserved: u8,
            dw_layer_mask: u32,
            dw_visible_mask: u32,
            dw_damage_mask: u32,
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateWindowExW(
                ex_style: u32,
                class_name: *const u16,
                window_name: *const u16,
                style: u32,
                x: i32,
                y: i32,
                w: i32,
                h: i32,
                parent: isize,
                menu: isize,
                instance: isize,
                param: *const c_void,
            ) -> isize;
            fn DestroyWindow(hwnd: isize) -> i32;
            fn GetDC(hwnd: isize) -> isize;
            fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
        }
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn ChoosePixelFormat(hdc: isize, pfd: *const PixelFormatDescriptor) -> i32;
            fn SetPixelFormat(hdc: isize, format: i32, pfd: *const PixelFormatDescriptor) -> i32;
        }
        #[link(name = "opengl32")]
        unsafe extern "system" {
            fn wglCreateContext(hdc: isize) -> isize;
            fn wglMakeCurrent(hdc: isize, hglrc: isize) -> i32;
            fn wglDeleteContext(hglrc: isize) -> i32;
            fn glGetString(name: u32) -> *const c_char;
        }

        const GL_VERSION: u32 = 0x1F02;
        const PFD_DRAW_TO_WINDOW: u32 = 0x0000_0004;
        const PFD_SUPPORT_OPENGL: u32 = 0x0000_0020;
        const PFD_DOUBLEBUFFER: u32 = 0x0000_0001;

        // SAFETY: Uses a temporary hidden STATIC window and cleans up all Win32/WGL handles.
        unsafe {
            let cls: Vec<u16> = "STATIC".encode_utf16().chain(std::iter::once(0)).collect();
            let title: [u16; 1] = [0];
            let hinst = GetModuleHandleW(std::ptr::null());
            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                1,
                1,
                0,
                0,
                hinst,
                std::ptr::null(),
            );
            if hwnd == 0 {
                return false;
            }
            let hdc = GetDC(hwnd);
            if hdc == 0 {
                DestroyWindow(hwnd);
                return false;
            }
            let pfd = PixelFormatDescriptor {
                n_size: std::mem::size_of::<PixelFormatDescriptor>() as u16,
                n_version: 1,
                dw_flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                i_pixel_type: 0,
                c_color_bits: 32,
                c_red_bits: 0,
                c_red_shift: 0,
                c_green_bits: 0,
                c_green_shift: 0,
                c_blue_bits: 0,
                c_blue_shift: 0,
                c_alpha_bits: 0,
                c_alpha_shift: 0,
                c_accum_bits: 0,
                c_accum_red_bits: 0,
                c_accum_green_bits: 0,
                c_accum_blue_bits: 0,
                c_accum_alpha_bits: 0,
                c_depth_bits: 24,
                c_stencil_bits: 8,
                c_aux_buffers: 0,
                i_layer_type: 0,
                b_reserved: 0,
                dw_layer_mask: 0,
                dw_visible_mask: 0,
                dw_damage_mask: 0,
            };
            let pf = ChoosePixelFormat(hdc, &pfd);
            let mut ok = false;
            if pf != 0 && SetPixelFormat(hdc, pf, &pfd) != 0 {
                let ctx = wglCreateContext(hdc);
                if ctx != 0 {
                    if wglMakeCurrent(hdc, ctx) != 0 {
                        let ptr = glGetString(GL_VERSION);
                        if !ptr.is_null()
                            && let Ok(ver) = CStr::from_ptr(ptr).to_str()
                        {
                            let major = ver
                                .split(|c: char| !c.is_ascii_digit())
                                .find(|s| !s.is_empty())
                                .and_then(|s| s.parse::<u32>().ok())
                                .unwrap_or(0);
                            ok = major >= 2;
                        }
                        wglMakeCurrent(0, 0);
                    }
                    wglDeleteContext(ctx);
                }
            }
            ReleaseDC(hwnd, hdc);
            DestroyWindow(hwnd);
            ok
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub download_url: String,
    pub exe_download_url: Option<String>,
    pub exe_sha256: Option<String>,
}

pub fn parse_semver_tuple(raw: &str) -> (u32, u32, u32) {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn parse_github_sha256_digest(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let hex_part = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed)
        .trim()
        .to_ascii_lowercase();
    if hex_part.len() == 64 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex_part)
    } else {
        None
    }
}

pub fn verify_sha256_hex(actual_hex: &str, expected_hex: &str) -> bool {
    let Some(exp) = parse_github_sha256_digest(expected_hex) else {
        return false;
    };
    let act = actual_hex.trim().to_ascii_lowercase();
    act.len() == 64 && crate::crypto::constant_time_eq_str(&act, &exp)
}

/// Checks GitHub Releases API for a newer RustLink version using Windows' built-in
/// `curl.exe` with `CREATE_NO_WINDOW` (zero console flash, zero extra crate bloat).
pub fn check_latest_github_release() -> Result<UpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let out = hidden_command("curl.exe")
        .args([
            "-fsSL",
            "--max-time",
            "10",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: RustLink-Desktop",
            "https://api.github.com/repos/patelmohitwork/RustLink/releases/latest",
        ])
        .output()
        .map_err(|e| format!("Failed to invoke curl.exe: {e}"))?;
    if !out.status.success() {
        return Err(format!("GitHub API request failed ({})", out.status));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Invalid GitHub API response: {e}"))?;
    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "No published release found yet.".to_string())?;
    let latest_clean = tag.trim_start_matches(['v', 'V']).to_string();
    let release_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or("https://github.com/patelmohitwork/RustLink/releases/latest")
        .to_string();
    let mut zip_url: Option<String> = None;
    let mut exe_download_url: Option<String> = None;
    let mut exe_sha256: Option<String> = None;
    if let Some(arr) = v.get("assets").and_then(|x| x.as_array()) {
        for a in arr {
            let Some(name) = a.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let url = a
                .get("browser_download_url")
                .and_then(|u| u.as_str())
                .map(|s| s.to_string());
            if name.ends_with("-windows-x64.zip") && zip_url.is_none() {
                zip_url = url;
            } else if name.eq_ignore_ascii_case("rustlink.exe") {
                exe_download_url = url;
                exe_sha256 = a
                    .get("digest")
                    .and_then(|d| d.as_str())
                    .and_then(parse_github_sha256_digest);
            }
        }
    }
    let download_url = zip_url.unwrap_or(release_url);
    let has_update = parse_semver_tuple(&latest_clean) > parse_semver_tuple(&current);
    Ok(UpdateCheckResult {
        current_version: current,
        latest_version: latest_clean,
        has_update,
        download_url,
        exe_download_url,
        exe_sha256,
    })
}

/// Downloads `rustlink.exe` over HTTPS and verifies its SHA-256 digest before returning
/// the staged path. Refuses to install if the digest is missing or does not match.
pub fn download_and_verify_windows_update(
    url: &str,
    expected_sha256: &str,
    version: &str,
) -> Result<std::path::PathBuf, String> {
    if !url.starts_with("https://github.com/patelmohitwork/RustLink/releases/download/") {
        return Err("Refusing update download from unexpected URL.".into());
    }
    let expected = parse_github_sha256_digest(expected_sha256)
        .ok_or_else(|| "Release asset is missing a valid SHA-256 digest.".to_string())?;
    let safe_ver: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    let dir = std::env::temp_dir().join("rustlink_update");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating update temp folder: {e}"))?;
    let part = dir.join(format!("rustlink-v{safe_ver}.exe.part"));
    let final_exe = dir.join(format!("rustlink-v{safe_ver}.exe"));
    let _ = std::fs::remove_file(&part);
    let _ = std::fs::remove_file(&final_exe);

    let out = hidden_command("curl.exe")
        .args([
            "-fsSL",
            "--max-time",
            "90",
            "-o",
            &part.to_string_lossy(),
            url,
        ])
        .output()
        .map_err(|e| format!("Failed running curl.exe: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Update download failed ({})", out.status));
    }
    let actual = sha256_file_hex(&part).ok_or_else(|| {
        let _ = std::fs::remove_file(&part);
        "Failed computing SHA-256 of downloaded update.".to_string()
    })?;
    if !verify_sha256_hex(&actual, &expected) {
        let _ = std::fs::remove_file(&part);
        return Err("SHA-256 mismatch — aborted update for safety.".into());
    }
    std::fs::rename(&part, &final_exe).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Failed staging verified update: {e}")
    })?;
    Ok(final_exe)
}

/// Spawns a detached hidden PowerShell updater that waits for this process to exit,
/// backs up the current binary to `.bak`, swaps in the verified exe, and relaunches.
pub fn launch_windows_update_installer(staged_exe: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let current_exe =
            std::env::current_exe().map_err(|e| format!("Cannot resolve current exe: {e}"))?;
        let pid = std::process::id();
        let dir = staged_exe
            .parent()
            .ok_or_else(|| "Invalid staging path".to_string())?;
        let script_path = dir.join("apply_update.ps1");
        let esc = |p: &std::path::Path| p.to_string_lossy().replace('\'', "''");
        let work_dir = current_exe.parent().unwrap_or(dir);
        let bak_path = current_exe.with_extension("exe.bak");
        let ps = format!(
            "$ErrorActionPreference = 'Stop'\r\n\
             $target = '{target}'\r\n\
             $staged = '{staged}'\r\n\
             $bak = '{bak}'\r\n\
             $wd = '{wd}'\r\n\
             $deadline = (Get-Date).AddSeconds(25)\r\n\
             while ((Get-Process -Id {pid} -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) {{ Start-Sleep -Milliseconds 150 }}\r\n\
             $swapped = $false\r\n\
             for ($i = 0; $i -lt 15; $i++) {{\r\n\
               try {{\r\n\
                 if (Test-Path $bak) {{ Remove-Item -Path $bak -Force -ErrorAction SilentlyContinue }}\r\n\
                 if (Test-Path $target) {{ Move-Item -Path $target -Destination $bak -Force }}\r\n\
                 Move-Item -Path $staged -Destination $target -Force\r\n\
                 $swapped = $true\r\n\
                 break\r\n\
               }} catch {{\r\n\
                 if ((-not (Test-Path $target)) -and (Test-Path $bak)) {{ Move-Item -Path $bak -Destination $target -Force -ErrorAction SilentlyContinue }}\r\n\
                 Start-Sleep -Milliseconds 250\r\n\
               }}\r\n\
             }}\r\n\
             if ($swapped) {{\r\n\
               Start-Process -FilePath $target -WorkingDirectory $wd\r\n\
               Start-Sleep -Seconds 2\r\n\
               Remove-Item -Path $bak -Force -ErrorAction SilentlyContinue\r\n\
               Remove-Item -Path '{dir}' -Recurse -Force -ErrorAction SilentlyContinue\r\n\
             }}\r\n",
            target = esc(&current_exe),
            staged = esc(staged_exe),
            bak = esc(&bak_path),
            wd = esc(work_dir),
            pid = pid,
            dir = esc(dir),
        );
        std::fs::write(&script_path, ps)
            .map_err(|e| format!("Failed writing updater script: {e}"))?;
        let mut cmd = std::process::Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path.to_string_lossy(),
        ]);
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        cmd.spawn()
            .map_err(|e| format!("Failed launching updater script: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = staged_exe;
        Err("In-app self-update is currently supported on Windows only.".into())
    }
}

#[cfg(test)]
mod update_tests {
    use super::{parse_github_sha256_digest, parse_semver_tuple, verify_sha256_hex};

    #[test]
    fn semver_parsing_handles_prefixes_and_prerelease() {
        assert_eq!(parse_semver_tuple("v0.2.0"), (0, 2, 0));
        assert_eq!(parse_semver_tuple("V1.10.3-rc1"), (1, 10, 3));
        assert!(parse_semver_tuple("v0.2.0") > parse_semver_tuple("0.1.3"));
        assert!(!(parse_semver_tuple("0.1.3") > parse_semver_tuple("v0.1.3")));
    }

    #[test]
    fn github_sha256_digest_parsing_and_verification() {
        let good = "bf932fd8939edd3ac0c16a55ccf76d93d1703877d26742d867445ba67c708ca3";
        let prefixed = format!("sha256:{good}");
        assert_eq!(parse_github_sha256_digest(&prefixed).as_deref(), Some(good));
        assert!(verify_sha256_hex(&good.to_ascii_uppercase(), &prefixed));
        assert!(!verify_sha256_hex(
            "0000000000000000000000000000000000000000000000000000000000000000",
            &prefixed
        ));
        assert!(parse_github_sha256_digest("sha256:not-hex").is_none());
        assert!(parse_github_sha256_digest("").is_none());
    }
}

/// Extracts a 4–8 digit OTP / 2FA verification code locally from SMS or notification text.
/// Uses strict keyword and false-positive guards so prices, order IDs, dates, and phone
/// numbers do not trigger spurious prompts.
pub fn extract_otp_code(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let has_intent = [
        "otp",
        "verification code",
        "verify",
        "one-time",
        "one time",
        "passcode",
        "security code",
        "login code",
        "sign-in code",
        "sign in code",
        "auth code",
        "2fa",
        "mfa",
        "secret code",
        "your code",
        "code is",
        "code:",
        "pin is",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    if !has_intent {
        return None;
    }

    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.' | '!' | '?' | '(' | ')' | '[' | ']' | '"' | '\''))
        .filter(|s| !s.is_empty())
        .collect();

    let mut fallback: Option<String> = None;
    for (idx, raw_tok) in tokens.iter().enumerate() {
        let prev_lower = idx
            .checked_sub(1)
            .map(|i| tokens[i].to_ascii_lowercase())
            .unwrap_or_default();
        // Skip currency amounts and phone prefixes.
        if raw_tok.starts_with(['$', '₹', '€', '£', '+'])
            || matches!(prev_lower.as_str(), "rs" | "inr" | "usd" | "eur" | "gbp" | "call" | "tel" | "order" | "ref" | "no" | "id" | "#")
        {
            continue;
        }
        // Skip clock times or ISO dates (e.g., 14:30, 2026-12-29).
        if raw_tok.contains(':') || raw_tok.contains('/') {
            continue;
        }
        // Allow Google-style "G-592014" prefix and hyphenated "123-456" / "1234-5678".
        let candidate = if let Some(rest) = raw_tok.strip_prefix("G-").or_else(|| raw_tok.strip_prefix("g-")) {
            rest.to_string()
        } else if let Some((a, b)) = raw_tok.split_once('-') {
            if a.len() >= 3 && b.len() >= 3 && a.len() + b.len() <= 8
                && a.bytes().all(|x| x.is_ascii_digit())
                && b.bytes().all(|x| x.is_ascii_digit())
            {
                format!("{a}{b}")
            } else {
                continue;
            }
        } else {
            raw_tok.trim_start_matches("code:").trim_start_matches("CODE:").to_string()
        };

        if !(4..=8).contains(&candidate.len()) || !candidate.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        // Avoid matching bare 4-digit years unless adjacent to an OTP keyword.
        let near_kw = matches!(prev_lower.as_str(), "otp" | "code" | "is" | "use" | "enter" | "pin" | "passcode" | "is:");
        if candidate.len() == 4
            && let Ok(year) = candidate.parse::<u32>()
            && (1990..=2099).contains(&year)
            && !near_kw
        {
            continue;
        }
        if candidate.len() == 6 || near_kw {
            return Some(candidate);
        }
        if fallback.is_none() {
            fallback = Some(candidate);
        }
    }
    fallback
}

/// Validates whether `action` is a supported PC remote control command and whether it
/// belongs to the privileged power category (`lock_pc`, `sleep_pc`).
pub fn classify_pc_control_action(action: &str) -> Option<(&'static str, bool)> {
    match action {
        "media_play_pause" => Some(("Media Play/Pause", false)),
        "media_next" => Some(("Next Track", false)),
        "media_prev" => Some(("Previous Track", false)),
        "vol_up" => Some(("Volume Up", false)),
        "vol_down" => Some(("Volume Down", false)),
        "vol_mute" => Some(("Mute / Unmute", false)),
        "slide_prev" => Some(("Previous Slide", false)),
        "slide_next" => Some(("Next Slide", false)),
        "lock_pc" => Some(("Lock PC", true)),
        "sleep_pc" => Some(("Sleep PC", true)),
        _ => None,
    }
}

/// Executes a whitelisted PC remote control command via native Win32 APIs (zero subprocess flash).
pub fn execute_pc_control(action: &str) -> Result<&'static str, String> {
    let (label, _) = classify_pc_control_action(action)
        .ok_or_else(|| format!("Unsupported PC control action: {action}"))?;
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
            fn LockWorkStation() -> i32;
        }
        #[link(name = "powrprof")]
        unsafe extern "system" {
            fn SetSuspendState(b_hibernate: u8, b_force: u8, b_wakeup_events_disabled: u8) -> u8;
        }
        const KEYEVENTF_KEYUP: u32 = 0x0002;
        let press_vk = |vk: u8| {
            // SAFETY: Standard Win32 virtual-key press/release pair with no pointers.
            unsafe {
                keybd_event(vk, 0, 0, 0);
                keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
            }
        };
        match action {
            "media_play_pause" => press_vk(0xB3),
            "media_next" => press_vk(0xB0),
            "media_prev" => press_vk(0xB1),
            "vol_up" => press_vk(0xAF),
            "vol_down" => press_vk(0xAE),
            "vol_mute" => press_vk(0xAD),
            "slide_prev" => press_vk(0x25),
            "slide_next" => press_vk(0x27),
            "lock_pc" => {
                // SAFETY: Takes no arguments.
                let ok = unsafe { LockWorkStation() };
                if ok == 0 {
                    return Err("Windows declined LockWorkStation.".into());
                }
            }
            "sleep_pc" => {
                // SAFETY: Sleeps system cleanly (non-forced, wake events enabled).
                let ok = unsafe { SetSuspendState(0, 0, 0) };
                if ok == 0 {
                    return Err("Windows declined suspend/sleep request.".into());
                }
            }
            _ => unreachable!(),
        }
        Ok(label)
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(label)
    }
}

#[cfg(test)]
mod otp_and_control_tests {
    use super::{classify_pc_control_action, extract_otp_code};

    #[test]
    fn extracts_real_otp_formats() {
        assert_eq!(extract_otp_code("Your OTP is 482913. Do not share it.").as_deref(), Some("482913"));
        assert_eq!(extract_otp_code("G-592014 is your Google verification code.").as_deref(), Some("592014"));
        assert_eq!(extract_otp_code("Use 123-456 as your login code.").as_deref(), Some("123456"));
        assert_eq!(extract_otp_code("Use 8492 to verify your sign-in.").as_deref(), Some("8492"));
        assert_eq!(extract_otp_code("Security code: 90123456").as_deref(), Some("90123456"));
    }

    #[test]
    fn rejects_non_otp_messages() {
        assert_eq!(extract_otp_code("Order #98421034 has shipped!"), None);
        assert_eq!(extract_otp_code("Your balance is ₹4500.00 today."), None);
        assert_eq!(extract_otp_code("Call +1 555 234 8910 tomorrow at 14:30."), None);
        assert_eq!(extract_otp_code("Verify your receipt for $1250 by 2026."), None);
        assert_eq!(extract_otp_code("Your OTP code has expired."), None);
    }

    #[test]
    fn classifies_pc_control_allowlist() {
        assert_eq!(classify_pc_control_action("media_play_pause"), Some(("Media Play/Pause", false)));
        assert_eq!(classify_pc_control_action("lock_pc"), Some(("Lock PC", true)));
        assert_eq!(classify_pc_control_action("sleep_pc"), Some(("Sleep PC", true)));
        assert_eq!(classify_pc_control_action("shutdown_pc"), None);
        assert_eq!(classify_pc_control_action("format_c"), None);
    }
}

pub fn build_app_icon_rgba() -> (Vec<u8>, u32, u32) {
    const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
    if let Ok(img) = image::load_from_memory(LOGO_PNG) {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        return (rgba.into_raw(), w, h);
    }
    build_fallback_icon_rgba()
}

fn build_fallback_icon_rgba() -> (Vec<u8>, u32, u32) {
    let size = 64u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) / size as f32;
            let ny = (y as f32 + 0.5) / size as f32;
            // Rounded square SDF
            let cx = (nx - 0.5).abs() - 0.34;
            let cy = (ny - 0.5).abs() - 0.34;
            let dist = cx.max(0.0).hypot(cy.max(0.0)) + cx.max(cy).min(0.0) - 0.14;
            let alpha = ((0.015 - dist) / 0.03).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            // Smooth blue-indigo-teal gradient
            let t = (nx * 0.65 + ny * 0.35).clamp(0.0, 1.0);
            let mut r = (24.0 * (1.0 - t) + 12.0 * t) as f32;
            let mut g = (118.0 * (1.0 - t) + 178.0 * t) as f32;
            let mut b = (232.0 * (1.0 - t) + 216.0 * t) as f32;

            // Phone outline in center-left
            let px = (nx - 0.43).abs();
            let py = (ny - 0.51).abs();
            let in_phone_outer = px < 0.155 && py < 0.255 && (px - 0.115).max(0.0).hypot((py - 0.215).max(0.0)) < 0.04;
            let in_phone_inner = px < 0.115 && py < 0.195;
            // Link ring overlapping top-right
            let lx = nx - 0.63;
            let ly = ny - 0.34;
            let ld = lx.hypot(ly);
            let in_ring = ld > 0.075 && ld < 0.125;

            if (in_phone_outer && !in_phone_inner) || in_ring {
                r = 255.0;
                g = 255.0;
                b = 255.0;
            } else if in_phone_inner && ny > 0.63 && nx > 0.39 && nx < 0.47 {
                r = 220.0;
                g = 240.0;
                b = 255.0;
            }

            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = r.clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (alpha * 255.0) as u8;
        }
    }
    (rgba, size, size)
}

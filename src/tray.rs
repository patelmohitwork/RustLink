//! Windows system tray daemon, single-instance guard, and PC shutdown listener.
//! Uses direct Win32 FFI (matching `crypto.rs` DPAPI style) with zero extra crates.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowMain,
    OpenControlScreen,
    TakeScreenshot,
    ToggleStartup,
    ShareFiles,
    ClipboardChanged,
    Quit,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::TrayAction;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;

    type HWND = isize;
    type HINSTANCE = isize;
    type HICON = isize;
    type HMENU = isize;
    type HBRUSH = isize;
    type HCURSOR = isize;
    type HANDLE = isize;
    type WPARAM = usize;
    type LPARAM = isize;
    type LRESULT = isize;
    type BOOL = i32;
    type UINT = u32;
    type DWORD = u32;
    type ATOM = u16;
    type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;

    const ERROR_ALREADY_EXISTS: DWORD = 183;
    const WM_DESTROY: UINT = 0x0002;
    const WM_CLOSE: UINT = 0x0010;
    const WM_QUERYENDSESSION: UINT = 0x0011;
    const WM_ENDSESSION: UINT = 0x0016;
    const WM_CONTEXTMENU: UINT = 0x007B;
    const WM_COMMAND: UINT = 0x0111;
    const WM_LBUTTONUP: UINT = 0x0202;
    const WM_LBUTTONDBLCLK: UINT = 0x0203;
    const WM_RBUTTONUP: UINT = 0x0205;
    const WM_CLIPBOARDUPDATE: UINT = 0x031D;
    const WM_APP: UINT = 0x8000;

    const WM_TRAY_CALLBACK: UINT = WM_APP + 41;
    const WM_RUSTLINK_SHOW_MAIN: UINT = WM_APP + 42;
    const WM_RUSTLINK_DESTROY: UINT = WM_APP + 43;
    const WM_RUSTLINK_HIDE_MAIN: UINT = WM_APP + 44;
    const WM_RUSTLINK_SHARE_FILES: UINT = WM_APP + 45;

    const NIN_SELECT: UINT = 0x0400;
    const NIN_KEYSELECT: UINT = 0x0401;

    const NIM_ADD: DWORD = 0x0000_0000;
    const NIM_MODIFY: DWORD = 0x0000_0001;
    const NIM_DELETE: DWORD = 0x0000_0002;
    const NIF_MESSAGE: UINT = 0x0000_0001;
    const NIF_ICON: UINT = 0x0000_0002;
    const NIF_TIP: UINT = 0x0000_0004;
    const NIF_INFO: UINT = 0x0000_0010;
    const NIIF_INFO: DWORD = 0x0000_0001;

    const MF_STRING: UINT = 0x0000_0000;
    const MF_SEPARATOR: UINT = 0x0000_0800;
    const MF_CHECKED: UINT = 0x0000_0008;
    const MF_UNCHECKED: UINT = 0x0000_0000;
    const MF_BYCOMMAND: UINT = 0x0000_0000;

    const TPM_RIGHTBUTTON: UINT = 0x0002;
    const TPM_BOTTOMALIGN: UINT = 0x0020;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    const IDM_OPEN: usize = 1001;
    const IDM_CONTROL: usize = 1002;
    const IDM_SCREENSHOT: usize = 1005;
    const IDM_STARTUP: usize = 1003;
    const IDM_QUIT: usize = 1004;

    const TRAY_ICON_ID: UINT = 1;
    const TRAY_CLASS_NAME: &str = "RustLinkTrayClass";
    const SINGLE_INSTANCE_MUTEX: &str = "Local\\RustLinkSingleInstance";

    #[repr(C)]
    struct WNDCLASSEXW {
        cb_size: UINT,
        style: UINT,
        lpfn_wnd_proc: WNDPROC,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: HICON,
    }

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct MSG {
        hwnd: HWND,
        message: UINT,
        w_param: WPARAM,
        l_param: LPARAM,
        time: DWORD,
        pt: POINT,
    }

    #[repr(C)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct NOTIFYICONDATAW {
        cb_size: DWORD,
        h_wnd: HWND,
        u_id: UINT,
        u_flags: UINT,
        u_callback_message: UINT,
        h_icon: HICON,
        sz_tip: [u16; 128],
        dw_state: DWORD,
        dw_state_mask: DWORD,
        sz_info: [u16; 256],
        u_timeout_or_version: UINT,
        sz_info_title: [u16; 64],
        dw_info_flags: DWORD,
        guid_item: GUID,
        h_balloon_icon: HICON,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(lp_mutex_attributes: *const c_void, b_initial_owner: BOOL, lp_name: *const u16) -> HANDLE;
        fn CloseHandle(h_object: HANDLE) -> BOOL;
        fn GetLastError() -> DWORD;
        fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
        fn GetCurrentProcessId() -> DWORD;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> ATOM;
        fn CreateWindowExW(
            dw_ex_style: DWORD,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: DWORD,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: HWND,
            h_menu: HMENU,
            h_instance: HINSTANCE,
            lp_param: *const c_void,
        ) -> HWND;
        fn DestroyWindow(h_wnd: HWND) -> BOOL;
        fn DefWindowProcW(h_wnd: HWND, msg: UINT, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
        fn GetMessageW(lp_msg: *mut MSG, h_wnd: HWND, w_msg_filter_min: UINT, w_msg_filter_max: UINT) -> BOOL;
        fn TranslateMessage(lp_msg: *const MSG) -> BOOL;
        fn DispatchMessageW(lp_msg: *const MSG) -> LRESULT;
        fn PostQuitMessage(n_exit_code: i32);
        fn PostMessageW(h_wnd: HWND, msg: UINT, w_param: WPARAM, l_param: LPARAM) -> BOOL;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> HWND;
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(HWND, LPARAM) -> BOOL,
            l_param: LPARAM,
        ) -> BOOL;
        fn GetWindowThreadProcessId(h_wnd: HWND, lpdw_process_id: *mut DWORD) -> DWORD;
        fn InternalGetWindowText(h_wnd: HWND, p_string: *mut u16, cch_max_count: i32) -> i32;
        fn GetClassNameW(h_wnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn ShowWindow(h_wnd: HWND, n_cmd_show: i32) -> BOOL;
        fn ShowWindowAsync(h_wnd: HWND, n_cmd_show: i32) -> BOOL;
        fn IsWindowVisible(h_wnd: HWND) -> BOOL;
        fn SetForegroundWindow(h_wnd: HWND) -> BOOL;
        fn LoadIconW(h_instance: HINSTANCE, lp_icon_name: *const u16) -> HICON;
        fn CreatePopupMenu() -> HMENU;
        fn DestroyMenu(h_menu: HMENU) -> BOOL;
        fn AppendMenuW(h_menu: HMENU, u_flags: UINT, u_id_new_item: usize, lp_new_item: *const u16) -> BOOL;
        fn SetMenuDefaultItem(h_menu: HMENU, u_item: UINT, f_by_pos: UINT) -> BOOL;
        fn TrackPopupMenu(
            h_menu: HMENU,
            u_flags: UINT,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: HWND,
            prc_rect: *const c_void,
        ) -> BOOL;
        fn GetCursorPos(lp_point: *mut POINT) -> BOOL;
        fn AddClipboardFormatListener(h_wnd: HWND) -> BOOL;
        fn RemoveClipboardFormatListener(h_wnd: HWND) -> BOOL;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(dw_message: DWORD, lp_data: *const NOTIFYICONDATAW) -> BOOL;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    static GLOBAL_TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

    fn write_u16_buf<const N: usize>(dst: &mut [u16; N], text: &str) {
        dst.fill(0);
        let mut i = 0usize;
        for ch in text.encode_utf16() {
            if i + 1 >= N {
                break;
            }
            dst[i] = ch;
            i += 1;
        }
    }

    pub fn show_balloon(title: &str, body: &str) {
        let hwnd = GLOBAL_TRAY_HWND.load(Ordering::Relaxed);
        if hwnd == 0 {
            return;
        }
        let mut nid = new_nid(hwnd);
        nid.u_flags = NIF_INFO;
        nid.dw_info_flags = NIIF_INFO;
        write_u16_buf(&mut nid.sz_info_title, title);
        write_u16_buf(&mut nid.sz_info, body);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn write_tip(dst: &mut [u16; 128], text: &str) {
        write_u16_buf(dst, text);
    }

    fn new_nid(hwnd: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cb_size: std::mem::size_of::<NOTIFYICONDATAW>() as DWORD,
            h_wnd: hwnd,
            u_id: TRAY_ICON_ID,
            u_flags: 0,
            u_callback_message: WM_TRAY_CALLBACK,
            h_icon: 0,
            sz_tip: [0; 128],
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_timeout_or_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: 0,
            guid_item: GUID { data1: 0, data2: 0, data3: 0, data4: [0; 8] },
            h_balloon_icon: 0,
        }
    }

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl SingleInstanceGuard {
        pub fn try_acquire(focus_existing: bool) -> Option<Self> {
            let name = to_wide(SINGLE_INSTANCE_MUTEX);
            let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if h == 0 {
                // Fails open rather than locking the user out of their own app.
                return Some(Self { handle: 0 });
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                if focus_existing {
                    signal_existing_instance();
                }
                unsafe {
                    CloseHandle(h);
                }
                return None;
            }
            Some(Self { handle: h })
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if self.handle != 0 {
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = 0;
            }
        }
    }

    pub fn signal_existing_share() {
        let cls = to_wide(TRAY_CLASS_NAME);
        let tray_hwnd = unsafe { FindWindowW(cls.as_ptr(), std::ptr::null()) };
        if tray_hwnd != 0 {
            unsafe {
                PostMessageW(tray_hwnd, WM_RUSTLINK_SHARE_FILES, 0, 0);
            }
        }
    }

    fn signal_existing_instance() {
        let cls = to_wide(TRAY_CLASS_NAME);
        let tray_hwnd = unsafe { FindWindowW(cls.as_ptr(), std::ptr::null()) };
        if tray_hwnd != 0 {
            unsafe {
                PostMessageW(tray_hwnd, WM_RUSTLINK_SHOW_MAIN, 0, 0);
            }
            return;
        }
        let title = to_wide("RustLink");
        let main_hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if main_hwnd != 0 {
            unsafe {
                ShowWindow(main_hwnd, SW_SHOW);
                ShowWindow(main_hwnd, SW_RESTORE);
                SetForegroundWindow(main_hwnd);
            }
        }
    }

    struct EnumState {
        pid: DWORD,
        found: HWND,
    }

    unsafe extern "system" fn find_main_enum(hwnd: HWND, l_param: LPARAM) -> BOOL {
        let st = unsafe { &mut *(l_param as *mut EnumState) };
        let mut pid: DWORD = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid != st.pid {
            return 1;
        }
        // Check class name first without sending any cross-thread messages.
        let mut cls = [0u16; 64];
        let cn = unsafe { GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32) };
        if cn > 0 {
            let class_name = String::from_utf16_lossy(&cls[..cn as usize]);
            if class_name == TRAY_CLASS_NAME {
                return 1;
            }
        }
        // InternalGetWindowText reads kernel-cached title directly (never sends WM_GETTEXT).
        let mut buf = [0u16; 128];
        let n = unsafe { InternalGetWindowText(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if n > 0 {
            let title = String::from_utf16_lossy(&buf[..n as usize]);
            if title == "RustLink" || title.starts_with("RustLink (") {
                st.found = hwnd;
                return 0;
            }
        }
        1
    }

    pub fn find_current_process_main_hwnd() -> isize {
        let mut st = EnumState {
            pid: unsafe { GetCurrentProcessId() },
            found: 0,
        };
        unsafe {
            EnumWindows(find_main_enum, (&mut st as *mut EnumState) as LPARAM);
        }
        st.found
    }

    struct TrayCtx {
        tx: mpsc::Sender<TrayAction>,
        egui_ctx: egui::Context,
        main_hwnd: Arc<AtomicIsize>,
        startup_checked: Arc<AtomicBool>,
        shutdown_requested: Arc<AtomicBool>,
    }

    static TRAY_CTX: std::sync::OnceLock<std::sync::Mutex<Option<Arc<TrayCtx>>>> = std::sync::OnceLock::new();

    fn tray_ctx_slot() -> &'static std::sync::Mutex<Option<Arc<TrayCtx>>> {
        TRAY_CTX.get_or_init(|| std::sync::Mutex::new(None))
    }

    fn get_tray_ctx() -> Option<Arc<TrayCtx>> {
        tray_ctx_slot().lock().ok().and_then(|g| g.clone())
    }

    fn ensure_and_get_main_hwnd(ctx: &TrayCtx) -> HWND {
        let h = ctx.main_hwnd.load(Ordering::Relaxed);
        if h != 0 {
            return h;
        }
        let found = find_current_process_main_hwnd();
        if found != 0 {
            ctx.main_hwnd.store(found, Ordering::SeqCst);
        }
        found
    }

    fn restore_main(hwnd: HWND) {
        if hwnd != 0 {
            unsafe {
                ShowWindowAsync(hwnd, SW_SHOW);
                ShowWindowAsync(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    fn hide_main(hwnd: HWND) {
        if hwnd != 0 {
            unsafe {
                ShowWindowAsync(hwnd, SW_HIDE);
            }
        }
    }

    fn show_tray_menu(hwnd: HWND, startup_checked: bool) {
        let menu = unsafe { CreatePopupMenu() };
        if menu == 0 {
            return;
        }
        let s_open = to_wide("Open RustLink");
        let s_ctrl = to_wide("Control screen");
        let s_shot = to_wide("Capture phone screenshot");
        let s_start = to_wide("Start with Windows");
        let s_quit = to_wide("Quit RustLink");
        unsafe {
            AppendMenuW(menu, MF_STRING, IDM_OPEN, s_open.as_ptr());
            SetMenuDefaultItem(menu, IDM_OPEN as UINT, MF_BYCOMMAND);
            AppendMenuW(menu, MF_STRING, IDM_CONTROL, s_ctrl.as_ptr());
            AppendMenuW(menu, MF_STRING, IDM_SCREENSHOT, s_shot.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            let flag = MF_STRING | if startup_checked { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, flag, IDM_STARTUP, s_start.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(menu, MF_STRING, IDM_QUIT, s_quit.as_ptr());

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetForegroundWindow(hwnd);
            TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
            PostMessageW(hwnd, 0, 0, 0);
            DestroyMenu(menu);
        }
    }

    unsafe extern "system" fn tray_wnd_proc(hwnd: HWND, msg: UINT, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
        match msg {
            WM_TRAY_CALLBACK => {
                let ev = (l_param & 0xFFFF) as UINT;
                match ev {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT => {
                        if let Some(ctx) = get_tray_ctx() {
                            let h = ensure_and_get_main_hwnd(&ctx);
                            restore_main(h);
                            let _ = ctx.tx.send(TrayAction::ShowMain);
                            ctx.egui_ctx.request_repaint();
                        }
                        return 0;
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let checked = get_tray_ctx()
                            .map(|c| c.startup_checked.load(Ordering::Relaxed))
                            .unwrap_or(false);
                        show_tray_menu(hwnd, checked);
                        return 0;
                    }
                    _ => {}
                }
            }
            WM_COMMAND => {
                let cmd = w_param & 0xFFFF;
                if let Some(ctx) = get_tray_ctx() {
                    match cmd {
                        IDM_OPEN => {
                            restore_main(ensure_and_get_main_hwnd(&ctx));
                            let _ = ctx.tx.send(TrayAction::ShowMain);
                            ctx.egui_ctx.request_repaint();
                        }
                        IDM_CONTROL => {
                            let _ = ctx.tx.send(TrayAction::OpenControlScreen);
                            ctx.egui_ctx.request_repaint();
                        }
                        IDM_SCREENSHOT => {
                            let _ = ctx.tx.send(TrayAction::TakeScreenshot);
                            ctx.egui_ctx.request_repaint();
                        }
                        IDM_STARTUP => {
                            let _ = ctx.tx.send(TrayAction::ToggleStartup);
                            ctx.egui_ctx.request_repaint();
                        }
                        IDM_QUIT => {
                            ctx.shutdown_requested.store(true, Ordering::SeqCst);
                            let _ = ctx.tx.send(TrayAction::Quit);
                            let h = ensure_and_get_main_hwnd(&ctx);
                            if h != 0 {
                                unsafe {
                                    PostMessageW(h, WM_CLOSE, 0, 0);
                                }
                            }
                            ctx.egui_ctx.request_repaint();
                        }
                        _ => {}
                    }
                }
                return 0;
            }
            WM_RUSTLINK_SHOW_MAIN => {
                if let Some(ctx) = get_tray_ctx() {
                    restore_main(ensure_and_get_main_hwnd(&ctx));
                    let _ = ctx.tx.send(TrayAction::ShowMain);
                    ctx.egui_ctx.request_repaint();
                }
                return 0;
            }
            WM_RUSTLINK_HIDE_MAIN => {
                if let Some(ctx) = get_tray_ctx() {
                    hide_main(ctx.main_hwnd.load(Ordering::Relaxed));
                }
                return 0;
            }
            WM_RUSTLINK_SHARE_FILES => {
                if let Some(ctx) = get_tray_ctx() {
                    let _ = ctx.tx.send(TrayAction::ShareFiles);
                    ctx.egui_ctx.request_repaint();
                }
                return 0;
            }
            WM_QUERYENDSESSION => {
                return 1;
            }
            WM_ENDSESSION => {
                if w_param != 0 {
                    let nid = new_nid(hwnd);
                    unsafe {
                        Shell_NotifyIconW(NIM_DELETE, &nid);
                    }
                    if let Some(ctx) = get_tray_ctx() {
                        ctx.shutdown_requested.store(true, Ordering::SeqCst);
                        let _ = ctx.tx.send(TrayAction::Quit);
                        let h = ensure_and_get_main_hwnd(&ctx);
                        if h != 0 {
                            unsafe {
                                PostMessageW(h, WM_CLOSE, 0, 0);
                            }
                        }
                        ctx.egui_ctx.request_repaint();
                    }
                }
                return 0;
            }
            WM_CLIPBOARDUPDATE => {
                if let Some(ctx) = get_tray_ctx() {
                    let _ = ctx.tx.send(TrayAction::ClipboardChanged);
                    ctx.egui_ctx.request_repaint();
                }
                return 0;
            }
            WM_RUSTLINK_DESTROY => {
                let nid = new_nid(hwnd);
                unsafe {
                    RemoveClipboardFormatListener(hwnd);
                    Shell_NotifyIconW(NIM_DELETE, &nid);
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            WM_DESTROY => {
                let nid = new_nid(hwnd);
                unsafe {
                    RemoveClipboardFormatListener(hwnd);
                    Shell_NotifyIconW(NIM_DELETE, &nid);
                    PostQuitMessage(0);
                }
                return 0;
            }
            _ => {}
        }
        unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
    }

    pub struct TrayHandle {
        tray_hwnd: Arc<AtomicIsize>,
        main_hwnd: Arc<AtomicIsize>,
        startup_checked: Arc<AtomicBool>,
        shutdown_requested: Arc<AtomicBool>,
        rx: mpsc::Receiver<TrayAction>,
        thread: Option<JoinHandle<()>>,
    }

    impl TrayHandle {
        pub fn start(egui_ctx: egui::Context, initial_startup_enabled: bool) -> Self {
            let (tx, rx) = mpsc::channel();
            let tray_hwnd = Arc::new(AtomicIsize::new(0));
            let main_hwnd = Arc::new(AtomicIsize::new(0));
            let startup_checked = Arc::new(AtomicBool::new(initial_startup_enabled));
            let shutdown_requested = Arc::new(AtomicBool::new(false));

            let shared = Arc::new(TrayCtx {
                tx,
                egui_ctx,
                main_hwnd: main_hwnd.clone(),
                startup_checked: startup_checked.clone(),
                shutdown_requested: shutdown_requested.clone(),
            });
            if let Ok(mut g) = tray_ctx_slot().lock() {
                *g = Some(shared);
            }

            let tray_hwnd_t = tray_hwnd.clone();
            let thread = std::thread::Builder::new()
                .name("rustlink-tray".into())
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(std::ptr::null());
                    let cls = to_wide(TRAY_CLASS_NAME);
                    let wnd_name = to_wide("RustLink Tray");
                    // Resource ID 1 matches assets/rustlink.rc (`1 ICON "logo.ico"`).
                    let icon = LoadIconW(hinst, 1usize as *const u16);

                    let wc = WNDCLASSEXW {
                        cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                        style: 0,
                        lpfn_wnd_proc: Some(tray_wnd_proc),
                        cb_cls_extra: 0,
                        cb_wnd_extra: 0,
                        h_instance: hinst,
                        h_icon: icon,
                        h_cursor: 0,
                        hbr_background: 0,
                        lpsz_menu_name: std::ptr::null(),
                        lpsz_class_name: cls.as_ptr(),
                        h_icon_sm: icon,
                    };
                    RegisterClassExW(&wc);

                    // Top-level invisible window (not HWND_MESSAGE) so FindWindowW & WM_ENDSESSION work reliably.
                    let hwnd = CreateWindowExW(
                        0,
                        cls.as_ptr(),
                        wnd_name.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        hinst,
                        std::ptr::null(),
                    );
                    if hwnd == 0 {
                        return;
                    }
                    tray_hwnd_t.store(hwnd, Ordering::SeqCst);
                    GLOBAL_TRAY_HWND.store(hwnd, Ordering::SeqCst);

                    let mut nid = new_nid(hwnd);
                    nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                    nid.u_callback_message = WM_TRAY_CALLBACK;
                    nid.h_icon = icon;
                    write_tip(&mut nid.sz_tip, "RustLink — Running in background");
                    Shell_NotifyIconW(NIM_ADD, &nid);
                    AddClipboardFormatListener(hwnd);

                    let mut msg = MSG {
                        hwnd: 0,
                        message: 0,
                        w_param: 0,
                        l_param: 0,
                        time: 0,
                        pt: POINT { x: 0, y: 0 },
                    };
                    while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    tray_hwnd_t.store(0, Ordering::SeqCst);
                })
                .ok();

            Self {
                tray_hwnd,
                main_hwnd,
                startup_checked,
                shutdown_requested,
                rx,
                thread,
            }
        }

        pub fn ensure_main_hwnd(&self) -> bool {
            if self.main_hwnd.load(Ordering::Relaxed) != 0 {
                return true;
            }
            let found = find_current_process_main_hwnd();
            if found != 0 {
                self.main_hwnd.store(found, Ordering::SeqCst);
                return true;
            }
            false
        }

        pub fn hide_main_window(&self) {
            self.ensure_main_hwnd();
            let h = self.main_hwnd.load(Ordering::Relaxed);
            if h != 0 {
                hide_main(h);
            }
        }

        pub fn show_main_window(&self) {
            self.ensure_main_hwnd();
            let h = self.main_hwnd.load(Ordering::Relaxed);
            if h != 0 {
                restore_main(h);
            }
        }

        pub fn is_main_visible(&self) -> bool {
            let h = self.main_hwnd.load(Ordering::Relaxed);
            if h == 0 {
                return false;
            }
            // SAFETY: `h` is a window handle captured for this process.
            unsafe { IsWindowVisible(h) != 0 }
        }

        pub fn set_startup_checked(&self, enabled: bool) {
            self.startup_checked.store(enabled, Ordering::Relaxed);
        }

        pub fn set_tooltip(&self, text: &str) {
            let hwnd = self.tray_hwnd.load(Ordering::Relaxed);
            if hwnd == 0 {
                return;
            }
            let mut nid = new_nid(hwnd);
            nid.u_flags = NIF_TIP;
            write_tip(&mut nid.sz_tip, text);
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

        pub fn shutdown_requested(&self) -> bool {
            self.shutdown_requested.load(Ordering::Relaxed)
        }

        pub fn try_recv_action(&mut self) -> Option<TrayAction> {
            self.rx.try_recv().ok()
        }
    }

    impl Drop for TrayHandle {
        fn drop(&mut self) {
            GLOBAL_TRAY_HWND.store(0, Ordering::SeqCst);
            let hwnd = self.tray_hwnd.load(Ordering::SeqCst);
            if hwnd != 0 {
                unsafe {
                    PostMessageW(hwnd, WM_RUSTLINK_DESTROY, 0, 0);
                }
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            if let Ok(mut g) = tray_ctx_slot().lock() {
                *g = None;
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::TrayAction;

    pub fn signal_existing_share() {}
    pub fn show_balloon(_title: &str, _body: &str) {}

    pub struct SingleInstanceGuard;

    impl SingleInstanceGuard {
        pub fn try_acquire(_focus_existing: bool) -> Option<Self> {
            Some(Self)
        }
    }

    pub struct TrayHandle;

    impl TrayHandle {
        pub fn start(_egui_ctx: egui::Context, _initial_startup_enabled: bool) -> Self {
            Self
        }

        pub fn ensure_main_hwnd(&self) -> bool {
            false
        }

        pub fn hide_main_window(&self) {}

        pub fn show_main_window(&self) {}

        pub fn is_main_visible(&self) -> bool {
            true
        }

        pub fn set_startup_checked(&self, _enabled: bool) {}

        pub fn set_tooltip(&self, _text: &str) {}

        pub fn shutdown_requested(&self) -> bool {
            false
        }

        pub fn try_recv_action(&mut self) -> Option<TrayAction> {
            None
        }
    }
}

pub use imp::{show_balloon, signal_existing_share, SingleInstanceGuard, TrayHandle};

//! Optional Windows Bluetooth RFCOMM responder that shares the PC's latest IP endpoints
//! when the paired phone cannot reach cached IPs or UDP broadcast (e.g., network/IP change).
//! Security: only returns the same non-sensitive discovery metadata as `/api/info`; all data
//! still flows exclusively over pinned TLS 1.2/1.3 with bearer authentication.

/// Fixed RustLink Bluetooth SPP service UUID: `7e8a4c20-9f1b-4d3a-b6e2-0c5a9f81d234`
#[cfg(target_os = "windows")]
const RUSTLINK_BT_GUID: Guid = Guid {
    data1: 0x7e8a_4c20,
    data2: 0x9f1b,
    data3: 0x4d3a,
    data4: [0xb6, 0xe2, 0x0c, 0x5a, 0x9f, 0x81, 0xd2, 0x34],
};

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{Guid, RUSTLINK_BT_GUID};
    use crate::network::{discover_host_endpoints, HostEndpoints};
    use crate::server::ServerEvent;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use tokio::sync::mpsc;

    type SOCKET = usize;
    const INVALID_SOCKET: SOCKET = usize::MAX;
    const AF_BTH: i32 = 32;
    const SOCK_STREAM: i32 = 1;
    const BTHPROTO_RFCOMM: i32 = 3;
    const BT_PORT_ANY: u32 = u32::MAX;
    const NS_BTH: u32 = 16;
    const RNRSERVICE_REGISTER: u32 = 0;
    const SD_SEND: i32 = 1;

    #[repr(C, packed(1))]
    #[derive(Clone, Copy)]
    struct SockAddrBth {
        address_family: u16,
        bt_addr: u64,
        service_class_id: Guid,
        port: u32,
    }

    #[repr(C)]
    struct SocketAddress {
        lp_sockaddr: *mut c_void,
        i_sockaddr_length: i32,
    }

    #[repr(C)]
    struct CsAddrInfo {
        local_addr: SocketAddress,
        remote_addr: SocketAddress,
        i_socket_type: i32,
        i_protocol: i32,
    }

    #[repr(C)]
    struct WsaQuerySetW {
        dw_size: u32,
        lpsz_service_instance_name: *mut u16,
        lp_service_class_id: *mut Guid,
        lp_version: *mut c_void,
        lpsz_comment: *mut u16,
        dw_name_space: u32,
        lp_ns_provider_id: *mut Guid,
        lpsz_context: *mut u16,
        dw_number_of_protocols: u32,
        lp_afp_protocols: *mut c_void,
        lpsz_query_string: *mut u16,
        dw_number_of_cs_addrs: u32,
        lp_csa_buffer: *mut CsAddrInfo,
        dw_output_flags: u32,
        lp_blob: *mut c_void,
    }

    #[repr(C)]
    struct WsaData {
        data: [u8; 408],
    }

    #[repr(C)]
    struct BthFindRadioParams {
        dw_size: u32,
    }

    #[repr(C)]
    struct BthRadioInfo {
        dw_size: u32,
        address: u64,
        sz_name: [u16; 248],
        ul_cod: u32,
        lmp_subversion: u16,
        manufacturer: u16,
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAStartup(w_version_requested: u16, lp_wsa_data: *mut WsaData) -> i32;
        fn WSAGetLastError() -> i32;
        fn socket(af: i32, kind: i32, protocol: i32) -> SOCKET;
        fn bind(s: SOCKET, name: *const c_void, namelen: i32) -> i32;
        fn getsockname(s: SOCKET, name: *mut c_void, namelen: *mut i32) -> i32;
        fn listen(s: SOCKET, backlog: i32) -> i32;
        fn accept(s: SOCKET, addr: *mut c_void, addrlen: *mut i32) -> SOCKET;
        fn send(s: SOCKET, buf: *const u8, len: i32, flags: i32) -> i32;
        fn shutdown(s: SOCKET, how: i32) -> i32;
        fn closesocket(s: SOCKET) -> i32;
        fn WSASetServiceW(lp_qs_reg_info: *mut WsaQuerySetW, ess_operation: u32, dw_control_flags: u32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(h: isize) -> i32;
    }

    #[link(name = "bthprops")]
    unsafe extern "system" {
        fn BluetoothFindFirstRadio(p_params: *const BthFindRadioParams, ph_radio: *mut isize) -> isize;
        fn BluetoothGetRadioInfo(h_radio: isize, p_info: *mut BthRadioInfo) -> u32;
        fn BluetoothFindRadioClose(h_find: isize) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Reads the PC's actual local Bluetooth radio MAC via `bthprops.cpl`
    /// (works even when the Bluetooth PAN network adapter is hidden or disconnected).
    pub fn local_bt_radio_mac() -> Option<String> {
        // SAFETY: Valid stack-allocated Win32 structs; all handles are closed before returning.
        unsafe {
            let params = BthFindRadioParams {
                dw_size: std::mem::size_of::<BthFindRadioParams>() as u32,
            };
            let mut h_radio: isize = 0;
            let h_find = BluetoothFindFirstRadio(&params, &mut h_radio);
            if h_find == 0 {
                return None;
            }
            let mut info = BthRadioInfo {
                dw_size: std::mem::size_of::<BthRadioInfo>() as u32,
                address: 0,
                sz_name: [0; 248],
                ul_cod: 0,
                lmp_subversion: 0,
                manufacturer: 0,
            };
            let rc = BluetoothGetRadioInfo(h_radio, &mut info);
            CloseHandle(h_radio);
            BluetoothFindRadioClose(h_find);
            if rc != 0 || info.address == 0 {
                return None;
            }
            let b = info.address;
            Some(format!(
                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                (b >> 40) & 0xff,
                (b >> 32) & 0xff,
                (b >> 24) & 0xff,
                (b >> 16) & 0xff,
                (b >> 8) & 0xff,
                b & 0xff
            ))
        }
    }

    pub fn spawn_bt_ip_responder(
        port: u16,
        cert_fp_hex: Arc<Mutex<String>>,
        host_endpoints: Arc<Mutex<HostEndpoints>>,
        tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
        ctx: egui::Context,
    ) {
        let _ = std::thread::Builder::new()
            .name("rustlink-bt-ip".into())
            .spawn(move || unsafe {
                let mut wsa = WsaData { data: [0; 408] };
                if WSAStartup(0x0202, &mut wsa) != 0 {
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: false,
                        detail: "Winsock init failed".into(),
                    });
                    ctx.request_repaint();
                    return;
                }
                let srv = socket(AF_BTH, SOCK_STREAM, BTHPROTO_RFCOMM);
                if srv == INVALID_SOCKET {
                    let err = WSAGetLastError();
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: false,
                        detail: format!("Bluetooth adapter unavailable (WSA {err})"),
                    });
                    ctx.request_repaint();
                    return;
                }
                let mut sa = SockAddrBth {
                    address_family: AF_BTH as u16,
                    bt_addr: 0,
                    service_class_id: Guid {
                        data1: 0,
                        data2: 0,
                        data3: 0,
                        data4: [0; 8],
                    },
                    port: BT_PORT_ANY,
                };
                if bind(
                    srv,
                    (&sa as *const SockAddrBth) as *const c_void,
                    std::mem::size_of::<SockAddrBth>() as i32,
                ) != 0
                {
                    let err = WSAGetLastError();
                    closesocket(srv);
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: false,
                        detail: format!("Bluetooth RFCOMM bind failed (WSA {err})"),
                    });
                    ctx.request_repaint();
                    return;
                }
                let mut sa_len = std::mem::size_of::<SockAddrBth>() as i32;
                if getsockname(srv, (&mut sa as *mut SockAddrBth) as *mut c_void, &mut sa_len) != 0 {
                    let err = WSAGetLastError();
                    closesocket(srv);
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: false,
                        detail: format!("Bluetooth getsockname failed (WSA {err})"),
                    });
                    ctx.request_repaint();
                    return;
                }
                if listen(srv, 4) != 0 {
                    let err = WSAGetLastError();
                    closesocket(srv);
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: false,
                        detail: format!("Bluetooth listen failed (WSA {err})"),
                    });
                    ctx.request_repaint();
                    return;
                }

                // Publish SDP record AFTER listen() so clients immediately find an active channel.
                let mut svc_guid = RUSTLINK_BT_GUID;
                let mut svc_name = to_wide("RustLink IP Sync");
                let mut svc_comment = to_wide("RustLink encrypted LAN endpoint discovery");
                let mut csa = CsAddrInfo {
                    local_addr: SocketAddress {
                        lp_sockaddr: (&mut sa as *mut SockAddrBth) as *mut c_void,
                        i_sockaddr_length: std::mem::size_of::<SockAddrBth>() as i32,
                    },
                    remote_addr: SocketAddress {
                        lp_sockaddr: (&mut sa as *mut SockAddrBth) as *mut c_void,
                        i_sockaddr_length: std::mem::size_of::<SockAddrBth>() as i32,
                    },
                    i_socket_type: SOCK_STREAM,
                    i_protocol: BTHPROTO_RFCOMM,
                };
                let mut qs = WsaQuerySetW {
                    dw_size: std::mem::size_of::<WsaQuerySetW>() as u32,
                    lpsz_service_instance_name: svc_name.as_mut_ptr(),
                    lp_service_class_id: &mut svc_guid,
                    lp_version: std::ptr::null_mut(),
                    lpsz_comment: svc_comment.as_mut_ptr(),
                    dw_name_space: NS_BTH,
                    lp_ns_provider_id: std::ptr::null_mut(),
                    lpsz_context: std::ptr::null_mut(),
                    dw_number_of_protocols: 0,
                    lp_afp_protocols: std::ptr::null_mut(),
                    lpsz_query_string: std::ptr::null_mut(),
                    dw_number_of_cs_addrs: 1,
                    lp_csa_buffer: &mut csa,
                    dw_output_flags: 0,
                    lp_blob: std::ptr::null_mut(),
                };
                let sdp_rc = WSASetServiceW(&mut qs, RNRSERVICE_REGISTER, 0);
                if sdp_rc != 0 {
                    let err = WSAGetLastError();
                    closesocket(srv);
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: false,
                        detail: format!("Bluetooth SDP register failed (WSA {err})"),
                    });
                    ctx.request_repaint();
                    return;
                }
                let rfcomm_ch = sa.port;
                let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                    active: true,
                    detail: format!("Bluetooth RFCOMM ready on channel {rfcomm_ch}"),
                });
                ctx.request_repaint();

                loop {
                    let client = accept(srv, std::ptr::null_mut(), std::ptr::null_mut());
                    if client == INVALID_SOCKET {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        continue;
                    }
                    // Refresh live network interfaces whenever a phone asks over Bluetooth.
                    let mut fresh = discover_host_endpoints();
                    if fresh.bt_mac.is_none() {
                        fresh.bt_mac = local_bt_radio_mac();
                    }
                    if let Ok(mut guard) = host_endpoints.lock() {
                        *guard = fresh.clone();
                    }
                    let fp_hex = cert_fp_hex.lock().map(|f| f.clone()).unwrap_or_default();
                    let payload = serde_json::json!({
                        "app": "RustLink",
                        "port": port,
                        "cert_fingerprint_hex": fp_hex,
                        "bt_mac": fresh.bt_mac,
                        "endpoints": fresh.endpoints,
                    });
                    if let Ok(mut line) = serde_json::to_vec(&payload) {
                        line.push(b'\n');
                        let _ = send(client, line.as_ptr(), line.len() as i32, 0);
                    }
                    // Half-close and allow RFCOMM to flush before closing so Android reads the full line.
                    let _ = shutdown(client, SD_SEND);
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    closesocket(client);
                    let _ = tx_to_ui.send(ServerEvent::BluetoothStatus {
                        active: true,
                        detail: format!("Shared live IPs over Bluetooth (ch {rfcomm_ch})"),
                    });
                    ctx.request_repaint();
                }
            });
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use crate::network::HostEndpoints;
    use crate::server::ServerEvent;
    use std::sync::{Arc, Mutex};
    use tokio::sync::mpsc;

    pub fn local_bt_radio_mac() -> Option<String> {
        None
    }

    pub fn spawn_bt_ip_responder(
        _port: u16,
        _cert_fp_hex: Arc<Mutex<String>>,
        _host_endpoints: Arc<Mutex<HostEndpoints>>,
        _tx_to_ui: mpsc::UnboundedSender<ServerEvent>,
        _ctx: egui::Context,
    ) {
    }
}

pub use imp::{local_bt_radio_mac, spawn_bt_ip_responder};

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    #[test]
    fn bt_sockaddr_size_matches_win32_spec() {
        // SOCKADDR_BTH on Windows is strictly 30 bytes (packed(1)).
        #[repr(C, packed(1))]
        struct Check {
            _af: u16,
            _addr: u64,
            _guid: [u8; 16],
            _port: u32,
        }
        assert_eq!(std::mem::size_of::<Check>(), 30);
    }
}

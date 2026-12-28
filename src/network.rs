use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointKind {
    Lan,
    Wifi,
    Tailscale,
    Vpn,
    Other,
}

impl EndpointKind {
    pub fn priority(self) -> u8 {
        match self {
            EndpointKind::Lan => 0,
            EndpointKind::Wifi => 1,
            EndpointKind::Tailscale => 2,
            EndpointKind::Vpn => 3,
            EndpointKind::Other => 4,
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            EndpointKind::Lan => "lan",
            EndpointKind::Wifi => "wifi",
            EndpointKind::Tailscale => "ts",
            EndpointKind::Vpn => "vpn",
            EndpointKind::Other => "other",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            EndpointKind::Lan => "LAN",
            EndpointKind::Wifi => "Wi-Fi",
            EndpointKind::Tailscale => "Tailscale",
            EndpointKind::Vpn => "VPN",
            EndpointKind::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkEndpoint {
    pub kind: EndpointKind,
    pub label: String,
    pub ip: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostEndpoints {
    pub endpoints: Vec<NetworkEndpoint>,
    pub bt_mac: Option<String>,
}

impl HostEndpoints {
    pub fn primary_ip(&self) -> String {
        self.endpoints
            .first()
            .map(|e| e.ip.clone())
            .unwrap_or_else(|| crate::platform::local_lan_ip())
    }

    pub fn ip_list(&self) -> Vec<String> {
        self.endpoints.iter().map(|e| e.ip.clone()).collect()
    }
}

/// Compact QR payload entry (`k` = short kind, `i` = IPv4 string).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactAddr {
    pub k: String,
    pub i: String,
}

/// Hybrid QR payload encoded as URL-safe Base64 (no padding) in `?p=...`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingPayload {
    pub v: u8,
    pub port: u16,
    pub pin: String,
    pub tok: String,
    pub fp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bt: Option<String>,
    pub addrs: Vec<CompactAddr>,
}

impl PairingPayload {
    pub fn from_host(
        host: &HostEndpoints,
        port: u16,
        pin: &str,
        token: &str,
        cert_fingerprint_hex: &str,
    ) -> Self {
        let mut sorted = host.endpoints.clone();
        sorted.sort_by_key(|e| (e.kind.priority(), e.ip.clone()));
        let addrs = sorted
            .into_iter()
            .map(|e| CompactAddr {
                k: e.kind.short_code().to_string(),
                i: e.ip,
            })
            .collect();
        Self {
            v: 2,
            port,
            pin: pin.to_string(),
            tok: token.to_string(),
            fp: cert_fingerprint_hex.to_lowercase(),
            bt: host.bt_mac.clone(),
            addrs,
        }
    }

    pub fn encode_b64url(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        URL_SAFE_NO_PAD.encode(json)
    }

    #[allow(dead_code)]
    pub fn decode_b64url(s: &str) -> Result<Self, String> {
        let bytes = URL_SAFE_NO_PAD
            .decode(s.trim())
            .map_err(|e| format!("Invalid base64url payload: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid JSON payload: {e}"))
    }

    pub fn to_hybrid_url(&self, primary_ip: &str) -> String {
        format!(
            "https://{}:{}/?p={}",
            primary_ip,
            self.port,
            self.encode_b64url()
        )
    }

    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RawIpRecord {
    #[serde(rename = "InterfaceAlias", default)]
    interface_alias: String,
    #[serde(rename = "IPAddress", default)]
    ip_address: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawAdapterRecord {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "InterfaceDescription", default)]
    description: String,
    #[serde(rename = "Status", default)]
    status: String,
    #[serde(rename = "PhysicalMediaType", default)]
    media_type: String,
    #[serde(rename = "MacAddress", default)]
    mac_address: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawNetSnapshot {
    #[serde(default)]
    ips: Vec<RawIpRecord>,
    #[serde(default)]
    adapters: Vec<RawAdapterRecord>,
}

pub fn discover_host_endpoints() -> HostEndpoints {
    #[cfg(target_os = "windows")]
    {
        if let Some(snapshot) = query_windows_network() {
            let mut host = classify_and_filter_endpoints(&snapshot.ips, &snapshot.adapters);
            if host.endpoints.is_empty() {
                let fallback_ip = crate::platform::local_lan_ip();
                if is_usable_ipv4(&fallback_ip) {
                    host.endpoints.push(NetworkEndpoint {
                        kind: EndpointKind::Other,
                        label: "Network".into(),
                        ip: fallback_ip,
                    });
                }
            }
            return host;
        }
    }

    let ip = crate::platform::local_lan_ip();
    let endpoints = if is_usable_ipv4(&ip) {
        vec![NetworkEndpoint {
            kind: classify_ip_only(&ip),
            label: "Network".into(),
            ip,
        }]
    } else {
        Vec::new()
    };
    HostEndpoints {
        endpoints,
        bt_mac: None,
    }
}

#[cfg(target_os = "windows")]
fn query_windows_network() -> Option<RawNetSnapshot> {
    let script = r#"
$ips = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Select-Object InterfaceAlias, IPAddress);
$adapters = @(Get-NetAdapter -ErrorAction SilentlyContinue | Select-Object Name, InterfaceDescription, Status, PhysicalMediaType, MacAddress);
@{ ips = $ips; adapters = $adapters } | ConvertTo-Json -Depth 4 -Compress
"#;

    let out = crate::platform::hidden_command("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<RawNetSnapshot>(text.trim()).ok()
}

fn is_usable_ipv4(ip: &str) -> bool {
    let Ok(addr) = ip.parse::<Ipv4Addr>() else {
        return false;
    };
    if addr.is_loopback() || addr.is_unspecified() || addr.is_link_local() || addr.is_multicast() {
        return false;
    }
    let o = addr.octets();
    // Skip 255.255.255.255 broadcast
    !(o == [255, 255, 255, 255])
}

fn is_tailscale_cgnat(ip: &str) -> bool {
    let Ok(addr) = ip.parse::<Ipv4Addr>() else {
        return false;
    };
    let o = addr.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

fn normalize_mac(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_uppercase();
    if cleaned.len() != 12 || cleaned == "000000000000" {
        return None;
    }
    let mut parts = Vec::with_capacity(6);
    for i in (0..12).step_by(2) {
        parts.push(&cleaned[i..i + 2]);
    }
    Some(parts.join(":"))
}

fn classify_ip_only(ip: &str) -> EndpointKind {
    if is_tailscale_cgnat(ip) {
        EndpointKind::Tailscale
    } else {
        EndpointKind::Other
    }
}

fn classify_adapter(adapter: &RawAdapterRecord, ip: &str) -> Option<EndpointKind> {
    let name = adapter.name.to_lowercase();
    let desc = adapter.description.to_lowercase();
    let media = adapter.media_type.to_lowercase();

    // Classify Tailscale and well-known VPN/overlay tunnels FIRST (before generic virtual skip)
    if name.contains("tailscale") || desc.contains("tailscale") || is_tailscale_cgnat(ip) {
        return Some(EndpointKind::Tailscale);
    }
    for kw in [
        "wireguard",
        "zerotier",
        "openvpn",
        "wintun",
        "tap-windows",
        "nordlynx",
        "protonvpn",
        "proton vpn",
        "cloudflare warp",
        "headscale",
        "nebula",
        "hamachi",
        "radmin",
        "softether",
        "vpn",
    ] {
        if name.contains(kw) || desc.contains(kw) {
            return Some(EndpointKind::Vpn);
        }
    }

    // Exclude virtual switches, container bridges, Bluetooth PAN, and Windows virtual Wi-Fi Direct
    for skip in [
        "vethernet",
        "hyper-v",
        "wsl",
        "vmware",
        "virtualbox",
        "vbox",
        "docker",
        "bluetooth",
        "loopback",
        "teredo",
        "isatap",
        "npcap",
        "miniport",
        "wi-fi direct",
        "local area connection*",
    ] {
        if name.contains(skip) || desc.contains(skip) {
            return None;
        }
    }

    if media.contains("802.11")
        || name.contains("wi-fi")
        || name.contains("wifi")
        || name.contains("wlan")
        || desc.contains("wireless")
    {
        return Some(EndpointKind::Wifi);
    }

    if media.contains("802.3") || name.contains("ethernet") || desc.contains("ethernet") {
        return Some(EndpointKind::Lan);
    }

    Some(EndpointKind::Other)
}

fn classify_and_filter_endpoints(
    ips: &[RawIpRecord],
    adapters: &[RawAdapterRecord],
) -> HostEndpoints {
    let mut bt_mac = adapters.iter().find_map(|a| {
        let name = a.name.to_lowercase();
        let desc = a.description.to_lowercase();
        let media = a.media_type.to_lowercase();
        if media.contains("bluetooth") || name.contains("bluetooth") || desc.contains("bluetooth") {
            normalize_mac(&a.mac_address)
        } else {
            None
        }
    });
    if bt_mac.is_none() {
        bt_mac = crate::bt_discovery::local_bt_radio_mac();
    }

    let mut seen = HashSet::new();
    let mut endpoints = Vec::new();

    for rec in ips {
        let ip = rec.ip_address.trim();
        if !is_usable_ipv4(ip) {
            continue;
        }
        let adapter = adapters
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(&rec.interface_alias));

        let Some(ad) = adapter else {
            continue;
        };
        if !ad.status.eq_ignore_ascii_case("up") {
            continue;
        }
        let Some(kind) = classify_adapter(ad, ip) else {
            continue;
        };
        if seen.insert(ip.to_string()) {
            endpoints.push(NetworkEndpoint {
                kind,
                label: ad.name.clone(),
                ip: ip.to_string(),
            });
        }
    }

    endpoints.sort_by_key(|e| (e.kind.priority(), e.ip.clone()));
    HostEndpoints { endpoints, bt_mac }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_and_apipa_and_sorts_lan_wifi_tailscale_vpn() {
        let adapters = vec![
            RawAdapterRecord {
                name: "vEthernet (WSL (Hyper-V firewall))".into(),
                description: "Hyper-V Virtual Ethernet Adapter #3".into(),
                status: "Up".into(),
                media_type: "Unspecified".into(),
                mac_address: "00-15-5D-01-02-03".into(),
            },
            RawAdapterRecord {
                name: "Bluetooth Network Connection".into(),
                description: "Bluetooth Device (Personal Area Network)".into(),
                status: "Disconnected".into(),
                media_type: "BlueTooth".into(),
                mac_address: "02-00-00-00-00-01".into(),
            },
            RawAdapterRecord {
                name: "Tailscale".into(),
                description: "Tailscale Tunnel".into(),
                status: "Up".into(),
                media_type: "Unspecified".into(),
                mac_address: "".into(),
            },
            RawAdapterRecord {
                name: "ZeroTier One".into(),
                description: "ZeroTier Virtual Port".into(),
                status: "Up".into(),
                media_type: "802.3".into(),
                mac_address: "AA-BB-CC-DD-EE-01".into(),
            },
            RawAdapterRecord {
                name: "Wi-Fi".into(),
                description: "MediaTek Wi-Fi 6E MT7922".into(),
                status: "Up".into(),
                media_type: "Native 802.11".into(),
                mac_address: "02-00-00-00-00-02".into(),
            },
            RawAdapterRecord {
                name: "Ethernet".into(),
                description: "Realtek Gaming 2.5GbE".into(),
                status: "Up".into(),
                media_type: "802.3".into(),
                mac_address: "02-00-00-00-00-03".into(),
            },
            RawAdapterRecord {
                name: "Ethernet 2".into(),
                description: "USB Ethernet".into(),
                status: "Disconnected".into(),
                media_type: "802.3".into(),
                mac_address: "02-00-00-00-00-04".into(),
            },
        ];

        let ips = vec![
            RawIpRecord { interface_alias: "vEthernet (WSL (Hyper-V firewall))".into(), ip_address: "172.20.64.1".into() },
            RawIpRecord { interface_alias: "Tailscale".into(), ip_address: "169.254.83.107".into() },
            RawIpRecord { interface_alias: "Tailscale".into(), ip_address: "100.72.10.5".into() },
            RawIpRecord { interface_alias: "ZeroTier One".into(), ip_address: "10.147.20.4".into() },
            RawIpRecord { interface_alias: "Wi-Fi".into(), ip_address: "192.168.1.25".into() },
            RawIpRecord { interface_alias: "Ethernet".into(), ip_address: "192.168.1.10".into() },
            RawIpRecord { interface_alias: "Ethernet 2".into(), ip_address: "192.168.1.99".into() },
            RawIpRecord { interface_alias: "Wi-Fi".into(), ip_address: "127.0.0.1".into() },
        ];

        let res = classify_and_filter_endpoints(&ips, &adapters);
        assert_eq!(res.bt_mac.as_deref(), Some("02:00:00:00:00:01"));
        let pairs: Vec<(EndpointKind, &str)> = res
            .endpoints
            .iter()
            .map(|e| (e.kind, e.ip.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                (EndpointKind::Lan, "192.168.1.10"),
                (EndpointKind::Wifi, "192.168.1.25"),
                (EndpointKind::Tailscale, "100.72.10.5"),
                (EndpointKind::Vpn, "10.147.20.4"),
            ]
        );
    }

    #[test]
    fn hybrid_qr_payload_roundtrips() {
        let host = HostEndpoints {
            endpoints: vec![
                NetworkEndpoint { kind: EndpointKind::Tailscale, label: "Tailscale".into(), ip: "100.72.10.5".into() },
                NetworkEndpoint { kind: EndpointKind::Lan, label: "Ethernet".into(), ip: "192.168.1.10".into() },
                NetworkEndpoint { kind: EndpointKind::Wifi, label: "Wi-Fi".into(), ip: "192.168.1.25".into() },
            ],
            bt_mac: Some("02:00:00:00:00:01".into()),
        };
        let payload = PairingPayload::from_host(&host, 37842, "482910", "abcdef0123456789abcdef01", "AA11BB22");
        let url = payload.to_hybrid_url("192.168.1.10");
        assert!(url.starts_with("https://192.168.1.10:37842/?p="));
        let b64 = url.split("?p=").nth(1).unwrap();
        let decoded = PairingPayload::decode_b64url(b64).unwrap();
        assert_eq!(decoded, payload);
        assert_eq!(decoded.addrs[0].k, "lan");
        assert_eq!(decoded.addrs[1].k, "wifi");
        assert_eq!(decoded.addrs[2].k, "ts");
        assert_eq!(decoded.fp, "aa11bb22");
        assert_eq!(decoded.bt.as_deref(), Some("02:00:00:00:00:01"));
    }
}

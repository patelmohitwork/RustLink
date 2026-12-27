package work.mohitpatel.rustlink.model

import android.net.Uri
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject

enum class EndpointKind(val priority: Int, val code: String, val label: String) {
    LAN(0, "lan", "LAN"),
    WIFI(1, "wifi", "Wi-Fi"),
    TAILSCALE(2, "ts", "Tailscale"),
    VPN(3, "vpn", "VPN"),
    OTHER(4, "other", "Other");

    companion object {
        fun fromCode(raw: String?): EndpointKind = when (raw?.lowercase()) {
            "lan", "ethernet" -> LAN
            "wifi", "wi-fi", "wlan" -> WIFI
            "ts", "tailscale" -> TAILSCALE
            "vpn", "wireguard", "zerotier" -> VPN
            else -> OTHER
        }
    }
}

data class NetworkEndpoint(
    val kind: EndpointKind,
    val label: String,
    val ip: String
) {
    fun toJson(): JSONObject = JSONObject()
        .put("kind", kind.code)
        .put("label", label)
        .put("ip", ip)

    companion object {
        fun fromJson(obj: JSONObject): NetworkEndpoint {
            val k = EndpointKind.fromCode(obj.optString("kind").ifEmpty { obj.optString("k") })
            val ip = obj.optString("ip").ifEmpty { obj.optString("i") }
            val lbl = obj.optString("label").ifEmpty { k.label }
            return NetworkEndpoint(k, lbl, ip)
        }
    }
}

data class PairingPayload(
    val version: Int,
    val port: Int,
    val pin: String,
    val token: String,
    val fpHex: String,
    val btMac: String?,
    val endpoints: List<NetworkEndpoint>
) {
    companion object {
        /**
         * Parses any RustLink pairing input:
         *  - Hybrid URL: https://192.168.1.5:37842/?p=<base64url>
         *  - Custom URI: rustlink://pair?p=<base64url>
         *  - Legacy URL: https://192.168.1.5:37842/?pin=123456&token=...
         *  - Raw JSON payload string
         */
        fun parse(raw: String): PairingPayload? {
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) return null

            if (trimmed.startsWith("{")) {
                return parseJson(trimmed, fallbackIp = null)
            }

            val uri = runCatching { Uri.parse(trimmed) }.getOrNull() ?: return null
            val pParam = uri.getQueryParameter("p")
            if (!pParam.isNullOrBlank()) {
                val decoded = runCatching {
                    String(
                        Base64.decode(
                            pParam,
                            Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING
                        ),
                        Charsets.UTF_8
                    )
                }.getOrNull() ?: return null
                return parseJson(decoded, fallbackIp = uri.host)
            }

            // Legacy query format
            val host = uri.host ?: return null
            val port = if (uri.port > 0) uri.port else 37842
            val pin = uri.getQueryParameter("pin").orEmpty()
            val tok = uri.getQueryParameter("token").orEmpty()
            if (pin.isEmpty() && tok.isEmpty()) return null
            return PairingPayload(
                version = 1,
                port = port,
                pin = pin,
                token = tok,
                fpHex = "",
                btMac = null,
                endpoints = listOf(NetworkEndpoint(EndpointKind.WIFI, "Wi-Fi", host))
            )
        }

        private fun parseJson(jsonText: String, fallbackIp: String?): PairingPayload? {
            val obj = runCatching { JSONObject(jsonText) }.getOrNull() ?: return null
            val port = obj.optInt("port", 37842).coerceIn(1, 65535)
            val pin = obj.optString("pin")
            val tok = obj.optString("tok").ifEmpty { obj.optString("token") }
            val fp = obj.optString("fp").ifEmpty { obj.optString("cert_fingerprint_hex") }.lowercase()
            val bt = obj.optString("bt").ifEmpty { obj.optString("bt_mac") }.takeIf { it.isNotBlank() }

            val list = mutableListOf<NetworkEndpoint>()
            val arr = obj.optJSONArray("addrs") ?: obj.optJSONArray("endpoints")
            if (arr != null) {
                for (idx in 0 until arr.length()) {
                    val item = arr.optJSONObject(idx) ?: continue
                    val ep = NetworkEndpoint.fromJson(item)
                    if (ep.ip.isNotBlank()) list.add(ep)
                }
            }
            if (list.isEmpty() && !fallbackIp.isNullOrBlank()) {
                list.add(NetworkEndpoint(EndpointKind.OTHER, "Host", fallbackIp))
            }
            val sorted = list
                .distinctBy { it.ip }
                .sortedWith(compareBy({ it.kind.priority }, { it.ip }))

            return PairingPayload(
                version = obj.optInt("v", 2),
                port = port,
                pin = pin,
                token = tok,
                fpHex = fp,
                btMac = bt,
                endpoints = sorted
            )
        }
    }
}

data class PairedPc(
    val id: String,
    val name: String,
    val port: Int,
    val deviceToken: String,
    val fpHex: String,
    val fpColon: String,
    val btMac: String?,
    val endpoints: List<NetworkEndpoint>,
    val lastIp: String,
    val lastKind: EndpointKind,
    val lastConnectedMs: Long
) {
    fun toJson(): JSONObject = JSONObject()
        .put("id", id)
        .put("name", name)
        .put("port", port)
        .put("deviceToken", deviceToken)
        .put("fpHex", fpHex)
        .put("fpColon", fpColon)
        .put("btMac", btMac ?: "")
        .put("endpoints", JSONArray().apply { endpoints.forEach { put(it.toJson()) } })
        .put("lastIp", lastIp)
        .put("lastKind", lastKind.code)
        .put("lastConnectedMs", lastConnectedMs)

    companion object {
        fun fromJson(obj: JSONObject): PairedPc {
            val eps = mutableListOf<NetworkEndpoint>()
            val arr = obj.optJSONArray("endpoints")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { eps.add(NetworkEndpoint.fromJson(it)) }
                }
            }
            return PairedPc(
                id = obj.getString("id"),
                name = obj.optString("name", "Desktop PC"),
                port = obj.optInt("port", 37842),
                deviceToken = obj.getString("deviceToken"),
                fpHex = obj.optString("fpHex").lowercase(),
                fpColon = obj.optString("fpColon"),
                btMac = obj.optString("btMac").takeIf { it.isNotBlank() },
                endpoints = eps.sortedWith(compareBy({ it.kind.priority }, { it.ip })),
                lastIp = obj.optString("lastIp"),
                lastKind = EndpointKind.fromCode(obj.optString("lastKind")),
                lastConnectedMs = obj.optLong("lastConnectedMs", 0L)
            )
        }
    }
}

enum class TransferKind { FILE, PHOTO, URL }

data class TransferRecord(
    val id: String,
    val filename: String,
    val sizeBytes: Long,
    val outgoing: Boolean,
    val kind: TransferKind,
    val sha256: String?,
    val status: String,
    val timestampMs: Long,
    val verified: Boolean
) {
    fun toJson(): JSONObject = JSONObject()
        .put("id", id)
        .put("filename", filename)
        .put("sizeBytes", sizeBytes)
        .put("outgoing", outgoing)
        .put("kind", kind.name)
        .put("sha256", sha256 ?: "")
        .put("status", status)
        .put("timestampMs", timestampMs)
        .put("verified", verified)

    companion object {
        fun fromJson(obj: JSONObject): TransferRecord = TransferRecord(
            id = obj.getString("id"),
            filename = obj.optString("filename", "file"),
            sizeBytes = obj.optLong("sizeBytes", 0L),
            outgoing = obj.optBoolean("outgoing", true),
            kind = runCatching { TransferKind.valueOf(obj.optString("kind")) }.getOrDefault(TransferKind.FILE),
            sha256 = obj.optString("sha256").takeIf { it.isNotBlank() },
            status = obj.optString("status", "Completed"),
            timestampMs = obj.optLong("timestampMs", System.currentTimeMillis()),
            verified = obj.optBoolean("verified", true)
        )
    }
}

enum class ThemeMode { LIGHT, DARK, SYSTEM }

data class MobileSettings(
    val clipboardSync: Boolean = true,
    val notificationMirror: Boolean = true,
    val messagesMms: Boolean = true,
    val callsBluetooth: Boolean = true,
    val cameraRollPhotos: Boolean = true,
    val appStreaming: Boolean = true,
    val startOnBoot: Boolean = true,
    val wifiOnlyMedia: Boolean = true,
    val vibrateOnRing: Boolean = false,
    val themeMode: ThemeMode = ThemeMode.DARK
)

data class ProbeResultRow(
    val endpoint: NetworkEndpoint,
    val status: String // "pending" | "checking" | "reachable" | "unreachable" | "fp_mismatch"
)

data class ConnectionUiState(
    val connected: Boolean = false,
    val connecting: Boolean = false,
    val activePcId: String? = null,
    val activePcName: String = "No PC paired",
    val activeEndpointLabel: String = "",
    val activeIpPort: String = "",
    val activeBtMac: String? = null,
    val statusText: String = "Tap QR scanner to link a PC",
    val lastClipboard: String = "",
    val lastClipboardMs: Long = 0L,
    val lastClipboardSource: String = "",
    val nowPlayingTitle: String = "No media playing",
    val nowPlayingSub: String = "Synced to PC rail",
    val nowPlayingPlaying: Boolean = false,
    val probeRows: List<ProbeResultRow> = emptyList(),
    val lastError: String? = null
)

package work.mohitpatel.rustlink.net

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothManager
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.os.Build
import androidx.core.content.ContextCompat
import work.mohitpatel.rustlink.model.EndpointKind
import work.mohitpatel.rustlink.model.NetworkEndpoint
import work.mohitpatel.rustlink.model.ProbeResultRow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Request
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import java.util.UUID

data class DiscoveredHost(
    val endpoint: NetworkEndpoint,
    val port: Int,
    val fpHex: String,
    val fpColon: String,
    val btMac: String?,
    val serverEndpoints: List<NetworkEndpoint>
)

/**
 * Probes candidate PC IP addresses strictly sequentially in priority order:
 *   LAN (Ethernet) -> Wi-Fi -> Tailscale -> VPN -> Other
 * Stops immediately on the first reachable endpoint matching the pinned SHA-256 fingerprint.
 */
object EndpointProber {
    private val RUSTLINK_BT_UUID: UUID = UUID.fromString("7e8a4c20-9f1b-4d3a-b6e2-0c5a9f81d234")

    suspend fun probeSequential(
        candidates: List<NetworkEndpoint>,
        port: Int,
        expectedFpHex: String,
        context: Context? = null,
        btMac: String? = null,
        onProgress: (List<ProbeResultRow>) -> Unit = {}
    ): DiscoveredHost? = withContext(Dispatchers.IO) {
        val ordered = candidates
            .distinctBy { it.ip }
            .sortedWith(compareBy({ it.kind.priority }, { it.ip }))
            .toMutableList()
        val states = ordered.map { ProbeResultRow(it, "pending") }.toMutableList()
        onProgress(states.toList())

        val triedIps = HashSet<String>()
        probeList(ordered, states, port, expectedFpHex, triedIps, onProgress)?.let { return@withContext it }

        // Fallback 1: Pinned UDP broadcast / gateway discovery (handles DHCP lease changes on LAN/Wi-Fi).
        if (context != null && expectedFpHex.isNotBlank()) {
            val discovered = discoverViaUdp(context, port, expectedFpHex)
                .filterNot { triedIps.contains(it.ip) }
                .distinctBy { it.ip }
                .sortedWith(compareBy({ it.kind.priority }, { it.ip }))
            if (discovered.isNotEmpty()) {
                val startIdx = ordered.size
                ordered.addAll(discovered)
                discovered.forEach { states.add(ProbeResultRow(it, "pending")) }
                onProgress(states.toList())
                probeList(ordered, states, port, expectedFpHex, triedIps, onProgress, startIdx)
                    ?.let { return@withContext it }
            }
        }

        // Fallback 2: Bluetooth RFCOMM IP-update query (handles switching to a completely different network).
        if (context != null && !btMac.isNullOrBlank() && expectedFpHex.isNotBlank()) {
            val btDiscovered = discoverViaBluetooth(context, btMac, expectedFpHex)
                .filterNot { triedIps.contains(it.ip) }
                .distinctBy { it.ip }
                .sortedWith(compareBy({ it.kind.priority }, { it.ip }))
            if (btDiscovered.isNotEmpty()) {
                val startIdx = ordered.size
                ordered.addAll(btDiscovered)
                btDiscovered.forEach { states.add(ProbeResultRow(it, "pending")) }
                onProgress(states.toList())
                probeList(ordered, states, port, expectedFpHex, triedIps, onProgress, startIdx)
                    ?.let { return@withContext it }
            }
        }
        null
    }

    private fun probeList(
        ordered: List<NetworkEndpoint>,
        states: MutableList<ProbeResultRow>,
        port: Int,
        expectedFpHex: String,
        triedIps: MutableSet<String>,
        onProgress: (List<ProbeResultRow>) -> Unit,
        startIdx: Int = 0
    ): DiscoveredHost? {
        for (i in startIdx until ordered.size) {
            val ep = ordered[i]
            triedIps.add(ep.ip)
            val timeoutMs = when (ep.kind) {
                EndpointKind.LAN, EndpointKind.WIFI -> 1600L
                EndpointKind.TAILSCALE, EndpointKind.VPN, EndpointKind.OTHER -> 2600L
            }
            states[i] = ProbeResultRow(ep, "checking")
            onProgress(states.toList())

            val client = PinnedTls.buildClient(
                pinnedFingerprintHex = expectedFpHex,
                connectTimeoutMs = timeoutMs,
                readTimeoutMs = timeoutMs,
                writeTimeoutMs = timeoutMs
            )
            val req = Request.Builder()
                .url("https://${ep.ip}:$port/api/info")
                .header("Cache-Control", "no-store")
                .get()
                .build()

            val outcome = try {
                runCatching {
                    client.newCall(req).execute().use { resp ->
                        if (!resp.isSuccessful) return@use null
                        val body = resp.body?.string() ?: return@use null
                        val obj = JSONObject(body)
                        val fpHex = obj.optString("cert_fingerprint_hex").lowercase()
                        val fpColon = obj.optString("cert_fingerprint_sha256")
                        if (expectedFpHex.isNotBlank() && fpHex.isNotBlank() && fpHex != expectedFpHex.lowercase()) {
                            return@use "fp_mismatch"
                        }
                        val serverEps = mutableListOf<NetworkEndpoint>()
                        val arr = obj.optJSONArray("endpoints")
                        if (arr != null) {
                            for (j in 0 until arr.length()) {
                                arr.optJSONObject(j)?.let { serverEps.add(NetworkEndpoint.fromJson(it)) }
                            }
                        }
                        // Ensure the live IP that just responded stays in our candidate list!
                        if (serverEps.none { it.ip == ep.ip }) {
                            serverEps.add(0, ep)
                        }
                        DiscoveredHost(
                            endpoint = ep,
                            port = obj.optInt("port", port),
                            fpHex = fpHex.ifEmpty { expectedFpHex.lowercase() },
                            fpColon = fpColon,
                            btMac = obj.optString("bt_mac").takeIf { it.isNotBlank() },
                            serverEndpoints = serverEps.ifEmpty { ordered }
                        )
                    }
                }
            } finally {
                runCatching { client.connectionPool.evictAll() }
                runCatching { client.dispatcher.executorService.shutdown() }
            }

            val value = outcome.getOrNull()
            if (value is DiscoveredHost) {
                states[i] = ProbeResultRow(ep, "reachable")
                onProgress(states.toList())
                return value
            } else if (value == "fp_mismatch" || outcome.exceptionOrNull()?.message?.contains("fingerprint", true) == true) {
                states[i] = ProbeResultRow(ep, "fp_mismatch")
                onProgress(states.toList())
            } else {
                states[i] = ProbeResultRow(ep, "unreachable")
                onProgress(states.toList())
            }
        }
        return null
    }

    private fun discoverViaUdp(
        context: Context,
        port: Int,
        expectedFpHex: String
    ): List<NetworkEndpoint> {
        val discPort = (port + 1).coerceIn(1, 65535)
        val wantFp = expectedFpHex.lowercase()
        val payload = "RUSTLINK_DISCOVER_V2:${wantFp.take(16)}".toByteArray(Charsets.UTF_8)
        val targets = LinkedHashSet<String>()
        targets.add("255.255.255.255")

        runCatching {
            val ifaces = NetworkInterface.getNetworkInterfaces()
            while (ifaces.hasMoreElements()) {
                val nif = ifaces.nextElement()
                if (!nif.isUp || nif.isLoopback) continue
                for (ia in nif.interfaceAddresses) {
                    val bc = ia.broadcast as? Inet4Address ?: continue
                    bc.hostAddress?.let { targets.add(it) }
                }
            }
        }
        // Include active IPv4 default gateway (covers Windows Hotspot & Android Emulator NAT)
        runCatching {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            val lp = cm.getLinkProperties(cm.activeNetwork)
            lp?.routes?.forEach { r ->
                val gw = r.gateway as? Inet4Address
                if (r.isDefaultRoute && gw != null && !gw.isLoopbackAddress) {
                    gw.hostAddress?.let { targets.add(it) }
                }
            }
        }

        val found = LinkedHashMap<String, NetworkEndpoint>()
        runCatching {
            DatagramSocket().use { sock ->
                sock.broadcast = true
                sock.soTimeout = 450
                for (t in targets) {
                    runCatching {
                        val addr = InetAddress.getByName(t)
                        sock.send(DatagramPacket(payload, payload.size, addr, discPort))
                    }
                }
                val deadline = System.currentTimeMillis() + 1200L
                val buf = ByteArray(2048)
                while (System.currentTimeMillis() < deadline) {
                    val pkt = DatagramPacket(buf, buf.size)
                    try {
                        sock.receive(pkt)
                    } catch (_: SocketTimeoutException) {
                        continue
                    }
                    val srcIp = pkt.address?.hostAddress ?: continue
                    val txt = String(pkt.data, pkt.offset, pkt.length, Charsets.UTF_8)
                    val obj = runCatching { JSONObject(txt) }.getOrNull() ?: continue
                    if (obj.optString("app") != "RustLink") continue
                    val replyFp = obj.optString("cert_fingerprint_hex").lowercase()
                    if (replyFp.isNotEmpty() && replyFp != wantFp) continue
                    // Source IP of the responder is directly reachable from this phone
                    found.putIfAbsent(srcIp, NetworkEndpoint(EndpointKind.WIFI, "Discovered", srcIp))
                    val arr = obj.optJSONArray("endpoints")
                    if (arr != null) {
                        for (j in 0 until arr.length()) {
                            arr.optJSONObject(j)?.let { epJson ->
                                val ep = NetworkEndpoint.fromJson(epJson)
                                found.putIfAbsent(ep.ip, ep)
                            }
                        }
                    }
                }
            }
        }
        return found.values.toList()
    }

    @SuppressLint("MissingPermission")
    private fun discoverViaBluetooth(
        context: Context,
        btMac: String,
        expectedFpHex: String
    ): List<NetworkEndpoint> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.BLUETOOTH_CONNECT) != PackageManager.PERMISSION_GRANTED
        ) {
            return emptyList()
        }
        val bm = context.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager ?: return emptyList()
        val adapter = bm.adapter ?: return emptyList()
        if (!adapter.isEnabled) return emptyList()

        val wantFp = expectedFpHex.lowercase()
        val normalizedMac = btMac.trim().uppercase()
        val found = LinkedHashMap<String, NetworkEndpoint>()
        runCatching {
            val device = adapter.getRemoteDevice(normalizedMac)
            device.createRfcommSocketToServiceRecord(RUSTLINK_BT_UUID).use { socket ->
                adapter.cancelDiscovery()
                socket.connect()
                val line = BufferedReader(InputStreamReader(socket.inputStream, Charsets.UTF_8)).readLine()
                    ?: return emptyList()
                val obj = JSONObject(line)
                if (obj.optString("app") != "RustLink") return emptyList()
                val replyFp = obj.optString("cert_fingerprint_hex").lowercase()
                if (replyFp.isNotEmpty() && replyFp != wantFp) return emptyList()
                val arr = obj.optJSONArray("endpoints") ?: return emptyList()
                for (j in 0 until arr.length()) {
                    arr.optJSONObject(j)?.let { epJson ->
                        val ep = NetworkEndpoint.fromJson(epJson)
                        found.putIfAbsent(ep.ip, ep)
                    }
                }
            }
        }
        return found.values.toList()
    }
}

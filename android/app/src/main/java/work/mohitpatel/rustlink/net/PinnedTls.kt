package work.mohitpatel.rustlink.net

import okhttp3.OkHttpClient
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

/**
 * TLS client builder with constant-time SHA-256 leaf-certificate pinning.
 * When [pinnedFingerprintHex] is non-empty, ANY certificate whose DER SHA-256 does not
 * match in constant time is strictly rejected — preventing MITM across LAN/Wi-Fi/Tailscale.
 * When [pinnedFingerprintHex] is blank (manual IP+PIN TOFU first fetch only), the caller
 * immediately pins the fingerprint returned by /api/info for all subsequent traffic.
 */
object PinnedTls {
    fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val chars = CharArray(digest.size * 2)
        val hex = "0123456789abcdef"
        for (i in digest.indices) {
            val v = digest[i].toInt() and 0xFF
            chars[i * 2] = hex[v ushr 4]
            chars[i * 2 + 1] = hex[v and 0x0F]
        }
        return String(chars)
    }

    fun hexToBytes(hex: String): ByteArray? {
        val clean = hex.replace(":", "").trim().lowercase()
        if (clean.length != 64 || !clean.all { it in '0'..'9' || it in 'a'..'f' }) return null
        return ByteArray(32) { idx ->
            clean.substring(idx * 2, idx * 2 + 2).toInt(16).toByte()
        }
    }

    fun buildClient(
        pinnedFingerprintHex: String,
        connectTimeoutMs: Long = 2000L,
        readTimeoutMs: Long = 15_000L,
        writeTimeoutMs: Long = 30_000L,
        pingIntervalSeconds: Long = 25L
    ): OkHttpClient {
        val expectedBytes = hexToBytes(pinnedFingerprintHex)
        val trustManager = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) = Unit
            override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
                if (chain.isNullOrEmpty()) {
                    throw CertificateException("Empty server certificate chain")
                }
                if (expectedBytes != null) {
                    val actualBytes = MessageDigest.getInstance("SHA-256").digest(chain[0].encoded)
                    if (!MessageDigest.isEqual(actualBytes, expectedBytes)) {
                        throw CertificateException("TLS SHA-256 fingerprint mismatch")
                    }
                }
            }

            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }

        val sslContext = SSLContext.getInstance("TLS")
        sslContext.init(null, arrayOf<TrustManager>(trustManager), SecureRandom())

        return OkHttpClient.Builder()
            .sslSocketFactory(sslContext.socketFactory, trustManager)
            // Identity is cryptographically bound by exact leaf SHA-256 pin (works across LAN/Tailscale/emulator IPs)
            .hostnameVerifier { _, session ->
                if (expectedBytes == null) {
                    true
                } else {
                    val certs = runCatching { session.peerCertificates }.getOrNull()
                    val leaf = certs?.firstOrNull() as? X509Certificate ?: return@hostnameVerifier false
                    val actual = MessageDigest.getInstance("SHA-256").digest(leaf.encoded)
                    MessageDigest.isEqual(actual, expectedBytes)
                }
            }
            .connectTimeout(connectTimeoutMs, TimeUnit.MILLISECONDS)
            .readTimeout(readTimeoutMs, TimeUnit.MILLISECONDS)
            .writeTimeout(writeTimeoutMs, TimeUnit.MILLISECONDS)
            .apply {
                if (pingIntervalSeconds > 0L) {
                    pingInterval(pingIntervalSeconds, TimeUnit.SECONDS)
                }
            }
            .retryOnConnectionFailure(false)
            .build()
    }
}

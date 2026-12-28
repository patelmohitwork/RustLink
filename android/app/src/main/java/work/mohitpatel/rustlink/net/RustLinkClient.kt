package work.mohitpatel.rustlink.net

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import work.mohitpatel.rustlink.model.PairedPc
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MultipartBody
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.BufferedSink
import okio.source
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest

data class PairResult(
    val deviceId: String,
    val token: String,
    val fpColon: String,
    val fpHex: String
)

data class PcFileEntry(
    val id: String,
    val filename: String,
    val sizeBytes: Long,
    val sha256: String,
    val status: String
)

data class UploadResult(
    val filename: String,
    val bytes: Long,
    val sha256: String
)

data class DownloadResult(
    val locationLabel: String,
    val bytes: Long,
    val sha256: String,
    val verified: Boolean
)

data class AppUpdateInfo(
    val currentVersion: String,
    val latestVersion: String,
    val hasUpdate: Boolean,
    val releaseUrl: String,
    val apkDownloadUrl: String,
    val apkSha256: String?
)

object RustLinkClient {
    private val JSON_MEDIA = "application/json; charset=utf-8".toMediaType()

    private fun shutdownTempClient(client: OkHttpClient) {
        client.connectionPool.evictAll()
        client.dispatcher.executorService.shutdown()
    }

    suspend fun pair(
        host: DiscoveredHost,
        pin: String,
        pairingToken: String,
        deviceName: String = "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}",
        batteryPercent: Int,
        charging: Boolean
    ): Result<PairResult> = withContext(Dispatchers.IO) {
        val client = PinnedTls.buildClient(host.fpHex, connectTimeoutMs = 4000L)
        try {
            runCatching {
                val bodyJson = JSONObject()
                    .put("pin", pin.trim())
                    .put("token", pairingToken.trim())
                    .put("name", deviceName.trim())
                    .put("model", Build.MODEL)
                    .put("os_version", "Android ${Build.VERSION.RELEASE}")
                    .put("battery_percent", batteryPercent.coerceIn(0, 100))
                    .put("charging", charging)

                val req = Request.Builder()
                    .url("https://${host.endpoint.ip}:${host.port}/api/pair")
                    .post(bodyJson.toString().toRequestBody(JSON_MEDIA))
                    .build()

                client.newCall(req).execute().use { resp ->
                    val text = resp.body?.string().orEmpty()
                    if (!resp.isSuccessful) {
                        val msg = runCatching { JSONObject(text).optString("error") }.getOrNull()
                            ?.takeIf { it.isNotBlank() } ?: "HTTP ${resp.code}"
                        error(msg)
                    }
                    val obj = JSONObject(text)
                    val fpColon = obj.optString("cert_fingerprint_sha256", host.fpColon)
                    val fpHex = host.fpHex.ifEmpty { fpColon.replace(":", "").lowercase() }
                    PairResult(
                        deviceId = obj.getString("device_id"),
                        token = obj.getString("token"),
                        fpColon = fpColon,
                        fpHex = fpHex
                    )
                }
            }
        } finally {
            shutdownTempClient(client)
        }
    }

    fun openWebSocket(
        pc: PairedPc,
        activeIp: String,
        listener: WebSocketListener
    ): Pair<OkHttpClient, WebSocket> {
        val client = PinnedTls.buildClient(
            pinnedFingerprintHex = pc.fpHex,
            connectTimeoutMs = 4000L,
            readTimeoutMs = 0L // persistent WS
        )
        val req = Request.Builder()
            .url("wss://$activeIp:${pc.port}/ws")
            .header("Authorization", "Bearer ${pc.deviceToken}")
            .build()
        return client to client.newWebSocket(req, listener)
    }

    suspend fun uploadUri(
        pc: PairedPc,
        activeIp: String,
        resolver: ContentResolver,
        uri: Uri,
        displayName: String,
        isPhotoPreview: Boolean = false,
        takenAtMs: Long = 0L
    ): Result<UploadResult> = withContext(Dispatchers.IO) {
        val client = PinnedTls.buildClient(pc.fpHex, connectTimeoutMs = 5000L, writeTimeoutMs = 60_000L)
        try {
            runCatching {
                val mime = resolver.getType(uri) ?: "application/octet-stream"
                val streamBody = object : RequestBody() {
                    override fun contentType() = mime.toMediaType()
                    override fun writeTo(sink: BufferedSink) {
                        resolver.openInputStream(uri)?.use { input ->
                            sink.writeAll(input.source())
                        } ?: error("Cannot open selected file")
                    }
                }
                val multipart = MultipartBody.Builder()
                    .setType(MultipartBody.FORM)
                    .addFormDataPart("file", displayName, streamBody)
                    .build()
                val path = if (isPhotoPreview) {
                    if (takenAtMs > 0L) "/api/upload?kind=photo_preview&taken_ms=$takenAtMs"
                    else "/api/upload?kind=photo_preview"
                } else {
                    "/api/upload"
                }
                val req = Request.Builder()
                    .url("https://$activeIp:${pc.port}$path")
                    .header("Authorization", "Bearer ${pc.deviceToken}")
                    .post(multipart)
                    .build()
                client.newCall(req).execute().use { resp ->
                    val text = resp.body?.string().orEmpty()
                    if (!resp.isSuccessful) error("Upload failed (HTTP ${resp.code})")
                    val o = JSONObject(text)
                    UploadResult(
                        filename = o.optString("filename", displayName),
                        bytes = o.optLong("bytes", 0L),
                        sha256 = o.optString("sha256")
                    )
                }
            }
        } finally {
            shutdownTempClient(client)
        }
    }

    suspend fun listOutgoingFiles(pc: PairedPc, activeIp: String): Result<List<PcFileEntry>> =
        withContext(Dispatchers.IO) {
            val client = PinnedTls.buildClient(pc.fpHex, connectTimeoutMs = 3000L)
            try {
                runCatching {
                    val req = Request.Builder()
                        .url("https://$activeIp:${pc.port}/api/files")
                        .header("Authorization", "Bearer ${pc.deviceToken}")
                        .get()
                        .build()
                    client.newCall(req).execute().use { resp ->
                        if (!resp.isSuccessful) error("HTTP ${resp.code}")
                        val o = JSONObject(resp.body?.string().orEmpty())
                        val arr = o.optJSONArray("files") ?: return@use emptyList()
                        buildList {
                            for (i in 0 until arr.length()) {
                                val f = arr.optJSONObject(i) ?: continue
                                add(
                                    PcFileEntry(
                                        id = f.getString("id"),
                                        filename = f.getString("filename"),
                                        sizeBytes = f.optLong("size_bytes", 0L),
                                        sha256 = f.optString("sha256"),
                                        status = f.optString("status")
                                    )
                                )
                            }
                        }
                    }
                }
            } finally {
                shutdownTempClient(client)
            }
        }

    suspend fun downloadFile(
        context: Context,
        pc: PairedPc,
        activeIp: String,
        entry: PcFileEntry
    ): Result<DownloadResult> = withContext(Dispatchers.IO) {
        val client = PinnedTls.buildClient(pc.fpHex, connectTimeoutMs = 4000L, readTimeoutMs = 120_000L)
        try {
            runCatching {
                val req = Request.Builder()
                    .url("https://$activeIp:${pc.port}/api/files/${entry.id}")
                    .header("Authorization", "Bearer ${pc.deviceToken}")
                    .get()
                    .build()
                val safeName = entry.filename.replace(Regex("[/\\\\:*?\"<>|]"), "_")
                val ext = safeName.substringAfterLast('.', "").lowercase()
                val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
                    ?: "application/octet-stream"

                client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) error("Download failed (HTTP ${resp.code})")
                    val headerSha = resp.header("X-File-SHA256")?.lowercase().orEmpty()
                    val expectedSha = entry.sha256.lowercase().ifEmpty { headerSha }
                    val md = MessageDigest.getInstance("SHA-256")
                    var totalBytes = 0L

                    val locationLabel: String
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        val resolver = context.contentResolver
                        val values = ContentValues().apply {
                            put(MediaStore.Downloads.DISPLAY_NAME, safeName)
                            put(MediaStore.Downloads.MIME_TYPE, mime)
                            put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/RustLink")
                            put(MediaStore.Downloads.IS_PENDING, 1)
                        }
                        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                            ?: error("Cannot create entry in Downloads/RustLink")
                        try {
                            resolver.openOutputStream(uri)?.use { out ->
                                resp.body?.byteStream()?.use { input ->
                                    val buf = ByteArray(16 * 1024)
                                    while (true) {
                                        val n = input.read(buf)
                                        if (n <= 0) break
                                        md.update(buf, 0, n)
                                        out.write(buf, 0, n)
                                        totalBytes += n
                                    }
                                } ?: error("Empty download body")
                            } ?: error("Cannot open output stream for Downloads/RustLink")
                            values.clear()
                            values.put(MediaStore.Downloads.IS_PENDING, 0)
                            resolver.update(uri, values, null, null)
                        } catch (e: Throwable) {
                            resolver.delete(uri, null, null)
                            throw e
                        }
                        locationLabel = "Downloads/RustLink/$safeName"
                    } else {
                        val dir = File(
                            context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir,
                            "RustLink"
                        ).apply { mkdirs() }
                        val dest = File(dir, safeName)
                        resp.body?.byteStream()?.use { input ->
                            FileOutputStream(dest).use { out ->
                                val buf = ByteArray(16 * 1024)
                                while (true) {
                                    val n = input.read(buf)
                                    if (n <= 0) break
                                    md.update(buf, 0, n)
                                    out.write(buf, 0, n)
                                    totalBytes += n
                                }
                            }
                        } ?: error("Empty download body")
                        locationLabel = dest.absolutePath
                    }

                    val actualSha = md.digest().joinToString("") { "%02x".format(it) }
                    val verified = expectedSha.isEmpty() || actualSha == expectedSha
                    DownloadResult(locationLabel, totalBytes, actualSha, verified)
                }
            }
        } finally {
            shutdownTempClient(client)
        }
    }

    private fun parseSemver(raw: String): Triple<Int, Int, Int> {
        val parts = raw.trim().trimStart('v', 'V')
            .split('.', '-', '+')
            .mapNotNull { it.toIntOrNull() }
        return Triple(
            parts.getOrElse(0) { 0 },
            parts.getOrElse(1) { 0 },
            parts.getOrElse(2) { 0 }
        )
    }

    suspend fun checkLatestRelease(currentVersion: String): Result<AppUpdateInfo> = withContext(Dispatchers.IO) {
        val client = OkHttpClient.Builder()
            .connectTimeout(8, java.util.concurrent.TimeUnit.SECONDS)
            .readTimeout(8, java.util.concurrent.TimeUnit.SECONDS)
            .build()
        try {
            runCatching {
                val req = Request.Builder()
                    .url("https://api.github.com/repos/patelmohitwork/RustLink/releases/latest")
                    .header("Accept", "application/vnd.github+json")
                    .header("User-Agent", "RustLink-Android")
                    .get()
                    .build()
                client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) error("GitHub API HTTP ${resp.code}")
                    val obj = JSONObject(resp.body?.string().orEmpty())
                    val tag = obj.optString("tag_name").trim()
                    if (tag.isEmpty()) error("No published release found")
                    val latest = tag.trimStart('v', 'V')
                    val releaseUrl = obj.optString(
                        "html_url",
                        "https://github.com/patelmohitwork/RustLink/releases/latest"
                    )
                    var apkUrl = releaseUrl
                    var apkSha256: String? = null
                    val assets = obj.optJSONArray("assets")
                    if (assets != null) {
                        for (i in 0 until assets.length()) {
                            val a = assets.optJSONObject(i) ?: continue
                            if (a.optString("name").endsWith(".apk", ignoreCase = true)) {
                                apkUrl = a.optString("browser_download_url", releaseUrl)
                                val rawDigest = a.optString("digest").trim()
                                    .removePrefix("sha256:")
                                    .removePrefix("SHA256:")
                                    .lowercase()
                                if (rawDigest.length == 64 && rawDigest.all { it in '0'..'9' || it in 'a'..'f' }) {
                                    apkSha256 = rawDigest
                                }
                                break
                            }
                        }
                    }
                    val (c0, c1, c2) = parseSemver(currentVersion)
                    val (l0, l1, l2) = parseSemver(latest)
                    val newer = l0 > c0 || (l0 == c0 && l1 > c1) || (l0 == c0 && l1 == c1 && l2 > c2)
                    AppUpdateInfo(currentVersion, latest, newer, releaseUrl, apkUrl, apkSha256)
                }
            }
        } finally {
            shutdownTempClient(client)
        }
    }

    suspend fun downloadAndVerifyUpdateApk(
        context: Context,
        url: String,
        expectedSha256: String,
        version: String,
        onProgress: (Int) -> Unit
    ): Result<File> = withContext(Dispatchers.IO) {
        val client = OkHttpClient.Builder()
            .connectTimeout(15, java.util.concurrent.TimeUnit.SECONDS)
            .readTimeout(120, java.util.concurrent.TimeUnit.SECONDS)
            .followRedirects(true)
            .build()
        try {
            runCatching {
                if (!url.startsWith("https://github.com/patelmohitwork/RustLink/releases/download/")) {
                    error("Refusing APK download from unexpected URL")
                }
                val expected = expectedSha256.trim().removePrefix("sha256:").lowercase()
                if (expected.length != 64 || !expected.all { it in '0'..'9' || it in 'a'..'f' }) {
                    error("Release APK is missing a valid SHA-256 digest")
                }
                val safeVer = version.filter { it.isLetterOrDigit() || it == '.' || it == '-' }.ifEmpty { "latest" }
                val dir = File(context.cacheDir, "updates").apply { mkdirs() }
                dir.listFiles()?.forEach { old -> runCatching { old.delete() } }
                val part = File(dir, "rustlink-$safeVer.apk.part")
                val dest = File(dir, "rustlink-$safeVer.apk")

                val req = Request.Builder()
                    .url(url)
                    .header("User-Agent", "RustLink-Android")
                    .get()
                    .build()
                client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) error("Download failed (HTTP ${resp.code})")
                    val body = resp.body ?: error("Empty APK response")
                    val total = body.contentLength()
                    val md = MessageDigest.getInstance("SHA-256")
                    var readTotal = 0L
                    var lastPct = -1
                    body.byteStream().use { input ->
                        FileOutputStream(part).use { out ->
                            val buf = ByteArray(16 * 1024)
                            while (true) {
                                val n = input.read(buf)
                                if (n <= 0) break
                                md.update(buf, 0, n)
                                out.write(buf, 0, n)
                                readTotal += n
                                if (total > 0L) {
                                    val pct = ((readTotal * 100L) / total).toInt().coerceIn(0, 100)
                                    if (pct != lastPct && (pct == 100 || pct - lastPct >= 2)) {
                                        lastPct = pct
                                        onProgress(pct)
                                    }
                                }
                            }
                        }
                    }
                    val actual = md.digest().joinToString("") { "%02x".format(it) }
                    if (!MessageDigest.isEqual(actual.toByteArray(), expected.toByteArray())) {
                        part.delete()
                        error("SHA-256 mismatch — aborted APK install")
                    }
                    if (!part.renameTo(dest)) {
                        part.copyTo(dest, overwrite = true)
                        part.delete()
                    }
                    dest
                }
            }
        } finally {
            shutdownTempClient(client)
        }
    }
}

package work.mohitpatel.rustlink.service

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.util.DisplayMetrics
import android.util.Log
import android.view.WindowManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString.Companion.toByteString
import work.mohitpatel.rustlink.R
import work.mohitpatel.rustlink.net.PinnedTls
import work.mohitpatel.rustlink.ui.MainActivity
import java.io.ByteArrayOutputStream
import java.util.concurrent.atomic.AtomicBoolean

/**
 * High-FPS wireless screen casting service powered by user-consented MediaProjection.
 * Streams compact binary JPEG frames ("RLSC" header + phone W/H + JPEG) over a dedicated
 * pinned TLS WebSocket (/ws/screen) — works on ColorOS 16+ without USB/ADB or ffmpeg.
 */
class ScreenCastService : Service() {
    private var projection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var imageReader: ImageReader? = null
    private var handlerThread: HandlerThread? = null
    private var bgHandler: Handler? = null
    private var wsClient: OkHttpClient? = null
    @Volatile
    private var ws: WebSocket? = null
    private val wsOpen = AtomicBoolean(false)
    private var phoneW = 1080
    private var phoneH = 2400
    private var capW = 540
    private var capH = 1200
    private var lastFrameMs = 0L
    private var reusableBitmap: Bitmap? = null
    private val jpgOut = ByteArrayOutputStream(64 * 1024)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopCast()
            stopSelf()
            return START_NOT_STICKY
        }

        ensureChannel()
        val notif = buildCastNotification()
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
            } else {
                startForeground(NOTIF_ID, notif)
            }
        } catch (e: Exception) {
            Log.e("RustLinkCast", "startForeground(mediaProjection) failed: ${e.message}", e)
            stopCast()
            stopSelf()
            return START_NOT_STICKY
        }

        val requestId = intent?.getStringExtra(EXTRA_REQUEST_ID).orEmpty()
        if (requestId.isNotEmpty() && RustLinkSyncService.isCastRequestCanceled(requestId)) {
            Log.i("RustLinkCast", "Aborting cast service start for canceled id=$requestId")
            stopCast()
            stopSelf()
            return START_NOT_STICKY
        }

        val resultCode = intent?.getIntExtra(EXTRA_RESULT_CODE, Activity.RESULT_CANCELED) ?: Activity.RESULT_CANCELED
        val data = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent?.getParcelableExtra(EXTRA_DATA, Intent::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent?.getParcelableExtra(EXTRA_DATA)
        }
        val target = RustLinkSyncService.currentTarget()
        if (resultCode != Activity.RESULT_OK || data == null || target == null) {
            val msg = "Missing cast params (resultCode=$resultCode hasData=${data != null} hasTarget=${target != null})"
            Log.w("RustLinkCast", msg)
            if (requestId.isNotEmpty()) {
                RustLinkSyncService.reportCastStatus(requestId, "error", "Could not start cast — phone connection lost.")
            }
            stopCast()
            stopSelf()
            return START_NOT_STICKY
        }

        stopCast()
        isCasting = true
        activeRequestId = requestId
        val (pc, ip) = target
        openScreenWebSocket(pc.fpHex, ip, pc.port, pc.deviceToken, requestId)

        val mpm = getSystemService(MediaProjectionManager::class.java)
        val mp = try {
            mpm.getMediaProjection(resultCode, data)
        } catch (e: Exception) {
            Log.e("RustLinkCast", "getMediaProjection failed: ${e.message}", e)
            if (requestId.isNotEmpty()) {
                RustLinkSyncService.reportCastStatus(requestId, "error", "Android blocked MediaProjection: ${e.message}")
            }
            null
        } ?: run {
            stopCast()
            stopSelf()
            return START_NOT_STICKY
        }
        projection = mp

        val dm = DisplayMetrics()
        @Suppress("DEPRECATION")
        (getSystemService(Context.WINDOW_SERVICE) as WindowManager).defaultDisplay.getRealMetrics(dm)
        phoneW = dm.widthPixels.coerceAtLeast(1)
        phoneH = dm.heightPixels.coerceAtLeast(1)
        val scale = (540f / phoneW.toFloat()).coerceAtMost(1f)
        capW = ((phoneW * scale).toInt() and 0xFFFE).coerceAtLeast(240)
        capH = ((phoneH * scale).toInt() and 0xFFFE).coerceAtLeast(240)
        val densityDpi = (dm.densityDpi * scale).toInt().coerceAtLeast(120)

        val thread = HandlerThread("rustlink-cast").apply { start() }
        handlerThread = thread
        val handler = Handler(thread.looper)
        bgHandler = handler

        mp.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                Log.i("RustLinkCast", "MediaProjection stopped by system/user")
                stopCast()
                stopSelf()
            }
        }, handler)

        val reader = ImageReader.newInstance(capW, capH, PixelFormat.RGBA_8888, 3)
        imageReader = reader
        reader.setOnImageAvailableListener({ r ->
            val img = r.acquireLatestImage() ?: return@setOnImageAvailableListener
            try {
                val now = System.currentTimeMillis()
                // Cap at ~35 fps & skip if socket send queue backs up -> silky low latency!
                if (now - lastFrameMs < 28L) return@setOnImageAvailableListener
                val sock = ws ?: return@setOnImageAvailableListener
                if (!wsOpen.get() || sock.queueSize() > 262_144L) return@setOnImageAvailableListener
                lastFrameMs = now

                val plane = img.planes[0]
                val buf = plane.buffer
                val pixelStride = plane.pixelStride
                val rowStride = plane.rowStride
                val rowPadding = rowStride - pixelStride * capW
                val bmpW = capW + (rowPadding / pixelStride)

                var bmp = reusableBitmap
                if (bmp == null || bmp.width != bmpW || bmp.height != capH) {
                    bmp?.recycle()
                    bmp = Bitmap.createBitmap(bmpW, capH, Bitmap.Config.ARGB_8888)
                    reusableBitmap = bmp
                }
                buf.rewind()
                bmp.copyPixelsFromBuffer(buf)

                val frameBmp = if (bmpW == capW) bmp else Bitmap.createBitmap(bmp, 0, 0, capW, capH)
                jpgOut.reset()
                // 8-byte RLSC header: "RLSC" + phone_w (u16 BE) + phone_h (u16 BE)
                jpgOut.write('R'.code)
                jpgOut.write('L'.code)
                jpgOut.write('S'.code)
                jpgOut.write('C'.code)
                jpgOut.write((phoneW shr 8) and 0xFF)
                jpgOut.write(phoneW and 0xFF)
                jpgOut.write((phoneH shr 8) and 0xFF)
                jpgOut.write(phoneH and 0xFF)
                frameBmp.compress(Bitmap.CompressFormat.JPEG, 64, jpgOut)
                if (frameBmp !== bmp) frameBmp.recycle()

                val bytes = jpgOut.toByteArray()
                sock.send(bytes.toByteString(0, bytes.size))
            } catch (e: Exception) {
                Log.w("RustLinkCast", "Frame encode error: ${e.message}")
            } finally {
                img.close()
            }
        }, handler)

        virtualDisplay = mp.createVirtualDisplay(
            "RustLinkCast",
            capW,
            capH,
            densityDpi,
            DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
            reader.surface,
            null,
            handler
        )
        Log.i("RustLinkCast", "Started cast ${capW}x${capH} (phone ${phoneW}x${phoneH})")
        return START_NOT_STICKY
    }

    private fun openScreenWebSocket(fpHex: String, ip: String, port: Int, token: String, requestId: String) {
        val client = PinnedTls.buildClient(fpHex, connectTimeoutMs = 4000L, readTimeoutMs = 0L)
        wsClient = client
        val qs = if (requestId.isNotEmpty()) "?request_id=$requestId" else ""
        val req = Request.Builder()
            .url("wss://$ip:$port/ws/screen$qs")
            .header("Authorization", "Bearer $token")
            .build()
        ws = client.newWebSocket(req, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                if (requestId.isNotEmpty() && RustLinkSyncService.isCastRequestCanceled(requestId)) {
                    Log.i("RustLinkCast", "Closing newly opened cast WSS for canceled id=$requestId")
                    webSocket.close(1000, "cast_canceled")
                    stopCast()
                    stopSelf()
                    return
                }
                wsOpen.set(true)
                Log.i("RustLinkCast", "Screen cast WSS open id=$requestId")
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                wsOpen.set(false)
                if (reason == "cast_canceled") {
                    Log.i("RustLinkCast", "Cast WSS closed by PC cancel id=$requestId")
                    stopCast()
                    stopSelf()
                }
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                wsOpen.set(false)
                Log.w("RustLinkCast", "Screen cast WSS failed: ${t.message}")
                if (requestId.isNotEmpty() && !RustLinkSyncService.isCastRequestCanceled(requestId)) {
                    RustLinkSyncService.reportCastStatus(requestId, "error", "Cast stream failed: ${t.message}")
                }
                stopCast()
                stopSelf()
            }
        })
    }

    private fun stopCast() {
        isCasting = false
        activeRequestId = ""
        wsOpen.set(false)
        runCatching { ws?.close(1000, "cast stopped") }
        ws = null
        runCatching { wsClient?.connectionPool?.evictAll() }
        runCatching { wsClient?.dispatcher?.executorService?.shutdown() }
        wsClient = null
        runCatching { virtualDisplay?.release() }
        virtualDisplay = null
        runCatching { imageReader?.close() }
        imageReader = null
        runCatching { projection?.stop() }
        projection = null
        runCatching { handlerThread?.quitSafely() }
        handlerThread = null
        bgHandler = null
        reusableBitmap?.recycle()
        reusableBitmap = null
    }

    override fun onDestroy() {
        stopCast()
        super.onDestroy()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(
                CHANNEL_ID,
                "RustLink Screen Cast",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Active wireless screen cast session"
            }
            nm.createNotificationChannel(ch)
        }
    }

    private fun buildCastNotification(): Notification {
        val openPi = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val stopPi = PendingIntent.getService(
            this,
            5102,
            Intent(this, ScreenCastService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_smartphone)
            .setContentTitle("Casting screen to PC")
            .setContentText("Encrypted local stream active — tap Stop to end")
            .setOngoing(true)
            .setContentIntent(openPi)
            .addAction(R.drawable.ic_smartphone, "Stop casting", stopPi)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "rustlink_cast"
        private const val NOTIF_ID = 1002
        const val ACTION_STOP = "work.mohitpatel.rustlink.STOP_CAST"
        private const val EXTRA_RESULT_CODE = "result_code"
        private const val EXTRA_DATA = "result_data"
        private const val EXTRA_REQUEST_ID = "cast_request_id"

        @Volatile
        var isCasting: Boolean = false
            private set

        @Volatile
        var activeRequestId: String = ""
            private set

        fun start(context: Context, resultCode: Int, data: Intent, requestId: String = "") {
            val intent = Intent(context, ScreenCastService::class.java)
                .putExtra(EXTRA_RESULT_CODE, resultCode)
                .putExtra(EXTRA_DATA, data)
                .putExtra(EXTRA_REQUEST_ID, requestId)
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            runCatching {
                context.startService(Intent(context, ScreenCastService::class.java).setAction(ACTION_STOP))
            }
        }
    }
}

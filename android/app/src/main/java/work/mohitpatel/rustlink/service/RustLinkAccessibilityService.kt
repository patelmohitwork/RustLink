package work.mohitpatel.rustlink.service

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Path
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.view.Display
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import java.io.ByteArrayOutputStream

/**
 * Optional opt-in AccessibilityService for zero-ADB wireless touch, swipe, and navigation
 * control while the user is actively screen-casting to their paired Windows PC.
 */
class RustLinkAccessibilityService : AccessibilityService() {

    override fun onServiceConnected() {
        super.onServiceConnected()
        instance = this
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        // Intentionally minimal — no screen text scraping.
    }

    override fun onInterrupt() {}

    override fun onUnbind(intent: android.content.Intent?): Boolean {
        if (instance === this) instance = null
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        if (instance === this) instance = null
        super.onDestroy()
    }

    private fun performTap(x: Float, y: Float) {
        val path = Path().apply { moveTo(x, y) }
        val stroke = GestureDescription.StrokeDescription(path, 0L, 45L)
        dispatchGesture(GestureDescription.Builder().addStroke(stroke).build(), null, null)
    }

    private fun performSwipe(x1: Float, y1: Float, x2: Float, y2: Float, durationMs: Long) {
        val path = Path().apply {
            moveTo(x1, y1)
            lineTo(x2, y2)
        }
        val dur = durationMs.coerceIn(60L, 1200L)
        val stroke = GestureDescription.StrokeDescription(path, 0L, dur)
        dispatchGesture(GestureDescription.Builder().addStroke(stroke).build(), null, null)
    }

    private fun performKey(keycode: Int) {
        when (keycode) {
            4 -> performGlobalAction(GLOBAL_ACTION_BACK)
            3 -> performGlobalAction(GLOBAL_ACTION_HOME)
            187 -> performGlobalAction(GLOBAL_ACTION_RECENTS)
            26 -> performGlobalAction(GLOBAL_ACTION_POWER_DIALOG)
            24 -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_RAISE, AudioManager.FLAG_SHOW_UI)
            }
            25 -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                am.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_LOWER, AudioManager.FLAG_SHOW_UI)
            }
            66 -> {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    val focused = rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
                    focused?.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
                }
            }
            67 -> {
                // Backspace via AccessibilityNodeInfo ACTION_SET_TEXT (Unicode-safe)
                val focused = rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return
                val cur = focused.text?.toString().orEmpty()
                if (cur.isNotEmpty() && !focused.isShowingHintText) {
                    val cpCount = cur.codePointCount(0, cur.length)
                    val endIdx = cur.offsetByCodePoints(0, (cpCount - 1).coerceAtLeast(0))
                    val next = cur.substring(0, endIdx)
                    val args = Bundle().apply {
                        putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, next)
                    }
                    focused.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)
                }
            }
        }
    }

    private fun performTextInput(text: String): Boolean {
        if (text.isEmpty()) return false
        val focused = rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return false
        val existing = if (focused.isShowingHintText) "" else focused.text?.toString().orEmpty()
        val combined = existing + text
        val args = Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, combined)
        }
        if (focused.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) {
            return true
        }
        // Fallback: copy to clipboard and invoke ACTION_PASTE for custom WebView/Compose fields
        return runCatching {
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            cm.setPrimaryClip(ClipData.newPlainText("rustlink_input", text))
            focused.performAction(AccessibilityNodeInfo.ACTION_PASTE)
        }.getOrDefault(false)
    }

    companion object {
        @Volatile
        private var instance: RustLinkAccessibilityService? = null

        fun isConnected(): Boolean = instance != null

        fun captureScreenshotPng(onDone: (ByteArray?, String?) -> Unit) {
            val svc = instance
            if (svc == null) {
                onDone(null, "Enable RustLink Remote Control in Android Accessibility settings for 1-click screenshots.")
                return
            }
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
                onDone(null, "Remote screenshot requires Android 11 or newer.")
                return
            }
            runCatching {
                svc.takeScreenshot(
                    Display.DEFAULT_DISPLAY,
                    svc.mainExecutor,
                    object : TakeScreenshotCallback {
                        override fun onSuccess(screenshot: ScreenshotResult) {
                            val hb = screenshot.hardwareBuffer
                            val cs = screenshot.colorSpace
                            val bmp = runCatching {
                                Bitmap.wrapHardwareBuffer(hb, cs)?.copy(Bitmap.Config.ARGB_8888, false)
                            }.getOrNull()
                            hb.close()
                            if (bmp == null) {
                                onDone(null, "Could not decode captured screenshot.")
                                return
                            }
                            Thread {
                                val out = ByteArrayOutputStream()
                                bmp.compress(Bitmap.CompressFormat.PNG, 95, out)
                                bmp.recycle()
                                onDone(out.toByteArray(), null)
                            }.start()
                        }

                        override fun onFailure(errorCode: Int) {
                            onDone(null, "Screenshot failed (code $errorCode). Screen may be secure/locked.")
                        }
                    }
                )
            }.onFailure { e ->
                onDone(null, e.message ?: "Screenshot failed")
            }
        }

        fun dispatchRemoteInput(
            kind: String,
            x: Int?,
            y: Int?,
            x2: Int?,
            y2: Int?,
            durationMs: Int?,
            keycode: Int?,
            text: String?
        ): Boolean {
            val svc = instance ?: return false
            return when (kind) {
                "tap" -> {
                    if (x == null || y == null) return false
                    svc.performTap(x.toFloat(), y.toFloat())
                    true
                }
                "swipe" -> {
                    if (x == null || y == null || x2 == null || y2 == null) return false
                    svc.performSwipe(x.toFloat(), y.toFloat(), x2.toFloat(), y2.toFloat(), (durationMs ?: 180).toLong())
                    true
                }
                "key" -> {
                    if (keycode == null) return false
                    svc.performKey(keycode)
                    true
                }
                "text" -> {
                    if (text.isNullOrEmpty()) return false
                    svc.performTextInput(text)
                }
                else -> false
            }
        }
    }
}

package work.mohitpatel.rustlink.service

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Context
import android.graphics.Path
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo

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
        }
    }

    companion object {
        @Volatile
        private var instance: RustLinkAccessibilityService? = null

        fun isConnected(): Boolean = instance != null

        fun dispatchRemoteInput(
            kind: String,
            x: Int?,
            y: Int?,
            x2: Int?,
            y2: Int?,
            durationMs: Int?,
            keycode: Int?,
            @Suppress("UNUSED_PARAMETER") text: String?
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
                else -> false
            }
        }
    }
}

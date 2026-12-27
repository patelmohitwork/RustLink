package work.mohitpatel.rustlink.ui

import android.app.Activity
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Toast
import work.mohitpatel.rustlink.RustLinkApp
import work.mohitpatel.rustlink.service.RustLinkSyncService
import work.mohitpatel.rustlink.util.AppUtils

/**
 * Transparent, task-isolated helper Activity triggered by explicit user taps
 * (the ongoing notification "Send clipboard" action or the Quick Settings tile).
 * Briefly acquires window focus as required by Android 10-16 ClipboardService,
 * pushes the clipboard text to the paired PC, shows a toast, and finishes immediately
 * without bringing the main RustLink UI forward.
 */
class ClipboardPushActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private var handled = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        suppressTransitions()
        if ((application as RustLinkApp).store.getActivePc() != null &&
            !RustLinkSyncService.state.value.connected
        ) {
            RustLinkSyncService.start(this)
        }
        // Failsafe so the translucent activity never lingers if focus fails to arrive.
        handler.postDelayed({ finishQuietly() }, 1500L)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && !handled) {
            handler.postDelayed({ readAndPushOnce() }, 90L)
        }
    }

    private fun readAndPushOnce() {
        if (handled || isFinishing || isDestroyed) return
        handled = true
        val clip = AppUtils.getClipboardText(this)
        if (clip.isBlank()) {
            Toast.makeText(this, "Phone clipboard is empty", Toast.LENGTH_SHORT).show()
            finishQuietly()
            return
        }
        val tsMs = AppUtils.getClipboardTimestamp(this)
        val sent = RustLinkSyncService.pushClipboard(this, clip, tsMs = tsMs, force = true)
        val msg = if (sent) {
            "Clipboard sent to PC"
        } else {
            "Saved to shared pool — will send when connected"
        }
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
        finishQuietly()
    }

    private fun finishQuietly() {
        handler.removeCallbacksAndMessages(null)
        if (!isFinishing) {
            finish()
            suppressTransitions()
        }
    }

    @Suppress("DEPRECATION")
    private fun suppressTransitions() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            overrideActivityTransition(OVERRIDE_TRANSITION_OPEN, 0, 0)
            overrideActivityTransition(OVERRIDE_TRANSITION_CLOSE, 0, 0)
        } else {
            overridePendingTransition(0, 0)
        }
    }
}

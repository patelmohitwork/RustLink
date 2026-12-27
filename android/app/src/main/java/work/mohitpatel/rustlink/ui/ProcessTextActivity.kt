package work.mohitpatel.rustlink.ui

import android.app.Activity
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.widget.Toast
import work.mohitpatel.rustlink.RustLinkApp
import work.mohitpatel.rustlink.service.RustLinkSyncService
import work.mohitpatel.rustlink.util.AppUtils

/**
 * Adds a "Send to PC" action directly beside Copy/Share in Android's text-selection menu
 * (ACTION_PROCESS_TEXT). Copies the selected text into the shared clipboard pool (both PC
 * and Android clipboards) and finishes instantly without opening the RustLink UI.
 */
class ProcessTextActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        suppressTransitions()

        val selected = intent?.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)?.toString().orEmpty()
        if (selected.isNotBlank()) {
            if ((application as RustLinkApp).store.getActivePc() != null &&
                !RustLinkSyncService.state.value.connected
            ) {
                RustLinkSyncService.start(this)
            }
            val sent = RustLinkSyncService.pushClipboard(
                this,
                selected,
                tsMs = System.currentTimeMillis(),
                force = true
            )
            AppUtils.setClipboardText(this, selected)
            val msg = if (sent) {
                "Sent to PC clipboard"
            } else {
                "Saved to shared pool — will send when connected"
            }
            Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
        } else {
            Toast.makeText(this, "No text selected", Toast.LENGTH_SHORT).show()
        }

        // Leave the source app's text unchanged.
        setResult(RESULT_CANCELED)
        finish()
        suppressTransitions()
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

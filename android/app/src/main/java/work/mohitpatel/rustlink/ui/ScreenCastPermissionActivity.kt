package work.mohitpatel.rustlink.ui

import android.app.Activity
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import work.mohitpatel.rustlink.service.RustLinkSyncService
import work.mohitpatel.rustlink.service.ScreenCastService
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Transparent trampoline activity that requests Android's MediaProjection screen-cast
 * consent dialog once (never loops!) and hands the approved token to ScreenCastService.
 * Carries `request_id` so PC-side cancels abort both pending notifications and late grants.
 */
class ScreenCastPermissionActivity : ComponentActivity() {
    private var launchedPrompt = false
    private var requestId: String = ""
    private var cancelReceiverRegistered = false

    private val cancelReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            val cancelId = intent?.getStringExtra(EXTRA_REQUEST_ID).orEmpty()
            if (cancelId.isEmpty() || cancelId == requestId) {
                Log.i("RustLinkCast", "Closing permission prompt due to cancel (id=$requestId)")
                isPromptOpen.set(false)
                finish()
            }
        }
    }

    private val castLauncher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { res ->
        val data = res.data
        Log.i("RustLinkCast", "MediaProjection consent id=$requestId resultCode=${res.resultCode} hasData=${data != null}")
        isPromptOpen.set(false)
        if (RustLinkSyncService.isCastRequestCanceled(requestId)) {
            Log.i("RustLinkCast", "Ignoring consent result for canceled cast request id=$requestId")
            finish()
            return@registerForActivityResult
        }
        if (res.resultCode == Activity.RESULT_OK && data != null) {
            ScreenCastService.start(applicationContext, res.resultCode, Intent(data), requestId)
            Toast.makeText(applicationContext, "Starting screen cast to PC…", Toast.LENGTH_SHORT).show()
        } else {
            RustLinkSyncService.reportCastStatus(
                requestId = requestId,
                status = "denied",
                reason = "Screen cast permission was denied on your phone."
            )
            Toast.makeText(applicationContext, "Screen cast canceled", Toast.LENGTH_SHORT).show()
        }
        finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        getSystemService(NotificationManager::class.java)?.cancel(NOTIF_ID_CAST_PROMPT)

        requestId = savedInstanceState?.getString(KEY_REQUEST_ID)
            ?: intent?.getStringExtra(EXTRA_REQUEST_ID).orEmpty()

        if (RustLinkSyncService.isCastRequestCanceled(requestId)) {
            Log.i("RustLinkCast", "Skipping canceled cast prompt id=$requestId")
            isPromptOpen.set(false)
            finish()
            return
        }

        if (ScreenCastService.isCasting) {
            isPromptOpen.set(false)
            Toast.makeText(applicationContext, "Already casting screen to PC", Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        val filter = IntentFilter(ACTION_CANCEL_PROMPT)
        ContextCompat.registerReceiver(this, cancelReceiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        cancelReceiverRegistered = true

        // Guard against Activity recreation (config change / duplicate launch) re-opening the dialog.
        if (savedInstanceState != null) {
            launchedPrompt = savedInstanceState.getBoolean(KEY_LAUNCHED, false)
            if (launchedPrompt) {
                return
            }
        }
        if (!isPromptOpen.compareAndSet(false, true)) {
            Log.i("RustLinkCast", "Permission prompt already open; ignoring duplicate launch")
            finish()
            return
        }

        val mpm = getSystemService(MediaProjectionManager::class.java)
        if (mpm == null) {
            isPromptOpen.set(false)
            RustLinkSyncService.reportCastStatus(
                requestId = requestId,
                status = "error",
                reason = "Screen cast is unavailable on this Android device."
            )
            Toast.makeText(applicationContext, "Screen cast unavailable on this device", Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        launchedPrompt = true
        runCatching {
            Log.i("RustLinkCast", "Launching MediaProjection consent dialog id=$requestId")
            RustLinkSyncService.reportCastStatus(
                requestId = requestId,
                status = "waiting",
                reason = "Permission dialog is open on your phone."
            )
            castLauncher.launch(mpm.createScreenCaptureIntent())
        }.onFailure { err ->
            isPromptOpen.set(false)
            val msg = "Could not request screen cast: ${err.message}"
            Log.e("RustLinkCast", msg, err)
            RustLinkSyncService.reportCastStatus(requestId = requestId, status = "error", reason = msg)
            Toast.makeText(applicationContext, msg, Toast.LENGTH_SHORT).show()
            finish()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean(KEY_LAUNCHED, launchedPrompt)
        outState.putString(KEY_REQUEST_ID, requestId)
        super.onSaveInstanceState(outState)
    }

    override fun onDestroy() {
        if (cancelReceiverRegistered) {
            runCatching { unregisterReceiver(cancelReceiver) }
            cancelReceiverRegistered = false
        }
        if (isFinishing) {
            isPromptOpen.set(false)
        }
        super.onDestroy()
    }

    companion object {
        const val NOTIF_ID_CAST_PROMPT = 2305
        const val EXTRA_REQUEST_ID = "cast_request_id"
        const val ACTION_CANCEL_PROMPT = "work.mohitpatel.rustlink.CANCEL_CAST_PROMPT"
        private const val KEY_LAUNCHED = "launched_prompt"
        private const val KEY_REQUEST_ID = "request_id"
        val isPromptOpen = AtomicBoolean(false)
    }
}

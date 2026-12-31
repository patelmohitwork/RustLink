package work.mohitpatel.rustlink.service

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

sealed class UpdateInstallState {
    data object Idle : UpdateInstallState()
    data object Staging : UpdateInstallState()
    data class WaitingForUser(val confirmIntent: Intent) : UpdateInstallState()
    data object Success : UpdateInstallState()
    data class Failed(val message: String) : UpdateInstallState()
}

/**
 * Explicit BroadcastReceiver for PackageInstaller.Session OTA update results.
 * Avoids FileProvider URI stalls on Android 14-16 / ColorOS 16 self-updates and surfaces
 * exact install failure reasons back to MainActivity.
 */
class UpdateInstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_INSTALL_RESULT) return
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val rawMsg = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty().trim()
        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirmIntent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_INTENT)
                }
                if (confirmIntent != null) {
                    _state.value = UpdateInstallState.WaitingForUser(confirmIntent)
                    if (!hostActivityVisible) {
                        runCatching {
                            confirmIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            context.startActivity(confirmIntent)
                        }.onFailure { err ->
                            _state.value = UpdateInstallState.Failed(
                                err.message ?: "Could not open install confirmation"
                            )
                        }
                    }
                } else {
                    _state.value = UpdateInstallState.Failed("Installer returned empty confirmation intent")
                }
            }
            PackageInstaller.STATUS_SUCCESS -> {
                cleanupCachedUpdates(context)
                _state.value = UpdateInstallState.Success
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> {
                _state.value = UpdateInstallState.Failed("Install canceled")
            }
            else -> {
                val label = when (status) {
                    PackageInstaller.STATUS_FAILURE_BLOCKED -> "Blocked by Android / Play Protect"
                    PackageInstaller.STATUS_FAILURE_CONFLICT -> "Conflicts with an existing app or signature"
                    PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> "Incompatible APK or lower version"
                    PackageInstaller.STATUS_FAILURE_INVALID -> "Invalid APK package"
                    PackageInstaller.STATUS_FAILURE_STORAGE -> "Not enough storage space"
                    else -> "Install failed (code $status)"
                }
                val detail = if (rawMsg.isNotEmpty()) "$label: $rawMsg" else label
                _state.value = UpdateInstallState.Failed(detail)
            }
        }
    }

    companion object {
        const val ACTION_INSTALL_RESULT = "work.mohitpatel.rustlink.UPDATE_INSTALL_RESULT"

        @Volatile
        var hostActivityVisible: Boolean = false

        private val _state = MutableStateFlow<UpdateInstallState>(UpdateInstallState.Idle)
        val state: StateFlow<UpdateInstallState> = _state.asStateFlow()

        fun setStaging() {
            _state.value = UpdateInstallState.Staging
        }

        fun reset() {
            _state.value = UpdateInstallState.Idle
        }

        fun createStatusPendingIntent(context: Context, sessionId: Int): PendingIntent {
            val callback = Intent(context, UpdateInstallReceiver::class.java).apply {
                action = ACTION_INSTALL_RESULT
                setPackage(context.packageName)
            }
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            return PendingIntent.getBroadcast(context, sessionId, callback, flags)
        }

        private fun cleanupCachedUpdates(context: Context) {
            runCatching {
                File(context.cacheDir, "updates").listFiles()?.forEach { it.delete() }
            }
        }
    }
}

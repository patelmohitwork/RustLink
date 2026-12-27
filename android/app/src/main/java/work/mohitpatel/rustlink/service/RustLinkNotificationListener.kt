package work.mohitpatel.rustlink.service

import android.Manifest
import android.app.Notification
import android.app.RemoteInput
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import androidx.core.content.ContextCompat
import work.mohitpatel.rustlink.RustLinkApp
import work.mohitpatel.rustlink.sync.PhoneDataSync
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap

/**
 * Low-overhead NotificationListenerService honoring the user's "Notification mirror" toggle.
 * Throttles repeated bursts per package (1.5s), ignores ongoing/group-summary noise, caches
 * RemoteInput actions for PC quick-reply, and enriches Android 15 redacted SMS notifications
 * using the user's already-granted READ_SMS/READ_CONTACTS permissions.
 */
class RustLinkNotificationListener : NotificationListenerService() {
    private val lastPostedByKey = ConcurrentHashMap<String, Long>()
    @Volatile
    private var lastEnrichedSmsId: Long = -1L

    override fun onListenerConnected() {
        super.onListenerConnected()
        instance = this
    }

    override fun onListenerDisconnected() {
        if (instance === this) instance = null
        super.onListenerDisconnected()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        if (sbn == null) return
        if (sbn.packageName == packageName) return
        val n = sbn.notification ?: return
        if ((n.flags and Notification.FLAG_ONGOING_EVENT) != 0) return
        if ((n.flags and Notification.FLAG_GROUP_SUMMARY) != 0) return

        // Cache reply action even if throttled so PC quick-reply works
        n.actions?.firstOrNull { !it.remoteInputs.isNullOrEmpty() }?.let { act ->
            replyActions[sbn.key] = act
        }

        val store = (application as RustLinkApp).store
        val settings = store.loadSettings()
        if (!settings.notificationMirror) return

        val extras = n.extras ?: return
        var title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString()?.trim().orEmpty()
        var body = extractBestBody(extras)

        val appLabel = runCatching {
            val ai = packageManager.getApplicationInfo(sbn.packageName, 0)
            packageManager.getApplicationLabel(ai).toString()
        }.getOrDefault(sbn.packageName)

        var dedupeKey = sbn.packageName
        if (isRedactedText(body)) {
            val isSmsPkg = isSmsPackage(sbn.packageName)
            if (isSmsPkg && settings.messagesMms &&
                ContextCompat.checkSelfPermission(this, Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED
            ) {
                val enriched = readLatestIncomingSms()
                if (enriched != null) {
                    if (enriched.id == lastEnrichedSmsId) return
                    lastEnrichedSmsId = enriched.id
                    title = enriched.sender
                    body = enriched.body
                    dedupeKey = "${sbn.packageName}:sms:${enriched.id}"
                } else {
                    body = "Sensitive notification content hidden (Android 15)"
                }
            } else if (body.isNotEmpty()) {
                body = "Sensitive notification content hidden (restricted by Android 15)"
            }
        }

        if (title.isEmpty() && body.isEmpty()) return

        val now = System.currentTimeMillis()
        val prev = lastPostedByKey[dedupeKey] ?: 0L
        if (now - prev < 1500L) return
        lastPostedByKey[dedupeKey] = now

        RustLinkSyncService.sendEvent(
            JSONObject()
                .put("type", "notification")
                .put("key", sbn.key)
                .put("app_name", appLabel)
                .put("title", title.ifEmpty { appLabel })
                .put("body", body)
        )
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification?) {
        if (sbn != null) replyActions.remove(sbn.key)
    }

    private fun extractBestBody(extras: Bundle): String {
        val text = extras.getCharSequence(Notification.EXTRA_TEXT)?.toString()?.trim().orEmpty()
        if (text.isNotEmpty() && !isRedactedText(text)) return text

        val bigText = extras.getCharSequence(Notification.EXTRA_BIG_TEXT)?.toString()?.trim().orEmpty()
        if (bigText.isNotEmpty() && !isRedactedText(bigText)) return bigText

        val msgText = extractLastMessagingStyleText(extras)
        if (msgText.isNotEmpty() && !isRedactedText(msgText)) return msgText

        return text
    }

    @Suppress("DEPRECATION")
    private fun extractLastMessagingStyleText(extras: Bundle): String {
        val arr = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            extras.getParcelableArray(Notification.EXTRA_MESSAGES, Bundle::class.java)
        } else {
            extras.getParcelableArray(Notification.EXTRA_MESSAGES)
                ?.mapNotNull { it as? Bundle }
                ?.toTypedArray()
        } ?: return ""
        for (i in arr.indices.reversed()) {
            val t = arr[i]?.getCharSequence("text")?.toString()?.trim().orEmpty()
            if (t.isNotEmpty()) return t
        }
        return ""
    }

    private fun isRedactedText(text: String): Boolean {
        val lower = text.trim().lowercase()
        return lower.isEmpty() ||
            lower == "sensitive notification content hidden" ||
            lower.contains("sensitive notification content") ||
            lower == "contents hidden" ||
            lower == "hidden content"
    }

    private fun isSmsPackage(pkg: String): Boolean {
        val defaultSms = runCatching { Telephony.Sms.getDefaultSmsPackage(this) }.getOrNull()
        return pkg == defaultSms || pkg == "com.google.android.apps.messaging"
    }

    private data class EnrichedSms(val id: Long, val sender: String, val body: String)

    private fun readLatestIncomingSms(): EnrichedSms? {
        val now = System.currentTimeMillis()
        val contacts = PhoneDataSync.buildContactsMap(this)
        return runCatching {
            contentResolver.query(
                Telephony.Sms.CONTENT_URI,
                arrayOf(
                    Telephony.Sms._ID,
                    Telephony.Sms.ADDRESS,
                    Telephony.Sms.BODY,
                    Telephony.Sms.DATE
                ),
                "${Telephony.Sms.TYPE} = ?",
                arrayOf(Telephony.Sms.MESSAGE_TYPE_INBOX.toString()),
                "${Telephony.Sms.DATE} DESC"
            )?.use { c ->
                if (!c.moveToFirst()) return@use null
                val id = c.getLong(0)
                val addr = c.getString(1).orEmpty().trim()
                val body = c.getString(2).orEmpty().trim()
                val dateMs = c.getLong(3)
                if (body.isEmpty() || now - dateMs > 60_000L) return@use null
                val norm = addr.replace(Regex("[^+0-9]"), "").takeLast(10)
                val sender = contacts[norm] ?: addr.ifEmpty { "Messages" }
                EnrichedSms(id, sender, body)
            }
        }.getOrNull()
    }

    companion object {
        fun cancelMatchingSmsNotification(
            context: android.content.Context,
            phoneNumber: String,
            contactName: String,
        ): Int {
            val svc = instance ?: return 0
            val targetDigits = phoneNumber.replace(Regex("[^0-9]"), "").takeLast(10)
            val targetName = contactName.trim().lowercase()
            val defaultSms = runCatching { Telephony.Sms.getDefaultSmsPackage(context) }.getOrNull()
            var cancelled = 0
            runCatching {
                val active = svc.activeNotifications ?: return@runCatching
                for (sbn in active) {
                    if (sbn.packageName == context.packageName) continue
                    val isSms = sbn.packageName == defaultSms || sbn.packageName == "com.google.android.apps.messaging"
                    if (!isSms) continue
                    val title = sbn.notification?.extras?.getCharSequence(Notification.EXTRA_TITLE)
                        ?.toString()?.trim().orEmpty()
                    val titleDigits = title.replace(Regex("[^0-9]"), "").takeLast(10)
                    val titleLower = title.lowercase()
                    val matchesName = targetName.isNotEmpty() && (titleLower == targetName || titleLower.contains(targetName))
                    val matchesPhone = targetDigits.length >= 6 && titleDigits == targetDigits
                    if (matchesName || matchesPhone) {
                        svc.cancelNotification(sbn.key)
                        replyActions.remove(sbn.key)
                        cancelled++
                    }
                }
            }
            return cancelled
        }

        private val replyActions = ConcurrentHashMap<String, Notification.Action>()
        @Volatile
        private var instance: RustLinkNotificationListener? = null

        fun sendQuickReply(context: android.content.Context, key: String, body: String): Boolean {
            val act = replyActions[key] ?: replyActions.values.lastOrNull() ?: return false
            val ri = act.remoteInputs?.firstOrNull() ?: return false
            val intent = Intent()
            val bundle = Bundle().apply { putCharSequence(ri.resultKey, body) }
            RemoteInput.addResultsToIntent(arrayOf(ri), intent, bundle)
            return runCatching {
                act.actionIntent.send(context, 0, intent)
                true
            }.getOrDefault(false)
        }
    }
}

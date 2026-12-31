package work.mohitpatel.rustlink.service

import android.Manifest
import android.app.Notification
import android.app.RemoteInput
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import androidx.core.content.ContextCompat
import work.mohitpatel.rustlink.RustLinkApp
import work.mohitpatel.rustlink.sync.NotificationDedupeDb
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
    private val dedupeDb by lazy { NotificationDedupeDb(applicationContext) }
    private val mainHandler = Handler(Looper.getMainLooper())
    private val trackedControllers = HashMap<String, Pair<MediaController, MediaController.Callback>>()
    private var mediaSessionMgr: MediaSessionManager? = null
    @Volatile
    private var lastAudioSignature: String = ""
    @Volatile
    private var lastEnrichedSmsId: Long = -1L

    private val sessionsChangedListener = MediaSessionManager.OnActiveSessionsChangedListener { controllers ->
        syncMediaControllers(controllers.orEmpty())
        pushCurrentMediaSnapshot()
    }

    override fun onListenerConnected() {
        super.onListenerConnected()
        instance = this
        startMediaSessionWatcher()
        syncActiveReplyableNotifications(pushToPc = true)
    }

    override fun onListenerDisconnected() {
        stopMediaSessionWatcher()
        if (instance === this) instance = null
        super.onListenerDisconnected()
    }

    override fun onDestroy() {
        stopMediaSessionWatcher()
        runCatching { dedupeDb.close() }
        if (instance === this) instance = null
        super.onDestroy()
    }

    private fun startMediaSessionWatcher() {
        runCatching {
            val msm = getSystemService(MediaSessionManager::class.java) ?: return
            mediaSessionMgr = msm
            val cn = ComponentName(this, RustLinkNotificationListener::class.java)
            msm.addOnActiveSessionsChangedListener(sessionsChangedListener, cn, mainHandler)
            syncMediaControllers(msm.getActiveSessions(cn))
            pushCurrentMediaSnapshot()
        }
    }

    private fun stopMediaSessionWatcher() {
        runCatching {
            mediaSessionMgr?.removeOnActiveSessionsChangedListener(sessionsChangedListener)
        }
        synchronized(trackedControllers) {
            for ((ctrl, cb) in trackedControllers.values) {
                runCatching { ctrl.unregisterCallback(cb) }
            }
            trackedControllers.clear()
        }
        mediaSessionMgr = null
    }

    private fun syncMediaControllers(controllers: List<MediaController>) {
        val activeKeys = controllers.map { it.sessionToken.toString() }.toSet()
        synchronized(trackedControllers) {
            val stale = trackedControllers.keys.filterNot { it in activeKeys }
            for (k in stale) {
                trackedControllers.remove(k)?.let { (ctrl, cb) ->
                    runCatching { ctrl.unregisterCallback(cb) }
                }
            }
            for (ctrl in controllers) {
                val key = ctrl.sessionToken.toString()
                if (trackedControllers.containsKey(key)) continue
                val cb = object : MediaController.Callback() {
                    override fun onMetadataChanged(metadata: MediaMetadata?) {
                        pushCurrentMediaSnapshot(controllersHint = null)
                    }

                    override fun onPlaybackStateChanged(state: PlaybackState?) {
                        pushCurrentMediaSnapshot(controllersHint = null)
                    }

                    override fun onSessionDestroyed() {
                        synchronized(trackedControllers) {
                            trackedControllers.remove(key)
                        }
                        pushCurrentMediaSnapshot(controllersHint = null)
                    }
                }
                runCatching {
                    ctrl.registerCallback(cb, mainHandler)
                    trackedControllers[key] = ctrl to cb
                }
            }
        }
    }

    private fun pushCurrentMediaSnapshot(controllersHint: List<MediaController>? = null) {
        val controllers = controllersHint ?: runCatching {
            val msm = mediaSessionMgr ?: return
            val cn = ComponentName(this, RustLinkNotificationListener::class.java)
            msm.getActiveSessions(cn)
        }.getOrDefault(emptyList())

        val ctrl = controllers.firstOrNull {
            it.playbackState?.state == PlaybackState.STATE_PLAYING
        } ?: controllers.firstOrNull()

        if (ctrl == null) {
            val sig = "inactive"
            if (sig != lastAudioSignature) {
                lastAudioSignature = sig
                RustLinkSyncService.updateNowPlaying("No media playing", "Synced to PC rail", false)
                RustLinkSyncService.sendEvent(
                    JSONObject()
                        .put("type", "audio")
                        .put("active", false)
                        .put("playing", false)
                        .put("source_app", "")
                        .put("title", "")
                        .put("artist", "")
                )
            }
            return
        }

        val md = ctrl.metadata
        val title = md?.getString(MediaMetadata.METADATA_KEY_TITLE)
            ?: md?.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
            ?: ""
        if (title.isBlank()) return
        val artist = md?.getString(MediaMetadata.METADATA_KEY_ARTIST)
            ?: md?.getString(MediaMetadata.METADATA_KEY_ALBUM_ARTIST)
            ?: md?.getString(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE)
            ?: ""
        val playing = ctrl.playbackState?.state == PlaybackState.STATE_PLAYING
        val durationMs = (md?.getLong(MediaMetadata.METADATA_KEY_DURATION) ?: 0L).coerceAtLeast(0L)
        val rawState = ctrl.playbackState
        val posMs = if (rawState != null) {
            val base = rawState.position.coerceAtLeast(0L)
            val elapsed = if (playing && rawState.lastPositionUpdateTime > 0L) {
                ((android.os.SystemClock.elapsedRealtime() - rawState.lastPositionUpdateTime).coerceAtLeast(0L) *
                    rawState.playbackSpeed.coerceAtLeast(1f)).toLong()
            } else 0L
            val est = base + elapsed
            if (durationMs > 0L) est.coerceAtMost(durationMs) else est
        } else 0L
        val speed = rawState?.playbackSpeed ?: if (playing) 1f else 0f
        val appName = runCatching {
            val ai = packageManager.getApplicationInfo(ctrl.packageName, 0)
            packageManager.getApplicationLabel(ai).toString()
        }.getOrDefault(ctrl.packageName)

        // Include 2s position bucket only when state/metadata/duration hasn't already changed,
        // so scrubbing on the phone immediately updates PC without flooding on normal playback.
        val posBucket = posMs / 2000L
        val sig = "$appName|$title|$artist|$playing|$durationMs|$posBucket"
        val metaChanged = !lastAudioSignature.startsWith("$appName|$title|$artist|$playing|$durationMs|")
        val jumped = if (!metaChanged && lastAudioSentMs > 0L) {
            val expected = lastAudioPosMs + if (playing) ((System.currentTimeMillis() - lastAudioSentMs) * speed.coerceAtLeast(1f)).toLong() else 0L
            kotlin.math.abs(posMs - expected) > 1800L
        } else true
        if (!metaChanged && !jumped && sig == lastAudioSignature) return
        lastAudioSignature = sig
        lastAudioPosMs = posMs
        lastAudioSentMs = System.currentTimeMillis()

        val sub = if (artist.isNotBlank()) "$artist • $appName" else appName
        RustLinkSyncService.updateNowPlaying(title, sub, playing)
        RustLinkSyncService.sendEvent(
            JSONObject()
                .put("type", "audio")
                .put("active", true)
                .put("playing", playing)
                .put("source_app", appName)
                .put("title", title)
                .put("artist", artist)
                .put("position_ms", posMs)
                .put("duration_ms", durationMs)
                .put("speed", speed.toDouble())
        )
    }

    private var lastAudioPosMs: Long = 0L
    private var lastAudioSentMs: Long = 0L

    private fun performMediaSeek(positionMs: Long?, deltaMs: Long?) {
        val msm = mediaSessionMgr ?: return
        val cn = ComponentName(this, RustLinkNotificationListener::class.java)
        val controllers = runCatching { msm.getActiveSessions(cn) }.getOrDefault(emptyList())
        val ctrl = controllers.firstOrNull {
            it.playbackState?.state == PlaybackState.STATE_PLAYING
        } ?: controllers.firstOrNull() ?: return
        val md = ctrl.metadata
        val durationMs = (md?.getLong(MediaMetadata.METADATA_KEY_DURATION) ?: 0L).coerceAtLeast(0L)
        val rawState = ctrl.playbackState
        val curPos = if (rawState != null) {
            val base = rawState.position.coerceAtLeast(0L)
            val playing = rawState.state == PlaybackState.STATE_PLAYING
            val elapsed = if (playing && rawState.lastPositionUpdateTime > 0L) {
                ((android.os.SystemClock.elapsedRealtime() - rawState.lastPositionUpdateTime).coerceAtLeast(0L) *
                    rawState.playbackSpeed.coerceAtLeast(1f)).toLong()
            } else 0L
            base + elapsed
        } else 0L
        val rawTarget = when {
            positionMs != null -> positionMs
            deltaMs != null -> curPos + deltaMs
            else -> return
        }.coerceAtLeast(0L)
        val target = if (durationMs > 0L) rawTarget.coerceAtMost(durationMs) else rawTarget
        runCatching {
            ctrl.transportControls.seekTo(target)
        }
        mainHandler.postDelayed({
            lastAudioSignature = ""
            lastAudioSentMs = 0L
            pushCurrentMediaSnapshot()
        }, 180L)
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        if (sbn == null) return
        if (sbn.packageName == packageName) return
        val n = sbn.notification ?: return
        if ((n.flags and Notification.FLAG_ONGOING_EVENT) != 0) return
        if ((n.flags and Notification.FLAG_GROUP_SUMMARY) != 0) return

        // Cache actual replyable RemoteInput action (including WearableExtender fallback)
        // so PC knows precisely whether this notification supports inline reply.
        val replyAction = findReplyAction(n, sbn.packageName)
        if (replyAction != null) {
            replyActions[sbn.key] = replyAction
        } else {
            replyActions.remove(sbn.key)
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

        val finalTitle = title.ifEmpty { appLabel }
        if (!dedupeDb.shouldForward(sbn.key, appLabel, finalTitle, body)) return

        val now = System.currentTimeMillis()
        val prev = lastPostedByKey[dedupeKey] ?: 0L
        if (now - prev < 1500L) return
        lastPostedByKey[dedupeKey] = now

        RustLinkSyncService.sendEvent(
            JSONObject()
                .put("type", "notification")
                .put("key", sbn.key)
                .put("app_name", appLabel)
                .put("title", finalTitle)
                .put("body", body)
                .put("can_reply", replyAction != null)
        )
    }

    private fun extractWearableActions(n: Notification): List<Notification.Action> {
        val out = mutableListOf<Notification.Action>()
        runCatching {
            Notification.WearableExtender(n).actions?.let { out.addAll(it) }
        }
        if (out.isEmpty()) {
            val ext = n.extras?.getBundle("android.wearable.EXTENSIONS")
            val wearActs = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                ext?.getParcelableArrayList("actions", Notification.Action::class.java)
            } else {
                @Suppress("DEPRECATION")
                ext?.getParcelableArrayList<Notification.Action>("actions")
            }
            if (wearActs != null) out.addAll(wearActs)
        }
        return out
    }

    private fun findReplyAction(n: Notification, pkg: String): Notification.Action? {
        val mainActs = n.actions?.toList().orEmpty()
        mainActs.firstOrNull { !it.remoteInputs.isNullOrEmpty() }?.let { act ->
            android.util.Log.i("RustLinkNotif", "pkg=$pkg reply=main title=${act.title} ri=${act.remoteInputs?.size ?: 0}")
            return act
        }
        val wearActs = extractWearableActions(n)
        wearActs.firstOrNull { !it.remoteInputs.isNullOrEmpty() }?.let { act ->
            android.util.Log.i("RustLinkNotif", "pkg=$pkg reply=wearable title=${act.title} ri=${act.remoteInputs?.size ?: 0}")
            return act
        }
        if (pkg == "com.whatsapp" || pkg == "com.google.android.apps.messaging" || pkg == "com.oplus.mms") {
            val mainTitles = mainActs.joinToString(",") { "${it.title}(ri=${it.remoteInputs?.size ?: 0})" }
            val wearTitles = wearActs.joinToString(",") { "${it.title}(ri=${it.remoteInputs?.size ?: 0})" }
            android.util.Log.i("RustLinkNotif", "pkg=$pkg reply=NONE main=[$mainTitles] wear=[$wearTitles]")
        }
        return null
    }

    private fun syncActiveReplyableNotifications(pushToPc: Boolean) {
        val store = (application as RustLinkApp).store
        val settings = store.loadSettings()
        if (!settings.notificationMirror) return
        val active = runCatching { activeNotifications }.getOrNull() ?: return
        for (sbn in active) {
            if (sbn.packageName == packageName) continue
            val n = sbn.notification ?: continue
            if ((n.flags and Notification.FLAG_ONGOING_EVENT) != 0) continue
            if ((n.flags and Notification.FLAG_GROUP_SUMMARY) != 0) continue

            val replyAction = findReplyAction(n, sbn.packageName)
            if (replyAction != null) {
                replyActions[sbn.key] = replyAction
            } else {
                replyActions.remove(sbn.key)
            }
            if (!pushToPc || replyAction == null) continue

            val extras = n.extras ?: continue
            var title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString()?.trim().orEmpty()
            var body = extractBestBody(extras)
            if (isRedactedText(body)) {
                val isSmsPkg = isSmsPackage(sbn.packageName)
                if (isSmsPkg && settings.messagesMms &&
                    ContextCompat.checkSelfPermission(this, Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED
                ) {
                    val enriched = readLatestIncomingSms()
                    if (enriched != null) {
                        title = enriched.sender
                        body = enriched.body
                    }
                }
            }
            if (title.isEmpty() && body.isEmpty()) continue
            val appLabel = runCatching {
                val ai = packageManager.getApplicationInfo(sbn.packageName, 0)
                packageManager.getApplicationLabel(ai).toString()
            }.getOrDefault(sbn.packageName)
            val finalTitle = title.ifEmpty { appLabel }
            val finalBody = body.ifEmpty { "New message" }
            if (!dedupeDb.shouldForward(sbn.key, appLabel, finalTitle, finalBody)) continue

            RustLinkSyncService.sendEvent(
                JSONObject()
                    .put("type", "notification")
                    .put("key", sbn.key)
                    .put("app_name", appLabel)
                    .put("title", finalTitle)
                    .put("body", finalBody)
                    .put("can_reply", true)
            )
        }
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

        fun refreshNowPlayingNow() {
            instance?.let { svc ->
                svc.lastAudioSignature = ""
                svc.lastAudioSentMs = 0L
                svc.mainHandler.post { svc.pushCurrentMediaSnapshot() }
            }
        }

        fun syncActiveNotificationsNow() {
            instance?.let { svc ->
                svc.mainHandler.post { svc.syncActiveReplyableNotifications(pushToPc = true) }
            }
        }

        fun seekMedia(positionMs: Long?, deltaMs: Long?) {
            instance?.let { svc ->
                svc.mainHandler.post { svc.performMediaSeek(positionMs, deltaMs) }
            }
        }

        fun sendQuickReply(context: android.content.Context, key: String, body: String): Pair<Boolean, String> {
            if (key.isBlank()) {
                return false to "Missing notification key on this alert."
            }
            // Refresh action from activeNotifications if available so stale actions aren't used,
            // and NEVER fall back to replying to a different app's notification!
            val svc = instance
            var act = replyActions[key]
            if (svc != null) {
                val liveSbn = runCatching {
                    svc.activeNotifications?.firstOrNull { it.key == key }
                }.getOrNull()
                if (liveSbn != null) {
                    val liveAct = liveSbn.notification?.let { n ->
                        svc.findReplyAction(n, liveSbn.packageName)
                    }
                    if (liveAct != null) {
                        act = liveAct
                        replyActions[key] = liveAct
                    }
                } else if (act == null) {
                    return false to "Notification was dismissed on your phone or does not support replies."
                }
            }
            val action = act ?: return false to "This notification does not support quick reply."
            val ri = action.remoteInputs?.firstOrNull()
                ?: return false to "Reply input is unavailable for this notification."
            val intent = Intent()
            val bundle = Bundle().apply { putCharSequence(ri.resultKey, body) }
            RemoteInput.addResultsToIntent(arrayOf(ri), intent, bundle)
            return runCatching {
                action.actionIntent.send(context, 0, intent)
                true to "Reply sent"
            }.getOrElse { err ->
                false to "Android rejected the reply: ${err.message ?: "expired notification"}"
            }
        }
    }
}

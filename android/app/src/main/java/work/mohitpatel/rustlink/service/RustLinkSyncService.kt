package work.mohitpatel.rustlink.service

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.provider.CallLog
import android.provider.Telephony
import android.telecom.TelecomManager
import android.telephony.PhoneStateListener
import android.telephony.TelephonyCallback
import android.telephony.TelephonyManager
import android.view.KeyEvent
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import work.mohitpatel.rustlink.R
import work.mohitpatel.rustlink.RustLinkApp
import work.mohitpatel.rustlink.model.ConnectionUiState
import work.mohitpatel.rustlink.model.PairedPc
import work.mohitpatel.rustlink.model.TransferKind
import work.mohitpatel.rustlink.model.TransferRecord
import work.mohitpatel.rustlink.net.EndpointProber
import work.mohitpatel.rustlink.net.PcFileEntry
import work.mohitpatel.rustlink.net.RustLinkClient
import work.mohitpatel.rustlink.sync.PhoneDataSync
import work.mohitpatel.rustlink.ui.MainActivity
import work.mohitpatel.rustlink.util.AppUtils
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONObject

import java.util.concurrent.atomic.AtomicLong

class RustLinkSyncService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val connectLock = Any()
    private val wsGeneration = AtomicLong(0L)
    private var connectJob: Job? = null
    @Volatile
    private var wsClient: OkHttpClient? = null
    @Volatile
    private var ws: WebSocket? = null
    @Volatile
    private var activePc: PairedPc? = null
    @Volatile
    private var activeIp: String? = null
    private var lastBattery: Pair<Int, Boolean>? = null
    @Volatile
    private var backoffMs = 2000L
    private var networkRegistered = false
    private var batteryRegistered = false
    private var observersRegistered = false
    private var callListenerRegistered = false
    private var telephonyCallback: Any? = null
    @Suppress("DEPRECATION")
    private var legacyPhoneListener: PhoneStateListener? = null
    private var lastDialedNumber = ""
    private var syncJob: Job? = null
    @Volatile
    private var lastRemoteClipboard = ""
    @Volatile
    private var lastRemoteWriteMs = 0L
    @Volatile
    private var stoppedByUser = false
    private val mainHandler = Handler(Looper.getMainLooper())

    private val smsObserver = object : ContentObserver(mainHandler) {
        override fun onChange(selfChange: Boolean) {
            schedulePhoneSync(debounceMs = 1200L, includePhotos = false)
        }
    }
    private val callObserver = object : ContentObserver(mainHandler) {
        override fun onChange(selfChange: Boolean) {
            schedulePhoneSync(debounceMs = 1200L, includePhotos = false)
        }
    }
    private val clipListener = ClipboardManager.OnPrimaryClipChangedListener {
        val store = (application as RustLinkApp).store
        if (!store.loadSettings().clipboardSync) return@OnPrimaryClipChangedListener
        if (System.currentTimeMillis() - lastRemoteWriteMs < 600L) return@OnPrimaryClipChangedListener
        val txt = AppUtils.getClipboardText(this)
        val prevPool = store.loadLastClipboard().first
        if (txt.isNotBlank() && txt != lastRemoteClipboard && txt != prevPool) {
            val clipTs = AppUtils.getClipboardTimestamp(this)
            pushClipboard(this, txt, tsMs = clipTs, force = false)
        }
    }

    private val batteryReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent == null) return
            val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
            val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1)
            if (level < 0) return
            val pct = ((level * 100) / scale).coerceIn(0, 100)
            val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
            val charging = status == BatteryManager.BATTERY_STATUS_CHARGING ||
                status == BatteryManager.BATTERY_STATUS_FULL
            val nowPair = pct to charging
            if (nowPair != lastBattery) {
                lastBattery = nowPair
                sendStatusUpdate(pct, charging)
            }
        }
    }

    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            if (activePc != null && !_state.value.connected && !_state.value.connecting) {
                backoffMs = 2000L
                scheduleConnect(immediate = true, force = false)
            }
        }

        override fun onLost(network: Network) {
            val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            val stillHasInternet = cm.activeNetwork?.let { active ->
                cm.getNetworkCapabilities(active)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
            } ?: false
            if (!stillHasInternet) {
                if (_state.value.connected || _state.value.connecting) {
                    closeSocket(cancelImmediately = true)
                    _state.update {
                        it.copy(
                            connected = false,
                            connecting = false,
                            statusText = "Network lost — waiting to reconnect…"
                        )
                    }
                    updateNotification("RustLink — Offline", "Waiting for network…")
                }
            } else if (activePc != null && _state.value.connected) {
                // Network changed (e.g. Wi-Fi <-> cellular/Tailscale); re-probe after brief settle
                backoffMs = 1500L
                scheduleConnect(immediate = false, force = true)
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
        ensureChannel()
        val store = (application as RustLinkApp).store
        val (clip, clipMs, clipSrc) = store.loadClipboardState()
        lastRemoteClipboard = clip
        activePc = store.getActivePc()
        _state.update {
            it.copy(
                activePcId = activePc?.id,
                activePcName = activePc?.name ?: "No PC paired",
                activeBtMac = activePc?.btMac,
                lastClipboard = clip,
                lastClipboardMs = clipMs,
                lastClipboardSource = clipSrc
            )
        }
        registerBattery()
        registerNetwork()
        registerObservers()
        registerCallStateListener()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startForegroundCompat(buildNotification("RustLink", _state.value.statusText))
        when (intent?.action) {
            ACTION_STOP -> {
                stoppedByUser = true
                closeSocket(cancelImmediately = true)
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_RECONNECT -> {
                stoppedByUser = false
                activePc = (application as RustLinkApp).store.getActivePc()
                backoffMs = 2000L
                scheduleConnect(immediate = true, force = true)
            }
            ACTION_SYNC_NOW -> {
                stoppedByUser = false
                if (_state.value.connected) {
                    schedulePhoneSync(debounceMs = 200L, includePhotos = true)
                } else {
                    activePc = (application as RustLinkApp).store.getActivePc()
                    if (activePc != null && !_state.value.connecting) {
                        backoffMs = 2000L
                        scheduleConnect(immediate = true, force = false)
                    }
                }
            }
            else -> {
                stoppedByUser = false
                activePc = (application as RustLinkApp).store.getActivePc()
                if (activePc != null && !_state.value.connected && !_state.value.connecting) {
                    scheduleConnect(immediate = true, force = false)
                } else if (activePc == null) {
                    scheduleConnect(immediate = true, force = true)
                }
            }
        }
        return START_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // Keep foreground sync alive even if the user swipes the app card out of Recents.
        val store = (application as RustLinkApp).store
        if (!stoppedByUser && store.getActivePc() != null) {
            start(applicationContext)
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        // Android 15 dataSync FGS runtime limit handler: stop cleanly instead of crashing.
        closeSocket(cancelImmediately = true)
        stopSelf(startId)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        if (instance === this) instance = null
        closeSocket(cancelImmediately = true)
        if (batteryRegistered) runCatching { unregisterReceiver(batteryReceiver) }
        if (networkRegistered) {
            val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            runCatching { cm.unregisterNetworkCallback(networkCallback) }
        }
        if (observersRegistered) {
            runCatching { contentResolver.unregisterContentObserver(smsObserver) }
            runCatching { contentResolver.unregisterContentObserver(callObserver) }
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            runCatching { cm.removePrimaryClipChangedListener(clipListener) }
        }
        unregisterCallStateListener()
        scope.cancel()
        super.onDestroy()
    }

    private fun registerBattery() {
        runCatching {
            registerReceiver(batteryReceiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
            batteryRegistered = true
        }
    }

    private fun registerNetwork() {
        runCatching {
            val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            val req = NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .build()
            cm.registerNetworkCallback(req, networkCallback)
            networkRegistered = true
        }
    }

    private fun registerObservers() {
        runCatching {
            contentResolver.registerContentObserver(Telephony.Sms.CONTENT_URI, true, smsObserver)
            contentResolver.registerContentObserver(CallLog.Calls.CONTENT_URI, true, callObserver)
            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            cm.addPrimaryClipChangedListener(clipListener)
            observersRegistered = true
        }
    }

    private fun registerCallStateListener() {
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.READ_PHONE_STATE) != PackageManager.PERMISSION_GRANTED) {
            return
        }
        if (callListenerRegistered) return
        val tm = getSystemService(Context.TELEPHONY_SERVICE) as TelephonyManager
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val cb = object : TelephonyCallback(), TelephonyCallback.CallStateListener {
                    override fun onCallStateChanged(state: Int) {
                        reportCallState(state)
                    }
                }
                tm.registerTelephonyCallback(mainExecutor, cb)
                telephonyCallback = cb
            } else {
                @Suppress("DEPRECATION")
                val listener = object : PhoneStateListener() {
                    @Deprecated("Deprecated in Java")
                    override fun onCallStateChanged(state: Int, phoneNumber: String?) {
                        if (!phoneNumber.isNullOrBlank()) lastDialedNumber = phoneNumber
                        reportCallState(state)
                    }
                }
                @Suppress("DEPRECATION")
                tm.listen(listener, PhoneStateListener.LISTEN_CALL_STATE)
                legacyPhoneListener = listener
            }
            callListenerRegistered = true
        }
    }

    private fun unregisterCallStateListener() {
        if (!callListenerRegistered) return
        val tm = getSystemService(Context.TELEPHONY_SERVICE) as TelephonyManager
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                (telephonyCallback as? TelephonyCallback)?.let { tm.unregisterTelephonyCallback(it) }
            } else {
                @Suppress("DEPRECATION")
                legacyPhoneListener?.let { tm.listen(it, PhoneStateListener.LISTEN_NONE) }
            }
        }
        callListenerRegistered = false
    }

    private fun reportCallState(state: Int) {
        val stateName = when (state) {
            TelephonyManager.CALL_STATE_OFFHOOK -> "offhook"
            TelephonyManager.CALL_STATE_RINGING -> "ringing"
            else -> "idle"
        }
        sendJson(
            JSONObject()
                .put("type", "call_state")
                .put("state", stateName)
                .put("number", lastDialedNumber)
        )
    }

    @SuppressLint("MissingPermission")
    private fun placeRealCall(rawNumber: String) {
        val clean = rawNumber.replace(Regex("[^+0-9*#]"), "")
        if (clean.isBlank()) {
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", "failed")
                    .put("reason", "Invalid phone number")
            )
            return
        }
        lastDialedNumber = clean
        val uri = Uri.fromParts("tel", clean, null)
        val hasCallPerm = ContextCompat.checkSelfPermission(this, Manifest.permission.CALL_PHONE) ==
            PackageManager.PERMISSION_GRANTED

        if (hasCallPerm) {
            val placed = runCatching {
                val tm = getSystemService(Context.TELECOM_SERVICE) as TelecomManager
                tm.placeCall(uri, Bundle())
                true
            }.getOrElse { err ->
                // Fallback high-priority notification so Android 15 BAL never silently drops the call
                postActionNotification(
                    id = 2001,
                    title = "Tap to call $clean",
                    body = err.message ?: "Call requested from PC",
                    intent = Intent(Intent.ACTION_CALL, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                )
                false
            }
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", if (placed) "dialing" else "failed")
                    .put("number", clean)
                    .put("reason", if (placed) "" else "Tap notification on phone to place call")
            )
        } else {
            // Post high-priority tap-to-dial notification (Android 15 blocks background startActivity)
            postActionNotification(
                id = 2001,
                title = "Call $clean",
                body = "Grant Phone permission in RustLink to auto-dial from PC",
                intent = Intent(Intent.ACTION_DIAL, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", "failed")
                    .put("number", clean)
                    .put("reason", "Phone permission (CALL_PHONE) not granted on Android — posted dial prompt")
            )
        }
    }

    @SuppressLint("MissingPermission")
    private fun endRealCall() {
        val hasAnswerPerm = ContextCompat.checkSelfPermission(this, Manifest.permission.ANSWER_PHONE_CALLS) ==
            PackageManager.PERMISSION_GRANTED
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && hasAnswerPerm) {
            runCatching {
                val tm = getSystemService(Context.TELECOM_SERVICE) as TelecomManager
                @Suppress("DEPRECATION")
                tm.endCall()
            }
        }
        sendJson(
            JSONObject()
                .put("type", "call_state")
                .put("state", "ended")
                .put("number", lastDialedNumber)
        )
    }

    private fun postActionNotification(id: Int, title: String, body: String, intent: Intent) {
        val nm = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val ch = NotificationChannel(
                ACTION_CHANNEL_ID,
                "RustLink Actions",
                NotificationManager.IMPORTANCE_HIGH
            )
            nm.createNotificationChannel(ch)
        }
        val pi = PendingIntent.getActivity(
            this,
            id,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val notif = NotificationCompat.Builder(this, ACTION_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_call)
            .setContentTitle(title)
            .setContentText(body)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(pi)
            .build()
        nm.notify(id, notif)
    }

    private fun schedulePhoneSync(debounceMs: Long, includePhotos: Boolean) {
        syncJob?.cancel()
        syncJob = scope.launch {
            if (debounceMs > 0) delay(debounceMs)
            val pc = activePc ?: return@launch
            val ip = activeIp ?: return@launch
            val settings = (application as RustLinkApp).store.loadSettings()
            val contactsMap = PhoneDataSync.buildContactsMap(this@RustLinkSyncService)

            if (settings.messagesMms) {
                PhoneDataSync.buildSmsSyncPayload(this@RustLinkSyncService, contactsMap)?.let { sendJson(it) }
            }
            for (chunk in PhoneDataSync.buildContactsSyncPayloads(this@RustLinkSyncService)) {
                sendJson(chunk)
            }
            if (settings.callsBluetooth) {
                PhoneDataSync.buildCallsSyncPayload(this@RustLinkSyncService, contactsMap)?.let { sendJson(it) }
            }
            if (settings.appStreaming) {
                for (chunk in PhoneDataSync.buildAppsSyncPayloads(this@RustLinkSyncService)) {
                    sendJson(chunk)
                }
            }
            PhoneDataSync.queryNowPlaying(this@RustLinkSyncService)?.let { np ->
                _state.update {
                    it.copy(
                        nowPlayingTitle = np.optString("title", "No media playing"),
                        nowPlayingSub = "${np.optString("artist")} • ${np.optString("source_app")}",
                        nowPlayingPlaying = np.optBoolean("playing", false)
                    )
                }
                sendJson(np)
            }
            if (includePhotos && settings.cameraRollPhotos) {
                // Lightweight JPEG previews (~40 KB each) sync immediately on startup over Wi-Fi, LAN, or Tailscale.
                PhoneDataSync.uploadRecentPhotos(this@RustLinkSyncService, pc, ip)
            }
        }
    }

    private fun scheduleConnect(immediate: Boolean, force: Boolean = false) {
        val attemptGen: Long
        val pc: PairedPc?
        synchronized(connectLock) {
            pc = activePc
            if (pc == null) {
                connectJob?.cancel()
                connectJob = null
                closeSocketLocked(cancelImmediately = true)
                activeIp = null
                _state.update {
                    it.copy(
                        connected = false,
                        connecting = false,
                        activePcId = null,
                        activePcName = "No PC paired",
                        activeEndpointLabel = "",
                        activeIpPort = "",
                        activeBtMac = null,
                        probeRows = emptyList(),
                        statusText = "Tap QR scanner to link a PC",
                        lastError = null
                    )
                }
                updateNotification("RustLink", "No PC paired")
                return
            }
            if (!force && (_state.value.connected || _state.value.connecting)) {
                return
            }
            connectJob?.cancel()
            if (force) {
                closeSocketLocked(cancelImmediately = true)
            }
            attemptGen = wsGeneration.incrementAndGet()
            connectJob = scope.launch {
                runConnectAttempt(attemptGen, pc, immediate)
            }
        }
    }

    private suspend fun runConnectAttempt(attemptGen: Long, pc: PairedPc, immediate: Boolean) {
        if (!immediate) delay(backoffMs)
        if (attemptGen != wsGeneration.get()) return
        _state.update {
            it.copy(
                connecting = true,
                activePcId = pc.id,
                activePcName = pc.name,
                activeBtMac = pc.btMac,
                statusText = "Probing LAN → Wi-Fi → Tailscale/VPN…",
                lastError = null
            )
        }

        // Strict sequential probe honoring LAN -> Wi-Fi -> Tailscale -> VPN -> Other
        // (falls back to pinned UDP LAN/gateway discovery if PC's IP changed via DHCP).
        val host = EndpointProber.probeSequential(
            candidates = pc.endpoints,
            port = pc.port,
            expectedFpHex = pc.fpHex,
            context = this@RustLinkSyncService,
            btMac = pc.btMac,
            onProgress = { rows ->
                if (attemptGen == wsGeneration.get()) {
                    _state.update { it.copy(probeRows = rows) }
                }
            }
        )
        if (attemptGen != wsGeneration.get()) return

        if (host == null) {
            backoffMs = (backoffMs * 2L).coerceAtMost(30_000L)
            val msg = if (pc.btMac != null) {
                "PC unreachable on IP endpoints (BT ${pc.btMac} stored)"
            } else {
                "PC unreachable — retrying in ${backoffMs / 1000}s"
            }
            _state.update {
                it.copy(connected = false, connecting = false, statusText = msg)
            }
            updateNotification("RustLink — Disconnected", msg)
            scheduleConnect(immediate = false, force = false)
            return
        }

        // Persist any updated endpoint list/BT MAC returned by PC
        val updatedPc = pc.copy(
            endpoints = host.serverEndpoints,
            btMac = host.btMac ?: pc.btMac,
            lastIp = host.endpoint.ip,
            lastKind = host.endpoint.kind,
            lastConnectedMs = System.currentTimeMillis()
        )
        activePc = updatedPc
        activeIp = host.endpoint.ip
        (application as RustLinkApp).store.upsertPairedPc(updatedPc)

        synchronized(connectLock) {
            if (attemptGen != wsGeneration.get()) return
            closeSocketLocked(cancelImmediately = true, bumpGeneration = false)
            val (client, socket) = RustLinkClient.openWebSocket(
                updatedPc,
                host.endpoint.ip,
                object : WebSocketListener() {
                    override fun onOpen(webSocket: WebSocket, response: Response) {
                        if (attemptGen != wsGeneration.get()) {
                            webSocket.cancel()
                            return
                        }
                        backoffMs = 2000L
                        val label = if (host.endpoint.label.equals(host.endpoint.kind.label, ignoreCase = true)) {
                            "Connected over ${host.endpoint.kind.label}"
                        } else {
                            "Connected over ${host.endpoint.kind.label} • ${host.endpoint.label}"
                        }
                        _state.update {
                            it.copy(
                                connected = true,
                                connecting = false,
                                activePcId = updatedPc.id,
                                activePcName = updatedPc.name,
                                activeEndpointLabel = label,
                                activeIpPort = "${host.endpoint.ip}:${host.port}",
                                activeBtMac = updatedPc.btMac,
                                statusText = label,
                                lastError = null
                            )
                        }
                        updateNotification(updatedPc.name, label)
                        postActivityNotification(
                            this@RustLinkSyncService,
                            id = 2201,
                            title = "Connected to PC",
                            body = "${updatedPc.name} • $label",
                            iconRes = R.drawable.ic_computer
                        )
                        registerCallStateListener()
                        val (pct, chg) = AppUtils.getBatteryStatus(this@RustLinkSyncService)
                        lastBattery = pct to chg
                        sendStatusUpdate(pct, chg)
                        val store = (application as RustLinkApp).store
                        if (store.isPendingClipboardPush() && store.loadSettings().clipboardSync) {
                            val (pendingText, pendingTs, _) = store.loadClipboardState()
                            if (pendingText.isNotBlank()) {
                                val sent = sendJson(
                                    JSONObject()
                                        .put("type", "clipboard")
                                        .put("text", pendingText)
                                        .put("ts_ms", if (pendingTs > 0L) pendingTs else System.currentTimeMillis())
                                        .put("source", "phone")
                                )
                                if (sent) store.setPendingClipboardPush(false)
                            } else {
                                store.setPendingClipboardPush(false)
                            }
                        }
                        syncPendingPcFiles(updatedPc, host.endpoint.ip)
                        schedulePhoneSync(debounceMs = 300L, includePhotos = true)
                    }

                    override fun onMessage(webSocket: WebSocket, text: String) {
                        if (attemptGen != wsGeneration.get()) return
                        handleDesktopCommand(text)
                    }

                    override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                        if (attemptGen != wsGeneration.get()) return
                        onDisconnected(if (reason.isNotBlank()) reason else "Disconnected")
                    }

                    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                        if (attemptGen != wsGeneration.get()) return
                        val err = t.message ?: "Connection lost"
                        if (response?.code == 401) {
                            closeSocket(cancelImmediately = true)
                            _state.update {
                                it.copy(
                                    connected = false,
                                    connecting = false,
                                    statusText = "Token revoked — please re-pair",
                                    lastError = "PC rejected token (401)"
                                )
                            }
                            updateNotification("RustLink", "Token revoked — re-pair")
                            return
                        }
                        onDisconnected(err)
                    }
                }
            )
            wsClient = client
            ws = socket
        }
    }

    private fun onDisconnected(reason: String) {
        closeSocket(cancelImmediately = true)
        _state.update { it.copy(connected = false, connecting = false, statusText = reason) }
        updateNotification("RustLink — Reconnecting", reason)
        backoffMs = (backoffMs * 2L).coerceAtMost(30_000L)
        scheduleConnect(immediate = false, force = false)
    }

    private fun handleDesktopCommand(jsonText: String) {
        val obj = runCatching { JSONObject(jsonText) }.getOrNull() ?: return
        val store = (application as RustLinkApp).store
        val settings = store.loadSettings()

        when (obj.optString("type")) {
            "clipboard" -> {
                val txt = obj.optString("text")
                if (settings.clipboardSync && txt.isNotBlank()) {
                    val tsMs = obj.optLong("ts_ms", 0L).let { if (it > 0L) it else System.currentTimeMillis() }
                    val (prevText, prevTs, _) = store.loadClipboardState()
                    // Do not overwrite a newer queued phone copy waiting to flush.
                    if (store.isPendingClipboardPush() && prevTs > tsMs && prevText.isNotBlank()) {
                        return
                    }
                    val changed = txt != prevText
                    lastRemoteClipboard = txt
                    lastRemoteWriteMs = System.currentTimeMillis()
                    if (changed) {
                        AppUtils.setClipboardText(this, txt)
                    }
                    store.saveLastClipboard(txt, tsMs, source = "pc")
                    store.setPendingClipboardPush(false)
                    _state.update {
                        it.copy(lastClipboard = txt, lastClipboardMs = tsMs, lastClipboardSource = "pc")
                    }
                    if (changed) {
                        val preview = if (txt.length > 60) "${txt.take(60)}…" else txt
                        postActivityNotification(
                            this,
                            id = 2202,
                            title = "Clipboard updated from PC",
                            body = preview,
                            iconRes = R.drawable.ic_clipboard
                        )
                    }
                }
            }
            "send_message" -> {
                if (settings.messagesMms) {
                    val to = obj.optString("to")
                    val body = obj.optString("body")
                    val ok = PhoneDataSync.sendSms(this, to, body)
                    if (ok) {
                        schedulePhoneSync(debounceMs = 1500L, includePhotos = false)
                        val preview = if (body.length > 60) "${body.take(60)}…" else body
                        postActivityNotification(
                            this,
                            id = 2203,
                            title = "SMS sent to $to",
                            body = preview,
                            iconRes = R.drawable.ic_chat
                        )
                    } else {
                        postActivityNotification(
                            this,
                            id = 2203,
                            title = "SMS send failed",
                            body = "Could not send message to $to",
                            iconRes = R.drawable.ic_chat
                        )
                    }
                }
            }
            "reply_notification" -> {
                val id = obj.optString("id")
                val body = obj.optString("body")
                val ok = RustLinkNotificationListener.sendQuickReply(this, id, body)
                if (ok) {
                    val preview = if (body.length > 60) "${body.take(60)}…" else body
                    postActivityNotification(
                        this,
                        id = 2204,
                        title = "Reply sent from PC",
                        body = preview,
                        iconRes = R.drawable.ic_send
                    )
                }
            }
            "set_dnd" -> {
                val enabled = obj.optBoolean("enabled", false)
                val nm = getSystemService(NotificationManager::class.java)
                if (nm.isNotificationPolicyAccessGranted) {
                    runCatching {
                        nm.setInterruptionFilter(
                            if (enabled) NotificationManager.INTERRUPTION_FILTER_PRIORITY
                            else NotificationManager.INTERRUPTION_FILTER_ALL
                        )
                        postActivityNotification(
                            this,
                            id = 2205,
                            title = if (enabled) "Do Not Disturb turned on" else "Do Not Disturb turned off",
                            body = "Updated from RustLink PC",
                            iconRes = R.drawable.ic_shield
                        )
                    }
                }
            }
            "set_ringer" -> {
                val mode = obj.optString("mode")
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                val nm = getSystemService(NotificationManager::class.java)
                runCatching {
                    val applied = when (mode) {
                        "Vibrate" -> {
                            am.ringerMode = AudioManager.RINGER_MODE_VIBRATE
                            "Vibrate"
                        }
                        "Silent" -> if (nm.isNotificationPolicyAccessGranted) {
                            am.ringerMode = AudioManager.RINGER_MODE_SILENT
                            "Silent"
                        } else null
                        else -> {
                            am.ringerMode = AudioManager.RINGER_MODE_NORMAL
                            "Sound"
                        }
                    }
                    if (applied != null) {
                        postActivityNotification(
                            this,
                            id = 2205,
                            title = "Ringer set to $applied",
                            body = "Updated from RustLink PC",
                            iconRes = R.drawable.ic_bell
                        )
                    }
                }
            }
            "audio_control" -> {
                val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                val keyCode = when (obj.optString("action")) {
                    "play" -> KeyEvent.KEYCODE_MEDIA_PLAY
                    "pause" -> KeyEvent.KEYCODE_MEDIA_PAUSE
                    "next" -> KeyEvent.KEYCODE_MEDIA_NEXT
                    "previous" -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
                    else -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
                }
                am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, keyCode))
                am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, keyCode))
            }
            "launch_app" -> {
                if (settings.appStreaming) {
                    val pkg = obj.optString("package_name")
                    if (pkg.isNotBlank()) {
                        val launch = packageManager.getLaunchIntentForPackage(pkg)
                            ?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        if (launch != null) {
                            runCatching { startActivity(launch) }
                            val label = runCatching {
                                packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString()
                            }.getOrDefault(pkg)
                            postActionNotification(
                                id = 2002,
                                title = "Open $label",
                                body = "Launch requested from RustLink PC",
                                intent = launch
                            )
                        }
                    }
                }
            }
            "mark_read" -> {
                val threadId = obj.optString("thread_id").removePrefix("sms-")
                val phone = obj.optString("phone_number")
                val name = obj.optString("contact_name")
                RustLinkNotificationListener.cancelMatchingSmsNotification(this, phone, name)
                // Android blocks non-default SMS apps from modifying content://sms; attempt safely.
                if (threadId.isNotBlank()) {
                    runCatching {
                        val values = android.content.ContentValues().apply { put("read", 1) }
                        contentResolver.update(
                            android.provider.Telephony.Sms.CONTENT_URI,
                            values,
                            "thread_id = ? AND read = 0",
                            arrayOf(threadId)
                        )
                    }
                }
            }
            "sync_now" -> {
                schedulePhoneSync(debounceMs = 100L, includePhotos = true)
                postActivityNotification(
                    this,
                    id = 2208,
                    title = "Syncing with PC",
                    body = "Refreshing messages, calls, contacts, photos, and apps",
                    iconRes = R.drawable.ic_share
                )
            }
            "file_available" -> {
                val pc = activePc ?: return
                val ip = activeIp ?: return
                val entry = PcFileEntry(
                    id = obj.optString("id"),
                    filename = obj.optString("filename", "file"),
                    sizeBytes = obj.optLong("size_bytes", 0L),
                    sha256 = obj.optString("sha256"),
                    status = "Available"
                )
                if (entry.id.isBlank()) return
                downloadFromPc(pc, ip, entry)
            }
            "dial" -> {
                if (settings.callsBluetooth) {
                    registerCallStateListener()
                    placeRealCall(obj.optString("number"))
                } else {
                    sendJson(
                        JSONObject()
                            .put("type", "call_state")
                            .put("state", "failed")
                            .put("reason", "Calls toggle is disabled on Android")
                    )
                }
            }
            "end_call" -> {
                endRealCall()
            }
        }
    }

    private val activeDownloads = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()

    private fun downloadFromPc(pc: PairedPc, ip: String, entry: PcFileEntry) {
        if (!activeDownloads.add(entry.id)) return
        scope.launch {
            try {
                val store = (application as RustLinkApp).store
                val ext = entry.filename.substringAfterLast('.', "").lowercase()
                val kind = if (ext in setOf("png", "jpg", "jpeg", "webp", "gif", "bmp")) TransferKind.PHOTO else TransferKind.FILE
                RustLinkClient.downloadFile(this@RustLinkSyncService, pc, ip, entry)
                    .onSuccess { res ->
                        store.addTransfer(
                            TransferRecord(
                                id = entry.id,
                                filename = entry.filename,
                                sizeBytes = if (res.bytes > 0) res.bytes else entry.sizeBytes,
                                outgoing = false,
                                kind = kind,
                                sha256 = res.sha256,
                                status = if (res.verified) "Saved to ${res.locationLabel}" else "Hash mismatch • ${res.locationLabel}",
                                timestampMs = System.currentTimeMillis(),
                                verified = res.verified
                            )
                        )
                        _transfersTick.update { it + 1 }
                        val openIntent = Intent(this@RustLinkSyncService, MainActivity::class.java)
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                        postActionNotification(
                            id = 2100 + (entry.id.hashCode() and 0x7FFF),
                            title = if (res.verified) "Received from PC" else "File hash mismatch",
                            body = "${entry.filename} • ${AppUtils.formatBytes(res.bytes)} (${res.locationLabel})",
                            intent = openIntent
                        )
                    }
                    .onFailure { err ->
                        store.addTransfer(
                            TransferRecord(
                                id = entry.id,
                                filename = entry.filename,
                                sizeBytes = entry.sizeBytes,
                                outgoing = false,
                                kind = kind,
                                sha256 = entry.sha256,
                                status = "Download failed: ${err.message ?: "unknown error"}",
                                timestampMs = System.currentTimeMillis(),
                                verified = false
                            )
                        )
                        _transfersTick.update { it + 1 }
                    }
            } finally {
                activeDownloads.remove(entry.id)
            }
        }
    }

    private fun syncPendingPcFiles(pc: PairedPc, ip: String) {
        scope.launch {
            val store = (application as RustLinkApp).store
            val alreadyDone = store.loadTransfers()
                .filter { !it.outgoing && it.verified }
                .map { it.id }
                .toSet()
            RustLinkClient.listOutgoingFiles(pc, ip)
                .onSuccess { files ->
                    for (entry in files) {
                        if (entry.status.startsWith("Ready for phone", ignoreCase = true) &&
                            entry.id !in alreadyDone
                        ) {
                            downloadFromPc(pc, ip, entry)
                        }
                    }
                }
        }
    }

    private fun sendStatusUpdate(batteryPct: Int, charging: Boolean) {
        val btReady = EndpointProber.isBluetoothReadyForPc(this, activePc?.btMac)
        sendJson(
            JSONObject()
                .put("type", "status")
                .put("battery_percent", batteryPct)
                .put("charging", charging)
                .put("wifi_connected", AppUtils.isWifiConnected(this))
                .put("bluetooth_ready", btReady)
        )
    }

    fun sendJson(obj: JSONObject): Boolean {
        val sock = ws ?: return false
        return sock.send(obj.toString())
    }

    fun getCurrentTarget(): Pair<PairedPc, String>? {
        val pc = activePc ?: return null
        val ip = activeIp ?: return null
        return pc to ip
    }

    private fun closeSocket(cancelImmediately: Boolean = false) {
        synchronized(connectLock) {
            closeSocketLocked(cancelImmediately = cancelImmediately, bumpGeneration = true)
        }
    }

    private fun closeSocketLocked(cancelImmediately: Boolean, bumpGeneration: Boolean = true) {
        if (bumpGeneration) {
            wsGeneration.incrementAndGet()
        }
        val oldWs = ws
        val oldClient = wsClient
        ws = null
        wsClient = null
        runCatching {
            if (cancelImmediately) oldWs?.cancel() else oldWs?.close(1000, "closing")
        }
        runCatching { oldClient?.connectionPool?.evictAll() }
        runCatching { oldClient?.dispatcher?.executorService?.shutdown() }
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(
                CHANNEL_ID,
                "RustLink Sync",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Persistent encrypted link status"
                setShowBadge(false)
            }
            nm.createNotificationChannel(ch)
        }
    }

    private fun buildNotification(title: String, body: String): Notification {
        val pi = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val pushClipIntent = Intent(this, work.mohitpatel.rustlink.ui.ClipboardPushActivity::class.java)
            .addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_NO_ANIMATION
            )
        val pushClipPi = PendingIntent.getActivity(
            this,
            4102,
            pushClipIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_smartphone)
            .setContentTitle(title)
            .setContentText(body)
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(pi)
            .addAction(R.drawable.ic_clipboard, "Send clipboard", pushClipPi)
            .build()
    }

    private fun updateNotification(title: String, body: String) {
        val nm = getSystemService(NotificationManager::class.java)
        nm.notify(NOTIF_ID, buildNotification(title, body))
    }

    private fun startForegroundCompat(notification: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notification)
        }
    }

    companion object {
        private const val CHANNEL_ID = "rustlink_sync"
        private const val ACTION_CHANNEL_ID = "rustlink_actions"
        private const val ACTIVITY_CHANNEL_ID = "rustlink_activity"
        private const val NOTIF_ID = 1001
        const val ACTION_RECONNECT = "work.mohitpatel.rustlink.RECONNECT"
        const val ACTION_SYNC_NOW = "work.mohitpatel.rustlink.SYNC_NOW"
        const val ACTION_STOP = "work.mohitpatel.rustlink.STOP"

        fun postActivityNotification(
            context: Context,
            id: Int,
            title: String,
            body: String,
            iconRes: Int = R.drawable.ic_check
        ) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            ) {
                return
            }
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val ch = NotificationChannel(
                    ACTIVITY_CHANNEL_ID,
                    "RustLink Activity Alerts",
                    NotificationManager.IMPORTANCE_DEFAULT
                ).apply {
                    description = "Alerts when actions finish between PC and phone"
                }
                nm.createNotificationChannel(ch)
            }
            val pi = PendingIntent.getActivity(
                context,
                id,
                Intent(context, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            )
            val notif = NotificationCompat.Builder(context, ACTIVITY_CHANNEL_ID)
                .setSmallIcon(iconRes)
                .setContentTitle(title)
                .setContentText(body)
                .setAutoCancel(true)
                .setContentIntent(pi)
                .build()
            nm.notify(id, notif)
        }

        @Volatile
        private var instance: RustLinkSyncService? = null

        private val _state = MutableStateFlow(ConnectionUiState())
        val state: StateFlow<ConnectionUiState> = _state.asStateFlow()

        private val _transfersTick = MutableStateFlow(0)
        val transfersTick: StateFlow<Int> = _transfersTick.asStateFlow()

        fun start(context: Context, reconnect: Boolean = false) {
            val intent = Intent(context, RustLinkSyncService::class.java).apply {
                if (reconnect) action = ACTION_RECONNECT
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        fun requestSyncNow() {
            instance?.schedulePhoneSync(debounceMs = 100L, includePhotos = true)
        }

        fun sendEvent(obj: JSONObject): Boolean = instance?.sendJson(obj) ?: false

        fun currentTarget(): Pair<PairedPc, String>? = instance?.getCurrentTarget()

        fun notifyTransfersUpdated() {
            _transfersTick.update { it + 1 }
        }

        fun markClipboardKnown(text: String) {
            instance?.let {
                it.lastRemoteClipboard = text
                it.lastRemoteWriteMs = System.currentTimeMillis()
            }
        }

        fun pushClipboard(
            context: Context,
            text: String,
            tsMs: Long = System.currentTimeMillis(),
            force: Boolean = false
        ): Boolean {
            if (text.isBlank()) return false
            val store = (context.applicationContext as RustLinkApp).store
            if (!force && !store.loadSettings().clipboardSync) return false
            val effTs = if (tsMs > 0L) tsMs else System.currentTimeMillis()
            instance?.let {
                it.lastRemoteClipboard = text
                it.lastRemoteWriteMs = System.currentTimeMillis()
            }
            store.saveLastClipboard(text, effTs, source = "phone")
            _state.update {
                it.copy(lastClipboard = text, lastClipboardMs = effTs, lastClipboardSource = "phone")
            }
            val sent = sendEvent(
                JSONObject()
                    .put("type", "clipboard")
                    .put("text", text)
                    .put("ts_ms", effTs)
                    .put("source", "phone")
            )
            store.setPendingClipboardPush(!sent)
            return sent
        }

        /**
         * Reads the Android system clipboard while an Activity has window focus
         * (permitted on Android 10–16) and syncs any new phone-copied text into the shared pool.
         */
        fun syncFocusedClipboard(context: Context): Boolean {
            val store = (context.applicationContext as RustLinkApp).store
            if (!store.loadSettings().clipboardSync) return false
            val txt = AppUtils.getClipboardText(context)
            if (txt.isBlank()) return false
            val clipTs = AppUtils.getClipboardTimestamp(context)
            val (poolText, poolMs, poolSource) = store.loadClipboardState()
            if (txt == poolText) return false
            if (txt == instance?.lastRemoteClipboard) return false
            // Guard against an older Android system clip resurrecting over a newer shared-pool item.
            // Use strict timestamp comparison for phone-sourced items (same clock) and 5s skew margin for PC.
            if (clipTs > 0L && poolMs > 0L) {
                val skewMargin = if (poolSource == "pc") 5_000L else 0L
                if (clipTs + skewMargin <= poolMs) {
                    return false
                }
            }
            return pushClipboard(context, txt, tsMs = clipTs, force = false)
        }

        fun ringPc(): Boolean = sendEvent(
            JSONObject()
                .put("type", "ring_pc")
                .put("device_name", Build.MODEL),
        )

        fun sendPcControl(action: String): Boolean = sendEvent(
            JSONObject()
                .put("type", "pc_control")
                .put("action", action)
        )

        fun shareUrl(url: String, title: String = url): Boolean = sendEvent(
            JSONObject()
                .put("type", "browser_url")
                .put("title", title)
                .put("url", url)
                .put("device_name", Build.MODEL)
        )
    }
}

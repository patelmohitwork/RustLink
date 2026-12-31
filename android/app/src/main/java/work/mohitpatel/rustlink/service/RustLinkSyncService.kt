package work.mohitpatel.rustlink.service

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.content.BroadcastReceiver
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.media.AudioDeviceInfo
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
    private var btReceiverRegistered = false
    @Volatile
    private var lastSentHelloJson = ""
    private var observersRegistered = false
    private var callListenerRegistered = false
    private var phoneStateReceiverRegistered = false
    private var telephonyCallback: Any? = null
    @Suppress("DEPRECATION")
    private var legacyPhoneListener: PhoneStateListener? = null
    @Volatile
    private var lastDialedNumber = ""
    private val phoneStateReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action != TelephonyManager.ACTION_PHONE_STATE_CHANGED) return
            @Suppress("DEPRECATION")
            val incoming = intent.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER)
            if (!incoming.isNullOrBlank()) {
                lastDialedNumber = incoming
            }
            val stateStr = intent.getStringExtra(TelephonyManager.EXTRA_STATE)
            if (stateStr == TelephonyManager.EXTRA_STATE_RINGING && !incoming.isNullOrBlank()) {
                // Re-send ringing with caller number if TelephonyCallback fired before the broadcast extra arrived.
                if (lastTelephonyState == TelephonyManager.CALL_STATE_RINGING) {
                    sendJson(
                        JSONObject()
                            .put("type", "call_state")
                            .put("state", "ringing")
                            .put("number", lastDialedNumber)
                            .put("muted", callMuted)
                            .put("on_pc", callOnPc)
                            .put("ringing", true)
                    )
                }
            }
        }
    }
    @Volatile
    private var lastTelephonyState: Int = TelephonyManager.CALL_STATE_IDLE
    @Volatile
    private var callMuted: Boolean = false
    @Volatile
    private var ringerMutedByCall: Boolean = false
    @Volatile
    private var callOnPc: Boolean = false
    @Volatile
    private var pendingAudioToPc: Boolean = false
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

    private val btReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (!_state.value.connected) return
            when (intent?.action) {
                BluetoothAdapter.ACTION_STATE_CHANGED,
                BluetoothDevice.ACTION_BOND_STATE_CHANGED -> {
                    sendHelloPacket(force = false)
                    val (pct, chg) = AppUtils.getBatteryStatus(this@RustLinkSyncService)
                    sendStatusUpdate(pct, chg)
                }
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
        registerBtReceiver()
        registerNetwork()
        registerObservers()
        registerCallStateListener()
        restorePendingUploads(store)
    }

    private fun restorePendingUploads(store: work.mohitpatel.rustlink.security.SecureStore) {
        if (activePc == null) return
        val pending = store.loadPendingUploads()
        for (item in pending) {
            val uri = runCatching { Uri.parse(item.uriString) }.getOrNull() ?: continue
            savedUploadParams[item.id] = Triple(uri, item.filename, item.kind)
            updateActiveTransfer(
                work.mohitpatel.rustlink.net.ActiveTransferState(
                    id = item.id,
                    filename = item.filename,
                    totalBytes = item.totalBytes,
                    bytesDone = 0L,
                    speedBps = 0L,
                    outgoing = true,
                    paused = true,
                    status = "Paused — tap Resume"
                )
            )
        }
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
            ACTION_TRANSFER_PAUSE -> {
                intent.getStringExtra(EXTRA_TRANSFER_ID)?.let { id ->
                    pauseTransfer(id)
                }
            }
            ACTION_TRANSFER_RESUME -> {
                intent.getStringExtra(EXTRA_TRANSFER_ID)?.let { id ->
                    resumeTransfer(id)
                }
            }
            ACTION_TRANSFER_CANCEL -> {
                intent.getStringExtra(EXTRA_TRANSFER_ID)?.let { id ->
                    cancelTransfer(id)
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
        if (btReceiverRegistered) runCatching { unregisterReceiver(btReceiver) }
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

    private fun registerBtReceiver() {
        runCatching {
            val f = IntentFilter().apply {
                addAction(BluetoothAdapter.ACTION_STATE_CHANGED)
                addAction(BluetoothDevice.ACTION_BOND_STATE_CHANGED)
            }
            registerReceiver(btReceiver, f)
            btReceiverRegistered = true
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
        if (!phoneStateReceiverRegistered) {
            runCatching {
                ContextCompat.registerReceiver(
                    this,
                    phoneStateReceiver,
                    IntentFilter(TelephonyManager.ACTION_PHONE_STATE_CHANGED),
                    ContextCompat.RECEIVER_NOT_EXPORTED
                )
                phoneStateReceiverRegistered = true
            }
        }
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
        if (phoneStateReceiverRegistered) {
            runCatching { unregisterReceiver(phoneStateReceiver) }
            phoneStateReceiverRegistered = false
        }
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
        lastTelephonyState = state
        val stateName = when (state) {
            TelephonyManager.CALL_STATE_OFFHOOK -> "offhook"
            TelephonyManager.CALL_STATE_RINGING -> "ringing"
            else -> "idle"
        }
        var pendingRouteErr: String? = null
        if (state == TelephonyManager.CALL_STATE_OFFHOOK && pendingAudioToPc) {
            pendingAudioToPc = false
            // Route to PC Bluetooth HFP as soon as the call goes live.
            val err = setCallAudioRoute(toPc = true, emitState = false)
            if (err.isNotEmpty()) pendingRouteErr = err
        }
        if (state == TelephonyManager.CALL_STATE_IDLE) {
            resetCallAudioState()
        }
        sendJson(
            JSONObject()
                .put("type", "call_state")
                .put("state", stateName)
                .put("number", lastDialedNumber)
                .put("muted", callMuted)
                .put("on_pc", callOnPc)
                .put("ringing", state == TelephonyManager.CALL_STATE_RINGING)
        )
        if (pendingRouteErr != null) {
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", "audio_route_failed")
                    .put("number", lastDialedNumber)
                    .put("muted", callMuted)
                    .put("on_pc", false)
                    .put("ringing", false)
                    .put("reason", pendingRouteErr)
            )
        }
    }

    private fun currentCallStateName(): String = when (lastTelephonyState) {
        TelephonyManager.CALL_STATE_OFFHOOK -> "offhook"
        TelephonyManager.CALL_STATE_RINGING -> "ringing"
        else -> "idle"
    }

    private fun resetCallAudioState() {
        val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        if (ringerMutedByCall) {
            runCatching { am.adjustStreamVolume(AudioManager.STREAM_RING, AudioManager.ADJUST_UNMUTE, 0) }
            ringerMutedByCall = false
        }
        if (callMuted) {
            runCatching { am.isMicrophoneMute = false }
            callMuted = false
        }
        if (callOnPc) {
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    am.clearCommunicationDevice()
                } else {
                    @Suppress("DEPRECATION")
                    am.stopBluetoothSco()
                    @Suppress("DEPRECATION")
                    am.isBluetoothScoOn = false
                }
            }
            callOnPc = false
        }
        pendingAudioToPc = false
    }

    @SuppressLint("MissingPermission")
    private fun answerRealCall() {
        val hasAnswerPerm = ContextCompat.checkSelfPermission(this, Manifest.permission.ANSWER_PHONE_CALLS) ==
            PackageManager.PERMISSION_GRANTED
        if (!hasAnswerPerm) {
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", "answer_failed")
                    .put("number", lastDialedNumber)
                    .put("muted", callMuted)
                    .put("on_pc", callOnPc)
                    .put("ringing", lastTelephonyState == TelephonyManager.CALL_STATE_RINGING)
                    .put("reason", "Grant Answer phone calls permission in RustLink on your phone.")
            )
            return
        }
        val ok = runCatching {
            val tm = getSystemService(Context.TELECOM_SERVICE) as TelecomManager
            @Suppress("DEPRECATION")
            tm.acceptRingingCall()
            true
        }.getOrElse { err ->
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", "answer_failed")
                    .put("number", lastDialedNumber)
                    .put("muted", callMuted)
                    .put("on_pc", callOnPc)
                    .put("ringing", lastTelephonyState == TelephonyManager.CALL_STATE_RINGING)
                    .put("reason", err.message ?: "Android rejected acceptRingingCall()")
            )
            false
        }
        if (ok && ringerMutedByCall) {
            val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
            runCatching { am.adjustStreamVolume(AudioManager.STREAM_RING, AudioManager.ADJUST_UNMUTE, 0) }
            ringerMutedByCall = false
        }
    }

    private fun setCallMute(muted: Boolean) {
        val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val isRinging = lastTelephonyState == TelephonyManager.CALL_STATE_RINGING
        var errMsg = ""
        if (isRinging) {
            runCatching {
                am.adjustStreamVolume(
                    AudioManager.STREAM_RING,
                    if (muted) AudioManager.ADJUST_MUTE else AudioManager.ADJUST_UNMUTE,
                    0
                )
                ringerMutedByCall = muted
            }.onFailure { err ->
                errMsg = err.message ?: "Could not mute ringer (check Do Not Disturb access)."
            }
        } else {
            runCatching {
                am.isMicrophoneMute = muted
            }.onFailure { err ->
                errMsg = err.message ?: "Could not toggle microphone mute."
            }
        }
        val actualMuted = if (isRinging) {
            ringerMutedByCall
        } else {
            runCatching { am.isMicrophoneMute }.getOrDefault(muted)
        }
        callMuted = actualMuted
        sendJson(
            JSONObject()
                .put("type", "call_state")
                .put("state", if (errMsg.isEmpty()) currentCallStateName() else "mute_failed")
                .put("number", lastDialedNumber)
                .put("muted", callMuted)
                .put("on_pc", callOnPc)
                .put("ringing", isRinging)
                .put("reason", errMsg)
        )
    }

    private fun findPcBluetoothCommDevice(am: AudioManager): AudioDeviceInfo? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return null
        val candidates = am.availableCommunicationDevices.filter { dev ->
            dev.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO ||
                dev.type == AudioDeviceInfo.TYPE_BLE_HEADSET ||
                dev.type == AudioDeviceInfo.TYPE_HEARING_AID
        }
        val targetMac = activePc?.btMac?.trim().orEmpty()
        if (targetMac.isNotEmpty()) {
            candidates.firstOrNull { it.address.equals(targetMac, ignoreCase = true) }?.let { return it }
            // Do not silently claim audio is on the PC when only earbuds/another headset is connected.
            val pcName = activePc?.name?.ifBlank { "PC" } ?: "PC"
            val matchedByName = candidates.firstOrNull {
                it.productName?.toString()?.contains(pcName, ignoreCase = true) == true
            }
            if (matchedByName != null) return matchedByName
            return null
        }
        return candidates.firstOrNull()
    }

    private fun setCallAudioRoute(toPc: Boolean, emitState: Boolean = true): String {
        val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val isRinging = lastTelephonyState == TelephonyManager.CALL_STATE_RINGING
        if (!toPc) {
            pendingAudioToPc = false
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    am.clearCommunicationDevice()
                } else {
                    @Suppress("DEPRECATION")
                    am.stopBluetoothSco()
                    @Suppress("DEPRECATION")
                    am.isBluetoothScoOn = false
                }
            }
            callOnPc = false
            if (emitState) {
                sendJson(
                    JSONObject()
                        .put("type", "call_state")
                        .put("state", currentCallStateName())
                        .put("number", lastDialedNumber)
                        .put("muted", callMuted)
                        .put("on_pc", false)
                        .put("ringing", isRinging)
                        .put("reason", "")
                )
            }
            return ""
        }

        if (isRinging) {
            pendingAudioToPc = true
            if (emitState) {
                sendJson(
                    JSONObject()
                        .put("type", "call_state")
                        .put("state", "audio_route_pending")
                        .put("number", lastDialedNumber)
                        .put("muted", callMuted)
                        .put("on_pc", false)
                        .put("ringing", true)
                        .put("reason", "Audio will transfer to PC Bluetooth Hands-Free as soon as the call is answered.")
                )
            }
            return ""
        }

        val pcName = activePc?.name?.ifBlank { "your PC" } ?: "your PC"
        val errMsg = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val btDev = findPcBluetoothCommDevice(am)
            if (btDev == null) {
                "Bluetooth Hands-Free audio to $pcName is not connected. Connect $pcName in phone Bluetooth settings (Calls audio enabled)."
            } else {
                val ok = runCatching { am.setCommunicationDevice(btDev) }.getOrDefault(false)
                if (ok) {
                    callOnPc = true
                    ""
                } else {
                    "Android could not switch call audio to ${btDev.productName}. Check Bluetooth Calls toggle on phone."
                }
            }
        } else {
            val started = runCatching {
                @Suppress("DEPRECATION")
                am.startBluetoothSco()
                @Suppress("DEPRECATION")
                am.isBluetoothScoOn = true
                true
            }.getOrDefault(false)
            if (started) {
                callOnPc = true
                ""
            } else {
                "Could not start Bluetooth SCO audio to $pcName."
            }
        }
        if (errMsg.isNotEmpty()) {
            callOnPc = false
        }
        if (emitState) {
            sendJson(
                JSONObject()
                    .put("type", "call_state")
                    .put("state", if (errMsg.isEmpty()) currentCallStateName() else "audio_route_failed")
                    .put("number", lastDialedNumber)
                    .put("muted", callMuted)
                    .put("on_pc", callOnPc)
                    .put("ringing", isRinging)
                    .put("reason", errMsg)
            )
        }
        return errMsg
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
        resetCallAudioState()
        lastTelephonyState = TelephonyManager.CALL_STATE_IDLE
        sendJson(
            JSONObject()
                .put("type", "call_state")
                .put("state", "ended")
                .put("number", lastDialedNumber)
                .put("muted", false)
                .put("on_pc", false)
                .put("ringing", false)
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
                        sendHelloPacket(force = true)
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
                val (ok, reason) = RustLinkNotificationListener.sendQuickReply(this, id, body)
                sendJson(
                    JSONObject()
                        .put("type", "notification_reply_result")
                        .put("id", id)
                        .put("ok", ok)
                        .put("reason", reason)
                )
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
                val action = obj.optString("action")
                if (action == "seek" && obj.has("position_ms")) {
                    RustLinkNotificationListener.seekMedia(positionMs = obj.optLong("position_ms"), deltaMs = null)
                } else if (action == "seek_rel" && obj.has("delta_ms")) {
                    RustLinkNotificationListener.seekMedia(positionMs = null, deltaMs = obj.optLong("delta_ms"))
                } else {
                    val am = getSystemService(Context.AUDIO_SERVICE) as AudioManager
                    val keyCode = when (action) {
                        "play" -> KeyEvent.KEYCODE_MEDIA_PLAY
                        "pause" -> KeyEvent.KEYCODE_MEDIA_PAUSE
                        "next" -> KeyEvent.KEYCODE_MEDIA_NEXT
                        "previous" -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
                        else -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
                    }
                    am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, keyCode))
                    am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, keyCode))
                    mainHandler.postDelayed({ RustLinkNotificationListener.refreshNowPlayingNow() }, 250L)
                }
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
                RustLinkNotificationListener.syncActiveNotificationsNow()
                val prefs = getSharedPreferences("rustlink_pc_prefs", Context.MODE_PRIVATE)
                if (prefs.getBoolean("camera_backup_enabled", false)) {
                    val wifiOnly = prefs.getBoolean("camera_backup_wifi_only", true)
                    val pc = activePc
                    val ip = activeIp
                    if (pc != null && ip != null) {
                        scope.launch(Dispatchers.IO) {
                            PhoneDataSync.runCameraRollBackup(
                                this@RustLinkSyncService,
                                pc,
                                ip,
                                wifiOnly
                            ) { msg ->
                                sendJson(JSONObject().put("type", "camera_backup_status").put("status", msg))
                            }
                        }
                    }
                }
                postActivityNotification(
                    this,
                    id = 2208,
                    title = "Syncing with PC",
                    body = "Refreshing messages, calls, contacts, photos, and apps",
                    iconRes = R.drawable.ic_share
                )
            }
            "send_notification" -> {
                val text = obj.optString("text").trim()
                if (text.isNotEmpty()) {
                    postPcTextNotification(text)
                }
            }
            "open_permissions" -> {
                val piIntent = Intent(this, MainActivity::class.java).apply {
                    action = MainActivity.ACTION_OPEN_PERMISSIONS
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                }
                postActionNotification(
                    id = 2299,
                    title = "Review RustLink permissions",
                    body = "Your PC asked you to check missing permissions on this phone.",
                    intent = piIntent
                )
            }
            "list_phone_files" -> {
                val reqId = obj.optString("req_id")
                val folder = obj.optString("folder", "downloads")
                scope.launch(Dispatchers.IO) {
                    val (arr, err) = PhoneDataSync.listPhoneFiles(this@RustLinkSyncService, folder)
                    val resp = JSONObject()
                        .put("type", "phone_files_list")
                        .put("req_id", reqId)
                        .put("folder", folder)
                        .put("files", arr)
                    if (!err.isNullOrBlank()) resp.put("error", err)
                    sendJson(resp)
                }
            }
            "pull_phone_file" -> {
                val uriStr = obj.optString("uri")
                val name = obj.optString("name", "phone_file")
                if (uriStr.isNotBlank()) {
                    startResumableUploadInternal(Uri.parse(uriStr), name, TransferKind.FILE)
                }
            }
            "delete_phone_file" -> {
                val uriStr = obj.optString("uri")
                val name = obj.optString("name", "file")
                scope.launch(Dispatchers.IO) {
                    val (ok, reason) = try {
                        val rows = contentResolver.delete(Uri.parse(uriStr), null, null)
                        (rows > 0) to if (rows > 0) "" else "File could not be deleted (may belong to another app)."
                    } catch (se: SecurityException) {
                        false to "Android blocked deletion (requires user confirmation on phone)."
                    } catch (t: Throwable) {
                        false to (t.message ?: "Delete failed")
                    }
                    sendJson(
                        JSONObject()
                            .put("type", "phone_file_delete_result")
                            .put("uri", uriStr)
                            .put("name", name)
                            .put("ok", ok)
                            .put("reason", reason)
                    )
                }
            }
            "take_screenshot" -> {
                val pc = activePc
                val ip = activeIp
                if (pc == null || ip == null) return
                RustLinkAccessibilityService.captureScreenshotPng { png, err ->
                    if (png == null) {
                        val reason = err ?: "Enable RustLink Remote Control in Android Accessibility settings for 1-click screenshots."
                        sendJson(
                            JSONObject()
                                .put("type", "screenshot_error")
                                .put("reason", reason)
                        )
                        postActivityNotification(
                            this@RustLinkSyncService,
                            id = 2309,
                            title = "Screenshot needs Accessibility",
                            body = reason,
                            iconRes = R.drawable.ic_smartphone
                        )
                        return@captureScreenshotPng
                    }
                    val stamp = java.text.SimpleDateFormat("yyyyMMdd_HHmmss", java.util.Locale.US)
                        .format(java.util.Date())
                    val fname = "Screenshot_RustLink_$stamp.png"
                    scope.launch(Dispatchers.IO) {
                        val res = RustLinkClient.uploadBytes(
                            pc,
                            ip,
                            fname,
                            png,
                            mime = "image/png",
                            queryKind = "screenshot"
                        )
                        if (res.isSuccess) {
                            postActivityNotification(
                                this@RustLinkSyncService,
                                id = 2309,
                                title = "Screenshot sent to PC",
                                body = fname,
                                iconRes = R.drawable.ic_check
                            )
                        } else {
                            sendJson(
                                JSONObject()
                                    .put("type", "screenshot_error")
                                    .put("reason", res.exceptionOrNull()?.message ?: "Upload failed")
                            )
                        }
                    }
                }
            }
            "configure_camera_backup" -> {
                val enabled = obj.optBoolean("enabled", false)
                val wifiOnly = obj.optBoolean("wifi_only", true)
                val triggerNow = obj.optBoolean("trigger_now", false)
                val prefs = getSharedPreferences("rustlink_pc_prefs", Context.MODE_PRIVATE)
                prefs.edit()
                    .putBoolean("camera_backup_enabled", enabled)
                    .putBoolean("camera_backup_wifi_only", wifiOnly)
                    .apply()
                if (enabled && triggerNow) {
                    val pc = activePc ?: return
                    val ip = activeIp ?: return
                    scope.launch(Dispatchers.IO) {
                        PhoneDataSync.runCameraRollBackup(
                            this@RustLinkSyncService,
                            pc,
                            ip,
                            wifiOnly
                        ) { msg ->
                            sendJson(
                                JSONObject()
                                    .put("type", "camera_backup_status")
                                    .put("status", msg)
                            )
                        }
                    }
                }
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
            "answer_call" -> {
                registerCallStateListener()
                answerRealCall()
            }
            "set_call_mute" -> {
                setCallMute(obj.optBoolean("muted", false))
            }
            "set_call_audio_route" -> {
                setCallAudioRoute(obj.optBoolean("to_pc", false))
            }
            "end_call" -> {
                endRealCall()
            }
            "start_screen_cast" -> {
                val requestId = obj.optString("request_id")
                if (ScreenCastService.isCasting) {
                    return
                }
                val nowMs = System.currentTimeMillis()
                if (activeCastRequestId == requestId && requestId.isNotEmpty()) {
                    return
                }
                if (requestId.isEmpty() && nowMs - lastCastPromptMs < 2500L) {
                    return
                }
                lastCastPromptMs = nowMs
                activeCastRequestId = requestId
                if (requestId.isNotEmpty()) {
                    canceledCastIds.remove(requestId)
                }
                // Cancel any older pending notification so the user only sees the current request
                getSystemService(NotificationManager::class.java)
                    ?.cancel(work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity.NOTIF_ID_CAST_PROMPT)
                val intent = Intent(this, work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity::class.java)
                    .putExtra(work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity.EXTRA_REQUEST_ID, requestId)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                postActionNotification(
                    id = work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity.NOTIF_ID_CAST_PROMPT,
                    title = "Allow screen cast to PC?",
                    body = "Tap to approve high-FPS encrypted mirroring in RustLink",
                    intent = intent
                )
                if (requestId.isNotEmpty()) {
                    reportCastStatus(requestId, "waiting", "Notification sent to phone — tap to approve.")
                }
            }
            "stop_screen_cast" -> {
                val reqId = obj.optString("request_id")
                val targetCancel = reqId.ifEmpty { activeCastRequestId }
                if (targetCancel.isNotEmpty()) {
                    markCastRequestCanceled(targetCancel)
                }
                if (targetCancel.isEmpty() || targetCancel == activeCastRequestId) {
                    activeCastRequestId = ""
                }
                getSystemService(NotificationManager::class.java)
                    ?.cancel(work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity.NOTIF_ID_CAST_PROMPT)
                sendBroadcast(
                    Intent(work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity.ACTION_CANCEL_PROMPT)
                        .setPackage(packageName)
                        .putExtra(work.mohitpatel.rustlink.ui.ScreenCastPermissionActivity.EXTRA_REQUEST_ID, reqId)
                )
                if (ScreenCastService.isCasting && (reqId.isEmpty() || reqId == ScreenCastService.activeRequestId)) {
                    ScreenCastService.stop(this)
                }
            }
            "remote_input" -> {
                val ok = RustLinkAccessibilityService.dispatchRemoteInput(
                    kind = obj.optString("kind"),
                    x = if (obj.has("x")) obj.optInt("x") else null,
                    y = if (obj.has("y")) obj.optInt("y") else null,
                    x2 = if (obj.has("x2")) obj.optInt("x2") else null,
                    y2 = if (obj.has("y2")) obj.optInt("y2") else null,
                    durationMs = if (obj.has("duration_ms")) obj.optInt("duration_ms") else null,
                    keycode = if (obj.has("keycode")) obj.optInt("keycode") else null,
                    text = if (obj.has("text")) obj.optString("text") else null
                )
                if (!ok && !accessibilityHintShown) {
                    accessibilityHintShown = true
                    postActionNotification(
                        id = 2306,
                        title = "Enable Remote Touch Control",
                        body = "Tap to enable RustLink Remote Control in Accessibility for wireless touch",
                        intent = Intent(android.provider.Settings.ACTION_ACCESSIBILITY_SETTINGS)
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    )
                }
            }
        }
    }

    @Volatile
    private var accessibilityHintShown = false
    @Volatile
    private var lastCastPromptMs = 0L

    private val activeDownloads = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val pausedIds = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val canceledIds = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val savedUploadParams = java.util.concurrent.ConcurrentHashMap<String, Triple<Uri, String, TransferKind>>()
    private val savedDownloadEntries = java.util.concurrent.ConcurrentHashMap<String, PcFileEntry>()
    private val lastTransferNotifMs = java.util.concurrent.ConcurrentHashMap<String, Long>()
    private val lastTransferNotifPct = java.util.concurrent.ConcurrentHashMap<String, Int>()

    private fun transferNotifId(id: String): Int = 3000 + (id.hashCode() and 0x7FFF)

    private fun postTransferProgressNotification(
        id: String,
        filename: String,
        bytesDone: Long,
        totalBytes: Long,
        speedBps: Long,
        outgoing: Boolean,
        paused: Boolean = false,
        statusOverride: String? = null
    ) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val pct = if (totalBytes > 0L) ((bytesDone * 100L) / totalBytes).toInt().coerceIn(0, 100) else 0
        val now = System.currentTimeMillis()
        if (!paused && statusOverride == null && pct in 1..99) {
            val prevMs = lastTransferNotifMs[id] ?: 0L
            val prevPct = lastTransferNotifPct[id] ?: -1
            if (pct == prevPct && (now - prevMs) < 450L) return
            if ((now - prevMs) < 350L) return
        }
        lastTransferNotifMs[id] = now
        lastTransferNotifPct[id] = pct

        val nm = getSystemService(NotificationManager::class.java) ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val ch = NotificationChannel(
                TRANSFER_CHANNEL_ID,
                "RustLink File Transfers",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Live progress bars for file uploads and downloads"
                setShowBadge(false)
            }
            nm.createNotificationChannel(ch)
        }

        val notifId = transferNotifId(id)
        val openPi = PendingIntent.getActivity(
            this,
            notifId,
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val toggleAction = if (paused) ACTION_TRANSFER_RESUME else ACTION_TRANSFER_PAUSE
        val toggleLabel = if (paused) "Resume" else "Pause"
        val togglePi = PendingIntent.getService(
            this,
            notifId + 1,
            Intent(this, RustLinkSyncService::class.java).apply {
                action = toggleAction
                putExtra(EXTRA_TRANSFER_ID, id)
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val cancelPi = PendingIntent.getService(
            this,
            notifId + 2,
            Intent(this, RustLinkSyncService::class.java).apply {
                action = ACTION_TRANSFER_CANCEL
                putExtra(EXTRA_TRANSFER_ID, id)
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )

        val title = when {
            paused && outgoing -> "Upload paused • $pct%"
            paused -> "Download paused • $pct%"
            outgoing && totalBytes > 0L -> "Sending to PC • $pct%"
            outgoing -> "Sending to PC…"
            totalBytes > 0L -> "Receiving from PC • $pct%"
            else -> "Receiving from PC…"
        }
        val speedPart = if (!paused && speedBps > 0L) " • ${AppUtils.formatBytes(speedBps)}/s" else ""
        val sizePart = if (totalBytes > 0L) {
            " • ${AppUtils.formatBytes(bytesDone)} / ${AppUtils.formatBytes(totalBytes)}"
        } else {
            ""
        }
        val body = statusOverride?.let { "$filename • $it$sizePart" } ?: "$filename$sizePart$speedPart"
        val iconRes = when {
            paused -> R.drawable.ic_file
            outgoing -> android.R.drawable.stat_sys_upload
            else -> android.R.drawable.stat_sys_download
        }
        val notif = NotificationCompat.Builder(this, TRANSFER_CHANNEL_ID)
            .setSmallIcon(iconRes)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setProgress(100, pct, totalBytes <= 0L && !paused)
            .setOngoing(!paused)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setContentIntent(openPi)
            .addAction(0, toggleLabel, togglePi)
            .addAction(0, "Cancel", cancelPi)
            .build()
        nm.notify(notifId, notif)
    }

    private fun clearTransferNotification(id: String) {
        lastTransferNotifMs.remove(id)
        lastTransferNotifPct.remove(id)
        getSystemService(NotificationManager::class.java)?.cancel(transferNotifId(id))
    }

    private fun startResumableUploadInternal(uri: Uri, displayName: String, kind: TransferKind, existingId: String? = null): Boolean {
        val pc = activePc ?: return false
        val ip = activeIp ?: return false
        val id = existingId ?: java.util.UUID.randomUUID().toString().replace("-", "")
        pausedIds.remove(id)
        canceledIds.remove(id)
        savedUploadParams[id] = Triple(uri, displayName, kind)
        // Persist URI grant (if provider supports it) + queue metadata so paused uploads survive app restarts.
        runCatching {
            contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        val persistTotal = runCatching {
            contentResolver.openAssetFileDescriptor(uri, "r")?.use { it.length } ?: 0L
        }.getOrDefault(0L).coerceAtLeast(0L)
        (application as RustLinkApp).store.upsertPendingUpload(
            work.mohitpatel.rustlink.security.SecureStore.PendingUpload(
                id = id,
                uriString = uri.toString(),
                filename = displayName,
                kind = kind,
                totalBytes = persistTotal,
                createdMs = System.currentTimeMillis()
            )
        )
        updateActiveTransfer(
            work.mohitpatel.rustlink.net.ActiveTransferState(
                id = id,
                filename = displayName,
                totalBytes = 0L,
                bytesDone = 0L,
                speedBps = 0L,
                outgoing = true,
                paused = false,
                status = "Starting…"
            )
        )
        postTransferProgressNotification(
            id = id,
            filename = displayName,
            bytesDone = 0L,
            totalBytes = 0L,
            speedBps = 0L,
            outgoing = true,
            statusOverride = "Starting…"
        )
        scope.launch {
            val store = (application as RustLinkApp).store
            val res = RustLinkClient.uploadUriResumable(
                pc = pc,
                activeIp = ip,
                resolver = contentResolver,
                uri = uri,
                displayName = displayName,
                transferId = id,
                isPaused = { pausedIds.contains(id) },
                isCanceled = { canceledIds.contains(id) },
                onProgress = { done, total, speed ->
                    val pct = if (total > 0L) ((done * 100L) / total).toInt().coerceIn(0, 100) else 0
                    updateActiveTransfer(
                        work.mohitpatel.rustlink.net.ActiveTransferState(
                            id = id,
                            filename = displayName,
                            totalBytes = total,
                            bytesDone = done,
                            speedBps = speed,
                            outgoing = true,
                            paused = false,
                            status = "$pct%"
                        )
                    )
                    postTransferProgressNotification(
                        id = id,
                        filename = displayName,
                        bytesDone = done,
                        totalBytes = total,
                        speedBps = speed,
                        outgoing = true
                    )
                }
            )
            res.onSuccess { up ->
                savedUploadParams.remove(id)
                store.removePendingUpload(id)
                removeActiveTransfer(id)
                clearTransferNotification(id)
                store.addTransfer(
                    TransferRecord(
                        id = id,
                        filename = up.filename,
                        sizeBytes = up.bytes,
                        outgoing = true,
                        kind = kind,
                        sha256 = up.sha256,
                        status = "Sent to PC",
                        timestampMs = System.currentTimeMillis(),
                        verified = true
                    )
                )
                _transfersTick.update { it + 1 }
                postActivityNotification(
                    context = this@RustLinkSyncService,
                    id = 2206,
                    title = "Sent to PC",
                    body = "${up.filename} • ${AppUtils.formatBytes(up.bytes)} (SHA-256 verified)",
                    iconRes = R.drawable.ic_check
                )
            }.onFailure { err ->
                val cur = _activeTransfers.value.find { it.id == id }
                when (err) {
                    is work.mohitpatel.rustlink.net.TransferPausedException -> {
                        markActiveTransferPaused(id, true)
                        postTransferProgressNotification(
                            id = id,
                            filename = displayName,
                            bytesDone = cur?.bytesDone ?: 0L,
                            totalBytes = cur?.totalBytes ?: 0L,
                            speedBps = 0L,
                            outgoing = true,
                            paused = true,
                            statusOverride = "Paused"
                        )
                    }
                    is work.mohitpatel.rustlink.net.TransferCanceledException -> {
                        savedUploadParams.remove(id)
                        store.removePendingUpload(id)
                        removeActiveTransfer(id)
                        clearTransferNotification(id)
                    }
                    else -> {
                        markActiveTransferPaused(id, true, "Error — tap Resume")
                        postTransferProgressNotification(
                            id = id,
                            filename = displayName,
                            bytesDone = cur?.bytesDone ?: 0L,
                            totalBytes = cur?.totalBytes ?: 0L,
                            speedBps = 0L,
                            outgoing = true,
                            paused = true,
                            statusOverride = err.message ?: "Connection interrupted"
                        )
                    }
                }
            }
        }
        return true
    }

    private fun downloadFromPc(pc: PairedPc, ip: String, entry: PcFileEntry) {
        if (!activeDownloads.add(entry.id)) return
        pausedIds.remove(entry.id)
        canceledIds.remove(entry.id)
        savedDownloadEntries[entry.id] = entry
        updateActiveTransfer(
            work.mohitpatel.rustlink.net.ActiveTransferState(
                id = entry.id,
                filename = entry.filename,
                totalBytes = entry.sizeBytes,
                bytesDone = 0L,
                speedBps = 0L,
                outgoing = false,
                paused = false,
                status = "Downloading…"
            )
        )
        postTransferProgressNotification(
            id = entry.id,
            filename = entry.filename,
            bytesDone = 0L,
            totalBytes = entry.sizeBytes,
            speedBps = 0L,
            outgoing = false,
            statusOverride = "Starting…"
        )
        scope.launch {
            try {
                val store = (application as RustLinkApp).store
                val ext = entry.filename.substringAfterLast('.', "").lowercase()
                val kind = if (ext in setOf("png", "jpg", "jpeg", "webp", "gif", "bmp")) TransferKind.PHOTO else TransferKind.FILE
                RustLinkClient.downloadFileResumable(
                    context = this@RustLinkSyncService,
                    pc = pc,
                    activeIp = ip,
                    entry = entry,
                    isPaused = { pausedIds.contains(entry.id) },
                    isCanceled = { canceledIds.contains(entry.id) },
                    onProgress = { done, total, speed ->
                        val pct = if (total > 0L) ((done * 100L) / total).toInt().coerceIn(0, 100) else 0
                        updateActiveTransfer(
                            work.mohitpatel.rustlink.net.ActiveTransferState(
                                id = entry.id,
                                filename = entry.filename,
                                totalBytes = total,
                                bytesDone = done,
                                speedBps = speed,
                                outgoing = false,
                                paused = false,
                                status = "$pct%"
                            )
                        )
                        postTransferProgressNotification(
                            id = entry.id,
                            filename = entry.filename,
                            bytesDone = done,
                            totalBytes = total,
                            speedBps = speed,
                            outgoing = false
                        )
                    }
                )
                    .onSuccess { res ->
                        savedDownloadEntries.remove(entry.id)
                        removeActiveTransfer(entry.id)
                        clearTransferNotification(entry.id)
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
                        val cur = _activeTransfers.value.find { it.id == entry.id }
                        when (err) {
                            is work.mohitpatel.rustlink.net.TransferPausedException -> {
                                markActiveTransferPaused(entry.id, true)
                                postTransferProgressNotification(
                                    id = entry.id,
                                    filename = entry.filename,
                                    bytesDone = cur?.bytesDone ?: 0L,
                                    totalBytes = cur?.totalBytes ?: entry.sizeBytes,
                                    speedBps = 0L,
                                    outgoing = false,
                                    paused = true,
                                    statusOverride = "Paused"
                                )
                            }
                            is work.mohitpatel.rustlink.net.TransferCanceledException -> {
                                savedDownloadEntries.remove(entry.id)
                                removeActiveTransfer(entry.id)
                                clearTransferNotification(entry.id)
                            }
                            else -> {
                                markActiveTransferPaused(entry.id, true, "Paused — tap Resume")
                                postTransferProgressNotification(
                                    id = entry.id,
                                    filename = entry.filename,
                                    bytesDone = cur?.bytesDone ?: 0L,
                                    totalBytes = cur?.totalBytes ?: entry.sizeBytes,
                                    speedBps = 0L,
                                    outgoing = false,
                                    paused = true,
                                    statusOverride = err.message ?: "Paused — tap Resume"
                                )
                            }
                        }
                    }
            } finally {
                activeDownloads.remove(entry.id)
            }
        }
    }

    private fun updateActiveTransfer(item: work.mohitpatel.rustlink.net.ActiveTransferState) {
        _activeTransfers.update { list ->
            val idx = list.indexOfFirst { it.id == item.id }
            if (idx >= 0) list.toMutableList().apply { set(idx, item) }
            else listOf(item) + list
        }
    }

    private fun markActiveTransferPaused(id: String, paused: Boolean, label: String = "Paused") {
        _activeTransfers.update { list ->
            list.map {
                if (it.id == id) it.copy(paused = paused, speedBps = 0L, status = label) else it
            }
        }
    }

    private fun removeActiveTransfer(id: String) {
        _activeTransfers.update { list -> list.filterNot { it.id == id } }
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

    private fun buildHelloPacket(): JSONObject {
        fun granted(perm: String): Boolean =
            ContextCompat.checkSelfPermission(this, perm) == PackageManager.PERMISSION_GRANTED
        val btState = EndpointProber.bluetoothState(this, activePc?.btMac)
        val mediaPerm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_IMAGES
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }
        val perms = JSONObject()
            .put("nearby_devices", if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) granted(Manifest.permission.BLUETOOTH_CONNECT) else true)
            .put("notifications_post", if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) granted(Manifest.permission.POST_NOTIFICATIONS) else true)
            .put("notification_listener", AppUtils.isNotificationListenerGranted(this))
            .put("sms_read", granted(Manifest.permission.READ_SMS))
            .put("contacts_read", granted(Manifest.permission.READ_CONTACTS))
            .put("call_log_read", granted(Manifest.permission.READ_CALL_LOG))
            .put("phone_state", granted(Manifest.permission.READ_PHONE_STATE))
            .put("answer_calls", granted(Manifest.permission.ANSWER_PHONE_CALLS))
            .put("photos_read", granted(mediaPerm))
            .put("camera", granted(Manifest.permission.CAMERA))
            .put("accessibility", RustLinkAccessibilityService.isConnected())
            .put("battery_unrestricted", AppUtils.isBatteryUnrestricted(this))
        return JSONObject()
            .put("type", "hello")
            .put("app_version", work.mohitpatel.rustlink.BuildConfig.VERSION_NAME)
            .put("android_sdk", Build.VERSION.SDK_INT)
            .put("bluetooth_state", btState)
            .put("permissions", perms)
    }

    private fun sendHelloPacket(force: Boolean = false) {
        if (!_state.value.connected) return
        val pkt = buildHelloPacket()
        val raw = pkt.toString()
        if (!force && raw == lastSentHelloJson) return
        if (sendJson(pkt)) {
            lastSentHelloJson = raw
        }
    }

    private fun sendStatusUpdate(batteryPct: Int, charging: Boolean) {
        val btState = EndpointProber.bluetoothState(this, activePc?.btMac)
        sendJson(
            JSONObject()
                .put("type", "status")
                .put("battery_percent", batteryPct)
                .put("charging", charging)
                .put("wifi_connected", AppUtils.isWifiConnected(this))
                .put("bluetooth_ready", btState == "ready")
                .put("bluetooth_state", btState)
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

    private fun postPcTextNotification(text: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val nm = getSystemService(NotificationManager::class.java) ?: return
        val chId = "rustlink_pc_text"
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val ch = NotificationChannel(
                chId,
                "Text from PC",
                NotificationManager.IMPORTANCE_HIGH
            ).apply {
                description = "Messages and text sent from RustLink on your PC"
            }
            nm.createNotificationChannel(ch)
        }
        val tapIntent = Intent(this, MainActivity::class.java).apply {
            action = MainActivity.ACTION_COPY_PC_TEXT
            putExtra(MainActivity.EXTRA_COPY_TEXT, text)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        val notifId = (System.currentTimeMillis() % 100_000L).toInt() + 5000
        val pi = PendingIntent.getActivity(
            this,
            notifId,
            tapIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val n = NotificationCompat.Builder(this, chId)
            .setSmallIcon(R.drawable.ic_clipboard)
            .setContentTitle("Text from PC")
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(pi)
            .build()
        nm.notify(notifId, n)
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
        private const val TRANSFER_CHANNEL_ID = "rustlink_transfers"
        private const val NOTIF_ID = 1001
        const val ACTION_RECONNECT = "work.mohitpatel.rustlink.RECONNECT"
        const val ACTION_SYNC_NOW = "work.mohitpatel.rustlink.SYNC_NOW"
        const val ACTION_STOP = "work.mohitpatel.rustlink.STOP"
        const val ACTION_TRANSFER_PAUSE = "work.mohitpatel.rustlink.TRANSFER_PAUSE"
        const val ACTION_TRANSFER_RESUME = "work.mohitpatel.rustlink.TRANSFER_RESUME"
        const val ACTION_TRANSFER_CANCEL = "work.mohitpatel.rustlink.TRANSFER_CANCEL"
        const val EXTRA_TRANSFER_ID = "transfer_id"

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

        private val _activeTransfers = MutableStateFlow<List<work.mohitpatel.rustlink.net.ActiveTransferState>>(emptyList())
        val activeTransfers: StateFlow<List<work.mohitpatel.rustlink.net.ActiveTransferState>> = _activeTransfers.asStateFlow()

        fun startResumableUpload(uri: Uri, displayName: String, kind: TransferKind): Boolean =
            instance?.startResumableUploadInternal(uri, displayName, kind) ?: false

        fun pauseTransfer(id: String) {
            instance?.pausedIds?.add(id)
        }

        fun resumeTransfer(id: String) {
            val svc = instance ?: return
            val pc = svc.activePc ?: return
            val ip = svc.activeIp ?: return
            svc.pausedIds.remove(id)
            svc.savedUploadParams[id]?.let { (uri, name, kind) ->
                svc.startResumableUploadInternal(uri, name, kind, existingId = id)
                return
            }
            svc.savedDownloadEntries[id]?.let { entry ->
                svc.downloadFromPc(pc, ip, entry)
            }
        }

        fun cancelTransfer(id: String) {
            val svc = instance ?: return
            svc.canceledIds.add(id)
            svc.pausedIds.remove(id)
            svc.savedUploadParams.remove(id)
            svc.savedDownloadEntries.remove(id)
            (svc.application as RustLinkApp).store.removePendingUpload(id)
            svc.removeActiveTransfer(id)
            svc.clearTransferNotification(id)
            val pc = svc.activePc
            val ip = svc.activeIp
            if (pc != null && ip != null) {
                svc.scope.launch {
                    RustLinkClient.cancelResumableUpload(pc, ip, id)
                }
            }
        }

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

        fun notifyHelloUpdated() {
            val svc = instance ?: return
            if (!_state.value.connected) return
            svc.sendHelloPacket(force = false)
        }

        fun currentTarget(): Pair<PairedPc, String>? = instance?.getCurrentTarget()

        private val canceledCastIds: MutableSet<String> = java.util.Collections.synchronizedSet(LinkedHashSet())
        @Volatile
        private var activeCastRequestId: String = ""

        fun markCastRequestCanceled(requestId: String) {
            if (requestId.isEmpty()) return
            synchronized(canceledCastIds) {
                canceledCastIds.add(requestId)
                while (canceledCastIds.size > 64) {
                    val it = canceledCastIds.iterator()
                    if (it.hasNext()) {
                        it.next()
                        it.remove()
                    } else break
                }
            }
        }

        fun isCastRequestCanceled(requestId: String): Boolean =
            requestId.isNotEmpty() && canceledCastIds.contains(requestId)

        fun reportCastStatus(requestId: String, status: String, reason: String) {
            if (requestId.isEmpty()) return
            instance?.sendJson(
                JSONObject()
                    .put("type", "cast_status")
                    .put("request_id", requestId)
                    .put("status", status)
                    .put("reason", reason)
            )
        }

        fun notifyTransfersUpdated() {
            _transfersTick.update { it + 1 }
        }

        fun updateNowPlaying(title: String, sub: String, playing: Boolean) {
            _state.update {
                it.copy(
                    nowPlayingTitle = title,
                    nowPlayingSub = sub,
                    nowPlayingPlaying = playing
                )
            }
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

        fun uploadBytesToPc(filename: String, bytes: ByteArray, mime: String): Boolean {
            val svc = instance ?: return false
            val pc = svc.activePc ?: return false
            val ip = svc.activeIp ?: return false
            return kotlinx.coroutines.runBlocking(Dispatchers.IO) {
                RustLinkClient.uploadBytes(pc, ip, filename, bytes, mime).isSuccess
            }
        }
    }
}

package work.mohitpatel.rustlink.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.TextUtils
import android.view.Gravity
import android.view.LayoutInflater
import android.view.View
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.lifecycleScope
import work.mohitpatel.rustlink.BuildConfig
import work.mohitpatel.rustlink.R
import work.mohitpatel.rustlink.RustLinkApp
import work.mohitpatel.rustlink.databinding.ActivityMainBinding
import work.mohitpatel.rustlink.model.ConnectionUiState
import work.mohitpatel.rustlink.model.EndpointKind
import work.mohitpatel.rustlink.model.MobileSettings
import work.mohitpatel.rustlink.model.NetworkEndpoint
import work.mohitpatel.rustlink.model.PairedPc
import work.mohitpatel.rustlink.model.PairingPayload
import work.mohitpatel.rustlink.model.ThemeMode
import work.mohitpatel.rustlink.model.TransferKind
import work.mohitpatel.rustlink.model.TransferRecord
import work.mohitpatel.rustlink.net.BtDiscoveryResult
import work.mohitpatel.rustlink.net.EndpointProber
import work.mohitpatel.rustlink.net.RustLinkClient
import work.mohitpatel.rustlink.security.SecureStore
import work.mohitpatel.rustlink.service.RustLinkSyncService
import work.mohitpatel.rustlink.util.AppUtils
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.util.UUID

class MainActivity : AppCompatActivity() {
    private lateinit var b: ActivityMainBinding
    private lateinit var store: SecureStore
    private var settings = MobileSettings()
    private var qrScanner: QrScannerController? = null
    private var pendingInstallApk: java.io.File? = null
    private var lastRenderedClipMs = -1L

    private enum class Screen { DEVICES, SHARE, PERMISSIONS, QR, SETTINGS }
    private var activeScreen = Screen.DEVICES

    private val unknownSourcesLauncher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        val pending = pendingInstallApk
        if (pending != null && pending.exists()) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || packageManager.canRequestPackageInstalls()) {
                pendingInstallApk = null
                launchApkInstaller(pending)
            } else {
                toast("Allow \"Install unknown apps\" for RustLink to apply the update")
            }
        }
    }

    private val pickFileLauncher = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) uploadSelectedUri(uri, TransferKind.FILE)
    }

    private val pickPhotoLauncher = registerForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) uploadSelectedUri(uri, TransferKind.PHOTO)
    }

    private val pickQrImageLauncher = registerForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) {
            b.txtQrStatusPill.text = "Scanning image…"
            QrScannerController.decodeQrFromUri(this, uri) { decoded, err ->
                runOnUiThread {
                    if (decoded != null) {
                        b.txtQrStatusPill.text = "QR decoded"
                        handleScannedPayload(decoded)
                    } else {
                        b.txtQrStatusPill.text = "Scanner ready"
                        toast(err ?: "No QR code found in that image")
                    }
                }
            }
        }
    }

    private val camPermLauncher = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) startCameraScanner() else toast("Camera permission denied — paste URL or scan QR image instead")
    }

    private val notifPermLauncher = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        refreshPermissionBadges()
    }

    private val multiPermLauncher = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        refreshPermissionBadges()
        RustLinkSyncService.requestSyncNow()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        b = ActivityMainBinding.inflate(layoutInflater)
        setContentView(b.root)
        // Proper Android 15 edge-to-edge safe-area insets for status & gesture bars
        ViewCompat.setOnApplyWindowInsetsListener(b.rootContainer) { v, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.ime())
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        val isNight = (resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
        WindowInsetsControllerCompat(window, b.root).apply {
            isAppearanceLightStatusBars = !isNight
            isAppearanceLightNavigationBars = !isNight
        }
        store = (application as RustLinkApp).store
        settings = store.loadSettings()

        b.txtDeviceModel.text = Build.MODEL
        b.txtAppVersion.text = "RustLink Android ${BuildConfig.VERSION_NAME} (code ${BuildConfig.VERSION_CODE})"
        bindHeaderAndNav()
        bindDevicesPanel()
        bindSharePanel()
        bindPermissionsPanel()
        bindQrPanel()
        bindSettingsPanel()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notifPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }

        if (store.getActivePc() != null) {
            RustLinkSyncService.start(this)
        }

        observeSyncState()
        refreshPairedPcsList()
        refreshTransfersList()
        refreshClipboardHistory()
        refreshPermissionBadges()
        handleIncomingIntent(intent)
        showScreen(Screen.DEVICES)
        checkAppUpdate(silentIfCurrent = true)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleIncomingIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        work.mohitpatel.rustlink.service.UpdateInstallReceiver.hostActivityVisible = true
        refreshPermissionBadges()
        val st = RustLinkSyncService.state.value
        if (store.getActivePc() != null && !st.connected && !st.connecting) {
            RustLinkSyncService.start(this)
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            // Brief delay ensures Android 12–16 ClipboardService has registered focus for this window.
            b.root.postDelayed({
                if (!isFinishing && !isDestroyed && hasWindowFocus()) {
                    if (RustLinkSyncService.syncFocusedClipboard(this)) {
                        toast("Phone clipboard synced to PC")
                    }
                }
            }, 150L)
        }
    }

    override fun onPause() {
        work.mohitpatel.rustlink.service.UpdateInstallReceiver.hostActivityVisible = false
        super.onPause()
        stopCameraScanner()
    }

    override fun onDestroy() {
        qrScanner?.release()
        qrScanner = null
        super.onDestroy()
    }

    private fun handleIncomingIntent(intent: Intent?) {
        if (intent == null) return
        when (intent.action) {
            ACTION_COPY_PC_TEXT -> {
                val txt = intent.getStringExtra(EXTRA_COPY_TEXT).orEmpty()
                if (txt.isNotEmpty()) {
                    AppUtils.setClipboardText(this, txt)
                    toast("Copied text from PC")
                }
            }
            ACTION_OPEN_PERMISSIONS -> {
                showScreen(Screen.PERMISSIONS)
            }
            Intent.ACTION_VIEW -> {
                intent.dataString?.let {
                    showScreen(Screen.QR)
                    handleScannedPayload(it)
                }
            }
            Intent.ACTION_SEND -> {
                val uri = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_STREAM)
                }
                val text = intent.getStringExtra(Intent.EXTRA_TEXT)
                showScreen(Screen.SHARE)
                if (uri != null) {
                    val mime = intent.type.orEmpty()
                    uploadSelectedUri(uri, if (mime.startsWith("image/")) TransferKind.PHOTO else TransferKind.FILE)
                } else if (!text.isNullOrBlank()) {
                    if (text.startsWith("http://") || text.startsWith("https://")) {
                        if (RustLinkSyncService.shareUrl(text)) {
                            recordUrlTransfer(text)
                            toast("Shared URL to PC")
                        } else {
                            toast("Connect to a PC first")
                        }
                    } else {
                        val sent = RustLinkSyncService.pushClipboard(this, text, force = true)
                        AppUtils.setClipboardText(this, text)
                        toast(if (sent) "Shared text synced to PC clipboard" else "Saved to shared pool — will sync when connected")
                    }
                }
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                val uris = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
                }.orEmpty()
                showScreen(Screen.SHARE)
                if (uris.isNotEmpty()) {
                    val mime = intent.type.orEmpty()
                    val kind = if (mime.startsWith("image/")) TransferKind.PHOTO else TransferKind.FILE
                    toast("Sharing ${uris.size} item${if (uris.size == 1) "" else "s"} to PC…")
                    for (uri in uris) {
                        uploadSelectedUri(uri, kind)
                    }
                } else {
                    toast("No files found in share request")
                }
            }
        }
    }

    private fun bindHeaderAndNav() {
        b.btnHeaderQr.setOnClickListener { showScreen(Screen.QR) }
        b.btnHeaderSettings.setOnClickListener { showScreen(Screen.SETTINGS) }
        b.navDevices.setOnClickListener { showScreen(Screen.DEVICES) }
        b.navShare.setOnClickListener { showScreen(Screen.SHARE) }
        b.navPermissions.setOnClickListener { showScreen(Screen.PERMISSIONS) }
        b.btnQrBack.setOnClickListener { showScreen(Screen.DEVICES) }
        b.btnSettingsBack.setOnClickListener { showScreen(Screen.DEVICES) }
    }

    private fun showScreen(screen: Screen) {
        if (screen != Screen.QR) stopCameraScanner()
        activeScreen = screen

        b.panelDevices.visibility = if (screen == Screen.DEVICES) View.VISIBLE else View.GONE
        b.panelShare.visibility = if (screen == Screen.SHARE) View.VISIBLE else View.GONE
        b.panelPermissions.visibility = if (screen == Screen.PERMISSIONS) View.VISIBLE else View.GONE
        b.panelQr.visibility = if (screen == Screen.QR) View.VISIBLE else View.GONE
        b.panelSettings.visibility = if (screen == Screen.SETTINGS) View.VISIBLE else View.GONE

        val primary = ContextCompat.getColor(this, R.color.rl_primary)
        val muted = ContextCompat.getColor(this, R.color.rl_text_muted)
        val onPrimary = ContextCompat.getColor(this, R.color.rl_on_primary)

        // Header icons
        val qrActive = screen == Screen.QR
        b.btnHeaderQr.setBackgroundResource(if (qrActive) R.drawable.bg_btn_primary else R.drawable.bg_card)
        b.iconHeaderQr.imageTintList = ColorStateList.valueOf(if (qrActive) onPrimary else muted)

        val setActive = screen == Screen.SETTINGS
        b.btnHeaderSettings.setBackgroundResource(if (setActive) R.drawable.bg_btn_primary else R.drawable.bg_card)
        b.iconHeaderSettings.imageTintList = ColorStateList.valueOf(if (setActive) onPrimary else muted)

        // Bottom nav active pills
        styleTab(b.navDevices, b.navDevicesIcon, b.navDevicesLabel, screen == Screen.DEVICES, primary, muted)
        styleTab(b.navShare, b.navShareIcon, b.navShareLabel, screen == Screen.SHARE, primary, muted)
        styleTab(b.navPermissions, b.navPermissionsIcon, b.navPermissionsLabel, screen == Screen.PERMISSIONS, primary, muted)
    }

    private fun styleTab(wrap: View, icon: ImageView, label: TextView, active: Boolean, primary: Int, muted: Int) {
        wrap.setBackgroundResource(if (active) R.drawable.bg_nav_active else 0)
        icon.imageTintList = ColorStateList.valueOf(if (active) primary else muted)
        label.setTextColor(if (active) primary else muted)
    }

    private fun bindDevicesPanel() {
        b.btnHeroSendFile.setOnClickListener {
            showScreen(Screen.SHARE)
            pickFileLauncher.launch(arrayOf("*/*"))
        }
        b.btnHeroRingPc.setOnClickListener {
            if (RustLinkSyncService.ringPc()) {
                toast("Ringing PC…")
            } else {
                toast("Connect to your PC first")
            }
        }
        b.btnHeroReconnect.setOnClickListener {
            if (store.getActivePc() != null) {
                RustLinkSyncService.start(this, reconnect = true)
                toast("Refreshing connection…")
            } else {
                showScreen(Screen.QR)
            }
        }

        b.tileClipboard.setOnClickListener {
            settings = settings.copy(clipboardSync = !settings.clipboardSync)
            store.saveSettings(settings)
            updateClipboardTile()
        }
        updateClipboardTile()

        b.tileHotspot.setOnClickListener { AppUtils.openHotspotSettings(this) }

        b.tileRemoteInput.setOnClickListener {
            val input = EditText(this).apply {
                hint = "Type message to send to PC"
                setPadding(40, 32, 40, 32)
            }
            AlertDialog.Builder(this)
                .setTitle("Send message to PC")
                .setView(input)
                .setPositiveButton("Send") { _, _ ->
                    val body = input.text.toString().trim()
                    if (body.isNotEmpty()) {
                        val ok = RustLinkSyncService.sendEvent(
                            JSONObject()
                                .put("type", "message")
                                .put("sender", Build.MODEL)
                                .put("body", body)
                        )
                        toast(if (ok) "Sent encrypted message" else "Not connected to PC")
                    }
                }
                .setNegativeButton("Cancel", null)
                .show()
        }

        b.tileNowPlaying.setOnClickListener {
            val np = work.mohitpatel.rustlink.sync.PhoneDataSync.queryNowPlaying(this)
            if (np != null) {
                val ok = RustLinkSyncService.sendEvent(np)
                toast(if (ok) "Synced now playing to PC" else "Not connected to PC")
            } else {
                RustLinkSyncService.requestSyncNow()
                toast("No active media session — grant Notification Access if music is playing")
            }
        }

        val pcControls = listOf(
            b.btnPcPrev to "media_prev",
            b.btnPcPlayPause to "media_play_pause",
            b.btnPcNext to "media_next",
            b.btnPcVolDown to "vol_down",
            b.btnPcMute to "vol_mute",
            b.btnPcVolUp to "vol_up",
            b.btnPcSlidePrev to "slide_prev",
            b.btnPcSlideNext to "slide_next"
        )
        for ((view, action) in pcControls) {
            view.setOnClickListener {
                if (!RustLinkSyncService.sendPcControl(action)) {
                    toast("Connect to your PC first")
                }
            }
        }
        b.btnPcLock.setOnClickListener {
            if (RustLinkSyncService.sendPcControl("lock_pc")) {
                toast("Sent Lock PC command")
            } else {
                toast("Connect to your PC first")
            }
        }
        b.btnPcSleep.setOnClickListener {
            AlertDialog.Builder(this)
                .setTitle("Sleep PC?")
                .setMessage("Put your connected Windows PC to sleep now?")
                .setPositiveButton("Sleep") { _, _ ->
                    if (RustLinkSyncService.sendPcControl("sleep_pc")) {
                        toast("Sent Sleep PC command")
                    } else {
                        toast("Connect to your PC first")
                    }
                }
                .setNegativeButton("Cancel", null)
                .show()
        }
    }

    private fun updateClipboardTile() {
        val on = settings.clipboardSync
        b.tileClipboard.setBackgroundResource(if (on) R.drawable.bg_card_active else R.drawable.bg_card)
        b.txtTileClipboardState.text = if (on) "On" else "Off"
        val col = ContextCompat.getColor(this, if (on) R.color.rl_primary else R.color.rl_text_muted)
        b.txtTileClipboardState.setTextColor(col)
        b.iconTileClipboard.imageTintList = ColorStateList.valueOf(col)
        if (b.swClipAutoSync.isChecked != on) {
            b.swClipAutoSync.isChecked = on
        }
    }

    private fun bindSharePanel() {
        b.swClipAutoSync.isChecked = settings.clipboardSync
        b.swClipAutoSync.setOnCheckedChangeListener { _, checked ->
            if (settings.clipboardSync != checked) {
                settings = settings.copy(clipboardSync = checked)
                store.saveSettings(settings)
                updateClipboardTile()
                if (checked) {
                    val synced = RustLinkSyncService.syncFocusedClipboard(this)
                    toast(if (synced) "Auto-sync enabled • clipboard pushed to PC" else "Clipboard auto-sync enabled")
                } else {
                    toast("Clipboard auto-sync paused")
                }
            }
        }
        b.btnCopyClip.setOnClickListener {
            val txt = RustLinkSyncService.state.value.lastClipboard
            if (txt.isEmpty()) {
                toast("Shared clipboard is empty")
                return@setOnClickListener
            }
            RustLinkSyncService.markClipboardKnown(txt)
            AppUtils.setClipboardText(this, txt)
            b.txtCopyClip.text = "Copied"
            b.txtCopyClip.postDelayed({ b.txtCopyClip.text = "Copy text" }, 1400)
        }
        b.btnPushClip.setOnClickListener {
            val clip = AppUtils.getClipboardText(this)
            if (clip.isBlank()) {
                toast("Phone clipboard is empty")
                return@setOnClickListener
            }
            val clipTs = AppUtils.getClipboardTimestamp(this)
            val ok = RustLinkSyncService.pushClipboard(this, clip, tsMs = clipTs, force = true)
            b.txtPushClip.text = if (ok) "Pushed!" else "Queued"
            toast(if (ok) "Pushed phone clipboard to PC" else "Saved to shared pool — will push when connected")
            b.txtPushClip.postDelayed({ b.txtPushClip.text = "Push mine" }, 1400)
        }
        b.btnSendFile.setOnClickListener { pickFileLauncher.launch(arrayOf("*/*")) }
        b.btnSendPhoto.setOnClickListener { pickPhotoLauncher.launch("image/*") }
        b.btnScanDoc.setOnClickListener {
            startActivity(Intent(this, ScannerActivity::class.java))
        }
        b.btnSendUrl.setOnClickListener {
            val input = EditText(this).apply {
                hint = "https://example.com"
                setText(AppUtils.getClipboardText(this@MainActivity).takeIf { it.startsWith("http") }.orEmpty())
                setPadding(40, 32, 40, 32)
            }
            AlertDialog.Builder(this)
                .setTitle("Share Web URL to PC")
                .setView(input)
                .setPositiveButton("Send") { _, _ ->
                    val url = input.text.toString().trim()
                    if (url.startsWith("http://") || url.startsWith("https://")) {
                        if (RustLinkSyncService.shareUrl(url)) {
                            recordUrlTransfer(url)
                            toast("URL sent to PC")
                        } else {
                            toast("Connect to a PC first")
                        }
                    } else {
                        toast("Enter a valid http/https URL")
                    }
                }
                .setNegativeButton("Cancel", null)
                .show()
        }
    }

    private fun bindPermissionsPanel() {
        b.swNotifMirror.isChecked = settings.notificationMirror
        b.swMessages.isChecked = settings.messagesMms
        b.swCalls.isChecked = settings.callsBluetooth
        b.swPhotos.isChecked = settings.cameraRollPhotos
        b.swApps.isChecked = settings.appStreaming

        b.swNotifMirror.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(notificationMirror = checked)
            store.saveSettings(settings)
            if (checked && !AppUtils.isNotificationListenerGranted(this)) {
                AppUtils.openNotificationListenerSettings(this)
            }
            refreshPermissionBadges()
        }
        b.swMessages.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(messagesMms = checked); store.saveSettings(settings)
            if (checked) {
                multiPermLauncher.launch(arrayOf(
                    Manifest.permission.READ_SMS,
                    Manifest.permission.SEND_SMS,
                    Manifest.permission.READ_CONTACTS
                ))
            }
        }
        b.swCalls.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(callsBluetooth = checked); store.saveSettings(settings)
            if (checked) {
                multiPermLauncher.launch(arrayOf(
                    Manifest.permission.READ_CALL_LOG,
                    Manifest.permission.READ_PHONE_STATE,
                    Manifest.permission.CALL_PHONE,
                    Manifest.permission.ANSWER_PHONE_CALLS,
                    Manifest.permission.READ_CONTACTS
                ))
            }
        }
        b.swPhotos.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(cameraRollPhotos = checked); store.saveSettings(settings)
            if (checked) {
                val p = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    Manifest.permission.READ_MEDIA_IMAGES
                } else {
                    Manifest.permission.READ_EXTERNAL_STORAGE
                }
                multiPermLauncher.launch(arrayOf(p))
            }
        }
        b.swApps.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(appStreaming = checked); store.saveSettings(settings)
            if (checked) RustLinkSyncService.requestSyncNow()
        }
        b.rowBatteryOpt.setOnClickListener {
            if (!AppUtils.isBatteryUnrestricted(this)) {
                AppUtils.requestIgnoreBatteryOptimizations(this)
            } else {
                toast("Battery optimization already disabled")
            }
        }
        b.rowOpenAppSettings.setOnClickListener {
            AppUtils.openAppDetailsSettings(this)
        }
        b.btnGrantAllPerms.setOnClickListener {
            val missingRuntime = buildPermissionItems()
                .filter { !it.granted && it.runtimePermission != null }
                .mapNotNull { it.runtimePermission }
                .distinct()
            if (missingRuntime.isNotEmpty()) {
                multiPermLauncher.launch(missingRuntime.toTypedArray())
            } else {
                val nextSpecial = buildPermissionItems().firstOrNull { !it.granted }
                if (nextSpecial != null) {
                    toast("Enable ${nextSpecial.title}")
                    nextSpecial.onRequest()
                } else {
                    toast("All permissions are granted!")
                }
            }
        }
    }

    private data class PermissionEntry(
        val iconRes: Int,
        val title: String,
        val description: String,
        val granted: Boolean,
        val runtimePermission: String? = null,
        val onRequest: () -> Unit
    )

    private fun hasPerm(perm: String): Boolean =
        ContextCompat.checkSelfPermission(this, perm) == PackageManager.PERMISSION_GRANTED

    private fun buildPermissionItems(): List<PermissionEntry> {
        val list = mutableListOf<PermissionEntry>()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            list.add(
                PermissionEntry(
                    iconRes = R.drawable.ic_bell,
                    title = "Post notifications",
                    description = "Alerts, received files, and tap-to-call prompts",
                    granted = hasPerm(Manifest.permission.POST_NOTIFICATIONS),
                    runtimePermission = Manifest.permission.POST_NOTIFICATIONS,
                    onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS)) }
                )
            )
        }
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_bell,
                title = "Notification access",
                description = "Mirror phone notifications & PC quick-reply",
                granted = AppUtils.isNotificationListenerGranted(this),
                onRequest = { AppUtils.openNotificationListenerSettings(this) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_shield,
                title = "Do Not Disturb control",
                description = "Sync DND & ringer mode toggles from PC",
                granted = AppUtils.isDndPolicyGranted(this),
                onRequest = { AppUtils.openDndPolicySettings(this) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_chat,
                title = "Read SMS",
                description = "Sync messages & restore Android 15 redacted alerts",
                granted = hasPerm(Manifest.permission.READ_SMS),
                runtimePermission = Manifest.permission.READ_SMS,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.READ_SMS)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_send,
                title = "Send SMS",
                description = "Send and reply to text messages from PC",
                granted = hasPerm(Manifest.permission.SEND_SMS),
                runtimePermission = Manifest.permission.SEND_SMS,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.SEND_SMS)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_smartphone,
                title = "Contacts",
                description = "Resolve sender and caller names",
                granted = hasPerm(Manifest.permission.READ_CONTACTS),
                runtimePermission = Manifest.permission.READ_CONTACTS,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.READ_CONTACTS)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_call,
                title = "Call log",
                description = "Sync recent incoming, outgoing, and missed calls",
                granted = hasPerm(Manifest.permission.READ_CALL_LOG),
                runtimePermission = Manifest.permission.READ_CALL_LOG,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.READ_CALL_LOG)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_call,
                title = "Phone state",
                description = "Detect live incoming and active calls",
                granted = hasPerm(Manifest.permission.READ_PHONE_STATE),
                runtimePermission = Manifest.permission.READ_PHONE_STATE,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.READ_PHONE_STATE)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_call,
                title = "Make phone calls",
                description = "Start real phone calls directly from PC",
                granted = hasPerm(Manifest.permission.CALL_PHONE),
                runtimePermission = Manifest.permission.CALL_PHONE,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.CALL_PHONE)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_call,
                title = "Answer / end calls",
                description = "Hang up or answer calls from PC",
                granted = hasPerm(Manifest.permission.ANSWER_PHONE_CALLS),
                runtimePermission = Manifest.permission.ANSWER_PHONE_CALLS,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.ANSWER_PHONE_CALLS)) }
            )
        )
        val mediaPerm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_IMAGES
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_photo,
                title = "Photos & media",
                description = "Sync recent camera roll photos to PC",
                granted = hasPerm(mediaPerm),
                runtimePermission = mediaPerm,
                onRequest = { multiPermLauncher.launch(arrayOf(mediaPerm)) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_qr,
                title = "Camera",
                description = "Scan pairing QR codes shown on PC",
                granted = hasPerm(Manifest.permission.CAMERA),
                runtimePermission = Manifest.permission.CAMERA,
                onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.CAMERA)) }
            )
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            list.add(
                PermissionEntry(
                    iconRes = R.drawable.ic_link,
                    title = "Nearby devices (Bluetooth)",
                    description = "Discover PC's new IP over Bluetooth when networks change",
                    granted = hasPerm(Manifest.permission.BLUETOOTH_CONNECT),
                    runtimePermission = Manifest.permission.BLUETOOTH_CONNECT,
                    onRequest = { multiPermLauncher.launch(arrayOf(Manifest.permission.BLUETOOTH_CONNECT)) }
                )
            )
        }
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_battery,
                title = "Unrestricted battery",
                description = "Prevent Android from pausing background sync",
                granted = AppUtils.isBatteryUnrestricted(this),
                onRequest = { AppUtils.requestIgnoreBatteryOptimizations(this) }
            )
        )
        list.add(
            PermissionEntry(
                iconRes = R.drawable.ic_mouse,
                title = "Remote touch control (Accessibility)",
                description = "Optional: tap, swipe, and navigate wirelessly during screen cast",
                granted = work.mohitpatel.rustlink.service.RustLinkAccessibilityService.isConnected(),
                onRequest = {
                    runCatching {
                        startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                    }.onFailure {
                        toast("Open Accessibility Settings to enable RustLink Remote Control")
                    }
                }
            )
        )
        return list
    }

    private fun refreshPermissionBadges() {
        val items = buildPermissionItems()
        val grantedCount = items.count { it.granted }
        val totalCount = items.size
        RustLinkSyncService.notifyHelloUpdated()
        val notifOk = AppUtils.isNotificationListenerGranted(this)
        val battOk = AppUtils.isBatteryUnrestricted(this)

        b.txtNotifPermSub.text = if (notifOk) {
            "Forward phone alerts to desktop"
        } else {
            "Tap toggle to grant Notification Access"
        }
        b.txtBatterySub.text = if (battOk) {
            "Unrestricted battery • Always connected"
        } else {
            "Tap to disable battery optimization"
        }
        b.txtBatteryPill.text = if (battOk) "Active" else "Optimize"
        b.txtBatteryPill.setTextColor(
            ContextCompat.getColor(this, if (battOk) R.color.rl_success else R.color.rl_warning)
        )
        b.txtPermBadge.text = if (grantedCount == totalCount) {
            "All $totalCount granted"
        } else {
            "$grantedCount/$totalCount granted"
        }
        b.txtAllPermsHeader.text = "All permissions ($grantedCount/$totalCount)"
        b.btnGrantAllPerms.visibility = if (grantedCount == totalCount) View.GONE else View.VISIBLE

        b.allPermissionsContainer.removeAllViews()
        val inf = LayoutInflater.from(this)
        for (entry in items) {
            val row = inf.inflate(R.layout.item_permission, b.allPermissionsContainer, false)
            val icon = row.findViewById<ImageView>(R.id.permIcon)
            icon.setImageResource(entry.iconRes)
            icon.imageTintList = ColorStateList.valueOf(
                ContextCompat.getColor(this, if (entry.granted) R.color.rl_success else R.color.rl_primary)
            )
            row.findViewById<TextView>(R.id.permTitle).text = entry.title
            row.findViewById<TextView>(R.id.permSub).text = entry.description
            val pill = row.findViewById<TextView>(R.id.permAction)
            if (entry.granted) {
                pill.text = "Granted"
                pill.setBackgroundResource(R.drawable.bg_pill_success)
                pill.setTextColor(ContextCompat.getColor(this, R.color.rl_success))
            } else {
                pill.text = "Allow"
                pill.setBackgroundResource(R.drawable.bg_btn_primary)
                pill.setTextColor(ContextCompat.getColor(this, R.color.rl_on_primary))
            }
            val clickAction = {
                if (entry.granted) {
                    if (entry.title.startsWith("Nearby devices")) {
                        runBluetoothSelfTest()
                    } else {
                        toast("${entry.title} is already granted")
                    }
                } else {
                    entry.onRequest()
                }
            }
            row.setOnClickListener { clickAction() }
            pill.setOnClickListener { clickAction() }
            b.allPermissionsContainer.addView(row)
        }
    }

    private fun bindQrPanel() {
        b.btnStartCam.setOnClickListener {
            if (qrScanner?.isRunning == true) {
                stopCameraScanner()
                return@setOnClickListener
            }
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                startCameraScanner()
            } else {
                camPermLauncher.launch(Manifest.permission.CAMERA)
            }
        }
        b.btnPickQrImg.setOnClickListener { pickQrImageLauncher.launch("image/*") }
        b.btnPairConnect.setOnClickListener {
            val rawTarget = b.inputPairTarget.text.toString().trim()
            val manualPin = b.inputPairPin.text.toString().trim()
            if (rawTarget.isEmpty()) {
                toast("Paste a hybrid QR URL or enter PC IP:37842")
                return@setOnClickListener
            }
            val parsed = PairingPayload.parse(rawTarget) ?: run {
                // Manual IP[:port] fallback
                val parts = rawTarget.removePrefix("https://").removePrefix("http://").trimEnd('/').split(":")
                val ip = parts[0].trim()
                val port = parts.getOrNull(1)?.toIntOrNull() ?: 37842
                PairingPayload(
                    version = 2,
                    port = port,
                    pin = manualPin,
                    token = "",
                    fpHex = "",
                    btMac = null,
                    endpoints = listOf(NetworkEndpoint(EndpointKind.OTHER, "Manual", ip))
                )
            }
            val finalPin = manualPin.ifEmpty { parsed.pin }
            runPairFlow(parsed.copy(pin = finalPin))
        }
    }

    private fun startCameraScanner() {
        b.qrPlaceholder.visibility = View.GONE
        b.qrPreview.visibility = View.VISIBLE
        if (qrScanner == null) {
            qrScanner = QrScannerController(
                context = this,
                lifecycleOwner = this,
                previewView = b.qrPreview,
                onDecoded = { decoded ->
                    runOnUiThread {
                        stopCameraScanner()
                        handleScannedPayload(decoded)
                    }
                },
                onError = { err ->
                    runOnUiThread {
                        stopCameraScanner()
                        toast(err)
                    }
                }
            )
        }
        qrScanner?.start()
        b.btnStartCam.text = "Stop camera"
        b.txtQrStatusPill.text = "Scanning…"
    }

    private fun stopCameraScanner() {
        qrScanner?.stop()
        b.qrPreview.visibility = View.GONE
        b.qrPlaceholder.visibility = View.VISIBLE
        b.btnStartCam.text = "Start camera"
        b.txtQrStatusPill.text = "Scanner ready"
    }

    private fun handleScannedPayload(raw: String) {
        val payload = PairingPayload.parse(raw)
        if (payload == null) {
            toast("Unrecognized QR code")
            return
        }
        b.inputPairTarget.setText(raw)
        if (payload.pin.isNotEmpty()) b.inputPairPin.setText(payload.pin)
        runPairFlow(payload)
    }

    private fun runPairFlow(payload: PairingPayload) {
        b.btnPairConnect.isEnabled = false
        b.txtQrStatusPill.text = "Probing…"
        lifecycleScope.launch {
            val host = EndpointProber.probeSequential(
                candidates = payload.endpoints,
                port = payload.port,
                expectedFpHex = payload.fpHex,
                onProgress = { rows ->
                    runOnUiThread {
                        val sb = StringBuilder()
                        rows.forEachIndexed { idx, r ->
                            sb.append("${idx + 1}. ${r.endpoint.kind.label} (${r.endpoint.ip}:${payload.port}) — ${r.status}\n")
                        }
                        if (payload.btMac != null) sb.append("BT MAC: ${payload.btMac}")
                        b.txtQrProbeLog.text = sb.toString().trim()
                    }
                }
            )
            if (host == null) {
                b.btnPairConnect.isEnabled = true
                b.txtQrStatusPill.text = "Unreachable"
                toast("PC unreachable on all listed IPs")
                return@launch
            }
            val (bat, chg) = AppUtils.getBatteryStatus(this@MainActivity)
            val pairRes = RustLinkClient.pair(
                host = host,
                pin = payload.pin,
                pairingToken = payload.token,
                batteryPercent = bat,
                charging = chg
            )
            b.btnPairConnect.isEnabled = true
            pairRes.onSuccess { res ->
                val pc = PairedPc(
                    id = res.deviceId,
                    name = "Desktop (${host.endpoint.ip})",
                    port = host.port,
                    deviceToken = res.token,
                    fpHex = res.fpHex,
                    fpColon = res.fpColon,
                    btMac = host.btMac ?: payload.btMac,
                    endpoints = host.serverEndpoints,
                    lastIp = host.endpoint.ip,
                    lastKind = host.endpoint.kind,
                    lastConnectedMs = System.currentTimeMillis()
                )
                store.upsertPairedPc(pc)
                refreshPairedPcsList()
                RustLinkSyncService.start(this@MainActivity, reconnect = true)
                b.txtQrStatusPill.text = "Paired"
                toast("Paired securely over TLS!")
                RustLinkSyncService.postActivityNotification(
                    this@MainActivity,
                    id = 2209,
                    title = "Paired with PC",
                    body = "${pc.name} connected securely over TLS",
                    iconRes = R.drawable.ic_shield
                )
                showScreen(Screen.DEVICES)
            }.onFailure { err ->
                b.txtQrStatusPill.text = "Failed"
                toast("Pairing failed: ${err.message}")
            }
        }
    }

    private fun bindSettingsPanel() {
        b.swBoot.isChecked = settings.startOnBoot
        b.swWifiOnly.isChecked = settings.wifiOnlyMedia
        b.swVibrate.isChecked = settings.vibrateOnRing

        b.swBoot.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(startOnBoot = checked); store.saveSettings(settings)
        }
        b.swWifiOnly.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(wifiOnlyMedia = checked); store.saveSettings(settings)
        }
        b.swVibrate.setOnCheckedChangeListener { _, checked ->
            settings = settings.copy(vibrateOnRing = checked); store.saveSettings(settings)
        }

        b.btnThemeLight.setOnClickListener { setThemeMode(ThemeMode.LIGHT) }
        b.btnThemeDark.setOnClickListener { setThemeMode(ThemeMode.DARK) }
        b.btnThemeSystem.setOnClickListener { setThemeMode(ThemeMode.SYSTEM) }
        styleThemeButtons(settings.themeMode)

        b.btnForgetPc.setOnClickListener {
            val active = store.getActivePc() ?: return@setOnClickListener
            store.removePairedPc(active.id)
            refreshPairedPcsList()
            RustLinkSyncService.start(this, reconnect = true)
            toast("Unpaired ${active.name}")
        }

        b.btnCheckUpdate.setOnClickListener {
            checkAppUpdate(silentIfCurrent = false)
        }
    }

    private fun runBluetoothSelfTest() {
        val pc = store.getActivePc()
        val mac = pc?.btMac
        if (pc == null || mac.isNullOrBlank()) {
            toast("Pair with a PC that has Bluetooth first")
            return
        }
        toast("Testing Bluetooth RFCOMM to $mac…")
        lifecycleScope.launch {
            val msg = when (val res = EndpointProber.testBluetoothDiscovery(this@MainActivity, mac, pc.fpHex)) {
                is BtDiscoveryResult.Ok -> "Bluetooth OK (${res.mode}): ${res.endpoints.joinToString { it.ip }}"
                BtDiscoveryResult.PermissionMissing -> "Grant Nearby devices (Bluetooth) permission"
                BtDiscoveryResult.NoAdapter -> "No Bluetooth adapter on phone"
                BtDiscoveryResult.BluetoothOff -> "Turn on Bluetooth first"
                BtDiscoveryResult.NotPaired -> "Pair $mac in Android Bluetooth settings first"
                is BtDiscoveryResult.Failed -> "Bluetooth failed: ${res.reason}"
            }
            toast(msg)
        }
    }

    private fun checkAppUpdate(silentIfCurrent: Boolean) {
        b.btnCheckUpdate.isEnabled = false
        b.btnDownloadUpdate.isEnabled = false
        b.txtUpdateStatus.text = "Checking GitHub Releases…"
        lifecycleScope.launch {
            val res = RustLinkClient.checkLatestRelease(BuildConfig.VERSION_NAME)
            b.btnCheckUpdate.isEnabled = true
            b.btnDownloadUpdate.isEnabled = true
            res.onSuccess { info ->
                if (info.hasUpdate) {
                    val hasDigest = !info.apkSha256.isNullOrBlank()
                    b.txtUpdateStatus.text = if (hasDigest) {
                        "Update available: v${info.latestVersion} (installed v${info.currentVersion}) — SHA-256 verified install ready"
                    } else {
                        "Update available: v${info.latestVersion} (installed v${info.currentVersion})"
                    }
                    b.btnDownloadUpdate.text = if (hasDigest) "Install update" else "Download update"
                    b.btnDownloadUpdate.visibility = View.VISIBLE
                    b.btnDownloadUpdate.setOnClickListener {
                        val digest = info.apkSha256
                        if (!digest.isNullOrBlank()) {
                            downloadAndInstallUpdate(info.apkDownloadUrl, digest, info.latestVersion)
                        } else {
                            runCatching {
                                startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(info.apkDownloadUrl)))
                            }.onFailure {
                                toast("Could not open browser for update")
                            }
                        }
                    }
                    toast("RustLink v${info.latestVersion} update available!")
                } else {
                    b.txtUpdateStatus.text = "Up to date (v${info.currentVersion})"
                    b.btnDownloadUpdate.visibility = View.GONE
                    if (!silentIfCurrent) toast("You're on the latest version (v${info.currentVersion})")
                }
            }.onFailure { err ->
                b.txtUpdateStatus.text = "Update check failed: ${err.message}"
                b.btnDownloadUpdate.visibility = View.GONE
                if (!silentIfCurrent) toast("Update check failed: ${err.message}")
            }
        }
    }

    private fun downloadAndInstallUpdate(url: String, sha256: String, version: String) {
        b.btnCheckUpdate.isEnabled = false
        b.btnDownloadUpdate.isEnabled = false
        b.btnDownloadUpdate.text = "Downloading…"
        b.txtUpdateStatus.text = "Downloading v$version (0%)…"
        lifecycleScope.launch {
            val res = RustLinkClient.downloadAndVerifyUpdateApk(
                context = this@MainActivity,
                url = url,
                expectedSha256 = sha256,
                version = version,
                onProgress = { pct ->
                    runOnUiThread {
                        b.txtUpdateStatus.text = "Downloading v$version ($pct%)…"
                    }
                }
            )
            b.btnCheckUpdate.isEnabled = true
            b.btnDownloadUpdate.isEnabled = true
            b.btnDownloadUpdate.text = "Install update"
            res.onSuccess { apkFile ->
                b.txtUpdateStatus.text = "SHA-256 verified v$version — ready to install"
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !packageManager.canRequestPackageInstalls()) {
                    pendingInstallApk = apkFile
                    toast("Allow \"Install unknown apps\" for RustLink, then confirm install")
                    val permIntent = Intent(
                        Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:$packageName")
                    )
                    runCatching { unknownSourcesLauncher.launch(permIntent) }
                        .onFailure { toast("Enable Install unknown apps in Android Settings") }
                } else {
                    launchApkInstaller(apkFile)
                }
            }.onFailure { err ->
                b.txtUpdateStatus.text = "Update failed: ${err.message}"
                toast("Update failed: ${err.message}")
            }
        }
    }

    private fun launchApkInstaller(apkFile: java.io.File) {
        val totalLen = apkFile.length()
        if (totalLen <= 0L) {
            b.txtUpdateStatus.text = "Update failed: downloaded APK is empty"
            toast("Downloaded APK is empty")
            return
        }
        b.btnCheckUpdate.isEnabled = false
        b.btnDownloadUpdate.isEnabled = false
        b.btnDownloadUpdate.text = "Staging…"
        b.txtUpdateStatus.text = "Staging update with Android PackageInstaller…"
        work.mohitpatel.rustlink.service.UpdateInstallReceiver.setStaging()

        lifecycleScope.launch(kotlinx.coroutines.Dispatchers.IO) {
            val installer = packageManager.packageInstaller
            var session: PackageInstaller.Session? = null
            var sessionId = -1
            runCatching {
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                    setAppPackageName(packageName)
                    setSize(totalLen)
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                        setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
                    }
                }
                sessionId = installer.createSession(params)
                session = installer.openSession(sessionId)
                java.io.FileInputStream(apkFile).use { input ->
                    session!!.openWrite("rustlink_update.apk", 0L, totalLen).use { out ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            out.write(buf, 0, n)
                        }
                        session!!.fsync(out)
                    }
                }
                val sender = work.mohitpatel.rustlink.service.UpdateInstallReceiver
                    .createStatusPendingIntent(this@MainActivity, sessionId)
                    .intentSender
                session!!.commit(sender)
                session!!.close()
                session = null
            }.onFailure { err ->
                runCatching { session?.close() }
                if (sessionId >= 0) runCatching { installer.abandonSession(sessionId) }
                runOnUiThread {
                    work.mohitpatel.rustlink.service.UpdateInstallReceiver.reset()
                    b.btnCheckUpdate.isEnabled = true
                    b.btnDownloadUpdate.isEnabled = true
                    b.btnDownloadUpdate.text = "Install update"
                    val msg = err.message ?: "could not start PackageInstaller session"
                    b.txtUpdateStatus.text = "Install failed: $msg"
                    toast("Install failed: $msg")
                }
            }
        }
    }

    private fun setThemeMode(mode: ThemeMode) {
        settings = settings.copy(themeMode = mode)
        store.saveSettings(settings)
        styleThemeButtons(mode)
        (application as RustLinkApp).applyTheme(mode)
    }

    private fun styleThemeButtons(mode: ThemeMode) {
        val onPrimary = ContextCompat.getColor(this, R.color.rl_on_primary)
        val muted = ContextCompat.getColor(this, R.color.rl_text_muted)
        val buttons = listOf(
            b.btnThemeLight to (mode == ThemeMode.LIGHT),
            b.btnThemeDark to (mode == ThemeMode.DARK),
            b.btnThemeSystem to (mode == ThemeMode.SYSTEM)
        )
        for ((tv, active) in buttons) {
            tv.setBackgroundResource(if (active) R.drawable.bg_btn_primary else R.drawable.bg_btn_secondary)
            tv.setTextColor(if (active) onPrimary else muted)
        }
    }

    private fun observeSyncState() {
        lifecycleScope.launch {
            RustLinkSyncService.state.collectLatest { st -> renderConnectionState(st) }
        }
        lifecycleScope.launch {
            RustLinkSyncService.transfersTick.collectLatest { refreshTransfersList() }
        }
        lifecycleScope.launch {
            RustLinkSyncService.activeTransfers.collectLatest { refreshTransfersList() }
        }
        lifecycleScope.launch {
            work.mohitpatel.rustlink.service.UpdateInstallReceiver.state.collectLatest { st ->
                when (st) {
                    work.mohitpatel.rustlink.service.UpdateInstallState.Idle -> Unit
                    work.mohitpatel.rustlink.service.UpdateInstallState.Staging -> {
                        b.txtUpdateStatus.text = "Staging update with Android PackageInstaller…"
                    }
                    is work.mohitpatel.rustlink.service.UpdateInstallState.WaitingForUser -> {
                        b.btnCheckUpdate.isEnabled = true
                        b.btnDownloadUpdate.isEnabled = true
                        b.btnDownloadUpdate.text = "Install update"
                        b.txtUpdateStatus.text = "Confirm update in Android prompt"
                        work.mohitpatel.rustlink.service.UpdateInstallReceiver.reset()
                        runCatching {
                            // Launch directly on MainActivity's task (avoid NEW_TASK spinner on ColorOS 16).
                            val clean = Intent(st.confirmIntent).apply {
                                flags = flags and Intent.FLAG_ACTIVITY_NEW_TASK.inv()
                            }
                            startActivity(clean)
                        }.onFailure { err ->
                            b.txtUpdateStatus.text = "Install prompt failed: ${err.message}"
                            toast("Could not open install prompt: ${err.message}")
                        }
                    }
                    work.mohitpatel.rustlink.service.UpdateInstallState.Success -> {
                        b.btnCheckUpdate.isEnabled = true
                        b.btnDownloadUpdate.isEnabled = true
                        b.btnDownloadUpdate.text = "Install update"
                        b.txtUpdateStatus.text = "Update installed!"
                        work.mohitpatel.rustlink.service.UpdateInstallReceiver.reset()
                    }
                    is work.mohitpatel.rustlink.service.UpdateInstallState.Failed -> {
                        b.btnCheckUpdate.isEnabled = true
                        b.btnDownloadUpdate.isEnabled = true
                        b.btnDownloadUpdate.text = "Install update"
                        b.txtUpdateStatus.text = "Install failed: ${st.message}"
                        toast(st.message)
                        work.mohitpatel.rustlink.service.UpdateInstallReceiver.reset()
                    }
                }
            }
        }
    }

    private fun renderConnectionState(st: ConnectionUiState) {
        val dotRes = if (st.connected) R.drawable.dot_success else R.drawable.dot_warning
        b.deviceReadyDot.setBackgroundResource(dotRes)
        b.heroStatusDot.setBackgroundResource(dotRes)
        b.shareStatusDot.setBackgroundResource(dotRes)

        val hasPaired = store.getActivePc() != null
        b.txtReadyBadge.text = when {
            st.connected -> "${Build.MODEL.take(12)} Ready"
            hasPaired && st.lastError != null -> "Auth error"
            hasPaired -> "Reconnecting…"
            else -> "Ready to pair"
        }
        b.txtSharePcBadge.text = if (st.connected) st.activePcName else "Not linked"
        b.txtHeroPcName.text = st.activePcName
        b.txtHeroStatus.text = st.statusText
        b.btnHeroReconnect.visibility = if (!st.connected && hasPaired) View.VISIBLE else View.GONE
        b.txtHeroReconnect.text = if (st.connecting) "Connecting…" else "Refresh connection"
        b.txtHeroEndpoint.text = if (st.activeIpPort.isNotEmpty()) {
            val btLine = st.activeBtMac?.let { "\nBT $it" }.orEmpty()
            "${st.activeIpPort}$btLine"
        } else {
            "LAN → Wi-Fi → Tailscale/VPN"
        }

        if (st.lastClipboard.isNotEmpty()) {
            b.txtClipBody.text = st.lastClipboard
            val src = when (st.lastClipboardSource) {
                "pc" -> "From PC • "
                "phone" -> "From phone • "
                else -> ""
            }
            b.txtClipTime.text = "$src${AppUtils.relativeTime(st.lastClipboardMs)}"
        }
        if (st.lastClipboardMs != lastRenderedClipMs) {
            lastRenderedClipMs = st.lastClipboardMs
            refreshClipboardHistory()
        }

        if (st.nowPlayingTitle.isNotBlank()) {
            b.txtMediaTitle.text = st.nowPlayingTitle
        }

        if (st.probeRows.isNotEmpty()) {
            b.probeSummaryCard.visibility = View.VISIBLE
            b.txtProbeSummary.text = st.probeRows.joinToString("\n") { r ->
                "${r.endpoint.kind.label} (${r.endpoint.ip}) — ${r.status}"
            }
        } else {
            b.probeSummaryCard.visibility = View.GONE
        }

        val activePc = store.getActivePc()
        b.txtSecuritySummary.text = if (activePc != null) {
            "Android Keystore AES-256-GCM token storage\nPinned TLS SHA-256: ${activePc.fpColon.take(35)}…\nBluetooth MAC: ${activePc.btMac ?: "none"}"
        } else {
            "Tokens encrypted with Android Keystore AES-256-GCM. TLS SHA-256 pinned on pairing."
        }
    }

    private fun refreshPairedPcsList() {
        b.otherPcsContainer.removeAllViews()
        val activeId = store.getActivePcId()
        val others = store.loadPairedPcs().filterNot { it.id == activeId }
        b.txtNoOtherPcs.visibility = if (others.isEmpty()) View.VISIBLE else View.GONE
        val inf = LayoutInflater.from(this)
        for (pc in others) {
            val row = inf.inflate(R.layout.item_paired_pc, b.otherPcsContainer, false)
            row.findViewById<TextView>(R.id.pcName).text = pc.name
            row.findViewById<TextView>(R.id.pcMeta).text = "Last connected ${AppUtils.relativeTime(pc.lastConnectedMs)}"
            row.findViewById<TextView>(R.id.btnConnectPc).setOnClickListener {
                store.setActivePcId(pc.id)
                refreshPairedPcsList()
                RustLinkSyncService.start(this, reconnect = true)
            }
            b.otherPcsContainer.addView(row)
        }
    }

    private fun refreshClipboardHistory() {
        val items = store.loadClipboardHistory()
        b.clipHistoryContainer.removeAllViews()
        if (items.size <= 1) {
            b.clipHistorySection.visibility = View.GONE
            return
        }
        b.clipHistorySection.visibility = View.VISIBLE
        val density = resources.displayMetrics.density
        val padV = (7 * density).toInt()
        val padH = (10 * density).toInt()
        val gapB = (6 * density).toInt()
        for ((text, _, src) in items.drop(1).take(6)) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setBackgroundResource(R.drawable.bg_input)
                setPadding(padH, padV, padH, padV)
                layoutParams = LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.MATCH_PARENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT
                ).apply { bottomMargin = gapB }
                isClickable = true
                isFocusable = true
            }
            val badge = TextView(this).apply {
                this.text = if (src == "pc") "PC" else "Phone"
                textSize = 10.5f
                setTextColor(ContextCompat.getColor(this@MainActivity, R.color.rl_primary))
                setBackgroundResource(R.drawable.bg_icon_badge)
                setPadding((7 * density).toInt(), (2 * density).toInt(), (7 * density).toInt(), (2 * density).toInt())
            }
            val label = TextView(this).apply {
                this.text = text.replace('\n', ' ').trim()
                textSize = 12f
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                setTextColor(ContextCompat.getColor(this@MainActivity, R.color.rl_text_muted))
                layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginStart = (8 * density).toInt()
                }
            }
            row.addView(badge)
            row.addView(label)
            row.setOnClickListener {
                RustLinkSyncService.markClipboardKnown(text)
                AppUtils.setClipboardText(this, text)
                toast("Copied pool item")
            }
            b.clipHistoryContainer.addView(row)
        }
    }

    private fun refreshTransfersList() {
        val active = RustLinkSyncService.activeTransfers.value
        val list = store.loadTransfers()
        b.transfersContainer.removeAllViews()
        val totalCount = active.size + list.size
        b.txtTransfersCount.text = "$totalCount item${if (totalCount == 1) "" else "s"}"
        b.txtNoTransfers.visibility = if (totalCount == 0) View.VISIBLE else View.GONE
        val inf = LayoutInflater.from(this)
        for (a in active) {
            val row = inf.inflate(R.layout.item_transfer, b.transfersContainer, false)
            val pct = if (a.totalBytes > 0L) ((a.bytesDone * 100L) / a.totalBytes).toInt().coerceIn(0, 100) else 0
            val dir = if (a.outgoing) "Sending" else "Receiving"
            val speedStr = if (!a.paused && a.speedBps > 0L) " • ${AppUtils.formatBytes(a.speedBps)}/s" else ""
            val etaStr = if (!a.paused && a.speedBps > 0L && a.totalBytes > a.bytesDone) {
                val secs = (a.totalBytes - a.bytesDone + a.speedBps - 1) / a.speedBps
                " • ETA ${secs}s"
            } else ""
            row.findViewById<ImageView>(R.id.trIcon).setImageResource(
                if (a.outgoing) R.drawable.ic_upload else R.drawable.ic_file
            )
            row.findViewById<TextView>(R.id.trTitle).text = a.filename
            row.findViewById<TextView>(R.id.trSub).text = if (a.paused) {
                "${a.status.ifEmpty { "Paused" }} • $pct% (${AppUtils.formatBytes(a.bytesDone)} / ${AppUtils.formatBytes(a.totalBytes)})"
            } else {
                "$dir $pct%$speedStr$etaStr"
            }
            val bar = row.findViewById<android.widget.ProgressBar>(R.id.trProgress)
            bar.visibility = View.VISIBLE
            bar.progress = pct
            val actionsRow = row.findViewById<LinearLayout>(R.id.trActions)
            actionsRow.visibility = View.VISIBLE
            val btnPr = row.findViewById<TextView>(R.id.trPauseResume)
            btnPr.text = if (a.paused) "Resume" else "Pause"
            btnPr.setOnClickListener {
                if (a.paused) RustLinkSyncService.resumeTransfer(a.id)
                else RustLinkSyncService.pauseTransfer(a.id)
            }
            row.findViewById<TextView>(R.id.trCancel).setOnClickListener {
                RustLinkSyncService.cancelTransfer(a.id)
            }
            row.findViewById<ImageView>(R.id.trCheck).visibility = View.GONE
            b.transfersContainer.addView(row)
        }
        for (tr in list.take(15)) {
            val row = inf.inflate(R.layout.item_transfer, b.transfersContainer, false)
            val icon = row.findViewById<ImageView>(R.id.trIcon)
            icon.setImageResource(
                when (tr.kind) {
                    TransferKind.PHOTO -> R.drawable.ic_photo
                    TransferKind.URL -> R.drawable.ic_link
                    TransferKind.FILE -> R.drawable.ic_file
                }
            )
            row.findViewById<TextView>(R.id.trTitle).text = tr.filename
            row.findViewById<TextView>(R.id.trSub).text =
                "${AppUtils.formatBytes(tr.sizeBytes)} • ${tr.status} • ${AppUtils.relativeTime(tr.timestampMs)}"
            val check = row.findViewById<ImageView>(R.id.trCheck)
            check.imageTintList = ColorStateList.valueOf(
                ContextCompat.getColor(this, if (tr.verified) R.color.rl_success else R.color.rl_error)
            )
            b.transfersContainer.addView(row)
        }
    }

    private fun uploadSelectedUri(uri: Uri, kind: TransferKind) {
        val name = AppUtils.queryDisplayName(this, uri)
        if (RustLinkSyncService.startResumableUpload(uri, name, kind)) {
            toast("Uploading $name (resumable chunks)…")
        } else {
            toast("Connect to a PC first")
        }
    }

    private fun recordUrlTransfer(url: String) {
        store.addTransfer(
            TransferRecord(
                id = UUID.randomUUID().toString(),
                filename = url,
                sizeBytes = url.length.toLong(),
                outgoing = true,
                kind = TransferKind.URL,
                sha256 = null,
                status = "Sent to PC",
                timestampMs = System.currentTimeMillis(),
                verified = true
            )
        )
        refreshTransfersList()
        RustLinkSyncService.postActivityNotification(
            this,
            id = 2207,
            title = "URL sent to PC",
            body = url,
            iconRes = R.drawable.ic_link
        )
    }

    private fun toast(msg: String) {
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
    }

    companion object {
        const val ACTION_COPY_PC_TEXT = "work.mohitpatel.rustlink.COPY_PC_TEXT"
        const val ACTION_OPEN_PERMISSIONS = "work.mohitpatel.rustlink.OPEN_PERMISSIONS"
        const val EXTRA_COPY_TEXT = "extra_copy_text"
    }
}

package work.mohitpatel.rustlink.security

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import work.mohitpatel.rustlink.model.MobileSettings
import work.mohitpatel.rustlink.model.PairedPc
import work.mohitpatel.rustlink.model.ThemeMode
import work.mohitpatel.rustlink.model.TransferRecord
import org.json.JSONArray
import org.json.JSONObject
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed Android Keystore AES-256-GCM encrypted local store.
 * Stores paired PC tokens and transfer metadata with zero plaintext secrets on disk.
 */
class SecureStore(context: Context) {
    private val prefs = context.getSharedPreferences("rustlink_secure_v1", Context.MODE_PRIVATE)
    private val keyAlias = "rustlink_master_aes256"

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(keyAlias, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val spec = KeyGenParameterSpec.Builder(
            keyAlias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        gen.init(spec)
        return gen.generateKey()
    }

    private fun encryptString(plaintext: String): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = cipher.iv
        val ct = cipher.doFinal(plaintext.toByteArray(Charsets.UTF_8))
        val out = ByteArray(1 + iv.size + ct.size)
        out[0] = iv.size.toByte()
        System.arraycopy(iv, 0, out, 1, iv.size)
        System.arraycopy(ct, 0, out, 1 + iv.size, ct.size)
        return Base64.encodeToString(out, Base64.NO_WRAP)
    }

    private fun decryptString(encoded: String): String? = runCatching {
        val raw = Base64.decode(encoded, Base64.NO_WRAP)
        val ivLen = raw[0].toInt() and 0xFF
        val iv = raw.copyOfRange(1, 1 + ivLen)
        val ct = raw.copyOfRange(1 + ivLen, raw.size)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(128, iv))
        String(cipher.doFinal(ct), Charsets.UTF_8)
    }.getOrNull()

    fun loadPairedPcs(): List<PairedPc> {
        val enc = prefs.getString("pcs_enc", null) ?: return emptyList()
        val json = decryptString(enc) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(json)
            buildList {
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { add(PairedPc.fromJson(it)) }
                }
            }
        }.getOrDefault(emptyList())
    }

    fun savePairedPcs(pcs: List<PairedPc>) {
        val arr = JSONArray().apply { pcs.forEach { put(it.toJson()) } }
        prefs.edit().putString("pcs_enc", encryptString(arr.toString())).apply()
    }

    fun upsertPairedPc(pc: PairedPc) {
        val list = loadPairedPcs().filterNot { it.id == pc.id || (pc.fpHex.isNotEmpty() && it.fpHex == pc.fpHex) }
        savePairedPcs(listOf(pc) + list)
        setActivePcId(pc.id)
    }

    fun removePairedPc(id: String) {
        val remaining = loadPairedPcs().filterNot { it.id == id }
        savePairedPcs(remaining)
        if (getActivePcId() == id) {
            setActivePcId(remaining.firstOrNull()?.id)
        }
    }

    fun getActivePcId(): String? = prefs.getString("active_pc_id", null)
    fun setActivePcId(id: String?) {
        prefs.edit().putString("active_pc_id", id).apply()
    }

    fun getActivePc(): PairedPc? {
        val pcs = loadPairedPcs()
        val aid = getActivePcId()
        return pcs.firstOrNull { it.id == aid } ?: pcs.firstOrNull()
    }

    fun loadTransfers(): List<TransferRecord> {
        val enc = prefs.getString("transfers_enc", null) ?: return emptyList()
        val json = decryptString(enc) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(json)
            buildList {
                for (i in 0 until arr.length()) {
                    arr.optJSONObject(i)?.let { add(TransferRecord.fromJson(it)) }
                }
            }
        }.getOrDefault(emptyList())
    }

    fun addTransfer(record: TransferRecord) {
        val updated = (listOf(record) + loadTransfers().filterNot { it.id == record.id }).take(50)
        val arr = JSONArray().apply { updated.forEach { put(it.toJson()) } }
        prefs.edit().putString("transfers_enc", encryptString(arr.toString())).apply()
    }

    fun loadSettings(): MobileSettings {
        val raw = prefs.getString("settings_json", null) ?: return MobileSettings()
        return runCatching {
            val o = JSONObject(raw)
            MobileSettings(
                clipboardSync = o.optBoolean("clipboardSync", true),
                notificationMirror = o.optBoolean("notificationMirror", true),
                messagesMms = o.optBoolean("messagesMms", true),
                callsBluetooth = o.optBoolean("callsBluetooth", true),
                cameraRollPhotos = o.optBoolean("cameraRollPhotos", true),
                appStreaming = o.optBoolean("appStreaming", true),
                startOnBoot = o.optBoolean("startOnBoot", true),
                wifiOnlyMedia = o.optBoolean("wifiOnlyMedia", true),
                vibrateOnRing = o.optBoolean("vibrateOnRing", false),
                themeMode = runCatching { ThemeMode.valueOf(o.optString("themeMode")) }.getOrDefault(ThemeMode.DARK)
            )
        }.getOrDefault(MobileSettings())
    }

    fun saveSettings(s: MobileSettings) {
        val o = JSONObject()
            .put("clipboardSync", s.clipboardSync)
            .put("notificationMirror", s.notificationMirror)
            .put("messagesMms", s.messagesMms)
            .put("callsBluetooth", s.callsBluetooth)
            .put("cameraRollPhotos", s.cameraRollPhotos)
            .put("appStreaming", s.appStreaming)
            .put("startOnBoot", s.startOnBoot)
            .put("wifiOnlyMedia", s.wifiOnlyMedia)
            .put("vibrateOnRing", s.vibrateOnRing)
            .put("themeMode", s.themeMode.name)
        prefs.edit().putString("settings_json", o.toString()).apply()
    }

    fun saveLastClipboard(text: String, ts: Long, source: String = "phone") {
        prefs.edit()
            .putString("clip_enc", encryptString(text))
            .putLong("clip_ms", ts)
            .putString("clip_source", source)
            .apply()
        if (text.isNotBlank()) {
            appendClipboardHistory(text, ts, source)
        }
    }

    fun loadClipboardHistory(): List<Triple<String, Long, String>> {
        val enc = prefs.getString("clip_history_enc", null) ?: return emptyList()
        val json = decryptString(enc) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(json)
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val t = o.optString("t")
                    if (t.isNotBlank()) {
                        add(Triple(t, o.optLong("ts", 0L), o.optString("s", "phone")))
                    }
                }
            }
        }.getOrDefault(emptyList())
    }

    private fun appendClipboardHistory(text: String, ts: Long, source: String) {
        val current = loadClipboardHistory().toMutableList()
        val first = current.firstOrNull()
        if (first != null && first.first == text && first.third == source) {
            current[0] = Triple(text, ts, source)
        } else {
            current.add(0, Triple(text, ts, source))
        }
        val trimmed = current.take(10)
        val arr = JSONArray().apply {
            trimmed.forEach { (t, m, s) ->
                put(JSONObject().put("t", t).put("ts", m).put("s", s))
            }
        }
        prefs.edit().putString("clip_history_enc", encryptString(arr.toString())).apply()
    }

    fun loadLastClipboard(): Pair<String, Long> {
        val enc = prefs.getString("clip_enc", null) ?: return "" to 0L
        return (decryptString(enc) ?: "") to prefs.getLong("clip_ms", 0L)
    }

    fun loadClipboardState(): Triple<String, Long, String> {
        val enc = prefs.getString("clip_enc", null) ?: return Triple("", 0L, "")
        val txt = decryptString(enc) ?: ""
        val ts = prefs.getLong("clip_ms", 0L)
        val src = prefs.getString("clip_source", "") ?: ""
        return Triple(txt, ts, src)
    }

    fun setPendingClipboardPush(pending: Boolean) {
        prefs.edit().putBoolean("clip_pending_push", pending).apply()
    }

    fun isPendingClipboardPush(): Boolean = prefs.getBoolean("clip_pending_push", false)

    data class PendingUpload(
        val id: String,
        val uriString: String,
        val filename: String,
        val kind: work.mohitpatel.rustlink.model.TransferKind,
        val totalBytes: Long,
        val createdMs: Long
    )

    fun loadPendingUploads(): List<PendingUpload> {
        val enc = prefs.getString("pending_uploads_enc", null) ?: return emptyList()
        val json = decryptString(enc) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(json)
            buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id")
                    val uri = o.optString("uri")
                    val name = o.optString("name")
                    if (id.isNotBlank() && uri.isNotBlank() && name.isNotBlank()) {
                        add(
                            PendingUpload(
                                id = id,
                                uriString = uri,
                                filename = name,
                                kind = runCatching {
                                    work.mohitpatel.rustlink.model.TransferKind.valueOf(o.optString("kind"))
                                }.getOrDefault(work.mohitpatel.rustlink.model.TransferKind.FILE),
                                totalBytes = o.optLong("total", 0L),
                                createdMs = o.optLong("ts", 0L)
                            )
                        )
                    }
                }
            }
        }.getOrDefault(emptyList())
    }

    fun upsertPendingUpload(item: PendingUpload) {
        val updated = (listOf(item) + loadPendingUploads().filterNot { it.id == item.id }).take(20)
        val arr = JSONArray().apply {
            updated.forEach { u ->
                put(
                    JSONObject()
                        .put("id", u.id)
                        .put("uri", u.uriString)
                        .put("name", u.filename)
                        .put("kind", u.kind.name)
                        .put("total", u.totalBytes)
                        .put("ts", u.createdMs)
                )
            }
        }
        prefs.edit().putString("pending_uploads_enc", encryptString(arr.toString())).apply()
    }

    fun removePendingUpload(id: String) {
        val remaining = loadPendingUploads().filterNot { it.id == id }
        if (remaining.isEmpty()) {
            prefs.edit().remove("pending_uploads_enc").apply()
            return
        }
        val arr = JSONArray().apply {
            remaining.forEach { u ->
                put(
                    JSONObject()
                        .put("id", u.id)
                        .put("uri", u.uriString)
                        .put("name", u.filename)
                        .put("kind", u.kind.name)
                        .put("total", u.totalBytes)
                        .put("ts", u.createdMs)
                )
            }
        }
        prefs.edit().putString("pending_uploads_enc", encryptString(arr.toString())).apply()
    }
}

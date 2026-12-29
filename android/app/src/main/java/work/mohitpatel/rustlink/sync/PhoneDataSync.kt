package work.mohitpatel.rustlink.sync

import android.Manifest
import android.content.ComponentName
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.media.MediaMetadata
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.net.Uri
import android.os.Build
import android.provider.CallLog
import android.provider.ContactsContract
import android.provider.MediaStore
import android.provider.Telephony
import android.telephony.SmsManager
import android.util.Base64
import android.util.Size
import androidx.core.content.ContextCompat
import work.mohitpatel.rustlink.model.PairedPc
import work.mohitpatel.rustlink.net.RustLinkClient
import work.mohitpatel.rustlink.service.RustLinkNotificationListener
import work.mohitpatel.rustlink.util.AppUtils
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.ConcurrentHashMap

/**
 * Lightweight, permission-gated readers for Android SMS, Contacts, Call Log,
 * Installed Apps, Recent Photos, and active MediaSession metadata.
 */
object PhoneDataSync {
    private fun hasPerm(context: Context, perm: String): Boolean =
        ContextCompat.checkSelfPermission(context, perm) == PackageManager.PERMISSION_GRANTED

    fun buildContactsMap(context: Context): Map<String, String> {
        if (!hasPerm(context, Manifest.permission.READ_CONTACTS)) return emptyMap()
        val map = mutableMapOf<String, String>()
        runCatching {
            context.contentResolver.query(
                ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
                arrayOf(
                    ContactsContract.CommonDataKinds.Phone.NUMBER,
                    ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME
                ),
                null,
                null,
                null
            )?.use { c ->
                while (c.moveToNext()) {
                    val num = c.getString(0)?.replace(Regex("[^+0-9]"), "").orEmpty()
                    val name = c.getString(1).orEmpty()
                    if (num.isNotEmpty() && name.isNotEmpty()) {
                        map[num.takeLast(10)] = name
                    }
                }
            }
        }
        return map
    }

    fun buildSmsSyncPayload(context: Context, contactsMap: Map<String, String>): JSONObject? {
        if (!hasPerm(context, Manifest.permission.READ_SMS)) return null
        val threads = LinkedHashMap<String, MutableList<JSONObject>>()
        val threadPhones = mutableMapOf<String, String>()
        val threadUnread = mutableMapOf<String, Int>()

        runCatching {
            context.contentResolver.query(
                Telephony.Sms.CONTENT_URI,
                arrayOf(
                    Telephony.Sms._ID,
                    Telephony.Sms.THREAD_ID,
                    Telephony.Sms.ADDRESS,
                    Telephony.Sms.BODY,
                    Telephony.Sms.DATE,
                    Telephony.Sms.TYPE,
                    Telephony.Sms.READ
                ),
                null,
                null,
                "${Telephony.Sms.DATE} DESC"
            )?.use { c ->
                var rows = 0
                while (c.moveToNext() && rows < 600) {
                    rows++
                    val id = c.getString(0).orEmpty()
                    val tid = c.getString(1).orEmpty().ifEmpty { c.getString(2).orEmpty() }
                    val addr = c.getString(2).orEmpty().ifEmpty { "Unknown" }
                    val body = c.getString(3).orEmpty()
                    val dateMs = c.getLong(4)
                    val type = c.getInt(5)
                    val isRead = c.getInt(6) != 0
                    val fromMe = type == Telephony.Sms.MESSAGE_TYPE_SENT

                    val bucket = threads.getOrPut(tid) { mutableListOf() }
                    if (bucket.size >= 30) continue
                    if (threads.size > 50 && !threads.containsKey(tid)) continue

                    threadPhones.putIfAbsent(tid, addr)
                    if (!isRead && !fromMe) {
                        threadUnread[tid] = (threadUnread[tid] ?: 0) + 1
                    }
                    val norm = addr.replace(Regex("[^+0-9]"), "").takeLast(10)
                    val displaySender = if (fromMe) "You" else contactsMap[norm] ?: addr
                    bucket.add(
                        JSONObject()
                            .put("id", id)
                            .put("sender", displaySender)
                            .put("body", body)
                            .put("timestamp_ms", dateMs)
                            .put("from_me", fromMe)
                    )
                }
            }
        }

        if (threads.isEmpty()) return null
        val arr = JSONArray()
        for ((tid, msgs) in threads) {
            val phone = threadPhones[tid] ?: tid
            val norm = phone.replace(Regex("[^+0-9]"), "").takeLast(10)
            val title = contactsMap[norm] ?: phone
            // Oldest -> newest inside each thread
            val msgArr = JSONArray()
            for (m in msgs.asReversed()) msgArr.put(m)
            arr.put(
                JSONObject()
                    .put("id", tid)
                    .put("title", title)
                    .put("phone_number", phone)
                    .put("unread_count", threadUnread[tid] ?: 0)
                    .put("messages", msgArr)
            )
        }
        return JSONObject().put("type", "sync_messages").put("threads", arr)
    }

    fun buildContactsSyncPayloads(context: Context): List<JSONObject> {
        if (!hasPerm(context, Manifest.permission.READ_CONTACTS)) return emptyList()
        val seen = HashSet<String>()
        val all = mutableListOf<JSONObject>()
        runCatching {
            context.contentResolver.query(
                ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
                arrayOf(
                    ContactsContract.CommonDataKinds.Phone.CONTACT_ID,
                    ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME,
                    ContactsContract.CommonDataKinds.Phone.NUMBER,
                    ContactsContract.CommonDataKinds.Phone.STARRED
                ),
                null,
                null,
                "${ContactsContract.CommonDataKinds.Phone.STARRED} DESC, ${ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME} ASC"
            )?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getString(0).orEmpty()
                    if (!seen.add(id)) continue
                    val name = c.getString(1).orEmpty()
                    val num = c.getString(2).orEmpty()
                    val fav = c.getInt(3) != 0
                    if (num.isBlank()) continue
                    all.add(
                        JSONObject()
                            .put("id", id)
                            .put("name", name.ifEmpty { num })
                            .put("phone", num)
                            .put("favorite", fav)
                    )
                }
            }
        }
        if (all.isEmpty()) return emptyList()
        return all.chunked(200).mapIndexed { idx, chunk ->
            val arr = JSONArray()
            for (item in chunk) arr.put(item)
            JSONObject()
                .put("type", "sync_contacts")
                .put("append", idx > 0)
                .put("contacts", arr)
        }
    }

    fun buildCallsSyncPayload(context: Context, contactsMap: Map<String, String>): JSONObject? {
        if (!hasPerm(context, Manifest.permission.READ_CALL_LOG)) return null
        val arr = JSONArray()
        runCatching {
            context.contentResolver.query(
                CallLog.Calls.CONTENT_URI,
                arrayOf(
                    CallLog.Calls._ID,
                    CallLog.Calls.CACHED_NAME,
                    CallLog.Calls.NUMBER,
                    CallLog.Calls.TYPE,
                    CallLog.Calls.DATE,
                    CallLog.Calls.DURATION
                ),
                null,
                null,
                "${CallLog.Calls.DATE} DESC"
            )?.use { c ->
                while (c.moveToNext() && arr.length() < 100) {
                    val id = c.getString(0).orEmpty()
                    val cachedName = c.getString(1).orEmpty()
                    val num = c.getString(2).orEmpty().ifEmpty { "Unknown" }
                    val type = c.getInt(3)
                    val dateMs = c.getLong(4)
                    val dur = c.getLong(5).coerceAtLeast(0L)
                    val dir = when (type) {
                        CallLog.Calls.INCOMING_TYPE -> "Incoming"
                        CallLog.Calls.OUTGOING_TYPE -> "Outgoing"
                        CallLog.Calls.MISSED_TYPE, CallLog.Calls.REJECTED_TYPE -> "Missed"
                        else -> "Incoming"
                    }
                    val norm = num.replace(Regex("[^+0-9]"), "").takeLast(10)
                    val name = cachedName.ifEmpty { contactsMap[norm] ?: num }
                    arr.put(
                        JSONObject()
                            .put("id", id)
                            .put("name", name)
                            .put("number", num)
                            .put("direction", dir)
                            .put("timestamp_ms", dateMs)
                            .put("duration_secs", dur)
                    )
                }
            }
        }
        return if (arr.length() > 0) JSONObject().put("type", "sync_calls").put("calls", arr) else null
    }

    private val iconB64Cache = ConcurrentHashMap<String, String>()

    private fun renderAppIconB64(pm: PackageManager, pkg: String, ri: android.content.pm.ResolveInfo): String? {
        iconB64Cache[pkg]?.let { return it.ifEmpty { null } }
        val encoded = runCatching {
            val drawable = ri.loadIcon(pm)
            val size = 64
            val bmp = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(bmp)
            drawable.setBounds(0, 0, size, size)
            drawable.draw(canvas)
            val baos = ByteArrayOutputStream()
            bmp.compress(Bitmap.CompressFormat.PNG, 85, baos)
            bmp.recycle()
            val bytes = baos.toByteArray()
            if (bytes.isEmpty() || bytes.size > 24_000) "" else Base64.encodeToString(bytes, Base64.NO_WRAP)
        }.getOrDefault("")
        iconB64Cache[pkg] = encoded
        return encoded.ifEmpty { null }
    }

    fun buildAppsSyncPayloads(context: Context): List<JSONObject> {
        val pm = context.packageManager
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val activities = pm.queryIntentActivities(intent, 0)
        val seen = HashSet<String>()
        val all = mutableListOf<Pair<String, JSONObject>>()
        for (ri in activities) {
            val pkg = ri.activityInfo?.packageName ?: continue
            if (pkg == context.packageName || !seen.add(pkg)) continue
            val label = ri.loadLabel(pm).toString().ifBlank { pkg }
            val obj = JSONObject()
                .put("name", label)
                .put("package_name", pkg)
            renderAppIconB64(pm, pkg, ri)?.let { obj.put("icon_b64", it) }
            all.add(label.lowercase() to obj)
        }
        if (all.isEmpty()) return emptyList()
        all.sortBy { it.first }
        return all.map { it.second }.chunked(20).mapIndexed { idx, chunk ->
            val arr = JSONArray()
            for (item in chunk) arr.put(item)
            JSONObject()
                .put("type", "sync_apps")
                .put("append", idx > 0)
                .put("apps", arr)
        }
    }

    fun queryNowPlaying(context: Context): JSONObject? {
        if (!AppUtils.isNotificationListenerGranted(context)) return null
        return runCatching {
            val msm = context.getSystemService(Context.MEDIA_SESSION_SERVICE) as MediaSessionManager
            val cn = ComponentName(context, RustLinkNotificationListener::class.java)
            val sessions = msm.getActiveSessions(cn)
            val ctrl = sessions.firstOrNull {
                it.playbackState?.state == PlaybackState.STATE_PLAYING
            } ?: sessions.firstOrNull() ?: return null
            val md = ctrl.metadata ?: return null
            val title = md.getString(MediaMetadata.METADATA_KEY_TITLE).orEmpty()
            if (title.isBlank()) return null
            val artist = md.getString(MediaMetadata.METADATA_KEY_ARTIST).orEmpty()
            val playing = ctrl.playbackState?.state == PlaybackState.STATE_PLAYING
            val durationMs = md.getLong(MediaMetadata.METADATA_KEY_DURATION).coerceAtLeast(0L)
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
                val ai = context.packageManager.getApplicationInfo(ctrl.packageName, 0)
                context.packageManager.getApplicationLabel(ai).toString()
            }.getOrDefault(ctrl.packageName)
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
        }.getOrNull()
    }

    fun sendSms(context: Context, to: String, body: String): Boolean {
        if (to.isBlank() || body.isBlank()) return false
        if (!hasPerm(context, Manifest.permission.SEND_SMS)) return false
        return runCatching {
            val mgr = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                context.getSystemService(SmsManager::class.java)
            } else {
                @Suppress("DEPRECATION")
                SmsManager.getDefault()
            }
            val parts = mgr.divideMessage(body)
            if (parts.size > 1) {
                mgr.sendMultipartTextMessage(to, null, parts, null, null)
            } else {
                mgr.sendTextMessage(to, null, body, null, null)
            }
            true
        }.getOrDefault(false)
    }

    suspend fun uploadRecentPhotos(context: Context, pc: PairedPc, activeIp: String) {
        val perm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_IMAGES
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }
        if (!hasPerm(context, perm)) return

        val prefs = context.getSharedPreferences("rustlink_photo_sync", Context.MODE_PRIVATE)
        val syncedKey = "synced_ids_${pc.id}"
        val synced = LinkedHashSet(prefs.getStringSet(syncedKey, emptySet()) ?: emptySet())
        val toUpload = mutableListOf<Triple<String, Uri, Pair<String, Long>>>()

        runCatching {
            context.contentResolver.query(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                arrayOf(
                    MediaStore.Images.Media._ID,
                    MediaStore.Images.Media.DISPLAY_NAME,
                    MediaStore.Images.Media.DATE_TAKEN,
                    MediaStore.Images.Media.DATE_ADDED,
                ),
                null,
                null,
                "${MediaStore.Images.Media.DATE_ADDED} DESC"
            )?.use { c ->
                while (c.moveToNext() && toUpload.size < 48) {
                    val id = c.getLong(0)
                    val idStr = id.toString()
                    if (synced.contains(idStr)) continue
                    val name = c.getString(1).orEmpty().ifBlank { "photo_$idStr.jpg" }
                    val dateTaken = if (!c.isNull(2)) c.getLong(2) else 0L
                    val dateAddedMs = if (!c.isNull(3)) c.getLong(3) * 1000L else 0L
                    val takenMs = if (dateTaken > 0L) dateTaken else dateAddedMs
                    val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
                    toUpload.add(Triple(idStr, uri, name to takenMs))
                }
            }
        }

        for ((idStr, uri, meta) in toUpload) {
            val (name, takenMs) = meta
            val tmp = File(context.cacheDir, "rl_prev_$idStr.jpg")
            val okThumb = decodeAndWriteJpegPreview(context, uri, tmp)
            if (!okThumb || !tmp.exists()) {
                tmp.delete()
                continue
            }
            val uploadName = name.substringBeforeLast('.') + ".jpg"
            RustLinkClient.uploadUri(
                pc = pc,
                activeIp = activeIp,
                resolver = context.contentResolver,
                uri = Uri.fromFile(tmp),
                displayName = uploadName,
                isPhotoPreview = true,
                takenAtMs = takenMs
            ).onSuccess {
                synced.add(idStr)
            }
            tmp.delete()
        }
        prefs.edit().putStringSet(syncedKey, synced.toList().takeLast(500).toSet()).apply()
    }

    /** Decodes HEIC, RAW, JPEG, PNG, and WebP reliably into a compact ~960px JPEG preview. */
    private fun decodeAndWriteJpegPreview(context: Context, uri: Uri, dest: File): Boolean {
        return runCatching {
            val bmp: Bitmap = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                runCatching {
                    context.contentResolver.loadThumbnail(uri, Size(960, 960), null)
                }.getOrElse {
                    val src = ImageDecoder.createSource(context.contentResolver, uri)
                    ImageDecoder.decodeBitmap(src) { decoder, info, _ ->
                        val maxSide = maxOf(info.size.width, info.size.height)
                        if (maxSide > 960) {
                            val ratio = 960f / maxSide.toFloat()
                            decoder.setTargetSize(
                                (info.size.width * ratio).toInt().coerceAtLeast(1),
                                (info.size.height * ratio).toInt().coerceAtLeast(1)
                            )
                        }
                        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                    }
                }
            } else {
                val raw = context.contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it) }
                    ?: return@runCatching false
                val scale = (960f / maxOf(raw.width, raw.height)).coerceAtMost(1f)
                if (scale < 1f) {
                    val scaled = Bitmap.createScaledBitmap(
                        raw,
                        (raw.width * scale).toInt().coerceAtLeast(1),
                        (raw.height * scale).toInt().coerceAtLeast(1),
                        true
                    )
                    raw.recycle()
                    scaled
                } else {
                    raw
                }
            }
            FileOutputStream(dest).use { out ->
                bmp.compress(Bitmap.CompressFormat.JPEG, 80, out)
            }
            bmp.recycle()
            dest.length() > 0L
        }.getOrDefault(false)
    }
}

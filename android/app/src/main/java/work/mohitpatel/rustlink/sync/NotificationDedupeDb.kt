package work.mohitpatel.rustlink.sync

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import java.security.MessageDigest

/**
 * Privacy-preserving persistent SQLite deduplication database for mirrored notifications.
 * Stores only SHA-256 content fingerprints (zero plaintext message/notification text).
 */
class NotificationDedupeDb(context: Context) :
    SQLiteOpenHelper(context.applicationContext, DB_NAME, null, DB_VERSION) {

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS seen_notifications (
                fingerprint TEXT PRIMARY KEY,
                notif_key TEXT NOT NULL,
                seen_at_ms INTEGER NOT NULL
            )
            """.trimIndent()
        )
        db.execSQL(
            "CREATE INDEX IF NOT EXISTS idx_seen_notifications_ts ON seen_notifications(seen_at_ms)"
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        onCreate(db)
    }

    /**
     * Returns true if this notification should be forwarded to the PC, or false if it is a repeat.
     * - Same Android sbn.key + same content fingerprint: suppressed for 7 days.
     * - Different sbn.key + identical content fingerprint: suppressed for 60s (OEM double-posts).
     * - Updated body on the same sbn.key: produces a new fingerprint and passes through.
     */
    @Synchronized
    fun shouldForward(
        notifKey: String,
        appName: String,
        title: String,
        body: String,
        nowMs: Long = System.currentTimeMillis()
    ): Boolean {
        val fp = fingerprint(appName, title, body)
        val db = runCatching { writableDatabase }.getOrNull() ?: return true
        return runCatching {
            var isDup = false
            db.rawQuery(
                "SELECT notif_key, seen_at_ms FROM seen_notifications WHERE fingerprint = ?",
                arrayOf(fp)
            ).use { c ->
                if (c.moveToFirst()) {
                    val prevKey = c.getString(0).orEmpty()
                    val prevTs = c.getLong(1)
                    val sameKey = notifKey.isNotEmpty() && prevKey == notifKey
                    val windowMs = when {
                        sameKey -> SAME_KEY_TTL_MS
                        notifKey.isEmpty() -> EMPTY_KEY_TTL_MS
                        else -> CONTENT_DUP_WINDOW_MS
                    }
                    if (nowMs - prevTs in 0 until windowMs) {
                        isDup = true
                    }
                }
            }
            if (isDup) {
                false
            } else {
                val cv = ContentValues().apply {
                    put("fingerprint", fp)
                    put("notif_key", notifKey)
                    put("seen_at_ms", nowMs)
                }
                db.insertWithOnConflict(
                    "seen_notifications",
                    null,
                    cv,
                    SQLiteDatabase.CONFLICT_REPLACE
                )
                pruneLocked(db, nowMs)
                true
            }
        }.getOrDefault(true)
    }

    private fun pruneLocked(db: SQLiteDatabase, nowMs: Long) {
        val cutoff = nowMs - SAME_KEY_TTL_MS
        db.delete("seen_notifications", "seen_at_ms < ?", arrayOf(cutoff.toString()))
        db.execSQL(
            """
            DELETE FROM seen_notifications
            WHERE fingerprint NOT IN (
                SELECT fingerprint FROM seen_notifications
                ORDER BY seen_at_ms DESC
                LIMIT $MAX_ROWS
            )
            """.trimIndent()
        )
    }

    @Synchronized
    fun clearAll() {
        runCatching {
            writableDatabase.delete("seen_notifications", null, null)
        }
    }

    companion object {
        private const val DB_NAME = "rustlink_notif_dedupe.db"
        private const val DB_VERSION = 1
        private const val SAME_KEY_TTL_MS = 7L * 24L * 60L * 60L * 1000L
        private const val EMPTY_KEY_TTL_MS = 24L * 60L * 60L * 1000L
        private const val CONTENT_DUP_WINDOW_MS = 60L * 1000L
        private const val MAX_ROWS = 2000

        fun fingerprint(appName: String, title: String, body: String): String {
            val md = MessageDigest.getInstance("SHA-256")
            val norm = "${appName.trim().lowercase()}\u0000${title.trim()}\u0000${body.trim()}"
            return md.digest(norm.toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it) }
        }
    }
}

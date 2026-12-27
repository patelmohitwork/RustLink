package io.rustlink.companion

import android.app.Application
import androidx.appcompat.app.AppCompatDelegate
import io.rustlink.companion.model.ThemeMode
import io.rustlink.companion.security.SecureStore

class RustLinkApp : Application() {
    lateinit var store: SecureStore
        private set

    override fun onCreate() {
        super.onCreate()
        store = SecureStore(this)
        applyTheme(store.loadSettings().themeMode)
    }

    fun applyTheme(mode: ThemeMode) {
        AppCompatDelegate.setDefaultNightMode(
            when (mode) {
                ThemeMode.LIGHT -> AppCompatDelegate.MODE_NIGHT_NO
                ThemeMode.DARK -> AppCompatDelegate.MODE_NIGHT_YES
                ThemeMode.SYSTEM -> AppCompatDelegate.MODE_NIGHT_FOLLOW_SYSTEM
            }
        )
    }
}

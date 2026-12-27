package work.mohitpatel.rustlink

import android.app.Application
import androidx.appcompat.app.AppCompatDelegate
import work.mohitpatel.rustlink.model.ThemeMode
import work.mohitpatel.rustlink.security.SecureStore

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

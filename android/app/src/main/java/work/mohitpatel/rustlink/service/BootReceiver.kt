package work.mohitpatel.rustlink.service

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import work.mohitpatel.rustlink.RustLinkApp

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        if (action != Intent.ACTION_BOOT_COMPLETED && action != Intent.ACTION_MY_PACKAGE_REPLACED) {
            return
        }
        val store = (context.applicationContext as RustLinkApp).store
        if (store.loadSettings().startOnBoot && store.getActivePc() != null) {
            RustLinkSyncService.start(context)
        }
    }
}

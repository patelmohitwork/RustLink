package work.mohitpatel.rustlink

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import work.mohitpatel.rustlink.model.EndpointKind
import work.mohitpatel.rustlink.model.NetworkEndpoint
import work.mohitpatel.rustlink.model.ThemeMode
import work.mohitpatel.rustlink.model.TransferKind
import work.mohitpatel.rustlink.sync.NotificationDedupeDb

class RustLinkUnitTest {

    @Test
    fun notificationFingerprintNormalizesAppAndTrimsFields() {
        val a = NotificationDedupeDb.fingerprint("WhatsApp", " Mom ", "Hi there ")
        val b = NotificationDedupeDb.fingerprint("whatsapp", "Mom", "Hi there")
        assertEquals(64, a.length)
        assertTrue(a.all { it in '0'..'9' || it in 'a'..'f' })
        assertEquals(a, b)
    }

    @Test
    fun notificationFingerprintSeparatesDifferentContentAndFields() {
        val base = NotificationDedupeDb.fingerprint("Messages", "Alice", "Hello")
        val updated = NotificationDedupeDb.fingerprint("Messages", "Alice", "Hello!")
        val swapped = NotificationDedupeDb.fingerprint("Messages", "Hello", "Alice")
        val otherApp = NotificationDedupeDb.fingerprint("WhatsApp", "Alice", "Hello")
        assertNotEquals(base, updated)
        assertNotEquals(base, swapped)
        assertNotEquals(base, otherApp)
    }

    @Test
    fun endpointPriorityPrefersLanWifiTailscaleVpnOther() {
        val eps = listOf(
            NetworkEndpoint(EndpointKind.OTHER, "Other", "10.0.0.5"),
            NetworkEndpoint(EndpointKind.VPN, "VPN", "10.8.0.2"),
            NetworkEndpoint(EndpointKind.TAILSCALE, "Tailscale", "100.100.1.2"),
            NetworkEndpoint(EndpointKind.WIFI, "Wi-Fi", "192.168.1.5"),
            NetworkEndpoint(EndpointKind.LAN, "Ethernet", "192.168.1.2")
        ).sortedWith(compareBy({ it.kind.priority }, { it.ip }))
        assertEquals(
            listOf(
                EndpointKind.LAN,
                EndpointKind.WIFI,
                EndpointKind.TAILSCALE,
                EndpointKind.VPN,
                EndpointKind.OTHER
            ),
            eps.map { it.kind }
        )
    }

    @Test
    fun enumRoundTripValuesRemainStable() {
        assertEquals(TransferKind.FILE, TransferKind.valueOf("FILE"))
        assertEquals(TransferKind.PHOTO, TransferKind.valueOf("PHOTO"))
        assertEquals(ThemeMode.DARK, ThemeMode.valueOf("DARK"))
        assertEquals(ThemeMode.SYSTEM, ThemeMode.valueOf("SYSTEM"))
    }
}

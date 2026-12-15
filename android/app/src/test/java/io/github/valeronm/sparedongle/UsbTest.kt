package io.github.valeronm.sparedongle

import java.io.File
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class UsbTest {
    @Test
    fun theAppLooksForTheDongleTheNativeLibraryTalksTo() {
        val shared = JSONObject(File(System.getProperty("sparedongle.usb")!!).readText())
        assertEquals(
            listOf(shared.getInt("vid"), shared.getInt("pid"), shared.getInt("reportLen")),
            listOf(Dongle.VID, Dongle.PID, Dongle.REPORT_LEN),
        )
    }
}

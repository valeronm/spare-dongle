package io.github.valeronm.sparedongle

import java.io.File
import org.json.JSONException
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class ReadingTest {
    private val shared = File(System.getProperty("sparedongle.reading")!!).readText()

    private fun snapshot(edit: JSONObject.() -> Unit = {}): String = JSONObject(shared).apply(edit).toString()

    private val JSONObject.snapshotStatus get() = getJSONObject("snapshot").getJSONObject("status")
    private val JSONObject.keyboard get() = snapshotStatus.getJSONArray("devices").getJSONObject(0)

    @Test
    fun theReadingTheNativeLibraryWritesParsesIntoItsModel() {
        assertEquals(
            Reading.Snapshot(
                StatusModel(
                    protocol = ProtocolCode.Nuphy,
                    link = LinkCode.Connected,
                    usb = Usb.Live,
                    devices = listOf(
                        DeviceStatus(
                            0,
                            DeviceKind.Keyboard,
                            "MX Keys",
                            LinkCode.Connected,
                            Signal(-71, SignalQuality.Fair, 2),
                            BatteryLevel(85, false),
                            Charge.Charging,
                        ),
                    ),
                ),
                DongleModel(
                    firmware = Version(0, 12, 0),
                    bootloader = Bootloader.Adafruit(Version(0, 6, 0)),
                    softdevice = SoftDevice.Named(140, Version(6, 1, 1)),
                    uptime = Uptime(50, 2, 25, 19),
                    resetCauses = listOf(ResetCause.Pin),
                    counters = listOf(
                        CounterValue(CounterKey.Invalid, 1),
                        CounterValue(CounterKey.Dropped, 2),
                        CounterValue(CounterKey.UsbRetries, 5),
                        CounterValue(CounterKey.Merges, 6),
                        CounterValue(CounterKey.Surveys, 7),
                    ),
                    history = History(1440, 512),
                ),
            ),
            parseReading(snapshot()),
        )
    }

    @Test
    fun aMissingKeyFails() {
        assertThrows(JSONException::class.java) { parseReading(snapshot { keyboard.remove("charge") }) }
    }

    @Test
    fun anExplicitNullReadsAsNull() {
        val reading = parseReading(snapshot { keyboard.put("charge", JSONObject.NULL) }) as Reading.Snapshot
        assertNull(reading.status.devices[0].charge)
    }

    @Test
    fun aSlotThatTakesAnyDeviceHasNoKind() {
        val reading = parseReading(snapshot { keyboard.put("kind", JSONObject.NULL) }) as Reading.Snapshot
        assertNull(reading.status.devices[0].kind)
    }

    @Test
    fun anUnknownEnumValueFails() {
        assertThrows(JSONException::class.java) { parseReading(snapshot { snapshotStatus.put("link", "asleep") }) }
    }

    @Test
    fun aVersionMismatchParsesIntoBothVersionsAndTheOlderSide() {
        assertEquals(
            Reading.Mismatch(dongle = 3, app = 4, older = Side.Dongle),
            parseReading("""{"mismatch": {"dongle": 3, "app": 4, "older": "dongle"}}"""),
        )
    }
}

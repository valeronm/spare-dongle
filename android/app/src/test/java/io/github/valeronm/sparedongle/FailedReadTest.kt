package io.github.valeronm.sparedongle

import java.io.File
import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Test

class FailedReadTest {
    private val shown = parseReading(File(System.getProperty("sparedongle.reading")!!).readText()) as Reading.Snapshot

    @Test
    fun aFailedReadKeepsTheLastStatusWithItsReason() {
        assertEquals(UiState.Ready(shown, failure = "timed out"), afterFailedRead(IOException("timed out"), shown))
    }

    @Test
    fun aFailedFirstReadShowsItsReason() {
        assertEquals(UiState.Message(MessageKind.ReadFailed("timed out")), afterFailedRead(IOException("timed out"), null))
    }

    @Test
    fun aLostDongleShowsItsReasonInPlaceOfTheStatus() {
        assertEquals(UiState.Message(MessageKind.ReadFailed("gone")), afterFailedRead(LostException("gone"), shown))
    }
}

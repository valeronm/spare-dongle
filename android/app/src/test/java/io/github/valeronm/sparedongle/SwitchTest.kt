package io.github.valeronm.sparedongle

import org.junit.Assert.assertEquals
import org.junit.Test

class SwitchTest {
    private fun snapshot(protocol: ProtocolCode) = Reading.Snapshot(
        StatusModel(protocol, LinkCode.Connected, Usb.Live, emptyList()),
        DongleModel(
            firmware = Version(1, 2, 3),
            bootloader = Bootloader.Nordic,
            softdevice = SoftDevice.Absent,
            uptime = Uptime(null, 0, 0, 0),
            resetCauses = emptyList(),
            counters = emptyList(),
            history = History(0, 0),
        ),
    )

    private fun ready(protocol: ProtocolCode) = UiState.Ready(snapshot(protocol))

    private val switch = PendingSwitch(ProtocolCode.Unifying, deadline = 15_000)

    @Test
    fun theFirstReadyOnTheTargetEndsTheSwitchAnnouncingIt() {
        assertEquals(Step.Announce(Notice.Switched(ProtocolCode.Unifying)), switch.onState(ready(ProtocolCode.Unifying)))
    }

    @Test
    fun aReadyOnAnotherProtocolWaits() {
        assertEquals(
            listOf(Step.Wait, Step.Wait),
            listOf(ProtocolCode.Nuphy, ProtocolCode.Bluetooth).map { switch.onState(ready(it)) },
        )
    }

    @Test
    fun aDetachWaits() {
        assertEquals(Step.Wait, switch.onState(UiState.Message(MessageKind.PlugIn)))
    }

    @Test
    fun aUsbPromptPausesTheDeadline() {
        assertEquals(Step.Pause, switch.onState(UiState.Message(MessageKind.Waiting)))
    }

    @Test
    fun theFirstStateAfterTheUsbPromptGivesTheDongleTheWholeWaitAgain() {
        val paused = switch.copy(deadline = null)
        assertEquals(
            listOf(null, switch.copy(deadline = 40_000 + SWITCH_WAIT_MS), switch.copy(deadline = 40_000 + SWITCH_WAIT_MS)),
            listOf(UiState.Message(MessageKind.Waiting), UiState.Message(MessageKind.CannotOpen(null)), ready(ProtocolCode.Nuphy))
                .map { paused.resumed(it, now = 40_000) },
        )
    }

    @Test
    fun aRunningDeadlineIsNotRestarted() {
        assertEquals(null, switch.resumed(ready(ProtocolCode.Nuphy), now = 40_000))
    }

    @Test
    fun aFailedOpenOrReadRetries() {
        val kinds = listOf(MessageKind.CannotOpen("claim failed"), MessageKind.ReadFailed("timed out"))
        assertEquals(kinds.map { Step.Retry }, kinds.map { switch.onState(UiState.Message(it)) })
    }

    @Test
    fun aDenialOrAVersionMismatchEndsTheSwitchShowingItself() {
        val kinds = listOf(MessageKind.Denied, MessageKind.Outdated(Reading.Mismatch(dongle = 4, app = 3, older = Side.App)))
        assertEquals(kinds.map { Step.End }, kinds.map { switch.onState(UiState.Message(it)) })
    }

    @Test
    fun theDeadlineWithAStatusFromTheOpenSessionLeavesTheDongleUnswitched() {
        assertEquals(
            Step.Announce(Notice.SwitchFailed),
            switch.onDeadline(ready(ProtocolCode.Nuphy), readBy = 2, open = 2),
        )
    }

    @Test
    fun theDeadlineWithAStatusFromAnEarlierSessionFindsTheDongleNotBack() {
        assertEquals(
            listOf(Step.Show(MessageKind.NotBack), Step.Show(MessageKind.NotBack)),
            listOf(2, null).map { open -> switch.onDeadline(ready(ProtocolCode.Nuphy), readBy = 1, open = open) },
        )
    }

    @Test
    fun theDeadlineWithoutAStatusInHandFindsTheDongleNotBack() {
        val states = listOf(UiState.Message(MessageKind.ReadFailed("timed out")), UiState.Message(MessageKind.PlugIn), null)
        assertEquals(
            states.map { Step.Show(MessageKind.NotBack) },
            states.map { switch.onDeadline(it, readBy = 1, open = 1) },
        )
    }

    @Test
    fun theDeadlineWithAStatusKeptBesideAFailedReadFindsTheDongleNotBack() {
        val kept = UiState.Ready(snapshot(ProtocolCode.Nuphy), failure = "timed out")
        assertEquals(Step.Show(MessageKind.NotBack), switch.onDeadline(kept, readBy = 1, open = 1))
    }

    @Test
    fun aRestoredSwitchKeepsItsDeadline() {
        assertEquals(switch, restoredSwitch(ProtocolCode.Unifying, deadline = 15_000, now = 14_999))
    }

    @Test
    fun aRestoredSwitchPastItsDeadlineIsDropped() {
        assertEquals(
            listOf(null, null),
            listOf(15_000L, 20_000L).map { restoredSwitch(ProtocolCode.Unifying, deadline = 15_000, now = it) },
        )
    }

    @Test
    fun aSavedStateWithoutATargetRestoresNoSwitch() {
        assertEquals(null, restoredSwitch(null, deadline = 15_000, now = 0))
    }

    @Test
    fun aSwitchSavedWhileUsbAccessWasAskedStaysPaused() {
        assertEquals(switch.copy(deadline = null), restoredSwitch(ProtocolCode.Unifying, deadline = null, now = 40_000))
    }

    @Test
    fun theDialogListsEveryProtocolBesidesTheRunningOne() {
        assertEquals(listOf(ProtocolCode.Unifying, ProtocolCode.Bluetooth), switchTargets(ProtocolCode.Nuphy))
    }

    @Test
    fun whileSwitchingThePageShowsTheSwitchAndWhetherUsbAccessIsAsked() {
        assertEquals(
            listOf(
                Page.Switching(ProtocolCode.Unifying, askingAccess = false),
                Page.Switching(ProtocolCode.Unifying, askingAccess = true),
                Page.Switching(ProtocolCode.Unifying, askingAccess = false),
            ),
            listOf(
                ready(ProtocolCode.Nuphy),
                UiState.Message(MessageKind.Waiting),
                UiState.Message(MessageKind.PlugIn),
            ).map { page(it, Screen.Details, switch, answered = true) },
        )
    }

    @Test
    fun withoutASwitchThePageFollowsTheState() {
        val ready = ready(ProtocolCode.Nuphy)
        assertEquals(
            listOf(Page.Details(ready.snapshot), Page.Message(MessageKind.Waiting)),
            listOf(ready, UiState.Message(MessageKind.Waiting)).map { page(it, Screen.Details, null, answered = true) },
        )
    }

    @Test
    fun aShownNoticeClearsOnlyItself() {
        val switched = Notice.Switched(ProtocolCode.Unifying)
        assertEquals(
            listOf(null, Notice.SwitchFailed),
            listOf(switched, Notice.SwitchFailed).map { afterShown(it, shown = switched) },
        )
    }

    @Test
    fun aNewSessionKeepsTheStatusOnScreen() {
        val shown = ready(ProtocolCode.Nuphy)
        assertEquals(shown.snapshot, statusToKeep(shown, switch = null))
    }

    @Test
    fun aNewSessionDuringASwitchKeepsNoStatusSoItsFailuresRetry() {
        assertEquals(null, statusToKeep(ready(ProtocolCode.Nuphy), switch))
    }

    @Test
    fun theStatusPageOffersEveryOtherProtocolFromAStatusThatAnswered() {
        val ready = ready(ProtocolCode.Nuphy)
        assertEquals(
            Page.Status(ready.snapshot, null, listOf(ProtocolCode.Unifying, ProtocolCode.Bluetooth)),
            page(ready, Screen.Status, null, answered = true),
        )
    }

    @Test
    fun theStatusPageOffersNoSwitchFromAStatusThatDidNotAnswer() {
        val ready = ready(ProtocolCode.Nuphy)
        assertEquals(Page.Status(ready.snapshot, null, emptyList()), page(ready, Screen.Status, null, answered = false))
    }

    @Test
    fun aStatusKeptBesideAFailedReadDoesNotAnswer() {
        assertEquals(false, answeredBy(UiState.Ready(snapshot(ProtocolCode.Nuphy), failure = "timed out"), readBy = 1, open = 1))
    }
}

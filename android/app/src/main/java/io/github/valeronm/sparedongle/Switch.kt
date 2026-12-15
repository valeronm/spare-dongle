package io.github.valeronm.sparedongle

sealed interface Notice {
    data class Switched(val protocol: ProtocolCode) : Notice
    data object SwitchFailed : Notice
}

sealed interface Step {
    data object Wait : Step
    data object Pause : Step
    data object Retry : Step
    data object End : Step
    data class Announce(val notice: Notice) : Step
    data class Show(val kind: MessageKind) : Step
}

// The dongle's reboot-to-enumeration time on a phone is unmeasured; this is a guess.
const val SWITCH_WAIT_MS = 15_000L

/**
 * [deadline] is on the `SystemClock.elapsedRealtime` clock, and null while Android asks for USB access or the app is
 * paused.
 */
data class PendingSwitch(val target: ProtocolCode, val deadline: Long?) {
    /** A restart passes through failed opens and reads, a detach and a new USB prompt. */
    fun onState(state: UiState): Step = when (state) {
        is UiState.Ready ->
            if (state.snapshot.status.protocol == target) Step.Announce(Notice.Switched(target)) else Step.Wait
        is UiState.Message -> when (state.kind) {
            MessageKind.PlugIn -> Step.Wait
            MessageKind.Waiting -> Step.Pause
            is MessageKind.CannotOpen, is MessageKind.ReadFailed -> Step.Retry
            MessageKind.Denied, is MessageKind.Outdated, MessageKind.NotBack -> Step.End
        }
    }

    /** Time a person takes to answer Android is not the dongle's. */
    fun resumed(state: UiState, now: Long): PendingSwitch? =
        if (deadline == null && state != UiState.Message(MessageKind.Waiting)) copy(deadline = now + SWITCH_WAIT_MS) else null

    /** A dongle still answering at the deadline stayed on a protocol other than [target]. */
    fun <S : Any> onDeadline(ui: UiState?, readBy: S?, open: S?): Step =
        if (answeredBy(ui, readBy, open)) {
            Step.Announce(Notice.SwitchFailed)
        } else {
            Step.Show(MessageKind.NotBack)
        }
}

/** Null when [deadline] has passed or no switch was saved. */
fun restoredSwitch(target: ProtocolCode?, deadline: Long?, now: Long): PendingSwitch? =
    if (target != null && (deadline == null || deadline > now)) PendingSwitch(target, deadline) else null

/** A notice set while [shown] was showing outlives it. */
fun afterShown(current: Notice?, shown: Notice): Notice? = current.takeIf { it != shown }

/** A switch retries a failed read, which a kept status would turn into a [UiState.Ready]. */
fun statusToKeep(ui: UiState?, switch: PendingSwitch?): Reading.Snapshot? =
    if (switch == null) (ui as? UiState.Ready)?.snapshot else null

/**
 * A failed read keeps a status read earlier, maybe by another session, so [ui] answers only if [readBy] is the session
 * still [open] and its read succeeded.
 */
fun <S : Any> answeredBy(ui: UiState?, readBy: S?, open: S?): Boolean =
    open != null && readBy == open && ui is UiState.Ready && ui.failure == null

fun switchTargets(running: ProtocolCode): List<ProtocolCode> = ProtocolCode.entries.filter { it != running }

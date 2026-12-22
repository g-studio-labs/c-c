package dev.guzstudio.cac

import dev.guzstudio.cac.calls.CallMic
import dev.guzstudio.cac.calls.callMic
import org.junit.Assert.assertEquals
import org.junit.Test

class CallMicTest {
    /** Catches: «open» said while a phone call has the audio, and «on hold» said of a microphone the person closed. */
    @Test
    fun saysOpenOnlyWhenTheOthersHear() {
        assertEquals(CallMic.OPEN, callMic(asked = true, interrupted = false, listenOnly = false))
        assertEquals(CallMic.ON_HOLD, callMic(asked = true, interrupted = true, listenOnly = false))
        assertEquals(CallMic.CLOSED, callMic(asked = false, interrupted = true, listenOnly = false))
        assertEquals(CallMic.NONE, callMic(asked = false, interrupted = false, listenOnly = true))
    }
}

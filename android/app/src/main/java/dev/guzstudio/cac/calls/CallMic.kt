package dev.guzstudio.cac.calls

/** Whether the others hear this phone. What every screen and the notification say comes from here. */
enum class CallMic {
    OPEN,
    CLOSED,

    /** The person left it open, but a phone call or another app has the audio: nobody hears them. */
    ON_HOLD,

    /** No microphone to open: here only to listen. */
    NONE,
}

/** [asked]: what the person chose. [interrupted]: another call or app has the audio. */
fun callMic(asked: Boolean, interrupted: Boolean, listenOnly: Boolean): CallMic = when {
    listenOnly -> CallMic.NONE
    !asked -> CallMic.CLOSED
    interrupted -> CallMic.ON_HOLD
    else -> CallMic.OPEN
}

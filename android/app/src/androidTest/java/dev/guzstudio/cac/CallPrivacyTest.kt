package dev.guzstudio.cac

import android.Manifest
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.util.Log
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.guzstudio.cac.calls.LiveKitCallEngine
import io.livekit.android.LiveKit
import io.livekit.android.room.Room
import io.livekit.android.room.participant.RemoteParticipant
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.room.track.Track
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.cac_core.VoiceEvent

/**
 * What the others in the room get from this phone. Skipped unless `lkUrl`,
 * `lkToken` (the phone) and `lkWatcher` (someone else in the same room) are given.
 */
@RunWith(AndroidJUnit4::class)
class CallPrivacyTest {
    private val arguments = InstrumentationRegistry.getArguments()

    /** Catches: a microphone published open on joining, before the core asks, and a camera left on by a quick on and off. */
    @Test
    fun nothingIsPublishedUntilTheCoreAsks() = runBlocking {
        val url = arguments.getString("lkUrl")
        val token = arguments.getString("lkToken")
        val watcher = arguments.getString("lkWatcher")
        assumeTrue(url != null && token != null && watcher != null)
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        for (permission in listOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.CAMERA)) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, permission)
        }
        val reported = CopyOnWriteArrayList<VoiceEvent>()
        val engine = LiveKitCallEngine(context, { reported.add(it) }, {})
        val outside = LiveKit.create(context)
        // The call's service can only start from the foreground.
        ActivityScenario.launch(MainActivity::class.java).use {
            try {
                outside.connect(url!!, watcher!!)
                val me = engine.join(url, token!!)
                delay(3_000)
                assertEquals("open on joining", false, outside.open(me, Track.Source.MICROPHONE))

                engine.setMic(true)
                outside.until(me, Track.Source.MICROPHONE, open = true)
                engine.setMic(false)
                outside.until(me, Track.Source.MICROPHONE, open = false)

                // The others, as this phone tells them: an open microphone, and none at all.
                val them = outside.localParticipant.identity!!.value
                outside.localParticipant.setMicrophoneEnabled(true)
                reported.untilMuted(them, muted = false)
                val microphone = outside.localParticipant.getTrackPublication(Track.Source.MICROPHONE)!!.track as LocalAudioTrack
                outside.localParticipant.unpublishTrack(microphone)
                reported.untilMuted(them, muted = true)

                engine.setCamera(true)
                engine.setCamera(false)
                withTimeout(30_000) { while (reported.lastOrNull { it is VoiceEvent.Video }?.let { (it as VoiceEvent.Video).enabled } != false) delay(100) }
                delay(2_000)
                assertEquals("left on by a quick on and off", false, outside.open(me, Track.Source.CAMERA))
            } finally {
                engine.leave()
                outside.disconnect()
                outside.release()
            }
        }
    }

    /**
     * Another app takes the audio, as a phone call does. With `phoneCall` a real
     * one does it: whoever runs the test makes and ends it when the log says so.
     * Catches: a microphone still open during it, and one that opens again
     * after it although the person closed it meanwhile.
     */
    @Test
    fun aPhoneCallClosesTheMicrophone() = runBlocking {
        val url = arguments.getString("lkUrl")
        val token = arguments.getString("lkToken")
        val watcher = arguments.getString("lkWatcher")
        assumeTrue(url != null && token != null && watcher != null)
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.RECORD_AUDIO)
        val phone = arguments.getString("phoneCall") != null
        val manager = context.getSystemService(AudioManager::class.java)
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setOnAudioFocusChangeListener {}.build()
        fun take() = if (phone) Log.i("CallPrivacy", "CALL NOW").let {} else manager.requestAudioFocus(focus).let {}
        fun give() = if (phone) Log.i("CallPrivacy", "END NOW").let {} else manager.abandonAudioFocusRequest(focus).let {}
        val engine = LiveKitCallEngine(context, {}, {})
        val outside = LiveKit.create(context)
        ActivityScenario.launch(MainActivity::class.java).use {
            try {
                outside.connect(url!!, watcher!!)
                val me = engine.join(url, token!!)
                engine.setMic(true)
                outside.until(me, Track.Source.MICROPHONE, open = true)

                take()
                outside.until(me, Track.Source.MICROPHONE, open = false)
                repeat(50) {
                    assertEquals("open during the phone call", false, outside.open(me, Track.Source.MICROPHONE))
                    delay(100)
                }
                give()
                outside.until(me, Track.Source.MICROPHONE, open = true)

                take()
                outside.until(me, Track.Source.MICROPHONE, open = false)
                engine.setMic(false)
                give()
                withTimeout(30_000) { while (engine.audio.value.interrupted) delay(100) }
                delay(3_000)
                assertEquals("closed during the phone call and open after it", false, outside.open(me, Track.Source.MICROPHONE))
            } finally {
                engine.leave()
                outside.disconnect()
                outside.release()
            }
        }
    }

    private suspend fun List<VoiceEvent>.untilMuted(identity: String, muted: Boolean) = withTimeout(30_000) {
        while ((lastOrNull { it is VoiceEvent.Muted && it.identity == identity } as? VoiceEvent.Muted)?.muted != muted) delay(100)
    }

    private fun Room.open(identity: String, source: Track.Source): Boolean {
        val phone: RemoteParticipant? = remoteParticipants.values.firstOrNull { it.identity?.value == identity }
        return phone?.getTrackPublication(source)?.muted == false
    }

    private suspend fun Room.until(identity: String, source: Track.Source, open: Boolean) =
        withTimeout(30_000) { while (open(identity, source) != open) delay(100) }
}

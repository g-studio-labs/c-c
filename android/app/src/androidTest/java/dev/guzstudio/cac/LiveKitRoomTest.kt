package dev.guzstudio.cac

import android.Manifest
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.livekit.android.LiveKit
import io.livekit.android.room.track.RemoteAudioTrack
import io.livekit.android.room.track.Track
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import livekit.org.webrtc.AudioTrackSink
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The call SDK against a disposable LiveKit server with someone publishing a tone.
 * Skipped unless `lkUrl` and `lkToken` are given as instrumentation arguments.
 */
@RunWith(AndroidJUnit4::class)
class LiveKitRoomTest {
    @Test
    fun publishesTheMicrophoneAndHearsTheOtherParticipant() = runBlocking {
        val arguments = InstrumentationRegistry.getArguments()
        val url = arguments.getString("lkUrl")
        val token = arguments.getString("lkToken")
        assumeTrue(url != null && token != null)
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.RECORD_AUDIO)

        val room = LiveKit.create(context)
        val loudest = AtomicInteger()
        val sink = AudioTrackSink { data, bits, _, _, _, _ ->
            check(bits == 16)
            val samples = data.duplicate().order(ByteOrder.nativeOrder()).asShortBuffer()
            while (samples.hasRemaining()) loudest.getAndAccumulate(Math.abs(samples.get().toInt()), ::maxOf)
        }
        try {
            room.connect(url!!, token!!)
            assertTrue(room.localParticipant.setMicrophoneEnabled(true))
            val heard = withTimeout(30_000) {
                var track: RemoteAudioTrack? = null
                while (track == null) {
                    delay(200)
                    track = room.remoteParticipants.values
                        .firstNotNullOfOrNull { it.getTrackPublication(Track.Source.MICROPHONE)?.track as? RemoteAudioTrack }
                }
                track
            }
            heard.addSink(sink)
            withTimeout(20_000) { while (loudest.get() < 1000) delay(200) }
            heard.removeSink(sink)
            // Time for the script outside to ask the server what it is receiving.
            delay(arguments.getString("lkHold")?.toLong() ?: 0)
        } finally {
            room.disconnect()
            room.release()
        }
    }
}

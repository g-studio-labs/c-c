package dev.guzstudio.cac.calls

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioManager
import com.twilio.audioswitch.AudioDevice
import dev.guzstudio.cac.core.CallEngine
import dev.guzstudio.cac.core.CallEngineException
import io.livekit.android.LiveKit
import io.livekit.android.RoomOptions
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.Room
import io.livekit.android.room.participant.Participant
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoTrack
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import livekit.org.webrtc.RendererCommon
import uniffi.cac_core.VideoSource
import uniffi.cac_core.VoiceEvent

/** Where the sound of the call can go. */
enum class AudioRoute { BLUETOOTH, HEADSET, SPEAKER, EARPIECE }

/** What only the phone knows about the call: the core's state does not carry it. */
data class CallAudio(
    val routes: List<AudioRoute> = emptyList(),
    val route: AudioRoute? = null,
    /** Another call or app took the audio: the microphone and the speaker wait. */
    val interrupted: Boolean = false,
)

/**
 * The media of a call, with LiveKit's SDK. It decides nothing: it does what the
 * core asks and tells it what happens in the room. Everything that touches the
 * room runs on the main thread.
 */
class LiveKitCallEngine(
    private val context: Context,
    private val report: (VoiceEvent) -> Unit,
    private val metadata: (String) -> Unit,
) : CallEngine {
    private val scope: CoroutineScope = MainScope()
    private var room: Room? = null
    private var events: Job? = null
    private var micWanted = false
    private var deaf = false

    private val heard = MutableStateFlow(CallAudio())
    val audio: StateFlow<CallAudio> = heard

    /** Goes up when a video appears or goes away, so a tile looks for its track again. */
    private val videos = MutableStateFlow(0)
    val videoChanges: StateFlow<Int> = videos

    override suspend fun join(url: String, token: String): String = withContext(Dispatchers.Main) {
        end()
        val joining = LiveKit.create(context, RoomOptions(adaptiveStream = true, dynacast = true))
        room = joining
        // Closed until the core asks: whoever joins may have muted while this was connecting.
        micWanted = false
        deaf = false
        try {
            joining.setMicrophoneMute(true)
            prepareAudio(joining)
            events = scope.launch(start = CoroutineStart.UNDISPATCHED) { joining.events.collect { onEvent(joining, it) } }
            joining.connect(url, token)
            check(room === joining)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            if (room === joining) end()
            throw CallEngineException.Failed("voice-connect")
        }
        val me = joining.localParticipant.identity?.value.orEmpty()
        val microphone = granted(Manifest.permission.RECORD_AUDIO)
        // Before the core opens the microphone: the service is what lets the microphone run with the screen off.
        CallService.start(context, microphone = microphone, camera = false)
        if (!microphone) report(VoiceEvent.MicUnavailable("voice-mic-denied"))
        joining.remoteParticipants.values.forEach { announce(it) }
        metadata(joining.metadata.orEmpty())
        me
    }

    override suspend fun leave() = withContext(Dispatchers.Main) { end() }

    override fun setMic(on: Boolean) {
        scope.launch {
            micWanted = on
            applyMic()
        }
    }

    override fun setDeaf(on: Boolean) {
        scope.launch {
            deaf = on
            room?.setSpeakerMute(deaf || heard.value.interrupted)
        }
    }

    override fun setCamera(on: Boolean) {
        scope.launch {
            val now = room ?: return@launch
            val me = now.localParticipant.identity?.value ?: return@launch
            if (on && !granted(Manifest.permission.CAMERA)) {
                report(VoiceEvent.VideoFailed(VideoSource.CAMERA, "voice-camera-denied"))
                return@launch
            }
            if (on) CallService.start(context, granted(Manifest.permission.RECORD_AUDIO), camera = true)
            val done = runCatching { now.localParticipant.setCameraEnabled(on) }.getOrDefault(false)
            if (room !== now) return@launch
            if (!on) CallService.start(context, granted(Manifest.permission.RECORD_AUDIO), camera = false)
            if (on && !done) {
                report(VoiceEvent.VideoFailed(VideoSource.CAMERA, "voice-camera-busy"))
            } else {
                report(VoiceEvent.Video(me, VideoSource.CAMERA, on))
            }
            videos.value++
        }
    }

    /** Front camera to back and the other way round. */
    fun flipCamera() {
        val track = room?.localParticipant?.getTrackPublication(Track.Source.CAMERA)?.track as? LocalVideoTrack ?: return
        track.switchCamera()
    }

    fun selectRoute(route: AudioRoute) {
        val handler = room?.audioSwitchHandler ?: return
        handler.availableAudioDevices.firstOrNull { it.route() == route }?.let(handler::selectDevice)
    }

    /** Call once per view, before adding a track to it. */
    fun prepare(view: io.livekit.android.renderer.TextureViewRenderer, fill: Boolean) {
        room?.initVideoRenderer(view)
        view.setScalingType(if (fill) RendererCommon.ScalingType.SCALE_ASPECT_FILL else RendererCommon.ScalingType.SCALE_ASPECT_FIT)
    }

    fun videoTrack(identity: String, source: VideoSource): VideoTrack? {
        val now = room ?: return null
        val kind = if (source == VideoSource.CAMERA) Track.Source.CAMERA else Track.Source.SCREEN_SHARE
        val participant: Participant = if (now.localParticipant.identity?.value == identity) {
            now.localParticipant
        } else {
            now.remoteParticipants.values.firstOrNull { it.identity?.value == identity } ?: return null
        }
        return participant.getTrackPublication(kind)?.track as? VideoTrack
    }

    private fun end() {
        val leaving = room ?: return
        room = null
        // First: leaving on purpose is not a disconnection to tell anyone about.
        events?.cancel()
        events = null
        leaving.disconnect()
        leaving.release()
        CallService.stop(context)
        heard.value = CallAudio()
        videos.value++
    }

    private fun prepareAudio(room: Room) {
        val handler = room.audioSwitchHandler ?: return
        // A meeting on a phone is heard out loud unless something is plugged in or paired.
        handler.preferredDeviceList = listOf(
            AudioDevice.BluetoothHeadset::class.java,
            AudioDevice.WiredHeadset::class.java,
            AudioDevice.Speakerphone::class.java,
            AudioDevice.Earpiece::class.java,
        )
        handler.registerAudioDeviceChangeListener { devices, selected ->
            scope.launch { heard.value = heard.value.copy(routes = devices.map { it.route() }, route = selected?.route()) }
        }
        // A phone call coming in takes the audio focus.
        handler.registerOnAudioFocusChangeListener { change ->
            scope.launch {
                val interrupted = change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT
                heard.value = heard.value.copy(interrupted = interrupted)
                room.setSpeakerMute(deaf || interrupted)
                applyMic()
            }
        }
    }

    private suspend fun applyMic() {
        val now = room ?: return
        if (!granted(Manifest.permission.RECORD_AUDIO)) return
        val open = micWanted && !heard.value.interrupted
        // At once: closing the track waits for whatever is still being published.
        now.setMicrophoneMute(!open)
        val done = runCatching { now.localParticipant.setMicrophoneEnabled(open) }.getOrDefault(false)
        if (open && !done && room === now && micWanted) report(VoiceEvent.MicUnavailable("voice-mic-open"))
    }

    private fun announce(participant: Participant) {
        val identity = participant.identity?.value ?: return
        report(VoiceEvent.Joined(identity, participant.name.orEmpty()))
        participant.getTrackPublication(Track.Source.MICROPHONE)?.let { report(VoiceEvent.Muted(identity, it.muted)) }
        for ((kind, source) in listOf(Track.Source.CAMERA to VideoSource.CAMERA, Track.Source.SCREEN_SHARE to VideoSource.SCREEN)) {
            participant.getTrackPublication(kind)?.let { report(VoiceEvent.Video(identity, source, it.track != null && !it.muted)) }
        }
        videos.value++
    }

    private fun onEvent(now: Room, event: RoomEvent) {
        when (event) {
            is RoomEvent.ParticipantConnected -> announce(event.participant)
            is RoomEvent.ParticipantDisconnected -> event.participant.identity?.value?.let { report(VoiceEvent.Left(it)) }
            is RoomEvent.ActiveSpeakersChanged -> {
                val me = now.localParticipant.identity?.value
                val speakers = event.speakers.mapNotNull { it.identity?.value }
                report(VoiceEvent.Speaking(speakers.filter { it != me }))
                report(VoiceEvent.SelfSpeaking(me in speakers))
            }
            is RoomEvent.TrackMuted -> muted(now, event.participant, event.publication.source, true)
            is RoomEvent.TrackUnmuted -> muted(now, event.participant, event.publication.source, false)
            is RoomEvent.TrackSubscribed -> {
                video(event.participant, event.publication.source, !event.publication.muted)
                if (event.publication.source == Track.Source.MICROPHONE) {
                    event.participant.identity?.value?.let { report(VoiceEvent.Muted(it, event.publication.muted)) }
                }
                // A track that arrives while deaf would otherwise be heard.
                if (deaf || heard.value.interrupted) now.setSpeakerMute(true)
            }
            // Without a track nobody hears them.
            is RoomEvent.TrackUnpublished -> muted(now, event.participant, event.publication.source, true)
            is RoomEvent.TrackUnsubscribed -> video(event.participant, event.publications.source, false)
            is RoomEvent.RoomMetadataChanged -> metadata(event.newMetadata.orEmpty())
            is RoomEvent.Disconnected -> {
                // The reason as the core writes them: `ParticipantRemoved`.
                val reason = event.reason.name.split('_').joinToString("") { it.lowercase().replaceFirstChar(Char::uppercase) }
                end()
                report(VoiceEvent.Disconnected(reason))
            }
            else -> Unit
        }
    }

    private fun muted(now: Room, participant: Participant, source: Track.Source, muted: Boolean) {
        // What is yours the core already knows from your own buttons.
        if (participant === now.localParticipant) return
        if (source == Track.Source.MICROPHONE) {
            participant.identity?.value?.let { report(VoiceEvent.Muted(it, muted)) }
        } else {
            video(participant, source, !muted)
        }
    }

    private fun video(participant: Participant, source: Track.Source, enabled: Boolean) {
        val identity = participant.identity?.value ?: return
        val kind = when (source) {
            Track.Source.CAMERA -> VideoSource.CAMERA
            Track.Source.SCREEN_SHARE -> VideoSource.SCREEN
            else -> return
        }
        report(VoiceEvent.Video(identity, kind, enabled))
        videos.value++
    }

    private fun granted(permission: String) = context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    private fun AudioDevice.route() = when (this) {
        is AudioDevice.BluetoothHeadset -> AudioRoute.BLUETOOTH
        is AudioDevice.WiredHeadset -> AudioRoute.HEADSET
        is AudioDevice.Speakerphone -> AudioRoute.SPEAKER
        is AudioDevice.Earpiece -> AudioRoute.EARPIECE
    }
}

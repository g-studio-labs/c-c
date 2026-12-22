package dev.guzstudio.cac.calls

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.ServiceCompat
import dev.guzstudio.cac.MainActivity
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.pickLocale
import dev.guzstudio.cac.repository
import dev.guzstudio.cac.ui.Texts
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch
import uniffi.cac_core.Locale

/**
 * Keeps the call alive with the app out of sight, and says so in a notification
 * that says whether the microphone is open, closes and opens it, and hangs up.
 * It lives exactly as long as the room does.
 */
class CallService : Service() {
    /** All the notification shows: it is posted again only when one of these changes. */
    private data class Shown(val room: String, val mic: CallMic, val locale: Locale)

    private val scope = MainScope()
    private var following: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() = scope.cancel()

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            HANG_UP -> hangUp()
            CLOSE_MIC -> setMic(open = false)
            OPEN_MIC -> setMic(open = true)
        }
        if (intent?.action != null) return START_NOT_STICKY
        val microphone = intent?.getBooleanExtra(MICROPHONE, false) == true
        val camera = intent?.getBooleanExtra(CAMERA, false) == true
        var types = 0
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (microphone) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            if (camera) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        }
        ServiceCompat.startForeground(this, NOTIFICATION, notification(shown()), types)
        if (following == null) following = scope.launch { follow() }
        return START_NOT_STICKY
    }

    /** Swiped out of the recent apps: nobody can see the call any more, so it ends. */
    override fun onTaskRemoved(rootIntent: Intent?) = hangUp()

    private fun hangUp() {
        val repository = repository
        CoroutineScope(Dispatchers.Default).launch { repository.core().leaveCall() }
    }

    /** Asks for what the button said, not for «the other way round»: a late tap never opens what was closed since. */
    private fun setMic(open: Boolean) {
        val repository = repository
        CoroutineScope(Dispatchers.Default).launch {
            val core = repository.core()
            if (core.call(Locale.EN).state.mic != open) core.toggleCallMic()
        }
    }

    private suspend fun follow() {
        combine(repository.ticks, repository.calls.audio) { _, _ -> shown() }.flowOn(Dispatchers.Default).distinctUntilChanged().collect {
            getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification(it))
        }
    }

    private fun shown(): Shown {
        val core = repository.coreNow
        val locale = pickLocale(core?.workspace()?.session?.locale, resources.configuration.locales[0]?.toLanguageTag())
        val call = core?.call(locale)
        val mic = call?.let { callMic(it.state.mic, repository.calls.audio.value.interrupted, it.listenOnly != null) } ?: CallMic.CLOSED
        return Shown(call?.roomName ?: getString(R.string.app_name), mic, locale)
    }

    private fun micAction(shown: Shown, texts: Texts): NotificationCompat.Action? {
        val (action, icon, label) = when (shown.mic) {
            CallMic.OPEN, CallMic.ON_HOLD -> Triple(CLOSE_MIC, R.drawable.ic_mic_off, "common:servers.mute")
            CallMic.CLOSED -> Triple(OPEN_MIC, R.drawable.ic_mic, "common:servers.unmute")
            CallMic.NONE -> return null
        }
        val tap = PendingIntent.getService(this, 2, Intent(this, CallService::class.java).setAction(action), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Action.Builder(icon, texts[label], tap).build()
    }

    private fun notification(shown: Shown): Notification {
        val texts = Texts(this, shown.locale)
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, getString(R.string.call_channel), NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE)
        val end = PendingIntent.getService(this, 1, Intent(this, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_phone)
            .setContentIntent(open)
            .setContentText(
                texts.resource(
                    when (shown.mic) {
                        CallMic.OPEN -> R.string.call_mic_open
                        CallMic.CLOSED -> R.string.call_mic_closed
                        CallMic.ON_HOLD -> R.string.call_mic_on_hold
                        CallMic.NONE -> R.string.call_mic_none
                    },
                ),
            )
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setStyle(NotificationCompat.CallStyle.forOngoingCall(Person.Builder().setName(shown.room).build(), end))
            .apply { micAction(shown, texts)?.let(::addAction) }
            .build()
    }

    companion object {
        private const val CHANNEL = "call"
        private const val NOTIFICATION = 1
        private const val HANG_UP = "dev.guzstudio.cac.HANG_UP"
        private const val CLOSE_MIC = "dev.guzstudio.cac.CLOSE_MIC"
        private const val OPEN_MIC = "dev.guzstudio.cac.OPEN_MIC"
        private const val MICROPHONE = "microphone"
        private const val CAMERA = "camera"

        fun start(context: Context, microphone: Boolean, camera: Boolean) {
            val intent = Intent(context, CallService::class.java).putExtra(MICROPHONE, microphone).putExtra(CAMERA, camera)
            // Refused when the app is already in the background: the call goes on while it is visible.
            runCatching { context.startForegroundService(intent) }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, CallService::class.java))
        }
    }
}

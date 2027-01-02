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
import dev.guzstudio.cac.repository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import uniffi.cac_core.Locale

/**
 * Keeps the call alive with the app out of sight, and says so in a notification
 * that can hang up. It lives exactly as long as the room does.
 */
class CallService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == HANG_UP) {
            hangUp()
            return START_NOT_STICKY
        }
        val microphone = intent?.getBooleanExtra(MICROPHONE, false) == true
        val camera = intent?.getBooleanExtra(CAMERA, false) == true
        var types = 0
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (microphone) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            if (camera) types = types or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        }
        ServiceCompat.startForeground(this, NOTIFICATION, notification(), types)
        return START_NOT_STICKY
    }

    /** Swiped out of the recent apps: nobody can see the call any more, so it ends. */
    override fun onTaskRemoved(rootIntent: Intent?) = hangUp()

    private fun hangUp() {
        val repository = repository
        CoroutineScope(Dispatchers.Default).launch { repository.core().leaveCall() }
    }

    private fun notification(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, getString(R.string.call_channel), NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE)
        val end = PendingIntent.getService(this, 1, Intent(this, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE)
        val name = repository.coreNow?.call(Locale.EN)?.roomName ?: getString(R.string.app_name)
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_phone)
            .setContentIntent(open)
            .setOngoing(true)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setStyle(NotificationCompat.CallStyle.forOngoingCall(Person.Builder().setName(name).build(), end))
            .build()
    }

    companion object {
        private const val CHANNEL = "call"
        private const val NOTIFICATION = 1
        private const val HANG_UP = "dev.guzstudio.cac.HANG_UP"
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

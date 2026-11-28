package dev.agora.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.ServiceCompat

/**
 * Runs while a call is open, so Android lets the microphone and the voices keep going with the screen off or the
 * app in the background (a foreground service of type microphone, with an ongoing notification).
 */
class CallService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val manager = getSystemService(NotificationManager::class.java)
    manager.createNotificationChannel(NotificationChannel(CHANNEL, "Chats", NotificationManager.IMPORTANCE_LOW))
    val open =
      PendingIntent.getActivity(
        this,
        0,
        Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE,
      )
    val title = intent?.getStringExtra(EXTRA_TITLE) ?: "Chat"
    val notification =
      Notification.Builder(this, CHANNEL)
        .setSmallIcon(android.R.drawable.ic_btn_speak_now)
        .setContentTitle(title)
        .setContentText("Chat in progress")
        .setContentIntent(open)
        .setOngoing(true)
        .build()
    runCatching {
      ServiceCompat.startForeground(this, 1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
    }
    return START_NOT_STICKY
  }

  companion object {
    private const val CHANNEL = "call"
    private const val EXTRA_TITLE = "title"

    fun start(context: Context, title: String) {
      runCatching {
        context.startForegroundService(Intent(context, CallService::class.java).putExtra(EXTRA_TITLE, title))
      }
    }

    fun stop(context: Context) {
      context.stopService(Intent(context, CallService::class.java))
    }
  }
}

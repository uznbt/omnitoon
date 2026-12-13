package com.omnitoon.reader

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/**
 * FCM entry point. Data-only messages are used so the app controls the channel
 * and the tap target; this service still runs after the task is swiped away.
 */
class OmnitoonMessagingService : FirebaseMessagingService() {
  override fun onMessageReceived(message: RemoteMessage) {
    val data = message.data
    val title = data["title"].takeUnless { it.isNullOrBlank() }
      ?: message.notification?.title
      ?: "Omnitoon"
    val body = data["body"].takeUnless { it.isNullOrBlank() }
      ?: message.notification?.body
      ?: "Versi baru Omnitoon sudah tersedia."
    show(this, title, body, data["url"])
  }

  companion object {
    const val CHANNEL_ID = "omnitoon_updates"
    const val TOPIC = "omnitoon-release"

    fun ensureChannel(context: Context) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
      val manager = context.getSystemService(NotificationManager::class.java) ?: return
      if (manager.getNotificationChannel(CHANNEL_ID) != null) return
      manager.createNotificationChannel(
        NotificationChannel(
          CHANNEL_ID,
          "Pembaruan Omnitoon",
          NotificationManager.IMPORTANCE_HIGH,
        ).apply {
          description = "Kabar rilis baru Omnitoon"
        },
      )
    }

    fun show(context: Context, title: String, body: String, url: String?) {
      ensureChannel(context)
      val target = url?.takeUnless { it.isBlank() }
        ?: "https://omnitoon.my.id/settings"
      val intent = Intent(context, MainActivity::class.java).apply {
        action = Intent.ACTION_VIEW
        data = Uri.parse(target)
        flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      val pending = PendingIntent.getActivity(
        context,
        0,
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )
      val notification = NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_stat_omnitoon)
        .setContentTitle(title)
        .setContentText(body)
        .setStyle(NotificationCompat.BigTextStyle().bigText(body))
        .setAutoCancel(true)
        .setContentIntent(pending)
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .build()
      val manager = context.getSystemService(NotificationManager::class.java) ?: return
      manager.notify(RELEASE_NOTIFICATION_ID, notification)
    }

    private const val RELEASE_NOTIFICATION_ID = 47823
  }
}

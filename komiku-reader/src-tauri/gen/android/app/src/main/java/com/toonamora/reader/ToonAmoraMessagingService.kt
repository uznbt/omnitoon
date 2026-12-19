package com.toonamora.reader

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/**
 * FCM entry point. Data-only messages are used so the app controls the channel,
 * the grouping, and the tap target; this service still runs after the task is
 * swiped away.
 */
class ToonAmoraMessagingService : FirebaseMessagingService() {
  override fun onNewToken(token: String) {
    super.onNewToken(token)
    // A rotated token starts with no server-side topic subscriptions.
    NotificationTopics.onTokenRefreshed(this)
  }

  override fun onMessageReceived(message: RemoteMessage) {
    val data = message.data
    val kind = data["kind"].orEmpty().ifBlank { KIND_RELEASE }
    val title = data["title"].takeUnless { it.isNullOrBlank() }
      ?: message.notification?.title
      ?: defaultTitle(kind)
    val body = data["body"].takeUnless { it.isNullOrBlank() }
      ?: message.notification?.body
      ?: defaultBody(kind)
    val key = data["slug"].takeUnless { it.isNullOrBlank() }
      ?: data["url"].takeUnless { it.isNullOrBlank() }
      ?: title
    val targetKey = data["slug"].takeUnless { it.isNullOrBlank() } ?: key
    when (kind) {
      KIND_CHAPTER -> {
        if (!LibraryWatch.chaptersEnabled(this)) return
        if (LibraryWatch.shouldSkipFcmChapter(this, targetKey, body)) return
        show(this, kind, title, body, data["url"], targetKey)
        LibraryWatch.markChapterPushed(this, targetKey, body)
      }
      KIND_NEW_SERIES -> {
        if (!LibraryWatch.newSeriesEnabled(this)) return
        if (!LibraryWatch.claimNewSeriesDigest(this)) return
        show(this, kind, title, body, data["url"], targetKey)
      }
      else -> show(this, kind, title, body, data["url"], targetKey)
    }
  }

  companion object {
    const val KIND_RELEASE = "release"
    const val KIND_CHAPTER = "chapter"
    const val KIND_NEW_SERIES = "new_series"
    const val KIND_REMINDER = "reminder"

    const val CHANNEL_RELEASE = "toonamora_updates"
    const val CHANNEL_CHAPTERS = "toonamora_chapters"
    const val CHANNEL_NEW_SERIES = "toonamora_new_series"
    const val CHANNEL_REMINDER = "toonamora_reminder"

    const val TOPIC = "toonamora-release"
    const val GROUP_CHAPTERS = "toonamora_chapters_group"

    private const val RELEASE_NOTIFICATION_ID = 47823
    private const val NEW_SERIES_NOTIFICATION_ID = 47824
    private const val REMINDER_NOTIFICATION_ID = 47825
    private const val DEFAULT_URL = "https://toonamora.my.id/settings"

    fun channelFor(kind: String): String = when (kind) {
      KIND_CHAPTER -> CHANNEL_CHAPTERS
      KIND_NEW_SERIES -> CHANNEL_NEW_SERIES
      KIND_REMINDER -> CHANNEL_REMINDER
      else -> CHANNEL_RELEASE
    }

    /** True when global notifications or the channel for this kind is off. */
    fun channelBlocked(context: Context, kind: String): Boolean {
      if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return true
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return false
      val manager = context.getSystemService(NotificationManager::class.java) ?: return false
      val channel = manager.getNotificationChannel(channelFor(kind)) ?: return false
      return channel.importance == NotificationManager.IMPORTANCE_NONE
    }

    fun ensureChannel(context: Context, kind: String) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
      val manager = context.getSystemService(NotificationManager::class.java) ?: return
      val channelId = channelFor(kind)
      if (manager.getNotificationChannel(channelId) != null) return
      val (name, description, importance) = when (channelId) {
        CHANNEL_CHAPTERS -> Triple(
          "Chapter baru",
          "Chapter baru dari judul di Pustaka",
          NotificationManager.IMPORTANCE_DEFAULT,
        )
        CHANNEL_NEW_SERIES -> Triple(
          "Judul baru",
          "Ringkasan judul yang baru masuk katalog",
          NotificationManager.IMPORTANCE_DEFAULT,
        )
        CHANNEL_REMINDER -> Triple(
          "Pengingat",
          "Pengingat untuk melanjutkan bacaan",
          NotificationManager.IMPORTANCE_DEFAULT,
        )
        else -> Triple(
          "Pembaruan ToonAmora",
          "Kabar rilis baru ToonAmora",
          NotificationManager.IMPORTANCE_HIGH,
        )
      }
      manager.createNotificationChannel(
        NotificationChannel(channelId, name, importance).apply {
          this.description = description
        },
      )
    }

    fun show(
      context: Context,
      kind: String,
      title: String,
      body: String,
      url: String?,
      key: String? = null,
    ) {
      ensureChannel(context, kind)
      if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) return

      val target = absoluteUrl(url)
      val intent = Intent(context, MainActivity::class.java).apply {
        action = Intent.ACTION_VIEW
        data = Uri.parse(target)
        flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      val pending = PendingIntent.getActivity(
        context,
        key?.hashCode() ?: 0,
        intent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )

      val builder = NotificationCompat.Builder(context, channelFor(kind))
        .setSmallIcon(R.drawable.ic_stat_toonamora)
        .setContentTitle(title)
        .setContentText(body)
        .setStyle(NotificationCompat.BigTextStyle().bigText(body))
        .setAutoCancel(true)
        .setContentIntent(pending)
        .setPriority(
          if (kind == KIND_RELEASE) NotificationCompat.PRIORITY_HIGH
          else NotificationCompat.PRIORITY_DEFAULT,
        )

      if (kind == KIND_CHAPTER) {
        // Every chapter alert lands in one group so a busy day collapses into
        // a single stack instead of a wall of separate notifications.
        builder.setGroup(GROUP_CHAPTERS)
        builder.setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
      }

      val notificationId = when (kind) {
        KIND_CHAPTER -> (key ?: title).hashCode()
        KIND_NEW_SERIES -> NEW_SERIES_NOTIFICATION_ID
        KIND_REMINDER -> REMINDER_NOTIFICATION_ID
        else -> RELEASE_NOTIFICATION_ID
      }
      val manager = context.getSystemService(NotificationManager::class.java) ?: return
      manager.notify(notificationId, builder.build())
    }

    private fun absoluteUrl(url: String?): String {
      val value = url?.trim().orEmpty()
      if (value.isEmpty()) return DEFAULT_URL
      return if (value.startsWith("http://") || value.startsWith("https://")) value
      else "https://toonamora.my.id${if (value.startsWith("/")) value else "/$value"}"
    }

    private fun defaultTitle(kind: String): String = when (kind) {
      KIND_CHAPTER -> "Chapter baru"
      KIND_NEW_SERIES -> "Judul baru di ToonAmora"
      KIND_REMINDER -> "Lanjutkan bacaan"
      else -> "ToonAmora"
    }

    private fun defaultBody(kind: String): String = when (kind) {
      KIND_CHAPTER -> "Ada chapter baru di Pustaka kamu."
      KIND_NEW_SERIES -> "Ada judul baru di katalog ToonAmora."
      KIND_REMINDER -> "Pustaka kamu menunggu."
      else -> "Versi baru ToonAmora sudah tersedia."
    }
  }
}

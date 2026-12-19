package com.toonamora.reader

import android.content.Context
import android.util.Log
import com.google.firebase.FirebaseApp
import com.google.firebase.messaging.FirebaseMessaging

/**
 * Keeps topic subscriptions reconciled with the web app's Pustaka and
 * notification switches. Subscribe calls are only recorded after FCM reports
 * success, so a failed call during a cold/offline start is retried on the next
 * resume instead of being treated as subscribed forever.
 */
object NotificationTopics {
  private const val TAG = "ToonAmoraTopics"
  private const val PREFS = "toonamora_notify_topics"
  private const val KEY_DESIRED = "desired"
  private const val KEY_SUBSCRIBED = "subscribed"
  private const val MAX_TOPICS = 500
  private val TOPIC_REGEX = Regex("^(toonamora-[a-z-]{1,40}|m-[a-z0-9._~-]{1,160})$")
  private val lock = Any()

  fun allowed(topic: String): Boolean = TOPIC_REGEX.matches(topic)

  fun sync(context: Context, topics: List<String>) {
    val app = context.applicationContext
    val clean = topics
      .map { it.trim() }
      .filter { allowed(it) }
      .distinct()
      .take(MAX_TOPICS)
      .toSet()
    synchronized(lock) {
      val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      val subscribed = prefs.getStringSet(KEY_SUBSCRIBED, emptySet())?.toSet() ?: emptySet()
      prefs.edit().putStringSet(KEY_DESIRED, HashSet(clean)).apply()
      if (FirebaseApp.getApps(app).isEmpty()) return
      val messaging = try {
        FirebaseMessaging.getInstance()
      } catch (error: Exception) {
        Log.w(TAG, "Firebase belum siap: ${error.message}")
        return
      }
      for (topic in subscribed - clean) {
        try {
          messaging.unsubscribeFromTopic(topic)
            .addOnSuccessListener { updateSubscribed(app, topic, false) }
            .addOnFailureListener { error ->
              Log.w(TAG, "Gagal berhenti langganan $topic: ${error.message}")
            }
        } catch (error: Exception) {
          Log.w(TAG, "Gagal berhenti langganan $topic: ${error.message}")
        }
      }
      for (topic in clean - subscribed) {
        try {
          messaging.subscribeToTopic(topic)
            .addOnSuccessListener { updateSubscribed(app, topic, true) }
            .addOnFailureListener { error ->
              Log.w(TAG, "Gagal berlangganan $topic: ${error.message}")
            }
        } catch (error: Exception) {
          Log.w(TAG, "Gagal berlangganan $topic: ${error.message}")
        }
      }
    }
  }

  /** Legacy per-topic bridge kept for older web bundles. */
  fun subscribe(context: Context, topic: String) {
    val clean = topic.trim()
    if (!allowed(clean)) return
    val app = context.applicationContext
    withMessaging(app) { messaging ->
      messaging.subscribeToTopic(clean)
        .addOnSuccessListener { updateSubscribed(app, clean, true) }
        .addOnFailureListener { error ->
          Log.w(TAG, "Gagal berlangganan $clean: ${error.message}")
        }
    }
  }

  /** Legacy per-topic bridge kept for older web bundles. */
  fun unsubscribe(context: Context, topic: String) {
    val clean = topic.trim()
    if (!allowed(clean)) return
    val app = context.applicationContext
    withMessaging(app) { messaging ->
      messaging.unsubscribeFromTopic(clean)
        .addOnSuccessListener { updateSubscribed(app, clean, false) }
        .addOnFailureListener { error ->
          Log.w(TAG, "Gagal berhenti langganan $clean: ${error.message}")
        }
    }
  }

  /** A rotated FCM token can lose server-side subscriptions; replay them. */
  fun onTokenRefreshed(context: Context) {
    val app = context.applicationContext
    synchronized(lock) {
      app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        .edit()
        .remove(KEY_SUBSCRIBED)
        .apply()
    }
    retry(app)
  }

  private fun withMessaging(app: Context, action: (FirebaseMessaging) -> Unit) {
    if (FirebaseApp.getApps(app).isEmpty()) return
    try {
      action(FirebaseMessaging.getInstance())
    } catch (error: Exception) {
      Log.w(TAG, "Firebase belum siap: ${error.message}")
    }
  }

  fun retry(context: Context) {
    val app = context.applicationContext
    val desired = synchronized(lock) {
      app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        .getStringSet(KEY_DESIRED, emptySet())
        ?.toList()
        .orEmpty()
    }
    if (desired.isNotEmpty()) sync(app, desired)
  }

  private fun updateSubscribed(app: Context, topic: String, subscribed: Boolean) {
    synchronized(lock) {
      val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      val current = prefs.getStringSet(KEY_SUBSCRIBED, emptySet())
        ?.toMutableSet()
        ?: mutableSetOf()
      val changed = if (subscribed) current.add(topic) else current.remove(topic)
      if (changed) {
        prefs.edit().putStringSet(KEY_SUBSCRIBED, HashSet(current)).apply()
      }
    }
  }
}

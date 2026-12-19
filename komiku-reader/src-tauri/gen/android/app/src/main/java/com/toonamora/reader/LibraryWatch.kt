package com.toonamora.reader

import android.content.Context
import android.net.Uri
import android.util.Log
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.TimeUnit
import org.json.JSONArray
import org.json.JSONObject

/**
 * Checks chapter updates for bookmarked series on the device itself. The push
 * workflow can be delayed or fail upstream; this keeps the same alerts working
 * as long as the phone has network and the app was opened once to sync the
 * Pustaka list. FCM remains in place for devices that were closed when a
 * chapter landed; both paths share the same cooldown and notification ids.
 */
object LibraryWatch {
  private const val PREFS = "toonamora_library_watch"
  private const val KEY_BOOKMARKS = "bookmarks"
  private const val KEY_CHAPTERS = "chapters_enabled"
  private const val KEY_NEW_SERIES = "new_series_enabled"
  private const val KEY_CHAPTERS_SEEN = "chapters_seen"
  private const val KEY_CHAPTER_SENT = "chapter_sent"
  private const val KEY_NEW_SEEN = "new_seen"
  private const val KEY_NEW_INIT = "new_initialized"
  private const val KEY_LAST_NEW_DIGEST = "last_new_digest"
  private const val KEY_LAST_NEW_DIGEST_AT = "last_new_digest_at"
  private const val KEY_LAST_CHECK = "last_check"

  private const val UNIQUE_PERIODIC = "toonamora-library-periodic"
  private const val UNIQUE_NOW = "toonamora-library-now"
  private const val PERIODIC_MINUTES = 15L
  private const val CHECK_INTERVAL_MS = 15 * 60 * 1000L
  private const val CHAPTER_COOLDOWN_MS = 3 * 60 * 60 * 1000L
  private const val DAY_MS = 24 * 60 * 60 * 1000L
  private const val KEEP_MS = 60 * DAY_MS
  private const val API_HOME = "https://toonamora.my.id/api/home"
  private const val MAX_BOOKMARKS = 400
  private val NUMBER_REGEX = Regex("\\d+(?:\\.\\d+)?")
  private val WIB = TimeZone.getTimeZone("Asia/Jakarta")

  private data class ChapterUpdate(
    val slug: String,
    val title: String,
    val label: String,
    val num: Double,
  )

  private data class FreshSeries(
    val slug: String,
    val title: String,
    val genre: String,
  )

  @Synchronized
  fun configure(
    context: Context,
    bookmarks: List<String>,
    chapters: Boolean,
    newSeries: Boolean,
  ): Boolean {
    val app = context.applicationContext
    val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val clean = bookmarks
      .map { it.trim() }
      .filter { it.isNotEmpty() }
      .distinct()
      .take(MAX_BOOKMARKS)
    val previous = readStringList(prefs.getString(KEY_BOOKMARKS, "[]")).toSet()
    val changed = previous != clean.toSet() ||
      prefs.getBoolean(KEY_CHAPTERS, true) != chapters ||
      prefs.getBoolean(KEY_NEW_SERIES, true) != newSeries
    if (changed) {
      prefs.edit()
        .putString(KEY_BOOKMARKS, JSONArray(clean).toString())
        .putBoolean(KEY_CHAPTERS, chapters)
        .putBoolean(KEY_NEW_SERIES, newSeries)
        .apply()
    }
    ensureScheduled(app)
    return changed
  }

  fun chaptersEnabled(context: Context): Boolean {
    return context.applicationContext
      .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      .getBoolean(KEY_CHAPTERS, true)
  }

  fun newSeriesEnabled(context: Context): Boolean {
    return context.applicationContext
      .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      .getBoolean(KEY_NEW_SERIES, true)
  }

  fun ensureScheduled(context: Context) {
    val app = context.applicationContext
    val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val enabled = prefs.getBoolean(KEY_CHAPTERS, true) ||
      prefs.getBoolean(KEY_NEW_SERIES, true)
    val manager = WorkManager.getInstance(app)
    if (!enabled) {
      manager.cancelUniqueWork(UNIQUE_PERIODIC)
      return
    }
    val request = PeriodicWorkRequest.Builder(
      LibraryNotificationWorker::class.java,
      PERIODIC_MINUTES,
      TimeUnit.MINUTES,
    )
      .setConstraints(
        Constraints.Builder()
          .setRequiredNetworkType(NetworkType.CONNECTED)
          .build(),
      )
      .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
      .build()
    manager.enqueueUniquePeriodicWork(
      UNIQUE_PERIODIC,
      ExistingPeriodicWorkPolicy.KEEP,
      request,
    )
  }

  fun shouldCheckNow(context: Context): Boolean {
    val prefs = context.applicationContext
      .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val last = prefs.getLong(KEY_LAST_CHECK, 0L)
    return System.currentTimeMillis() - last > CHECK_INTERVAL_MS
  }

  fun requestImmediateCheck(context: Context) {
    val app = context.applicationContext
    val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val enabled = prefs.getBoolean(KEY_CHAPTERS, true) ||
      prefs.getBoolean(KEY_NEW_SERIES, true)
    if (!enabled) return
    val request = OneTimeWorkRequest.Builder(LibraryNotificationWorker::class.java)
      .setConstraints(
        Constraints.Builder()
          .setRequiredNetworkType(NetworkType.CONNECTED)
          .build(),
      )
      .build()
    WorkManager.getInstance(app).enqueueUniqueWork(
      UNIQUE_NOW,
      ExistingWorkPolicy.KEEP,
      request,
    )
  }

  fun check(context: Context) {
    val app = context.applicationContext
    val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val enabled = prefs.getBoolean(KEY_CHAPTERS, true) ||
      prefs.getBoolean(KEY_NEW_SERIES, true)
    if (!enabled) return
    // Keep network I/O outside the lock so an FCM delivery never waits on the
    // HTTP feed timeout before posting its own notification.
    val feed = fetchHome()
    synchronized(this) {
      applyFeed(app, prefs, feed)
    }
  }

  private fun applyFeed(
    app: Context,
    prefs: android.content.SharedPreferences,
    feed: JSONObject,
  ) {
    val chaptersOn = prefs.getBoolean(KEY_CHAPTERS, true)
    val newSeriesOn = prefs.getBoolean(KEY_NEW_SERIES, true)
    if (!chaptersOn && !newSeriesOn) return
    if (feed.optBoolean("is_fallback", false)) {
      prefs.edit().putLong(KEY_LAST_CHECK, System.currentTimeMillis()).apply()
      return
    }

    val latest = LinkedHashMap<String, ChapterUpdate>()
    val fresh = mutableListOf<FreshSeries>()
    val sections = feed.optJSONArray("sections") ?: JSONArray()
    for (index in 0 until sections.length()) {
      val section = sections.optJSONObject(index) ?: continue
      val title = section.optString("title").lowercase(Locale.ROOT)
      val items = section.optJSONArray("mangas") ?: continue
      val isFresh = title.contains("baru ditambahkan")
      val isUpdate = title.contains("terbaru")
      if (!isFresh && !isUpdate) continue
      for (itemIndex in 0 until items.length()) {
        val item = items.optJSONObject(itemIndex) ?: continue
        val slug = item.optString("slug").trim()
        if (slug.isEmpty() || isExternal(item)) continue
        if (isFresh) {
          fresh.add(
            FreshSeries(
              slug = slug,
              title = item.optString("title").trim().ifEmpty { slug },
              genre = genreOf(item),
            ),
          )
        }
        if (isUpdate || isFresh) {
          val live = item.optString("chapter").trim()
          val cached = item.optString("db_chapter").trim()
          val cachedNum = item.optDouble("db_chapter_num", 0.0).takeIf { it.isFinite() } ?: 0.0
          val liveNum = parseChapterNumber(live)
          val label = if (liveNum >= cachedNum && live.isNotEmpty()) live else cached.ifEmpty { live }
          if (label.isNotEmpty()) {
            val num = maxOf(liveNum, cachedNum)
            val current = latest[slug]
            if (current == null || num >= current.num) {
              latest[slug] = ChapterUpdate(
                slug = slug,
                title = item.optString("title").trim().ifEmpty { slug },
                label = label,
                num = num,
              )
            }
          }
        }
      }
    }

    val now = System.currentTimeMillis()
    val bookmarks = readStringList(prefs.getString(KEY_BOOKMARKS, "[]")).toSet()
    val seen = readObject(prefs.getString(KEY_CHAPTERS_SEEN, "{}"))
    val sent = readObject(prefs.getString(KEY_CHAPTER_SENT, "{}"))
    for (update in latest.values) {
      if (update.slug !in bookmarks) continue
      val previous = seen.optJSONObject(update.slug)
      if (previous == null) {
        seen.put(update.slug, JSONObject().put("num", update.num).put("label", update.label))
        continue
      }
      val previousNum = previous.optDouble("num", 0.0).takeIf { it.isFinite() } ?: 0.0
      if (update.num > previousNum) {
        val lastSent = sent.optLong(update.slug, 0L)
        if (chaptersOn && (lastSent <= 0L || now - lastSent >= CHAPTER_COOLDOWN_MS)) {
          ToonAmoraMessagingService.show(
            app,
            ToonAmoraMessagingService.KIND_CHAPTER,
            truncate(update.title, 45),
            "${update.label} sudah terbit.",
            "/manga/${Uri.encode(update.slug)}",
            update.slug,
          )
          sent.put(update.slug, now)
        }
        seen.put(update.slug, JSONObject().put("num", update.num).put("label", update.label))
      } else if (update.num >= previousNum) {
        seen.put(update.slug, JSONObject().put("num", update.num).put("label", update.label))
      }
    }
    val seenKeys = seen.keys().asSequence().toList()
    for (slug in seenKeys) {
      if (slug !in bookmarks) seen.remove(slug)
    }
    val sentKeys = sent.keys().asSequence().toList()
    for (slug in sentKeys) {
      if (slug !in bookmarks) sent.remove(slug)
    }
    prefs.edit()
      .putString(KEY_CHAPTERS_SEEN, seen.toString())
      .putString(KEY_CHAPTER_SENT, sent.toString())
      .apply()

    checkNewSeries(app, prefs, fresh, newSeriesOn, now)
    prefs.edit().putLong(KEY_LAST_CHECK, now).apply()
  }

  private fun checkNewSeries(
    context: Context,
    prefs: android.content.SharedPreferences,
    fresh: List<FreshSeries>,
    enabled: Boolean,
    now: Long,
  ) {
    val seen = readObject(prefs.getString(KEY_NEW_SEEN, "{}"))
    val initialized = prefs.getBoolean(KEY_NEW_INIT, false)
    for (item in fresh) {
      if (!enabled) {
        // Titles that arrive while the switch is off are silenced instead of
        // becoming a stale digest when the user turns it back on.
        seen.put(item.slug, 0L)
      } else if (!seen.has(item.slug)) {
        seen.put(item.slug, if (initialized) now else 0L)
      }
    }
    val keys = seen.keys().asSequence().toList()
    for (slug in keys) {
      val at = seen.optLong(slug, 0L)
      if (at > 0L && now - at >= KEEP_MS) seen.remove(slug)
    }
    prefs.edit()
      .putString(KEY_NEW_SEEN, seen.toString())
      .putBoolean(KEY_NEW_INIT, true)
      .apply()
    if (!enabled || !initialized) return

    val calendar = Calendar.getInstance(WIB).apply { timeInMillis = now }
    if (calendar.get(Calendar.HOUR_OF_DAY) < 10) return
    val lastDigestAt = prefs.getLong(KEY_LAST_NEW_DIGEST_AT, 0L)
    val recent = fresh.filter { item ->
      val at = seen.optLong(item.slug, 0L)
      at > lastDigestAt && at > 0L && now - at < DAY_MS
    }
    if (recent.isEmpty()) return
    if (!claimNewSeriesDigest(context, now)) return

    val first = recent[0]
    val title: String
    val body: String
    val url: String
    if (recent.size == 1) {
      title = truncate(first.title, 45)
      body = truncate("${first.genre} · Chapter 1 · baru di ToonAmora.", 90)
      url = "/manga/${Uri.encode(first.slug)}"
    } else {
      val picks = recent.take(3).map { truncate(it.title, 20) }
      val rest = recent.size - picks.size
      title = "${recent.size} judul baru di ToonAmora"
      body = truncate(
        picks.joinToString(", ") + if (rest > 0) ", +$rest lagi." else ".",
        90,
      )
      url = "/"
    }
    ToonAmoraMessagingService.show(
      context,
      ToonAmoraMessagingService.KIND_NEW_SERIES,
      title,
      body,
      url,
      first.slug,
    )
  }

  @Synchronized
  fun shouldSkipFcmChapter(context: Context, slug: String, body: String): Boolean {
    val cleanSlug = slug.trim()
    if (cleanSlug.isEmpty()) return false
    val prefs = context.applicationContext
      .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val label = body.removeSuffix(" sudah terbit.").trim()
    val fcmNum = parseChapterNumber(label)
    val seen = readObject(prefs.getString(KEY_CHAPTERS_SEEN, "{}"))
    val seenNum = seen.optJSONObject(cleanSlug)?.optDouble("num", 0.0) ?: 0.0
    if (fcmNum > 0.0 && seenNum > 0.0) {
      // The device worker already saw this chapter (and either alerted or
      // intentionally cooled it down). A genuinely newer FCM chapter passes.
      return fcmNum <= seenNum
    }
    val sent = readObject(prefs.getString(KEY_CHAPTER_SENT, "{}"))
    val at = sent.optLong(cleanSlug, 0L)
    return at > 0L && System.currentTimeMillis() - at <= CHAPTER_COOLDOWN_MS
  }

  @Synchronized
  fun markChapterPushed(context: Context, slug: String, body: String) {
    val cleanSlug = slug.trim()
    if (cleanSlug.isEmpty()) return
    val app = context.applicationContext
    val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val label = body.removeSuffix(" sudah terbit.").trim()
    val num = parseChapterNumber(label)
    val seen = readObject(prefs.getString(KEY_CHAPTERS_SEEN, "{}"))
    if (num > 0.0) {
      seen.put(cleanSlug, JSONObject().put("num", num).put("label", label))
    }
    val sent = readObject(prefs.getString(KEY_CHAPTER_SENT, "{}"))
    sent.put(cleanSlug, System.currentTimeMillis())
    prefs.edit()
      .putString(KEY_CHAPTERS_SEEN, seen.toString())
      .putString(KEY_CHAPTER_SENT, sent.toString())
      .apply()
  }

  @Synchronized
  fun claimNewSeriesDigest(context: Context, now: Long = System.currentTimeMillis()): Boolean {
    val prefs = context.applicationContext
      .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    val day = SimpleDateFormat("yyyy-MM-dd", Locale.US).apply {
      timeZone = WIB
    }.format(Date(now))
    if (prefs.getString(KEY_LAST_NEW_DIGEST, "") == day) return false
    prefs.edit()
      .putString(KEY_LAST_NEW_DIGEST, day)
      .putLong(KEY_LAST_NEW_DIGEST_AT, now)
      .apply()
    return true
  }

  private fun fetchHome(): JSONObject {
    val connection = URL(API_HOME).openConnection() as HttpURLConnection
    connection.requestMethod = "GET"
    connection.connectTimeout = 20_000
    connection.readTimeout = 20_000
    connection.instanceFollowRedirects = true
    connection.setRequestProperty("Accept", "application/json")
    connection.setRequestProperty("User-Agent", "ToonAmora-Android/1.0")
    try {
      val code = connection.responseCode
      if (code !in 200..299) throw IOException("HTTP $code")
      val text = connection.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
      return JSONObject(text)
    } finally {
      connection.disconnect()
    }
  }

  private fun readStringList(raw: String?): List<String> {
    if (raw.isNullOrBlank()) return emptyList()
    return try {
      val array = JSONArray(raw)
      val values = mutableListOf<String>()
      for (index in 0 until array.length()) {
        val value = array.optString(index).trim()
        if (value.isNotEmpty()) values.add(value)
      }
      values
    } catch (_: Exception) {
      emptyList()
    }
  }

  private fun readObject(raw: String?): JSONObject {
    if (raw.isNullOrBlank()) return JSONObject()
    return try {
      JSONObject(raw)
    } catch (_: Exception) {
      JSONObject()
    }
  }

  private fun parseChapterNumber(label: String): Double {
    return NUMBER_REGEX.findAll(label)
      .mapNotNull { it.value.toDoubleOrNull() }
      .lastOrNull() ?: 0.0
  }

  private fun isExternal(item: JSONObject): Boolean {
    if (item.optString("source").trim().isNotEmpty()) return true
    val slug = item.optString("slug").trim()
    return slug.startsWith("wurmz~") || slug.startsWith("cgbum~")
  }

  private fun genreOf(item: JSONObject): String {
    return item.optString("desc").split("·").firstOrNull()?.trim().orEmpty().ifEmpty { "Manga" }
  }

  private fun truncate(text: String, max: Int): String {
    val clean = text.trim()
    if (clean.length <= max) return clean
    return clean.substring(0, max - 1).trimEnd() + "…"
  }
}

class LibraryNotificationWorker(
  context: Context,
  params: WorkerParameters,
) : Worker(context, params) {
  override fun doWork(): Result {
    return try {
      NotificationTopics.retry(applicationContext)
      LibraryWatch.check(applicationContext)
      Result.success()
    } catch (error: Exception) {
      Log.w("ToonAmoraLibrary", "Pemeriksaan pustaka gagal: ${error.message}")
      if (runAttemptCount < 2) Result.retry() else Result.success()
    }
  }
}

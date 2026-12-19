package com.toonamora.reader

import android.content.Context
import androidx.work.Worker
import androidx.work.WorkerParameters

/**
 * One-shot reminder scheduled by the web UI. Every visit replaces the work, so
 * it only fires after the user has stayed away for the configured days.
 */
class ReminderWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
  override fun doWork(): Result {
    val title = inputData.getString("title").orEmpty()
    if (title.isBlank()) return Result.success()
    val body = inputData.getString("body").orEmpty()
    val url = inputData.getString("url")
    ToonAmoraMessagingService.show(
      applicationContext,
      ToonAmoraMessagingService.KIND_REMINDER,
      title,
      body,
      url,
      "reminder",
    )
    return Result.success()
  }
}

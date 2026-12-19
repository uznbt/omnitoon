package com.toonamora.reader

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Restores the keep-alive notification after a reboot or an app update.
 * The tunnel itself stays off until the reader is opened.
 */
class NodeBootReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent?) {
    when (intent?.action) {
      Intent.ACTION_BOOT_COMPLETED,
      Intent.ACTION_MY_PACKAGE_REPLACED -> NodeService.startKeepAliveOnly(context)
    }
  }
}

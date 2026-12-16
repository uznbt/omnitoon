package com.omnitoon.reader

/**
 * Binder contract with the separate `com.omnitoon.reader.node` helper.
 *
 * Keep the values in sync with NodeTunnelService.kt in that package. The two
 * APKs do not share a Gradle module on purpose: the reader must build and ship
 * without cloudflared, and the helper must update independently.
 */
internal object NodeProtocol {
  const val HELPER_PACKAGE = "com.omnitoon.reader.node"
  const val HELPER_SERVICE = "com.omnitoon.reader.node.NodeTunnelService"

  // Shared preferences owned by the reader. `node_enabled` remembers that the
  // user wanted the mirror on, so an app restart or a service kill does not
  // leave the settings switch off until it is toggled by hand.
  const val PREFS = "omnitoon_tunnel"
  const val PREF_NODE_ENABLED = "node_enabled"
  const val PREF_PENDING_START = "pending_start"
  // The reader keeps its process alive with a foreground service even when the
  // tunnel is off. `hide_recents` preserves the old opt-in workaround for
  // launchers that force-stop any app the user swipes away.
  const val PREF_KEEP_ALIVE = "keep_alive"
  const val PREF_HIDE_RECENTS = "hide_recents"

  const val MSG_START = 1
  const val MSG_STOP = 2
  const val MSG_STATUS = 3

  const val KEY_TOKEN = "token"
  const val KEY_PORT = "port"
  const val KEY_RUNNING = "running"
  const val KEY_STATE = "state"
  const val KEY_ERROR = "error"

  const val STATE_STARTING = "starting"
  const val STATE_RUNNING = "running"
  const val STATE_STOPPED = "stopped"
  const val STATE_ERROR = "error"
}

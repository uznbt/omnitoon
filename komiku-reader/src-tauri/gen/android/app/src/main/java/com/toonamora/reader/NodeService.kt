package com.toonamora.reader

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.ServiceConnection
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.PowerManager
import android.os.RemoteException
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Keeps the reader process alive and, while the mirror is on, binds the
 * separate node helper.
 *
 * A plain WebView app is a cached process: Android may kill it as soon as the
 * task leaves the screen. A foreground service with a persistent notification
 * keeps the reader alive even after the task is swiped away. The helper still
 * lives in its own package and only gets bound after the vault is unlocked, so
 * the tunnel can never outlive the reader process that serves its origin.
 */
class NodeService : Service() {
  private val running = AtomicBoolean(false)
  private var wakeLock: PowerManager.WakeLock? = null
  private var helper: Messenger? = null
  private var binding = false
  private var bound = false
  private var rebindAttempts = 0
  private var tunnelWanted = false
  private var packageReceiver: BroadcastReceiver? = null
  private var screenReceiver: BroadcastReceiver? = null
  private var rapidAttempts = 0
  private val handler = Handler(Looper.getMainLooper())

  private val rebindTask = Runnable {
    if (running.get() && tunnelWanted) bindHelper()
  }

  private val reassertTask = Runnable {
    if (active) reassertForeground()
  }

  // MIUI/HyperOS and some other OEM notification cleaners remove the
  // foreground notification after a task swipe while the service itself is
  // still alive. Re-calling startForeground re-posts the same ongoing
  // notification; the channel is silent and only-alert-once, so this does
  // not make noise or bring the service to the front.
  private val heartbeatTask = object : Runnable {
    override fun run() {
      if (!active) return
      reassertForeground()
      handler.postDelayed(this, HEARTBEAT_INTERVAL_MS)
    }
  }

  // A swipe removes the notification first and our next heartbeat is up to a
  // second away. This short 50 ms burst runs around the moment the task is
  // removed (and when the activity loses focus) so the gap stays imperceptible.
  private val rapidReassertTask = object : Runnable {
    override fun run() {
      if (!active) return
      reassertForeground()
      rapidAttempts += 1
      if (rapidAttempts < RAPID_ATTEMPTS) {
        handler.postDelayed(this, RAPID_INTERVAL_MS)
      }
    }
  }

  private val statusHandler = Handler(Looper.getMainLooper()) { message ->
    if (message.what == NodeProtocol.MSG_STATUS) handleHelperStatus(message)
    true
  }
  private val statusMessenger = Messenger(statusHandler)

  private val connection = object : ServiceConnection {
    override fun onServiceConnected(name: ComponentName?, binder: IBinder?) {
      binding = false
      if (!tunnelWanted) {
        // The user turned the mirror off while the binding was still being
        // established. Do not keep the helper around.
        try {
          unbindService(this)
        } catch (_: Throwable) {
        }
        helper = null
        return
      }
      bound = true
      rebindAttempts = 0
      helper = binder?.let { Messenger(it) }
      Log.i(TAG, "terhubung ke layanan dukungan")
      sendStart()
    }

    override fun onServiceDisconnected(name: ComponentName?) {
      bound = false
      helper = null
      helperRunning = false
      Log.w(TAG, "layanan dukungan terputus")
      scheduleRebind()
    }

    override fun onBindingDied(name: ComponentName?) {
      Log.w(TAG, "ikatan layanan dukungan mati")
      bound = false
      binding = false
      helper = null
      helperRunning = false
      try {
        unbindService(this)
      } catch (_: Throwable) {
      }
      scheduleRebind()
    }

    override fun onNullBinding(name: ComponentName?) {
      binding = false
      Log.w(TAG, "layanan dukungan tidak mengembalikan binder")
      stopTunnel()
    }
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    createChannel()
    registerPackageReceiver()
    registerScreenReceiver()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    var allowTunnel = true
    when (intent?.action) {
      ACTION_STOP -> {
        // Stop this session only. Keep-alive is on by default, so writing
        // keep_alive=false here left users without the notification on every
        // later launch with no way to turn it back on while the vault stayed
        // locked. A permanent opt-out is only the switch in Settings.
        getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
          .edit()
          .putBoolean(NodeProtocol.PREF_NODE_ENABLED, false)
          .apply()
        stopSelf()
        return START_NOT_STICKY
      }
      ACTION_KEEP_ALIVE_ONLY -> {
        // Boot and app-update restores protect the process with the
        // notification, but the tunnel still waits until the reader is opened.
        allowTunnel = false
      }
      ACTION_TUNNEL_ON -> {
        getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
          .edit()
          .putBoolean(NodeProtocol.PREF_NODE_ENABLED, true)
          .apply()
      }
      ACTION_TUNNEL_OFF -> {
        getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
          .edit()
          .putBoolean(NodeProtocol.PREF_NODE_ENABLED, false)
          .apply()
      }
      ACTION_RESTORE_NOTIFICATION -> {
        Log.i(TAG, "notifikasi ditutup; memasang ulang")
        if (active) {
          // Keep the current tunnel policy (for example, a keep-alive-only
          // service restored at boot must wait for the reader to open).
          reassertForeground()
          return START_STICKY
        }
      }
      ACTION_REASSERT_BURST -> {
        if (active) {
          startRapidReassert()
          return START_STICKY
        }
      }
    }

    try {
      startAsForeground()
    } catch (error: Throwable) {
      // Android 12+ can refuse a foreground start that did not come from a
      // user-visible action. Keep the service sticky like KDE Connect instead
      // of stopping for good; the next resume, screen-on, or restore broadcast
      // re-posts the notification.
      Log.w(TAG, "gagal memulai foreground service: ${error.message}")
      handler.removeCallbacks(reassertTask)
      handler.postDelayed(reassertTask, 2_000L)
    }

    val prefs = getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
    val keepAlive = keepAliveEnabled(this)
    TokenVault.restore(this)
    val tunnel = allowTunnel &&
      prefs.getBoolean(NodeProtocol.PREF_NODE_ENABLED, false) &&
      TokenVault.isUnlocked() &&
      NodeManifest.installed(this)
    tunnelWanted = tunnel

    if (!keepAlive && !tunnel) {
      // Both modes are off. The activity still runs normally; it just is not
      // protected from the system after the user leaves it.
      stopSelf()
      return START_NOT_STICKY
    }

    active = true
    running.set(true)
    handler.removeCallbacks(heartbeatTask)
    handler.postDelayed(heartbeatTask, HEARTBEAT_INTERVAL_MS)
    if (tunnel) {
      acquireWakeLock()
      bindHelper()
    } else {
      helperRunning = false
      unbindHelper()
      releaseWakeLock()
    }
    updateNotification()
    return START_STICKY
  }

  override fun onDestroy() {
    running.set(false)
    active = false
    tunnelWanted = false
    helperRunning = false
    handler.removeCallbacks(rebindTask)
    handler.removeCallbacks(reassertTask)
    handler.removeCallbacks(heartbeatTask)
    handler.removeCallbacks(rapidReassertTask)
    unregisterPackageReceiver()
    unregisterScreenReceiver()
    unbindHelper()
    releaseWakeLock()
    Log.i(TAG, "layanan latar belakang dihentikan")
    super.onDestroy()
  }

  override fun onTaskRemoved(rootIntent: Intent?) {
    super.onTaskRemoved(rootIntent)
    if (!active) return
    // Launchers that ignore `stopWithTask=false` can drop the task and the
    // foreground notification together. Re-assert the notification and make
    // sure the helper is still bound; a delayed pass catches OEMs that clear
    // the drawer shortly after the swipe. The loopback core keeps serving the
    // tunnel either way.
    Log.i(TAG, "tugas dibuang; mempertahankan layanan latar belakang")
    reassertForeground()
    if (tunnelWanted) bindHelper()
    startRapidReassert()
  }

  private fun startRapidReassert() {
    if (!active) return
    handler.removeCallbacks(rapidReassertTask)
    rapidAttempts = 0
    handler.post(rapidReassertTask)
  }

  private fun bindHelper() {
    if (bound || binding || !running.get() || !tunnelWanted) return
    if (!NodeManifest.installed(this)) {
      Log.w(TAG, "dukungan tunnel belum terpasang")
      scheduleRebind()
      return
    }
    val intent = Intent().apply {
      setClassName(NodeProtocol.HELPER_PACKAGE, NodeProtocol.HELPER_SERVICE)
    }
    binding = try {
      bindService(intent, connection, Context.BIND_AUTO_CREATE)
    } catch (error: SecurityException) {
      // A mismatched signing key or a missing permission cannot be fixed by
      // retrying. Let the activity report that the helper is unusable.
      Log.e(TAG, "izin layanan dukungan ditolak: ${error.message}")
      stopTunnel()
      return
    } catch (error: Throwable) {
      Log.w(TAG, "gagal mengikat layanan dukungan: ${error.message}")
      false
    }
    if (!binding) scheduleRebind()
  }

  private fun scheduleRebind() {
    if (!running.get() || !tunnelWanted) return
    handler.removeCallbacks(rebindTask)
    // A helper update, an OEM memory cleaner, or a brief package-manager gap
    // can keep the support service away longer than a minute. Keep the reader's
    // foreground service and loopback core alive and retry with a capped delay;
    // only an explicit stop or a real uninstall ends the mirror.
    val delay = minOf(30_000L, 1_000L shl minOf(rebindAttempts, 5))
    rebindAttempts += 1
    handler.postDelayed(rebindTask, delay)
  }

  private fun sendStart() {
    val target = helper ?: return
    val token = try {
      TokenVault.environmentValue(this)
    } catch (error: Throwable) {
      Log.w(TAG, "token hilang saat mengirim ke helper: ${error.message}")
      stopTunnel()
      return
    }
    val data = Bundle().apply {
      putString(NodeProtocol.KEY_TOKEN, token)
      putInt(NodeProtocol.KEY_PORT, CORE_PORT)
    }
    val message = Message.obtain(null, NodeProtocol.MSG_START).apply {
      this.data = data
      replyTo = statusMessenger
    }
    try {
      target.send(message)
    } catch (error: RemoteException) {
      Log.w(TAG, "gagal mengirim token ke helper: ${error.message}")
      bound = false
      helper = null
      scheduleRebind()
    }
  }

  private fun handleHelperStatus(message: Message) {
    val data = message.data ?: return
    val state = data.getString(NodeProtocol.KEY_STATE).orEmpty()
    val helperActive = data.getBoolean(NodeProtocol.KEY_RUNNING, false)
    val error = data.getString(NodeProtocol.KEY_ERROR)
    helperRunning = helperActive
    when {
      !error.isNullOrBlank() -> Log.w(TAG, "helper: $error")
      state.isNotEmpty() -> Log.i(TAG, "helper: $state")
    }
    if (!helperActive && tunnelWanted) {
      if (!error.isNullOrBlank() || state == NodeProtocol.STATE_ERROR) {
        // A bad token cannot be fixed by reconnecting. Drop the tunnel but
        // keep the foreground service so the reader itself survives.
        Log.w(TAG, "helper gagal; mirror dihentikan")
        stopTunnel()
      } else {
        // The helper can stop itself while the activity is being torn down
        // (for example when the task is swiped). Keep the reader's foreground
        // service alive and let the rebind loop bring the tunnel back instead
        // of killing the notification that proves the process is still there.
        Log.w(TAG, "helper berhenti sendiri; mencoba menyambung ulang")
        bound = false
        binding = false
        helper = null
        try {
          unbindService(connection)
        } catch (_: Throwable) {
        }
        scheduleRebind()
      }
    }
    updateNotification()
  }

  /**
   * A helper update sends PACKAGE_REMOVED with EXTRA_REPLACING. That is a
   * temporary gap and the rebind loop handles it. A real uninstall has no
   * replacement, so drop the mirror state immediately instead of leaving a
   * notification that claims the tunnel is still online.
   */
  private fun registerPackageReceiver() {
    if (packageReceiver != null) return
    val receiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context?, intent: Intent?) {
        if (intent?.action != Intent.ACTION_PACKAGE_REMOVED) return
        if (intent.getBooleanExtra(Intent.EXTRA_REPLACING, false)) return
        if (intent.data?.schemeSpecificPart != NodeProtocol.HELPER_PACKAGE) return
        Log.w(TAG, "dukungan tunnel dicopot; mirror dihentikan")
        getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
          .edit()
          .putBoolean(NodeProtocol.PREF_NODE_ENABLED, false)
          .apply()
        stopTunnel()
      }
    }
    packageReceiver = receiver
    val filter = IntentFilter(Intent.ACTION_PACKAGE_REMOVED).apply {
      addDataScheme("package")
    }
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        registerReceiver(receiver, filter, Context.RECEIVER_EXPORTED)
      } else {
        @Suppress("UnspecifiedRegisterReceiverFlag")
        registerReceiver(receiver, filter)
      }
    } catch (error: Throwable) {
      packageReceiver = null
      Log.w(TAG, "gagal memantau pencopotan dukungan: ${error.message}")
    }
  }

  private fun unregisterPackageReceiver() {
    packageReceiver?.let {
      try {
        unregisterReceiver(it)
      } catch (_: Throwable) {
      }
    }
    packageReceiver = null
  }

  private fun registerScreenReceiver() {
    if (screenReceiver != null) return
    val receiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context?, intent: Intent?) {
        val action = intent?.action
        if (active && (action == Intent.ACTION_SCREEN_ON || action == Intent.ACTION_USER_PRESENT)) {
          reassertForeground()
        }
      }
    }
    screenReceiver = receiver
    val filter = IntentFilter().apply {
      addAction(Intent.ACTION_SCREEN_ON)
      addAction(Intent.ACTION_USER_PRESENT)
    }
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        registerReceiver(receiver, filter, Context.RECEIVER_EXPORTED)
      } else {
        @Suppress("UnspecifiedRegisterReceiverFlag")
        registerReceiver(receiver, filter)
      }
    } catch (error: Throwable) {
      screenReceiver = null
      Log.w(TAG, "gagal memantau layar menyala: ${error.message}")
    }
  }

  private fun unregisterScreenReceiver() {
    screenReceiver?.let {
      try {
        unregisterReceiver(it)
      } catch (_: Throwable) {
      }
    }
    screenReceiver = null
  }

  private fun unbindHelper() {
    if (!bound && !binding) return
    try {
      unbindService(connection)
    } catch (_: Throwable) {
    }
    bound = false
    binding = false
    helper = null
  }

  /**
   * Stops the tunnel half of the service. The keep-alive half remains active
   * unless the user explicitly disabled it.
   */
  private fun stopTunnel() {
    tunnelWanted = false
    helperRunning = false
    handler.removeCallbacks(rebindTask)
    unbindHelper()
    releaseWakeLock()
    updateNotification()
    if (!keepAliveEnabled(this)) stopSelf()
  }

  private fun startAsForeground() {
    val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
    } else {
      0
    }
    ServiceCompat.startForeground(this, NOTIFICATION_ID, buildNotification(), type)
  }

  private fun reassertForeground() {
    if (!active) return
    try {
      startAsForeground()
    } catch (error: Throwable) {
      Log.w(TAG, "gagal memasang ulang notifikasi: ${error.message}")
    }
    updateNotification()
  }

  private fun updateNotification() {
    if (!active) return
    try {
      getSystemService(NotificationManager::class.java)
        ?.notify(NOTIFICATION_ID, buildNotification())
    } catch (error: Throwable) {
      Log.w(TAG, "gagal memperbarui notifikasi: ${error.message}")
    }
  }

  private fun buildNotification(): Notification {
    val open = PendingIntent.getActivity(
      this,
      0,
      Intent(this, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_NEW_TASK
      },
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val stop = PendingIntent.getService(
      this,
      1,
      Intent(this, NodeService::class.java).setAction(ACTION_STOP),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    // Android 14+ lets the user dismiss ongoing notifications. Re-post the
    // foreground notification whenever that happens.
    val dismiss = PendingIntent.getService(
      this,
      2,
      Intent(this, NodeService::class.java).setAction(ACTION_RESTORE_NOTIFICATION),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val title = when {
      tunnelWanted && helperRunning -> "ToonAmora mirror aktif"
      tunnelWanted -> "ToonAmora mirror menyambung ulang"
      else -> "ToonAmora tetap berjalan"
    }
    val text = when {
      tunnelWanted && helperRunning -> "Cloudflare Tunnel berjalan di latar belakang"
      tunnelWanted -> "Menunggu layanan dukungan tunnel siap"
      else -> "Aplikasi tetap hidup setelah ditutup. Ketuk untuk membuka."
    }
    return NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(android.R.drawable.stat_notify_sync)
      .setContentTitle(title)
      .setContentText(text)
      .setContentIntent(open)
      .setOngoing(true)
      .setAutoCancel(false)
      .setOnlyAlertOnce(true)
      .setShowWhen(false)
      .setGroup(NOTIFICATION_GROUP)
      .setDeleteIntent(dismiss)
      .setCategory(Notification.CATEGORY_SERVICE)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .addAction(0, "Matikan sementara", stop)
      .build()
      .also { notification ->
        // Ongoing already makes the notification non-dismissable on most
        // ROMs; the explicit flag also tells aggressive OEM cleaners not to
        // drop it when the task card is swiped.
        notification.flags = notification.flags or Notification.FLAG_NO_CLEAR
      }
  }

  private fun createChannel() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    val manager = getSystemService(NotificationManager::class.java) ?: return
    val channel = NotificationChannel(
      CHANNEL_ID,
      "Latar belakang ToonAmora",
      NotificationManager.IMPORTANCE_LOW,
    ).apply {
      description = "Menjaga ToonAmora tetap hidup dan, bila aktif, menjalankan Cloudflare Tunnel"
      setShowBadge(false)
    }
    manager.createNotificationChannel(channel)
  }

  @SuppressLint("WakelockTimeout")
  private fun acquireWakeLock() {
    if (wakeLock != null) return
    val power = getSystemService(PowerManager::class.java) ?: return
    wakeLock = power
      .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "toonamora:node")
      .apply {
        setReferenceCounted(false)
        acquire()
      }
  }

  private fun releaseWakeLock() {
    wakeLock?.let { if (it.isHeld) it.release() }
    wakeLock = null
  }

  companion object {
    private const val TAG = "ToonAmoraNode"
    private const val CHANNEL_ID = "toonamora_node"
    private const val NOTIFICATION_GROUP = "toonamora_background"
    private const val NOTIFICATION_ID = 47821
    private const val CORE_PORT = 8080
    private const val HEARTBEAT_INTERVAL_MS = 1_000L
    private const val RAPID_ATTEMPTS = 60
    private const val RAPID_INTERVAL_MS = 50L
    const val ACTION_STOP = "com.toonamora.reader.STOP_NODE"
    const val ACTION_TUNNEL_ON = "com.toonamora.reader.TUNNEL_ON"
    const val ACTION_TUNNEL_OFF = "com.toonamora.reader.TUNNEL_OFF"
    const val ACTION_RESTORE_NOTIFICATION = "com.toonamora.reader.RESTORE_NOTIFICATION"
    const val ACTION_REASSERT_BURST = "com.toonamora.reader.REASSERT_BURST"
    const val ACTION_KEEP_ALIVE_ONLY = "com.toonamora.reader.KEEP_ALIVE_ONLY"

    @Volatile
    private var active = false

    /**
     * Reports the helper's real state, not just the fact that this service
     * was asked to start. After a helper uninstall the UI must show the switch
     * as off even while the rebind loop is still winding down.
     */
    @Volatile
    private var helperRunning = false

    fun isRunning(): Boolean = helperRunning

    fun isActive(): Boolean = active

    /**
     * The reader survives the task being swiped even when the mirror has
     * never been configured, so keep-alive is on by default. Only the switch
     * in Settings can opt out. Older builds stored false from the notification
     * stop action without this marker; ignore that stale value.
     */
    fun keepAliveEnabled(context: Context): Boolean {
      val prefs = context.getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
      if (!prefs.getBoolean(NodeProtocol.PREF_KEEP_ALIVE_EXPLICIT, false)) return true
      return prefs.getBoolean(NodeProtocol.PREF_KEEP_ALIVE, true)
    }

    /** True when Android hides the service notification by permission or channel. */
    fun notificationBlocked(context: Context): Boolean {
      val manager = context.getSystemService(NotificationManager::class.java) ?: return false
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && !manager.areNotificationsEnabled()) {
        return true
      }
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val channel = manager.getNotificationChannel(CHANNEL_ID)
        if (channel != null && channel.importance == NotificationManager.IMPORTANCE_NONE) return true
      }
      return false
    }

    /** Reports whether the foreground notification is currently in the drawer. */
    fun notificationVisible(context: Context): Boolean {
      return try {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return true
        manager.activeNotifications.any {
          it.id == NOTIFICATION_ID && it.packageName == context.packageName
        }
      } catch (_: Throwable) {
        // Do not raise a false alarm on ROMs that restrict activeNotifications.
        true
      }
    }

    fun start(context: Context) {
      if (!keepAliveEnabled(context) &&
        !context.getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
          .getBoolean(NodeProtocol.PREF_NODE_ENABLED, false)
      ) {
        return
      }
      val intent = Intent(context, NodeService::class.java)
      startForegroundSafely(context, intent)
    }

    /**
     * Asks the already-running service to re-post the notification rapidly
     * around a task swipe. Called when the activity loses focus, because some
     * OEM launchers remove the notification before onTaskRemoved() arrives.
     */
    fun requestRapidReassert(context: Context) {
      if (!active) return
      val intent = Intent(context, NodeService::class.java).setAction(ACTION_REASSERT_BURST)
      startForegroundSafely(context, intent)
    }

    /**
     * Recreates the keep-alive notification after a reboot or an app update
     * without starting the tunnel. The tunnel still waits until the reader is
     * opened, as documented.
     */
    fun startKeepAliveOnly(context: Context) {
      if (!keepAliveEnabled(context)) return
      val intent = Intent(context, NodeService::class.java)
        .setAction(ACTION_KEEP_ALIVE_ONLY)
      startForegroundSafely(context, intent)
    }

    fun setKeepAlive(context: Context, enabled: Boolean) {
      val prefs = context.getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
      prefs.edit()
        .putBoolean(NodeProtocol.PREF_KEEP_ALIVE, enabled)
        .putBoolean(NodeProtocol.PREF_KEEP_ALIVE_EXPLICIT, true)
        .apply()
      if (enabled) {
        start(context)
        return
      }
      // The tunnel still needs this process. Keep the service in mirror mode
      // and let the user decide separately whether the tunnel should stop.
      if (prefs.getBoolean(NodeProtocol.PREF_NODE_ENABLED, false)) {
        start(context)
        return
      }
      context.stopService(Intent(context, NodeService::class.java))
    }

    fun setTunnel(context: Context, enabled: Boolean) {
      val prefs = context.getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
      val effectiveKeepAlive = keepAliveEnabled(context)
      val editor = prefs.edit()
      if (!prefs.contains(NodeProtocol.PREF_KEEP_ALIVE)) {
        // Turning the mirror on is a strong signal that this user wants the
        // process to survive. Persist that choice so turning the mirror off
        // later does not silently disable the keep-alive service.
        editor.putBoolean(NodeProtocol.PREF_KEEP_ALIVE, effectiveKeepAlive || enabled)
      }
      editor.putBoolean(NodeProtocol.PREF_NODE_ENABLED, enabled)
      editor.apply()

      val intent = Intent(context, NodeService::class.java).apply {
        action = if (enabled) ACTION_TUNNEL_ON else ACTION_TUNNEL_OFF
      }
      if (enabled || keepAliveEnabled(context)) {
        startForegroundSafely(context, intent)
      } else {
        context.stopService(Intent(context, NodeService::class.java))
      }
    }

    /**
     * Android 12+ can refuse a foreground start that does not come from a
     * visible screen. The service is restarted on the next resume, so log the
     * refusal instead of crashing the reader.
     */
    private fun startForegroundSafely(context: Context, intent: Intent) {
      try {
        ContextCompat.startForegroundService(context, intent)
      } catch (error: Throwable) {
        Log.w(TAG, "gagal memulai layanan latar belakang: ${error.message}")
      }
    }
  }
}

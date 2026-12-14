package com.omnitoon.reader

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
 * Keeps the reader's Rust core alive and binds the separate node helper.
 *
 * The helper owns cloudflared and runs it from its own nativeLibraryDir. This
 * foreground service only holds the wake lock, keeps the loopback core
 * process alive, and forwards the token from [TokenVault] over a
 * signature-protected Binder. Unbinding stops the helper, so the tunnel can
 * never outlive the reader process that serves its origin.
 */
class NodeService : Service() {
  private val running = AtomicBoolean(false)
  private var wakeLock: PowerManager.WakeLock? = null
  private var helper: Messenger? = null
  private var binding = false
  private var bound = false
  private var rebindAttempts = 0
  private var packageReceiver: BroadcastReceiver? = null
  private val handler = Handler(Looper.getMainLooper())

  private val rebindTask = Runnable {
    if (running.get()) bindHelper()
  }

  private val statusHandler = Handler(Looper.getMainLooper()) { message ->
    if (message.what == NodeProtocol.MSG_STATUS) handleHelperStatus(message)
    true
  }
  private val statusMessenger = Messenger(statusHandler)

  private val connection = object : ServiceConnection {
    override fun onServiceConnected(name: ComponentName?, binder: IBinder?) {
      binding = false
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
      stopSelf()
    }
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    createChannel()
    registerPackageReceiver()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ACTION_STOP) {
      // The notification action is an explicit stop. Do not let the saved
      // "enabled" flag revive the mirror the next time the app opens.
      getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
        .edit()
        .putBoolean(NodeProtocol.PREF_NODE_ENABLED, false)
        .apply()
      stopSelf()
      return START_NOT_STICKY
    }

    try {
      startAsForeground()
    } catch (error: Throwable) {
      // Android 12+ can refuse a foreground start that did not come from a
      // user-visible action. The activity launch is exempt, but a sticky
      // restart after a system kill may land here.
      Log.w(TAG, "gagal memulai foreground service: ${error.message}")
      stopSelf()
      return START_NOT_STICKY
    }

    // The token is restored from the Keystore-sealed copy when one exists.
    // A sticky restart must not bind the helper without it. startForeground
    // runs first so the restart never trips the 5-second foreground-service
    // deadline before stopping itself.
    TokenVault.restore(this)
    if (!TokenVault.isUnlocked()) {
      Log.w(TAG, "tunnel terkunci; layanan node tidak dijalankan")
      stopSelf()
      return START_NOT_STICKY
    }
    if (!NodeManifest.installed(this)) {
      // A sticky restart can happen after the support app was uninstalled
      // while the reader process was gone. The runtime receiver never saw that
      // removal, so stop here instead of retrying a bind forever.
      Log.w(TAG, "dukungan tunnel tidak terpasang; layanan node tidak dijalankan")
      stopSelf()
      return START_NOT_STICKY
    }

    if (running.compareAndSet(false, true)) {
      active = true
      acquireWakeLock()
      bindHelper()
    }
    return START_STICKY
  }

  override fun onDestroy() {
    running.set(false)
    active = false
    helperRunning = false
    handler.removeCallbacks(rebindTask)
    unregisterPackageReceiver()
    unbindHelper()
    releaseWakeLock()
    Log.i(TAG, "layanan node dihentikan")
    super.onDestroy()
  }

  override fun onTaskRemoved(rootIntent: Intent?) {
    super.onTaskRemoved(rootIntent)
    if (!running.get()) return
    // Launchers that ignore `stopWithTask=false` can drop the task and the
    // foreground notification together. Re-assert the notification and make
    // sure the helper is still bound; the loopback core keeps serving the
    // tunnel either way.
    Log.i(TAG, "tugas dibuang; mempertahankan layanan node")
    try {
      startAsForeground()
    } catch (error: Throwable) {
      Log.w(TAG, "gagal memasang ulang notifikasi: ${error.message}")
    }
    bindHelper()
  }

  private fun bindHelper() {
    if (bound || binding || !running.get()) return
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
      stopSelf()
      return
    } catch (error: Throwable) {
      Log.w(TAG, "gagal mengikat layanan dukungan: ${error.message}")
      false
    }
    if (!binding) scheduleRebind()
  }

  private fun scheduleRebind() {
    if (!running.get()) return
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
      stopSelf()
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
    if (!helperActive && running.get()) {
      // The helper gives up only when the token is unusable or the core never
      // came up. Stop the foreground service so the UI does not claim a
      // tunnel that is not there.
      Log.w(TAG, "helper berhenti sendiri")
      stopSelf()
    }
  }

  /**
   * A helper update sends PACKAGE_REMOVED with EXTRA_REPLACING. That is a
   * temporary gap and the rebind loop handles it. A real uninstall has no
   * replacement, so stop the foreground service immediately instead of
   * leaving a notification that claims the tunnel is still online.
   */
  private fun registerPackageReceiver() {
    if (packageReceiver != null) return
    val receiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context?, intent: Intent?) {
        if (intent?.action != Intent.ACTION_PACKAGE_REMOVED) return
        if (intent.getBooleanExtra(Intent.EXTRA_REPLACING, false)) return
        if (intent.data?.schemeSpecificPart != NodeProtocol.HELPER_PACKAGE) return
        Log.w(TAG, "dukungan tunnel dicopot; mirror dihentikan")
        stopSelf()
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

  private fun startAsForeground() {
    val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
    } else {
      0
    }
    ServiceCompat.startForeground(this, NOTIFICATION_ID, buildNotification(), type)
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
    return NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(android.R.drawable.stat_notify_sync)
      .setContentTitle("Omnitoon mirror aktif")
      .setContentText("Cloudflare Tunnel berjalan di latar belakang")
      .setContentIntent(open)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setCategory(Notification.CATEGORY_SERVICE)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .addAction(0, "Hentikan", stop)
      .build()
  }

  private fun createChannel() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    val manager = getSystemService(NotificationManager::class.java) ?: return
    val channel = NotificationChannel(
      CHANNEL_ID,
      "Mirror node",
      NotificationManager.IMPORTANCE_LOW,
    ).apply {
      description = "Cloudflare Tunnel yang membagikan Omnitoon ke internet"
      setShowBadge(false)
    }
    manager.createNotificationChannel(channel)
  }

  @SuppressLint("WakelockTimeout")
  private fun acquireWakeLock() {
    if (wakeLock != null) return
    val power = getSystemService(PowerManager::class.java) ?: return
    wakeLock = power
      .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "omnitoon:node")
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
    private const val TAG = "OmnitoonNode"
    private const val CHANNEL_ID = "omnitoon_node"
    private const val NOTIFICATION_ID = 47821
    private const val CORE_PORT = 8080
    const val ACTION_STOP = "com.omnitoon.reader.STOP_NODE"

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

    fun start(context: Context) {
      if (active) return
      if (!TokenVault.isUnlocked()) return
      if (!NodeManifest.installed(context)) return
      val intent = Intent(context, NodeService::class.java)
      ContextCompat.startForegroundService(context, intent)
    }

    fun stop(context: Context) {
      context.stopService(Intent(context, NodeService::class.java))
    }
  }
}

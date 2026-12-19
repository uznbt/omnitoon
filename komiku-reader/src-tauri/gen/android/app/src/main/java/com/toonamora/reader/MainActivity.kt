package com.toonamora.reader

import android.Manifest
import android.app.ActivityManager
import android.app.DownloadManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.core.view.updatePadding
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequest
import androidx.work.WorkManager
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import org.json.JSONObject

class MainActivity : TauriActivity() {
  private var chromeColor = "#0f0d0a"
  private var immersive = false
  private var barPadding = intArrayOf(0, 0, 0, 0)
  private var webView: WebView? = null
  private var jsReady = false
  @Volatile private var splashReady = false
  private val splashTimeout = Runnable { splashReady = true }
  private var pendingLink: String? = null
  private var readerBackActive = false
  private var pendingUpdate: UpdateRequest? = null
  private var pendingInstallKind = ""
  private var updateKind = UPDATE_KIND_READER
  private var updateDownloadId = -1L
  private var updateHandled = false
  private var expectedUpdateSize = 0L
  private var expectedUpdateDigest = ""
  private var updateReceiver: BroadcastReceiver? = null
  private val updateHandler = Handler(Looper.getMainLooper())
  private var updateProgressTask: Runnable? = null

  /** One APK download, with a stable target file per package. */
  private data class UpdateRequest(
    val url: String,
    val kind: String,
    val size: Long,
    val digest: String,
  )

  override fun onCreate(savedInstanceState: Bundle?) {
    val splashScreen = installSplashScreen()
    val recreated = activityWasDestroyed
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Hold the system splash until the bundled web app reports ready, with a
    // timeout so a failed WebView load never leaves the splash stuck.
    splashScreen.setKeepOnScreenCondition { !splashReady }
    updateHandler.postDelayed(splashTimeout, SPLASH_TIMEOUT_MS)
    TokenVault.restore(this)
    publishApkPath()

    // Android 15+ draws the app behind the system bars. Keep that edge-to-edge
    // window, but inset the WebView so the status bar and gesture area sit on a
    // plain theme-coloured strip instead of covering the page.
    val root = findViewById<ViewGroup>(android.R.id.content)
    root.setBackgroundColor(Color.parseColor(chromeColor))
    ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
      if (!immersive) {
        val bars = insets.getInsets(
          WindowInsetsCompat.Type.systemBars()
            or WindowInsetsCompat.Type.displayCutout()
            or WindowInsetsCompat.Type.ime()
        )
        barPadding = intArrayOf(bars.left, bars.top, bars.right, bars.bottom)
        applyWindowPadding(view)
      }
      insets
    }
    applyBarIcons(Color.parseColor(chromeColor))
    pendingLink = linkFromIntent(intent)
    registerUpdateReceiver()
    requestNodeNotificationPermission()
    createNotificationChannels()
    NotificationTopics.retry(this)
    LibraryWatch.ensureScheduled(this)
    maybeStartKeepAlive()

    // Tauri destroys its window with the activity and never rebuilds it in the
    // same process. After a task swipe the core is still alive thanks to the
    // foreground service, so attach a plain WebView to the loopback origin.
    if (recreated) {
      attachFallbackWebView()
    }

    // The tunnel is opt-in. The settings screen starts it through the native
    // bridge, so launching the app never opens a Cloudflare connector on its
    // own.
  }

  override fun onDestroy() {
    updateHandler.removeCallbacks(splashTimeout)
    stopProgressPolling()
    unregisterUpdateReceiver()
    // A configuration change keeps the Tauri window. A real destroy leaves the
    // activity blank until the user opens the app again.
    if (!isChangingConfigurations) {
      activityWasDestroyed = true
    }
    super.onDestroy()
  }

  override fun onPause() {
    // The task card always stays in Recent Apps. Clear any stale exclusion
    // from an older build before the system snapshots this task.
    ensureRecentsVisible()
    // MIUI can remove the notification while the task card is being swiped.
    // Start the fast re-post window as soon as the reader leaves the screen.
    if (!isChangingConfigurations) NodeService.requestRapidReassert(this)
    super.onPause()
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    // Opening Recent Apps does not always pause the activity; losing window
    // focus is the earliest reliable signal before a task swipe.
    if (!hasFocus && !isChangingConfigurations) {
      NodeService.requestRapidReassert(this)
    }
  }

  override fun onResume() {
    super.onResume()
    maybeStartPendingNode()
    maybeStartKeepAlive()
    ensureRecentsVisible()
    NotificationTopics.retry(this)
    LibraryWatch.ensureScheduled(this)
    // The user may have just allowed installs from ToonAmora. Resume the step
    // that was waiting on that permission instead of asking them to tap again.
    if (!canInstallPackages()) return
    val waiting = pendingUpdate ?: loadPendingUpdate()
    if (waiting != null) {
      pendingUpdate = null
      clearPendingUpdate()
      resumeUpdate(waiting)
      return
    }
    val installKind = pendingInstallKind.ifEmpty { loadPendingInstallKind() }
    if (installKind.isNotEmpty()) {
      pendingInstallKind = ""
      clearPendingInstallKind()
      installDownloadedApk(installKind)
    }
  }

  // After the passphrase opens the vault the reader may hand over to the
  // system installer for the node helper. When the activity resumes with the
  // helper installed and the token restored from Keystore, finish what the
  // user asked for: start the tunnel.
  private fun maybeStartPendingNode() {
    val prefs = getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
    val pending = prefs.getBoolean(NodeProtocol.PREF_PENDING_START, false)
    // `node_enabled` survives the reader process being killed. Without it the
    // foreground service can be gone while the user still expects the mirror
    // to be on, and the settings screen reports it as off.
    if (!pending && !prefs.getBoolean(NodeProtocol.PREF_NODE_ENABLED, false)) return
    TokenVault.restore(this)
    if (!TokenVault.isUnlocked()) return
    if (!NodeManifest.installed(this)) return
    if (pending) {
      // The passphrase flow means "start the mirror". Persist that intent so
      // NodeService keeps the tunnel on after this activity is recreated.
      prefs.edit()
        .putBoolean(NodeProtocol.PREF_PENDING_START, false)
        .putBoolean(NodeProtocol.PREF_NODE_ENABLED, true)
        .apply()
    }
    requestNodeNotificationPermission()
    NodeService.start(this)
  }

  /**
   * The keep-alive foreground service is independent from the tunnel. It is
   * on by default so the reader process and loopback server survive leaving
   * the app or swiping it away. The switch in Settings can turn it off.
   */
  private fun maybeStartKeepAlive() {
    // start() is a no-op when both keep-alive and the mirror are off. Calling
    // it on every resume also re-posts the notification if Android 14 let the
    // user dismiss it while the service kept running.
    NodeService.start(this)
  }

  /**
   * The app never hides its task. Older builds excluded it from Recent Apps
   * while the mirror was on, so clear that flag when the user updates.
   */
  private fun ensureRecentsVisible() {
    try {
      val manager = getSystemService(ActivityManager::class.java) ?: return
      val tasks = manager.appTasks
      val task = tasks.firstOrNull { it.taskInfo?.taskId == taskId } ?: tasks.firstOrNull()
      task?.setExcludeFromRecents(false)
    } catch (_: Throwable) {
      // Some OEM launchers reject the call. The foreground service still helps.
    }
  }

  private fun isIgnoringBatteryOptimizations(): Boolean {
    val power = getSystemService(PowerManager::class.java) ?: return true
    return power.isIgnoringBatteryOptimizations(packageName)
  }

  private fun oemTag(): String {
    val brand = "${Build.MANUFACTURER} ${Build.BRAND}".lowercase()
    return when {
      brand.contains("xiaomi") || brand.contains("redmi") || brand.contains("poco") -> "xiaomi"
      brand.contains("oneplus") -> "oneplus"
      brand.contains("oppo") || brand.contains("realme") -> "oppo"
      brand.contains("vivo") || brand.contains("iqoo") -> "vivo"
      brand.contains("huawei") || brand.contains("honor") -> "huawei"
      brand.contains("samsung") -> "samsung"
      else -> "other"
    }
  }

  private fun openAppDetails() {
    try {
      startActivity(
        Intent(
          Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
          Uri.parse("package:$packageName"),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
      )
    } catch (_: Throwable) {
    }
  }

  private fun openOemAutostartSettings() {
    val candidates = when (oemTag()) {
      "xiaomi" -> listOf(
        ComponentName("com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity"),
      )
      "oppo" -> listOf(
        ComponentName("com.coloros.safecenter", "com.coloros.safecenter.permission.startup.StartupAppListActivity"),
        ComponentName("com.coloros.safecenter", "com.coloros.safecenter.startupapp.StartupAppListActivity"),
        ComponentName("com.oppo.safe", "com.oppo.safe.permission.startup.StartupAppListActivity"),
      )
      "vivo" -> listOf(
        ComponentName("com.iqoo.secure", "com.iqoo.secure.safeguard.PurviewTabActivity"),
        ComponentName("com.vivo.permissionmanager", "com.vivo.permissionmanager.activity.BgStartUpManagerActivity"),
        ComponentName("com.iqoo.secure", "com.iqoo.secure.ui.phoneoptimize.AddWhiteListActivity"),
      )
      "oneplus" -> listOf(
        ComponentName("com.oneplus.security", "com.oneplus.security.chainlaunch.view.ChainLaunchAppListActivity"),
      )
      "huawei" -> listOf(
        ComponentName("com.huawei.systemmanager", "com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity"),
        ComponentName("com.huawei.systemmanager", "com.huawei.systemmanager.optimize.process.ProtectActivity"),
      )
      "samsung" -> listOf(
        ComponentName("com.samsung.android.lool", "com.samsung.android.sm.ui.battery.BatteryActivity"),
      )
      else -> emptyList()
    }
    for (component in candidates) {
      try {
        startActivity(
          Intent().setComponent(component).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        return
      } catch (_: Throwable) {
        // Try the next known OEM screen, then fall back to App info.
      }
    }
    if (oemTag() == "xiaomi") {
      try {
        startActivity(
          Intent("miui.intent.action.APP_PERM_EDITOR")
            .setClassName(
              "com.miui.securitycenter",
              "com.miui.permcenter.permissions.PermissionsEditorActivity",
            )
            .putExtra("extra_pkgname", packageName)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        return
      } catch (_: Throwable) {
      }
    }
    openAppDetails()
  }

  private fun openOemBatterySettings(): Boolean {
    val candidates = when (oemTag()) {
      "xiaomi" -> listOf(
        ComponentName("com.miui.powerkeeper", "com.miui.powerkeeper.ui.HiddenAppsConfigActivity"),
        ComponentName("com.miui.securitycenter", "com.miui.powerkeeper.ui.HiddenAppsConfigActivity"),
      )
      "oppo" -> listOf(
        ComponentName("com.coloros.oppoguardelf", "com.coloros.powermanager.fuelgaue.PowerUsageModelActivity"),
        ComponentName("com.oplus.battery", "com.oplus.powermanager.fuelgaue.PowerConsumptionActivity"),
      )
      "vivo" -> listOf(
        ComponentName("com.iqoo.secure", "com.iqoo.secure.ui.phoneoptimize.BgStartUpManager"),
        ComponentName("com.vivo.abe", "com.vivo.applicationbehaviorengine.ui.ExcessivePowerManagerActivity"),
      )
      "oneplus" -> listOf(
        ComponentName("com.oplus.battery", "com.oplus.powermanager.fuelgaue.PowerConsumptionActivity"),
      )
      "huawei" -> listOf(
        ComponentName("com.huawei.systemmanager", "com.huawei.systemmanager.optimize.process.ProtectActivity"),
      )
      else -> emptyList()
    }
    for (component in candidates) {
      try {
        val intent = Intent().setComponent(component).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (oemTag() == "xiaomi") {
          intent.putExtra("package_name", packageName)
          intent.putExtra("package_label", applicationInfo.loadLabel(packageManager).toString())
        }
        startActivity(intent)
        return true
      } catch (_: Throwable) {
      }
    }
    return false
  }

  // Mobile-web visitors download the same APK that is installed here. The Rust
  // server streams this path from /api/apk; it never needs a copy on disk.
  private fun publishApkPath() {
    try {
      File(dataDir, "apk.path").writeText(applicationInfo.sourceDir)
    } catch (e: Exception) {
      e.printStackTrace()
    }
  }

  private fun attachFallbackWebView() {
    val view = WebView(this).apply {
      layoutParams = ViewGroup.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.MATCH_PARENT,
      )
      settings.apply {
        javaScriptEnabled = true
        domStorageEnabled = true
        mediaPlaybackRequiresUserGesture = false
        javaScriptCanOpenWindowsAutomatically = true
      }
      webViewClient = object : WebViewClient() {
        override fun shouldOverrideUrlLoading(
          view: WebView,
          request: WebResourceRequest,
        ): Boolean {
          val host = request.url.host ?: return false
          if (host == "127.0.0.1" || host == "localhost") return false
          return try {
            startActivity(Intent(Intent.ACTION_VIEW, request.url))
            true
          } catch (_: Exception) {
            true
          }
        }
      }
    }
    setContentView(view)
    configureWebView(view)
    val token = coreToken()
    val bootstrap = if (token.isNotEmpty()) "?token=$token" else ""
    view.loadUrl("http://127.0.0.1:${corePort()}/$bootstrap")
  }

  private fun corePort(): Int = try {
    File(dataDir, "core.port").readText().trim().toInt()
  } catch (_: Exception) {
    47821
  }

  private fun coreToken(): String = try {
    File(dataDir, "core.token").readText().trim()
  } catch (_: Exception) {
    ""
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    val link = linkFromIntent(intent) ?: return
    pendingLink = link
    deliverPendingLink()
  }

  override fun onWebViewCreate(webView: WebView) {
    configureWebView(webView)
  }

  private fun configureWebView(webView: WebView) {
    this.webView = webView

    // The reader tells us when it is on screen and receives the back press
    // itself, so chapter changes never become browser history entries.
    // Everywhere else this walks the WebView history like the Tauri shell.
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          if (readerBackActive) {
            webView.evaluateJavascript(
              "window.__toonamoraReaderBack && window.__toonamoraReaderBack();",
              null,
            )
            return
          }
          if (webView.canGoBack()) {
            webView.goBack()
            return
          }
          isEnabled = false
          onBackPressedDispatcher.onBackPressed()
          isEnabled = true
        }
      },
    )

    // Page-level pinch zoom is disabled everywhere. The reader implements its
    // own zoom so the fixed top/bottom bars never scale with the panels.
    webView.settings.apply {
      setSupportZoom(false)
      builtInZoomControls = false
      displayZoomControls = false
    }

    // The theme toggle lives in the web app. Let it keep the native strip in
    // sync without pulling in a full Tauri plugin.
    webView.addJavascriptInterface(
      object {
        @JavascriptInterface
        fun setChromeColor(value: String) {
          val parsed = try {
            Color.parseColor(value)
          } catch (_: IllegalArgumentException) {
            return
          }
          runOnUiThread {
            chromeColor = value
            findViewById<ViewGroup>(android.R.id.content)?.setBackgroundColor(parsed)
            applyBarIcons(parsed)
          }
        }

        // The web app calls this once its deep-link handler is registered, so a
        // cold start can deliver the link that launched the activity.
        @JavascriptInterface
        fun ready() {
          runOnUiThread {
            jsReady = true
            splashReady = true
            updateHandler.removeCallbacks(splashTimeout)
            deliverPendingLink()
          }
        }

        // The three comic sites belong to other people, so Android cannot verify
        // them automatically. Take the user to the per-app link settings where
        // they can approve those domains.
        @JavascriptInterface
        fun openLinkSettings() {
          runOnUiThread {
            val packageUri = Uri.parse("package:$packageName")
            try {
              startActivity(Intent(Settings.ACTION_APP_OPEN_BY_DEFAULT_SETTINGS, packageUri))
            } catch (_: Exception) {
              try {
                startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, packageUri))
              } catch (_: Exception) {
              }
            }
          }
        }

        // Manga and chapter links leave through Android's own chooser so the
        // WebView does not need a share plugin or clipboard permission.
        @JavascriptInterface
        fun shareText(value: String) {
          val body = value.trim()
          if (body.isEmpty()) return
          runOnUiThread {
            val send = Intent(Intent.ACTION_SEND).apply {
              type = "text/plain"
              putExtra(Intent.EXTRA_TEXT, body)
            }
            try {
              startActivity(Intent.createChooser(send, "Bagikan lewat"))
            } catch (_: Exception) {
            }
          }
        }

        // The web layer asks Android for the installed version and ABI instead
        // of guessing them, so the update check always picks a compatible APK.
        @JavascriptInterface
        fun appVersion(): String = try {
          packageManager.getPackageInfo(packageName, 0).versionName ?: ""
        } catch (_: Exception) {
          ""
        }

        @JavascriptInterface
        fun deviceAbi(): String = Build.SUPPORTED_ABIS.firstOrNull() ?: ""

        // Downloads through DownloadManager so the transfer survives the app
        // going to the background, then hands the APK to the system installer.
        // `meta` carries the release asset's size and SHA-256 so a truncated
        // download is rejected instead of reaching the installer.
        @JavascriptInterface
        fun installUpdate(url: String, meta: String) {
          runOnUiThread { startUpdate(url, meta) }
        }

        // The tunnel is manual: report the real service state and start or
        // stop it only when the settings switch is used.
        @JavascriptInterface
        fun nodeStatus(): String = JSONObject().apply {
          TokenVault.restore(this@MainActivity)
          put("supported", true)
          put("installed", NodeManifest.installed(this@MainActivity))
          put("helperVersion", NodeManifest.installedVersion(this@MainActivity))
          put("running", NodeService.isRunning())
          put("unlocked", TokenVault.isUnlocked())
        }.toString()

        // The foreground keep-alive service works with or without the tunnel.
        // It is what keeps the reader process alive after the task is swiped.
        @JavascriptInterface
        fun backgroundStatus(): String = JSONObject().apply {
          put("supported", true)
          put("keepAlive", NodeService.keepAliveEnabled(this@MainActivity))
          put("serviceActive", NodeService.isActive())
          put("batteryOptimized", !isIgnoringBatteryOptimizations())
          put("notificationsBlocked", NodeService.notificationBlocked(this@MainActivity))
          put("notificationVisible", NodeService.notificationVisible(this@MainActivity))
          put(
            "chapterNotificationsBlocked",
            ToonAmoraMessagingService.channelBlocked(
              this@MainActivity,
              ToonAmoraMessagingService.KIND_CHAPTER,
            ),
          )
          put(
            "newSeriesNotificationsBlocked",
            ToonAmoraMessagingService.channelBlocked(
              this@MainActivity,
              ToonAmoraMessagingService.KIND_NEW_SERIES,
            ),
          )
          put(
            "releaseNotificationsBlocked",
            ToonAmoraMessagingService.channelBlocked(
              this@MainActivity,
              ToonAmoraMessagingService.KIND_RELEASE,
            ),
          )
          put(
            "reminderNotificationsBlocked",
            ToonAmoraMessagingService.channelBlocked(
              this@MainActivity,
              ToonAmoraMessagingService.KIND_REMINDER,
            ),
          )
          put("oem", oemTag())
        }.toString()

        // The settings screen posts a local test so the user can verify the
        // chapter channel and notification permission without waiting for an
        // update from GitHub/FCM.
        @JavascriptInterface
        fun testNotification(): String = try {
          val blocked = ToonAmoraMessagingService.channelBlocked(
            this@MainActivity,
            ToonAmoraMessagingService.KIND_CHAPTER,
          )
          if (!blocked) {
            ToonAmoraMessagingService.show(
              this@MainActivity,
              ToonAmoraMessagingService.KIND_CHAPTER,
              "Notifikasi ToonAmora aktif",
              "Kabar chapter baru, judul baru, dan rilis muncul seperti ini.",
              "/?mobile_view=settings",
              "test-${System.currentTimeMillis()}",
            )
          }
          JSONObject().put("ok", !blocked).put("blocked", blocked).toString()
        } catch (e: Exception) {
          e.printStackTrace()
          JSONObject().put("ok", false).put("blocked", false).toString()
        }

        @JavascriptInterface
        fun setKeepAlive(enabled: Boolean): String {
          runOnUiThread {
            if (enabled) requestNodeNotificationPermission()
            NodeService.setKeepAlive(this@MainActivity, enabled)
          }
          return JSONObject().put("ok", true).toString()
        }

        @JavascriptInterface
        fun openNotificationSettings() {
          runOnUiThread {
            try {
              startActivity(
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                  .putExtra(Settings.EXTRA_APP_PACKAGE, packageName),
              )
            } catch (_: Throwable) {
              try {
                startActivity(
                  Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:$packageName"),
                  ),
                )
              } catch (_: Throwable) {
              }
            }
          }
        }

        // Battery optimisation is the remaining lever on OEM launchers that
        // ignore START_STICKY after a task swipe. Open the system dialog.
        @JavascriptInterface
        fun openBatterySettings() {
          runOnUiThread {
            if (isIgnoringBatteryOptimizations()) {
              if (openOemBatterySettings()) return@runOnUiThread
              try {
                startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
              } catch (_: Exception) {
              }
              return@runOnUiThread
            }
            val request = Intent(
              Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
              Uri.parse("package:$packageName"),
            )
            try {
              startActivity(request)
            } catch (_: Exception) {
              if (openOemBatterySettings()) return@runOnUiThread
              try {
                startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
              } catch (_: Exception) {
              }
            }
          }
        }

        @JavascriptInterface
        fun openAutostartSettings() {
          runOnUiThread { openOemAutostartSettings() }
        }

        // The reader APK has no connector binary. After the passphrase opens
        // the vault, this reports the signed helper APK for the device ABI so
        // the WebView can hand it to the system installer.
        @JavascriptInterface
        fun nodeSupport(): String = NodeManifest.support(this@MainActivity).toString()

        // The helper updates through node-data independently from the reader
        // APK, so installing it never replaces the app the user is running.
        @JavascriptInterface
        fun nodeUpdate(): String = NodeManifest.update(this@MainActivity).toString()

        // The passphrase never leaves the WebView except for this call. PBKDF2
        // runs off the UI thread because 600k iterations can take a moment on
        // older phones. The vault is downloaded here, after the key is typed.
        @JavascriptInterface
        fun unlockNode(passphrase: String): String {
          val error = try {
            TokenVault.unlock(this@MainActivity, passphrase)
          } catch (failure: Throwable) {
            failure.message ?: "gagal membuka vault"
          }
          if (error != null) {
            return JSONObject().put("ok", false).put("error", error).toString()
          }
          val install = !NodeManifest.installed(this@MainActivity)
          if (install) {
            getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
              .edit()
              .putBoolean(NodeProtocol.PREF_PENDING_START, true)
              .apply()
          }
          return JSONObject()
            .put("ok", true)
            .put("install", install)
            .toString()
        }

        @JavascriptInterface
        fun lockNode(): String {
          getSharedPreferences(NodeProtocol.PREFS, Context.MODE_PRIVATE)
            .edit()
            .remove(NodeProtocol.PREF_PENDING_START)
            .apply()
          // Locking the vault stops the tunnel. The keep-alive service is a
          // separate switch, so the reader can still survive in background.
          // setTunnel persists the current keep-alive choice before clearing
          // node_enabled.
          TokenVault.lock(this@MainActivity)
          NodeService.setTunnel(this@MainActivity, false)
          return JSONObject().put("ok", true).toString()
        }

        @JavascriptInterface
        fun setNodeEnabled(enabled: Boolean): String {
          if (enabled && !TokenVault.isUnlocked()) {
            return JSONObject().put("ok", false).put("error", "terkunci").toString()
          }
          if (enabled && !NodeManifest.installed(this@MainActivity)) {
            return JSONObject()
              .put("ok", false)
              .put("error", "dukungan tunnel belum terpasang")
              .toString()
          }
          runOnUiThread {
            if (enabled) requestNodeNotificationPermission()
            NodeService.setTunnel(this@MainActivity, enabled)
          }
          return JSONObject().put("ok", true).toString()
        }

        // The reader owns the system back press while it is mounted so chapter
        // changes never become browser history entries.
        @JavascriptInterface
        fun setReaderBack(active: Boolean) {
          runOnUiThread { readerBackActive = active }
        }

        // The web app sends the full desired topic set plus bookmarked slugs.
        // Native keeps the FCM subscriptions reconciled (retrying failures on
        // resume) and hands the Pustaka list to the on-device update worker.
        @JavascriptInterface
        fun syncNotificationPrefs(payload: String) {
          try {
            val data = JSONObject(payload)
            val bookmarks = mutableListOf<String>()
            data.optJSONArray("bookmarks")?.let { array ->
              for (index in 0 until array.length()) {
                val slug = array.optString(index).trim()
                if (slug.isNotEmpty()) bookmarks.add(slug)
              }
            }
            val topics = mutableListOf<String>()
            data.optJSONArray("topics")?.let { array ->
              for (index in 0 until array.length()) {
                val topic = array.optString(index).trim()
                if (topic.isNotEmpty()) topics.add(topic)
              }
            }
            val chapters = data.optBoolean("chapters", true)
            val newSeries = data.optBoolean("newSeries", true)
            val changed = LibraryWatch.configure(
              this@MainActivity,
              bookmarks,
              chapters,
              newSeries,
            )
            if (changed || LibraryWatch.shouldCheckNow(this@MainActivity)) {
              LibraryWatch.requestImmediateCheck(this@MainActivity)
            }
            NotificationTopics.sync(this@MainActivity, topics)
          } catch (e: Exception) {
            e.printStackTrace()
          }
        }

        // Notification topics follow the Pustaka. The web app subscribes a
        // series when it is bookmarked and unsubscribes it on removal, so FCM
        // only wakes devices that actually follow the title.
        @JavascriptInterface
        fun subscribeTopic(topic: String) {
          NotificationTopics.subscribe(this@MainActivity, topic)
        }

        @JavascriptInterface
        fun unsubscribeTopic(topic: String) {
          NotificationTopics.unsubscribe(this@MainActivity, topic)
        }

        // One-shot reminder: every visit replaces the work, so it only appears
        // after the user has stayed away for the requested number of days.
        @JavascriptInterface
        fun scheduleReminder(title: String, body: String, url: String, days: Int) {
          if (title.isBlank()) return
          try {
            val input = Data.Builder()
              .putString("title", title.take(120))
              .putString("body", body.take(200))
              .putString("url", url.take(400))
              .build()
            val request = OneTimeWorkRequest.Builder(ReminderWorker::class.java)
              .setInitialDelay(days.coerceIn(1, 30).toLong(), TimeUnit.DAYS)
              .setInputData(input)
              .build()
            WorkManager.getInstance(this@MainActivity)
              .enqueueUniqueWork(REMINDER_WORK, ExistingWorkPolicy.REPLACE, request)
          } catch (e: Exception) {
            e.printStackTrace()
          }
        }

        @JavascriptInterface
        fun cancelReminder() {
          try {
            WorkManager.getInstance(this@MainActivity).cancelUniqueWork(REMINDER_WORK)
          } catch (e: Exception) {
            e.printStackTrace()
          }
        }

        // The WebView's Fullscreen API is unavailable on Android, so the reader
        // uses this bridge for real immersive mode instead.
        @JavascriptInterface
        fun setImmersive(enabled: Boolean) {
          runOnUiThread {
            immersive = enabled
            val root = findViewById<ViewGroup>(android.R.id.content) ?: return@runOnUiThread
            WindowCompat.getInsetsController(window, root).apply {
              systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
              if (enabled) {
                hide(WindowInsetsCompat.Type.systemBars())
              } else {
                show(WindowInsetsCompat.Type.systemBars())
              }
            }
            applyWindowPadding(root)
          }
        }
      },
      "ToonAmoraNative",
    )
  }

  private fun canInstallPackages(): Boolean =
    Build.VERSION.SDK_INT < Build.VERSION_CODES.O || packageManager.canRequestPackageInstalls()

  private fun isLoopbackHost(host: String?): Boolean {
    val normalized = host?.lowercase() ?: return false
    return normalized == "127.0.0.1" ||
      normalized == "localhost" ||
      normalized == "::1" ||
      normalized == "[::1]"
  }

  /// Updates normally point at the loopback server, which downloads from
  /// GitHub with resume/retry and then serves the finished APK. A direct
  /// GitHub URL is still accepted as a fallback for older servers.
  private fun isAllowedUpdateUrl(url: String): Boolean {
    val uri = try {
      Uri.parse(url)
    } catch (_: Exception) {
      return false
    }
    when (uri.scheme?.lowercase()) {
      "https" -> return true
      "http" -> return isLoopbackHost(uri.host)
      else -> return false
    }
  }

  private fun startUpdate(url: String, meta: String) {
    if (!isAllowedUpdateUrl(url)) {
      emitUpdateStatus("error", 0, "Alamat pembaruan tidak valid")
      return
    }
    val info = try {
      JSONObject(meta)
    } catch (_: Exception) {
      JSONObject()
    }
    val requestedKind = info.optString("kind").trim().lowercase()
    val kind = when (requestedKind) {
      UPDATE_KIND_NODE, UPDATE_KIND_READER -> requestedKind
      else -> inferUpdateKind(url)
    }
    val request = UpdateRequest(
      url = url,
      kind = kind,
      size = info.optLong("size", 0L),
      digest = info.optString("digest", "").trim().lowercase().removePrefix("sha256:"),
    )
    resumeUpdate(request)
  }

  /**
   * Reuses a finished APK when the user downloaded it but did not complete the
   * system installer. The old flow deleted the file and downloaded it again on
   * every tap, which is painful on slow connections.
   */
  private fun resumeUpdate(request: UpdateRequest) {
    updateKind = request.kind
    expectedUpdateSize = request.size
    expectedUpdateDigest = request.digest
    if (reuseDownloadedUpdate(request)) return
    startUpdateDownload(request)
  }

  private fun reuseDownloadedUpdate(request: UpdateRequest): Boolean {
    val file = updateFile(request.kind) ?: return false
    if (!file.isFile || file.length() == 0L) return false
    if (request.size > 0 && file.length() != request.size) {
      deleteUpdateFile(request.kind)
      return false
    }
    if (!looksLikeApk(file)) {
      deleteUpdateFile(request.kind)
      return false
    }
    val digest = request.digest.removePrefix("sha256:")
    if (digest.isEmpty() || isVerified(request.kind, digest, file)) {
      installDownloadedApk(request.kind)
      return true
    }
    emitUpdateStatus("verifying", 0, "")
    Thread {
      val actual = try {
        sha256(file)
      } catch (_: Exception) {
        ""
      }
      runOnUiThread {
        if (actual.equals(digest, ignoreCase = true)) {
          markVerified(request.kind, digest, file)
          installDownloadedApk(request.kind)
        } else {
          deleteUpdateFile(request.kind)
          startUpdateDownload(request)
        }
      }
    }.start()
    return true
  }

  private fun inferUpdateKind(url: String): String {
    val name = url.substringAfterLast('/').substringBefore('?')
    return if (url.contains("/node-data/") || name.startsWith("ToonAmora-node-")) {
      UPDATE_KIND_NODE
    } else {
      UPDATE_KIND_READER
    }
  }

  private fun openInstallPermission() {
    val packageUri = Uri.parse("package:$packageName")
    try {
      startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, packageUri))
    } catch (_: Exception) {
      try {
        startActivity(Intent(Settings.ACTION_MANAGE_APPLICATIONS_SETTINGS))
      } catch (_: Exception) {
        emitUpdateStatus("error", 0, "Pengaturan izin pemasangan tidak tersedia")
      }
    }
  }

  private fun startUpdateDownload(request: UpdateRequest) {
    if (!canInstallPackages()) {
      pendingUpdate = request
      savePendingUpdate(request)
      emitUpdateStatus("permission", 0, "Izinkan pemasangan dari ToonAmora, lalu kembali ke aplikasi")
      openInstallPermission()
      return
    }
    if (updateDownloadId >= 0) {
      if (updateKind == request.kind) {
        emitUpdateStatus("downloading", 0, "")
        val manager = getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
        startProgressPolling(manager)
      } else {
        emitUpdateStatus("error", 0, "Tunggu unduhan pembaruan yang sedang berjalan")
      }
      return
    }
    updateKind = request.kind
    expectedUpdateSize = request.size
    expectedUpdateDigest = request.digest
    clearPendingUpdate()
    pendingUpdate = null
    try {
      deleteUpdateFile(request.kind)
      val title = if (request.kind == UPDATE_KIND_NODE) "ToonAmora Node" else "ToonAmora"
      val description = if (request.kind == UPDATE_KIND_NODE) {
        "Mengunduh aplikasi dukungan tunnel"
      } else {
        "Mengunduh pembaruan aplikasi"
      }
      val uri = Uri.parse(request.url)
      val download = DownloadManager.Request(uri)
        .setTitle(title)
        .setDescription(description)
        .setMimeType(APK_MIME)
        .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
        .setDestinationInExternalFilesDir(
          this,
          Environment.DIRECTORY_DOWNLOADS,
          updateFileName(request.kind),
        )
      // The loopback core runs in app-only mode. DownloadManager has its own
      // cookie jar, so authenticate its local URLs with the session header.
      if (isLoopbackHost(uri.host)) {
        val token = coreToken()
        if (token.isNotEmpty()) download.addRequestHeader("X-ToonAmora-Token", token)
      }
      val manager = getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
      updateHandled = false
      updateDownloadId = manager.enqueue(download)
      emitUpdateStatus("downloading", 0, "")
      startProgressPolling(manager)
    } catch (error: Exception) {
      emitUpdateStatus("error", 0, error.message ?: "Gagal memulai unduhan")
    }
  }

  private fun startProgressPolling(manager: DownloadManager) {
    stopProgressPolling()
    val task = object : Runnable {
      override fun run() {
        val id = updateDownloadId
        if (id < 0 || updateHandled) return
        val cursor = try {
          manager.query(DownloadManager.Query().setFilterById(id))
        } catch (_: Exception) {
          null
        }
        if (cursor == null) {
          updateHandler.postDelayed(this, 500)
          return
        }
        cursor.use {
          if (!it.moveToFirst()) {
            updateHandler.postDelayed(this, 500)
            return
          }
          val status = it.getInt(it.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS))
          val downloaded = it.getLong(
            it.getColumnIndexOrThrow(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR)
          )
          val total = it.getLong(it.getColumnIndexOrThrow(DownloadManager.COLUMN_TOTAL_SIZE_BYTES))
          when (status) {
            DownloadManager.STATUS_SUCCESSFUL -> handleDownloadFinished(id)
            DownloadManager.STATUS_FAILED -> failUpdate("Unduhan gagal, coba lagi")
            DownloadManager.STATUS_PAUSED -> {
              emitUpdateStatus("paused", percent(downloaded, total), "Menunggu koneksi")
              updateHandler.postDelayed(this, 1000)
            }
            else -> {
              emitUpdateStatus("downloading", percent(downloaded, total), "")
              updateHandler.postDelayed(this, 500)
            }
          }
        }
      }
    }
    updateProgressTask = task
    updateHandler.postDelayed(task, 500)
  }

  private fun stopProgressPolling() {
    updateProgressTask?.let { updateHandler.removeCallbacks(it) }
    updateProgressTask = null
  }

  private fun percent(downloaded: Long, total: Long): Int =
    if (total > 0) ((downloaded * 100) / total).toInt().coerceIn(0, 100) else 0

  /// A DownloadManager broadcast fires for failed downloads too, so the final
  /// status is always re-queried. Installing a half-written file is what makes
  /// Android report "paket tidak valid".
  private fun handleDownloadFinished(id: Long) {
    if (updateHandled) return
    val manager = getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
    val status = try {
      manager.query(DownloadManager.Query().setFilterById(id))?.use { cursor ->
        if (cursor.moveToFirst()) {
          cursor.getInt(cursor.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS))
        } else {
          -1
        }
      } ?: -1
    } catch (_: Exception) {
      -1
    }
    if (status != DownloadManager.STATUS_SUCCESSFUL) {
      failUpdate("Unduhan gagal, coba lagi")
      return
    }
    updateHandled = true
    stopProgressPolling()
    updateDownloadId = -1L
    verifyUpdateFile()
  }

  private fun verifyUpdateFile() {
    val file = updateFile(updateKind)
    if (file == null || !file.isFile || file.length() == 0L) {
      failUpdate("Berkas pembaruan tidak ditemukan")
      return
    }
    if (expectedUpdateSize > 0 && file.length() != expectedUpdateSize) {
      failUpdate("Berkas pembaruan tidak lengkap, coba unduh lagi")
      return
    }
    if (!looksLikeApk(file)) {
      failUpdate("Berkas pembaruan tidak valid, coba unduh lagi")
      return
    }
    val digest = expectedUpdateDigest.removePrefix("sha256:")
    if (digest.isEmpty()) {
      installDownloadedApk(updateKind)
      return
    }
    emitUpdateStatus("verifying", 0, "")
    Thread {
      val actual = try {
        sha256(file)
      } catch (_: Exception) {
        ""
      }
      runOnUiThread {
        if (actual.equals(digest, ignoreCase = true)) {
          markVerified(updateKind, digest, file)
          installDownloadedApk(updateKind)
        } else {
          failUpdate("Berkas pembaruan rusak, coba unduh lagi")
        }
      }
    }.start()
  }

  private fun failUpdate(message: String) {
    updateHandled = true
    stopProgressPolling()
    updateDownloadId = -1L
    pendingInstallKind = ""
    clearPendingInstallKind()
    deleteUpdateFile(updateKind)
    clearVerified(updateKind)
    emitUpdateStatus("error", 0, message)
  }

  private fun updateFileName(kind: String): String =
    if (kind == UPDATE_KIND_NODE) UPDATE_FILE_NODE else UPDATE_FILE_READER

  private fun updateFile(kind: String = updateKind): File? =
    getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)?.let {
      File(it, updateFileName(kind))
    }

  private fun deleteUpdateFile(kind: String = updateKind) {
    val directory = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
    try {
      updateFile(kind)?.delete()
      // v0.1.27 used one shared file for both the reader and the helper.
      if (directory != null) File(directory, LEGACY_UPDATE_FILE).delete()
    } catch (_: Exception) {
    }
    clearVerified(kind)
  }

  private fun isVerified(kind: String, digest: String, file: File): Boolean {
    val prefs = getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE)
    return prefs.getString("verified_${kind}_digest", "") == digest &&
      prefs.getLong("verified_${kind}_size", -1L) == file.length() &&
      prefs.getLong("verified_${kind}_time", -1L) == file.lastModified()
  }

  private fun markVerified(kind: String, digest: String, file: File) {
    getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE).edit()
      .putString("verified_${kind}_digest", digest)
      .putLong("verified_${kind}_size", file.length())
      .putLong("verified_${kind}_time", file.lastModified())
      .apply()
  }

  private fun clearVerified(kind: String) {
    getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE).edit()
      .remove("verified_${kind}_digest")
      .remove("verified_${kind}_size")
      .remove("verified_${kind}_time")
      .apply()
  }

  private fun savePendingUpdate(request: UpdateRequest) {
    getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE).edit()
      .putString(PREF_PENDING_UPDATE_URL, request.url)
      .putString(PREF_PENDING_UPDATE_KIND, request.kind)
      .putLong(PREF_PENDING_UPDATE_SIZE, request.size)
      .putString(PREF_PENDING_UPDATE_DIGEST, request.digest)
      .apply()
  }

  private fun loadPendingUpdate(): UpdateRequest? {
    val prefs = getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE)
    val url = prefs.getString(PREF_PENDING_UPDATE_URL, "").orEmpty()
    if (url.isEmpty()) return null
    return UpdateRequest(
      url = url,
      kind = prefs.getString(PREF_PENDING_UPDATE_KIND, UPDATE_KIND_READER)
        ?.takeIf { it == UPDATE_KIND_NODE } ?: UPDATE_KIND_READER,
      size = prefs.getLong(PREF_PENDING_UPDATE_SIZE, 0L),
      digest = prefs.getString(PREF_PENDING_UPDATE_DIGEST, "").orEmpty(),
    )
  }

  private fun clearPendingUpdate() {
    getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE).edit()
      .remove(PREF_PENDING_UPDATE_URL)
      .remove(PREF_PENDING_UPDATE_KIND)
      .remove(PREF_PENDING_UPDATE_SIZE)
      .remove(PREF_PENDING_UPDATE_DIGEST)
      .apply()
  }

  private fun savePendingInstallKind(kind: String) {
    getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE).edit()
      .putString(PREF_PENDING_INSTALL_KIND, kind)
      .apply()
  }

  private fun loadPendingInstallKind(): String {
    val kind = getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE)
      .getString(PREF_PENDING_INSTALL_KIND, "")
      .orEmpty()
    return if (kind == UPDATE_KIND_NODE || kind == UPDATE_KIND_READER) kind else ""
  }

  private fun clearPendingInstallKind() {
    getSharedPreferences(UPDATE_PREFS, Context.MODE_PRIVATE).edit()
      .remove(PREF_PENDING_INSTALL_KIND)
      .apply()
  }

  private fun looksLikeApk(file: File): Boolean = try {
    file.inputStream().use { stream ->
      val header = ByteArray(2)
      stream.read(header) == 2 && header[0] == 'P'.code.toByte() && header[1] == 'K'.code.toByte()
    }
  } catch (_: Exception) {
    false
  }

  private fun sha256(file: File): String {
    val digest = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
      val buffer = ByteArray(1 shl 20)
      while (true) {
        val read = input.read(buffer)
        if (read < 0) break
        if (read > 0) digest.update(buffer, 0, read)
      }
    }
    return digest.digest().joinToString("") { byte -> "%02x".format(byte) }
  }

  private fun installDownloadedApk(kind: String) {
    val file = updateFile(kind)
    if (file == null || !file.isFile || file.length() == 0L) {
      updateKind = kind
      failUpdate("Berkas pembaruan tidak ditemukan")
      return
    }
    if (expectedUpdateSize > 0 && updateKind == kind && file.length() != expectedUpdateSize) {
      updateKind = kind
      failUpdate("Berkas pembaruan tidak lengkap, coba unduh lagi")
      return
    }
    if (!canInstallPackages()) {
      pendingInstallKind = kind
      savePendingInstallKind(kind)
      emitUpdateStatus("permission", 0, "Izinkan pemasangan dari ToonAmora, lalu kembali ke aplikasi")
      openInstallPermission()
      return
    }
    pendingInstallKind = ""
    clearPendingInstallKind()
    try {
      val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, APK_MIME)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      emitUpdateStatus("installing", 100, "")
      startActivity(intent)
    } catch (_: Exception) {
      emitUpdateStatus("error", 0, "Gagal membuka pemasang aplikasi")
    }
  }

  private fun registerUpdateReceiver() {
    if (updateReceiver != null) return
    val receiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context?, intent: Intent?) {
        if (intent?.action != DownloadManager.ACTION_DOWNLOAD_COMPLETE) return
        val id = intent.getLongExtra(DownloadManager.EXTRA_DOWNLOAD_ID, -1L)
        if (id < 0 || id != updateDownloadId) return
        handleDownloadFinished(id)
      }
    }
    updateReceiver = receiver
    val filter = IntentFilter(DownloadManager.ACTION_DOWNLOAD_COMPLETE)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      registerReceiver(receiver, filter, Context.RECEIVER_EXPORTED)
    } else {
      @Suppress("UnspecifiedRegisterReceiverFlag")
      registerReceiver(receiver, filter)
    }
  }

  private fun unregisterUpdateReceiver() {
    updateReceiver?.let {
      try {
        unregisterReceiver(it)
      } catch (_: Exception) {
      }
    }
    updateReceiver = null
  }

  private fun emitUpdateStatus(state: String, progress: Int, message: String) {
    val payload = JSONObject().apply {
      put("state", state)
      put("progress", progress)
      if (message.isNotEmpty()) put("message", message)
    }.toString()
    val view = webView ?: return
    val quoted = JSONObject.quote(payload)
    view.post {
      view.evaluateJavascript(
        "window.__toonamoraUpdate && window.__toonamoraUpdate($quoted);",
        null,
      )
    }
  }

  /** Create every channel up front so Android notification settings show them. */
  private fun createNotificationChannels() {
    for (kind in listOf(
      ToonAmoraMessagingService.KIND_RELEASE,
      ToonAmoraMessagingService.KIND_CHAPTER,
      ToonAmoraMessagingService.KIND_NEW_SERIES,
      ToonAmoraMessagingService.KIND_REMINDER,
    )) {
      ToonAmoraMessagingService.ensureChannel(this, kind)
    }
  }

  private fun requestNodeNotificationPermission() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) ==
      PackageManager.PERMISSION_GRANTED
    ) {
      return
    }
    requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATION_REQUEST)
  }

  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    // A foreground service started before the user granted notifications
    // keeps running silently. Re-issue the start so the permanent
    // notification appears immediately after the grant.
    if (requestCode == NOTIFICATION_REQUEST &&
      grantResults.isNotEmpty() &&
      grantResults[0] == PackageManager.PERMISSION_GRANTED
    ) {
      NodeService.start(this)
    }
  }

  private fun linkFromIntent(intent: Intent?): String? {
    if (intent == null) return null
    val raw = when (intent.action) {
      Intent.ACTION_VIEW -> intent.dataString
      Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
        ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
        ?: intent.getStringExtra(Intent.EXTRA_SUBJECT)
      else -> null
    }
    return raw?.trim()?.takeIf { it.isNotEmpty() }
  }

  private fun deliverPendingLink() {
    val view = webView ?: return
    if (!jsReady) return
    val link = pendingLink ?: return
    pendingLink = null
    val quoted = JSONObject.quote(link)
    view.post {
      view.evaluateJavascript(
        "window.__toonamoraDeepLink && window.__toonamoraDeepLink($quoted);",
        null,
      )
    }
  }

  private fun applyWindowPadding(view: View) {
    if (immersive) {
      view.updatePadding(0, 0, 0, 0)
    } else {
      view.updatePadding(barPadding[0], barPadding[1], barPadding[2], barPadding[3])
    }
  }

  private fun applyBarIcons(color: Int) {
    val root = findViewById<ViewGroup>(android.R.id.content) ?: return
    val luminance = (0.299 * Color.red(color) + 0.587 * Color.green(color) + 0.114 * Color.blue(color)) / 255.0
    val darkIcons = luminance >= 0.5
    WindowCompat.getInsetsController(window, root).apply {
      isAppearanceLightStatusBars = darkIcons
      isAppearanceLightNavigationBars = darkIcons
    }
  }

  companion object {
    private const val NOTIFICATION_REQUEST = 47822
    private const val SPLASH_TIMEOUT_MS = 3000L
    private const val REMINDER_WORK = "toonamora-reminder"
    private const val UPDATE_PREFS = "toonamora_update"
    private const val UPDATE_KIND_READER = "reader"
    private const val UPDATE_KIND_NODE = "node"
    private const val UPDATE_FILE_READER = "toonamora-reader-update.apk"
    private const val UPDATE_FILE_NODE = "toonamora-node-update.apk"
    private const val LEGACY_UPDATE_FILE = "toonamora-update.apk"
    private const val PREF_PENDING_UPDATE_URL = "pending_update_url"
    private const val PREF_PENDING_UPDATE_KIND = "pending_update_kind"
    private const val PREF_PENDING_UPDATE_SIZE = "pending_update_size"
    private const val PREF_PENDING_UPDATE_DIGEST = "pending_update_digest"
    private const val PREF_PENDING_INSTALL_KIND = "pending_install_kind"
    private const val APK_MIME = "application/vnd.android.package-archive"
    private var activityWasDestroyed = false
  }
}

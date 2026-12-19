package com.toonamora.reader.node

import android.app.Service
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.RemoteException
import android.util.Log
import java.io.File
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Headless Cloudflare connector for the ToonAmora reader.
 *
 * The reader app owns the loopback Rust core and the Keystore-sealed token.
 * This service receives the token in memory over a signature-protected Binder,
 * runs cloudflared from its own nativeLibraryDir, and stops as soon as the
 * reader unbinds or its process dies.
 */
class NodeTunnelService : Service() {
  private val running = AtomicBoolean(false)
  private val deliberateRestart = AtomicBoolean(false)
  private var supervisor: Thread? = null

  @Volatile
  private var connector: Process? = null

  @Volatile
  private var token: String? = null

  @Volatile
  private var corePort = DEFAULT_CORE_PORT

  private var networkCallback: ConnectivityManager.NetworkCallback? = null
  private val networkLock = Any()
  private var lastNetwork: Network? = null
  private var client: Messenger? = null

  private val handler = object : Handler(Looper.getMainLooper()) {
    override fun handleMessage(msg: Message) {
      when (msg.what) {
        MSG_START -> {
          client = msg.replyTo
          handleStart(msg)
        }
        MSG_STOP -> {
          stopTunnel()
          replyStatus()
        }
        MSG_STATUS -> replyStatus(msg.replyTo)
        else -> super.handleMessage(msg)
      }
    }
  }

  private val messenger = Messenger(handler)

  override fun onBind(intent: Intent?): IBinder = messenger.binder

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    // This service is bound, never started. A stray start has no token and
    // must not leave a process behind.
    stopSelf()
    return START_NOT_STICKY
  }

  override fun onUnbind(intent: Intent?): Boolean {
    stopTunnel()
    client = null
    return false
  }

  override fun onDestroy() {
    stopTunnel()
    super.onDestroy()
  }

  private fun handleStart(msg: Message) {
    val supplied = msg.data.getString(KEY_TOKEN)?.trim().orEmpty()
    if (supplied.isEmpty()) {
      replyError("token kosong")
      return
    }
    val port = msg.data.getInt(KEY_PORT, DEFAULT_CORE_PORT)
    if (port !in 1..65535) {
      replyError("port inti tidak valid")
      return
    }
    corePort = port

    val previous = token
    token = supplied
    if (running.compareAndSet(false, true)) {
      watchNetwork()
      supervisor = Thread({ supervise() }, "toonamora-node-tunnel").also { it.start() }
      replyStatus()
    } else {
      // A rotated token needs a fresh connector. Without a token change the
      // running supervisor already has what it needs.
      if (previous != supplied) restartConnector("token baru")
      replyStatus()
    }
  }

  private fun replyStatus(target: Messenger? = null) {
    val process = connector
    val state = when {
      !running.get() -> STATE_STOPPED
      process != null -> STATE_RUNNING
      else -> STATE_STARTING
    }
    val data = Bundle().apply {
      putBoolean(KEY_RUNNING, running.get())
      putString(KEY_STATE, state)
    }
    val message = Message.obtain(null, MSG_STATUS).apply { this.data = data }
    try {
      (target ?: client)?.send(message)
    } catch (_: RemoteException) {
    }
  }

  private fun replyError(reason: String) {
    Log.w(TAG, "tunnel gagal: $reason")
    val data = Bundle().apply {
      putBoolean(KEY_RUNNING, false)
      putString(KEY_STATE, STATE_ERROR)
      putString(KEY_ERROR, reason)
    }
    val message = Message.obtain(null, MSG_STATUS).apply { this.data = data }
    try {
      client?.send(message)
    } catch (_: RemoteException) {
    }
  }

  private fun stopTunnel() {
    val wasRunning = running.getAndSet(false)
    stopWatchingNetwork()
    val process = connector
    connector = null
    if (process != null) {
      process.destroy()
      Thread {
        try {
          if (!process.waitFor(5, java.util.concurrent.TimeUnit.SECONDS)) {
            process.destroyForcibly()
          }
        } catch (_: InterruptedException) {
          process.destroyForcibly()
        }
      }.start()
    }
    supervisor?.interrupt()
    supervisor = null
    token = null
    if (wasRunning) Log.i(TAG, "tunnel dihentikan")
  }

  /**
   * A connector that dialed the old default network can stay stuck after a
   * WiFi/data handover. Restart it so it rebinds its sockets and picks up the
   * new DNS servers.
   */
  private fun watchNetwork() {
    if (networkCallback != null) return
    val manager = getSystemService(ConnectivityManager::class.java) ?: return
    lastNetwork = manager.activeNetwork
    val callback = object : ConnectivityManager.NetworkCallback() {
      override fun onAvailable(network: Network) {
        val changed = synchronized(networkLock) {
          val previous = lastNetwork
          lastNetwork = network
          previous != network
        }
        if (changed) restartConnector("jaringan baru")
      }

      override fun onLost(network: Network) {
        synchronized(networkLock) {
          if (lastNetwork == network) lastNetwork = null
        }
      }
    }
    networkCallback = callback
    try {
      manager.registerDefaultNetworkCallback(callback)
    } catch (error: Throwable) {
      networkCallback = null
      Log.w(TAG, "gagal memantau jaringan: ${error.message}")
    }
  }

  private fun stopWatchingNetwork() {
    val callback = networkCallback ?: return
    networkCallback = null
    try {
      getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(callback)
    } catch (_: Throwable) {
    }
  }

  private fun restartConnector(reason: String) {
    val process = connector ?: return
    connector = null
    deliberateRestart.set(true)
    Log.i(TAG, "merestart cloudflared: $reason")
    process.destroy()
    Thread {
      try {
        if (!process.waitFor(5, java.util.concurrent.TimeUnit.SECONDS)) {
          process.destroyForcibly()
        }
      } catch (_: InterruptedException) {
        process.destroyForcibly()
      }
    }.start()
  }

  private fun supervise() {
    var failures = 0
    while (running.get()) {
      var intentional = false
      try {
        val exit = runConnector()
        if (!running.get()) break
        intentional = deliberateRestart.getAndSet(false)
        failures = if (intentional || exit == 0) 0 else failures + 1
        if (exit == 0) {
          Log.i(TAG, "cloudflared berhenti (kode 0)")
        } else {
          Log.w(TAG, "cloudflared berhenti dengan kode $exit")
        }
      } catch (interrupted: InterruptedException) {
        break
      } catch (error: Throwable) {
        deliberateRestart.set(false)
        failures += 1
        Log.e(TAG, "cloudflared gagal dijalankan: ${error.message}")
      }
      if (!running.get()) break
      // Back off after repeated failures so a broken binary or a revoked
      // token does not spin the CPU.
      val delay = when {
        intentional -> 1_000L
        failures <= 1 -> 5_000L
        failures <= 3 -> 15_000L
        else -> 60_000L
      }
      try {
        Thread.sleep(delay)
      } catch (interrupted: InterruptedException) {
        break
      }
    }
    if (running.compareAndSet(true, false)) {
      stopWatchingNetwork()
      replyStatus()
    }
  }

  private fun runConnector(): Int {
    val binary = File(applicationInfo.nativeLibraryDir, "libcloudflared.so")
    if (!binary.isFile) {
      throw IllegalStateException("libcloudflared.so tidak ada di ${binary.parent}")
    }
    if (!binary.canExecute()) {
      binary.setExecutable(true, false)
    }

    val secret = token ?: return -1
    val caFile = writeCaBundle()
    if (!waitForCore()) {
      if (!running.get()) return -1
      replyError("inti Rust belum siap di 127.0.0.1:$corePort")
      stopTunnel()
      return -1
    }

    // Android can kill this process during an update or uninstall without
    // calling onDestroy(). Run cloudflared behind a tiny shell watchdog so the
    // connector cannot survive as an orphan and keep the tunnel online.
    val watchdog = try {
      writeWatchdog()
    } catch (error: Throwable) {
      Log.w(TAG, "gagal menulis pengawas cloudflared: ${error.message}")
      null
    }
    val command = if (watchdog != null) {
      mutableListOf(
        "/system/bin/sh",
        watchdog.absolutePath,
        android.os.Process.myPid().toString(),
        binary.absolutePath,
      )
    } else {
      mutableListOf(binary.absolutePath)
    }
    command += listOf(
      "tunnel",
      "--no-autoupdate",
      "--no-prechecks",
      "--loglevel",
      "info",
      "--metrics",
      "127.0.0.1:0",
    )
    // Android has no /etc/resolv.conf, so cloudflared's static Go resolver
    // falls back to [::1]:53 and cannot resolve the edge SRV record. Resolve
    // the edge through Android's working resolver and pass static addresses.
    val edges = edgeAddrs()
    for (edge in edges) {
      command += "--edge"
      command += edge
    }
    command += "run"
    // A token-only connector has no local ingress. Point it at the reader's
    // loopback core so Cloudflare does not answer 503 for every request.
    command += "--url"
    command += "http://127.0.0.1:$corePort"
    val resolvers = dnsResolvers()
    // The CLI flag accepts multiple inputs by repetition, not a comma-joined
    // list. Joining them makes cloudflared parse the whole list as one address.
    for (resolver in resolvers) {
      command += "--dns-resolver-addrs"
      command += resolver
    }

    Log.i(
      TAG,
      "menjalankan cloudflared, edge=${edges.size} (${edges.joinToString(",")}), " +
        "resolver=${resolvers.joinToString(",")}",
    )
    val builder = ProcessBuilder(command)
    builder.redirectErrorStream(true)
    builder.environment().apply {
      put("HOME", filesDir.absolutePath)
      put("TMPDIR", cacheDir.absolutePath)
      put("TMP", cacheDir.absolutePath)
      put("SSL_CERT_FILE", caFile.absolutePath)
      put("SSL_CERT_DIR", "/system/etc/security/cacerts")
      // The bundled binary is static, but keeping the pure Go resolver makes
      // the behaviour the same on every OEM image.
      put("GODEBUG", "netdns=go")
      // TCP/443 is friendlier to carrier NAT and CGNAT than QUIC on 7844.
      put("TUNNEL_TRANSPORT_PROTOCOL", "http2")
      put("TUNNEL_TOKEN", secret)
    }

    if (!running.get()) return -1
    val process = builder.start()
    connector = process
    replyStatus()
    try {
      process.inputStream.bufferedReader().useLines { lines ->
        for (line in lines) {
          // cloudflared normally never prints the token, but redact it anyway
          // so a future verbose mode cannot leak it into logcat.
          Log.i(TAG, line.replace(secret, "***"))
        }
      }
      return process.waitFor()
    } finally {
      if (connector === process) connector = null
      process.destroy()
    }
  }

  private fun waitForCore(): Boolean {
    // The reader's Rust core only starts from the Tauri activity. Wait for the
    // tunnel listener instead of registering a connector that would only
    // return 502.
    val deadline = System.currentTimeMillis() + CORE_WAIT_MS
    while (running.get() && System.currentTimeMillis() < deadline) {
      try {
        Socket().use { socket ->
          socket.connect(InetSocketAddress("127.0.0.1", corePort), 500)
          return true
        }
      } catch (_: Throwable) {
        try {
          Thread.sleep(2_000L)
        } catch (interrupted: InterruptedException) {
          return false
        }
      }
    }
    return false
  }

  /**
   * Copies the watchdog next to the app data so `/system/bin/sh` can read it.
   * The script receives this process' PID and cloudflared's path, then kills
   * the connector as soon as either side disappears.
   */
  private fun writeWatchdog(): File {
    val target = File(filesDir, "node-watchdog.sh")
    resources.openRawResource(R.raw.node_watchdog).use { input ->
      target.outputStream().use { output -> input.copyTo(output) }
    }
    return target
  }

  /**
   * Go's certificate loader does not know where Android keeps system roots.
   * Merge them into one PEM file and point SSL_CERT_FILE at it.
   */
  private fun writeCaBundle(): File {
    val target = File(filesDir, "cacerts.pem")
    val roots = listOf(
      File("/system/etc/security/cacerts"),
      File("/apex/com.android.conscrypt/cacerts"),
    )
    val bundle = StringBuilder()
    for (root in roots) {
      val files = root.listFiles() ?: continue
      for (cert in files.sortedBy { it.name }) {
        if (!cert.isFile) continue
        try {
          bundle.append(cert.readText()).append('\n')
        } catch (error: Throwable) {
          Log.w(TAG, "gagal membaca ${cert.absolutePath}: ${error.message}")
        }
      }
    }
    if (bundle.isEmpty()) {
      Log.w(TAG, "tidak ada sertifikat sistem yang terbaca")
    }
    target.writeText(bundle.toString())
    return target
  }

  private fun dnsResolvers(): List<String> {
    val resolvers = LinkedHashSet<String>()
    try {
      val manager = getSystemService(ConnectivityManager::class.java)
      val dns = manager?.getLinkProperties(manager.activeNetwork)?.dnsServers.orEmpty()
      for (address in dns) {
        val formatted = formatResolver(address) ?: continue
        resolvers += formatted
      }
    } catch (error: Throwable) {
      Log.w(TAG, "gagal membaca DNS jaringan: ${error.message}")
    }
    // Carrier DNS sometimes refuses queries from apps; public resolvers are a
    // useful fallback. Keep both, cloudflared tries them in order.
    resolvers += "1.1.1.1:53"
    resolvers += "8.8.8.8:53"
    return resolvers.toList()
  }

  /**
   * cloudflared is a static Go binary, so it cannot use Android's netd
   * resolver and there is no /etc/resolv.conf to fall back on. Resolve the
   * edge hostnames with Android's resolver, then give cloudflared the IPs.
   */
  private fun edgeAddrs(): List<String> {
    val groups = EDGE_HOSTS.map { host -> resolveEdgeHost(host) }
    val v4 = roundRobin(groups.map { it.first }, MAX_EDGE_ADDRS / 2)
    val v6 = roundRobin(groups.map { it.second }, MAX_EDGE_ADDRS / 2)
    return if (activeNetworkHasIpv4()) v4 + v6 else v6 + v4
  }

  private fun resolveEdgeHost(host: String): Pair<List<String>, List<String>> {
    val v4 = mutableListOf<String>()
    val v6 = mutableListOf<String>()
    try {
      for (address in InetAddress.getAllByName(host)) {
        when (address) {
          is Inet4Address -> v4 += "${address.hostAddress}:$EDGE_PORT"
          is Inet6Address -> {
            if (!address.isLoopbackAddress && !address.isLinkLocalAddress) {
              v6 += "[${address.hostAddress}]:$EDGE_PORT"
            }
          }
        }
      }
    } catch (error: Throwable) {
      Log.w(TAG, "gagal resolve edge $host: ${error.message}")
    }
    return v4 to v6
  }

  private fun roundRobin(groups: List<List<String>>, limit: Int): List<String> {
    val result = mutableListOf<String>()
    var index = 0
    while (result.size < limit && groups.any { index < it.size }) {
      for (group in groups) {
        if (result.size >= limit) break
        if (index < group.size) result += group[index]
      }
      index++
    }
    return result
  }

  private fun activeNetworkHasIpv4(): Boolean = try {
    val manager = getSystemService(ConnectivityManager::class.java)
    val properties = manager?.let { it.getLinkProperties(it.activeNetwork) }
    properties == null || properties.linkAddresses.any { it.address is Inet4Address }
  } catch (_: Throwable) {
    true
  }

  private fun formatResolver(address: InetAddress): String? = when (address) {
    is Inet4Address -> if (address.isLoopbackAddress) null else "${address.hostAddress}:53"
    is Inet6Address ->
      if (address.isLoopbackAddress || address.isLinkLocalAddress) null
      else "[${address.hostAddress}]:53"
    else -> null
  }

  companion object {
    private const val TAG = "ToonAmoraNodeTunnel"
    private const val CORE_WAIT_MS = 5 * 60_000L
    private const val EDGE_PORT = 7844
    private const val MAX_EDGE_ADDRS = 8
    private const val DEFAULT_CORE_PORT = 8080
    private val EDGE_HOSTS =
      listOf("region1.v2.argotunnel.com", "region2.v2.argotunnel.com")

    // Keep these in sync with NodeProtocol.kt in the reader app. Binder
    // messages are plain integers so the helper has no shared module and no
    // dependency on the reader's classpath.
    private const val MSG_START = 1
    private const val MSG_STOP = 2
    private const val MSG_STATUS = 3
    private const val KEY_TOKEN = "token"
    private const val KEY_PORT = "port"
    private const val KEY_RUNNING = "running"
    private const val KEY_STATE = "state"
    private const val KEY_ERROR = "error"
    private const val STATE_STARTING = "starting"
    private const val STATE_RUNNING = "running"
    private const val STATE_STOPPED = "stopped"
    private const val STATE_ERROR = "error"
  }
}

package com.toonamora.reader

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

/**
 * Reads the public `node-data` manifest. The reader app uses it to install and
 * update the separate `com.toonamora.reader.node` helper for this device ABI.
 */
internal object NodeManifest {
  private const val ORIGIN =
    "https://github.com/uznbt/toonamora/releases/download/node-data"
  private const val CACHE_TTL_MS = 60 * 60 * 1000L
  private val lock = Any()
  private var cached: Pair<Long, String>? = null

  data class Asset(
    val abi: String,
    val file: String,
    val size: Long,
    val sha256: String,
    val versionCode: Long,
    val versionName: String,
  ) {
    val url: String get() = "$ORIGIN/$file"
    val digest: String get() = if (sha256.startsWith("sha256:")) sha256 else "sha256:$sha256"
  }

  fun support(context: Context): JSONObject = try {
    val asset = assetForDevice(context)
    JSONObject()
      .put("ok", true)
      .put("install", true)
      .put("installed", installed(context))
      .put("helperVersion", installedVersion(context))
      .put("url", asset.url)
      .put("size", asset.size)
      .put("digest", asset.digest)
      .put("versionName", asset.versionName)
      .put("versionCode", asset.versionCode)
  } catch (error: Throwable) {
    JSONObject().put("ok", false).put("error", reason(error))
  }

  fun update(context: Context): JSONObject = try {
    val asset = assetForDevice(context)
    val current = helperInfo(context)
    val currentCode = current?.let(::versionCode) ?: 0L
    JSONObject()
      .put("ok", true)
      .put("current", current?.versionName ?: "")
      .put("version", asset.versionName)
      .put("update_available", asset.versionCode > currentCode)
      .put("asset", JSONObject()
        .put("name", asset.file)
        .put("url", asset.url)
        .put("size", asset.size)
        .put("digest", asset.digest))
  } catch (error: Throwable) {
    JSONObject().put("ok", false).put("error", reason(error))
  }

  /** True only when the helper is installed and signed by the same key. */
  fun installed(context: Context): Boolean = helperInfo(context) != null

  fun installedVersion(context: Context): String =
    helperInfo(context)?.versionName ?: ""

  private fun helperInfo(context: Context): PackageInfo? {
    val manager = context.packageManager
    val info = try {
      manager.getPackageInfo(NodeProtocol.HELPER_PACKAGE, 0)
    } catch (_: PackageManager.NameNotFoundException) {
      return null
    } catch (_: Throwable) {
      return null
    }
    val match = try {
      manager.checkSignatures(context.packageName, NodeProtocol.HELPER_PACKAGE)
    } catch (_: Throwable) {
      PackageManager.SIGNATURE_UNKNOWN_PACKAGE
    }
    return info.takeIf { match == PackageManager.SIGNATURE_MATCH }
  }

  private fun assetForDevice(context: Context): Asset {
    val manifest = read(context)
    val android = manifest.optJSONObject("android")
      ?: throw IOException("manifest node tidak memuat APK Android")
    val abis = Build.SUPPORTED_ABIS.toList()
    val selected = abis.firstNotNullOfOrNull { abi -> android.optJSONObject(abi)?.let { abi to it } }
      ?: throw IOException("perangkat ${abis.firstOrNull() ?: "ini"} belum didukung")
    val (abi, value) = selected
    val file = value.optString("file")
    if (file.isBlank()) throw IOException("nama APK node kosong")
    return Asset(
      abi = abi,
      file = file,
      size = value.optLong("size", 0L),
      sha256 = value.optString("sha256", ""),
      versionCode = value.optLong("versionCode", 0L),
      versionName = value.optString("versionName", ""),
    )
  }

  private fun versionCode(info: PackageInfo): Long =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      info.longVersionCode
    } else {
      @Suppress("DEPRECATION")
      info.versionCode.toLong()
    }

  private fun read(context: Context): JSONObject {
    synchronized(lock) {
      cached?.let { (at, text) ->
        if (System.currentTimeMillis() - at < CACHE_TTL_MS) return JSONObject(text)
      }
    }
    val file = cacheFile(context)
    val cachedText = try {
      if (file.isFile) file.readText(Charsets.UTF_8) else null
    } catch (_: Throwable) {
      null
    }

    val text = try {
      download()
    } catch (error: Throwable) {
      cachedText ?: throw error
    }
    parse(text)
    synchronized(lock) { cached = System.currentTimeMillis() to text }
    try {
      file.writeText(text, Charsets.UTF_8)
    } catch (_: Throwable) {
    }
    return JSONObject(text)
  }

  /**
   * The manifest names APK files whose bytes are replaced in place on every
   * node-data release. Keying the cache by reader version prevents an update
   * from trusting a cached size/digest that belongs to the previous helper.
   */
  private fun cacheFile(context: Context): File {
    val version = try {
      context.packageManager.getPackageInfo(context.packageName, 0).versionName
    } catch (_: Throwable) {
      null
    }?.takeIf { it.isNotBlank() } ?: "unknown"
    return File(context.filesDir, "node-manifest-$version.json")
  }

  private fun parse(text: String): JSONObject {
    val manifest = try {
      JSONObject(text)
    } catch (_: Exception) {
      throw IOException("manifest node rusak")
    }
    if (manifest.optInt("version", 0) < 1) {
      throw IOException("format manifest node tidak didukung")
    }
    return manifest
  }

  private fun download(): String {
    val connection = (URL("$ORIGIN/node-manifest.json").openConnection() as HttpURLConnection).apply {
      connectTimeout = 15_000
      readTimeout = 30_000
      instanceFollowRedirects = true
      useCaches = false
      setRequestProperty("Accept", "application/json")
      setRequestProperty("User-Agent", "ToonAmora-Android")
    }
    try {
      val code = connection.responseCode
      if (code !in 200..299) throw IOException("HTTP $code")
      val text = connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
      if (text.isEmpty() || text.length > 1_000_000) throw IOException("ukuran manifest tidak wajar")
      return text
    } finally {
      connection.disconnect()
    }
  }

  private fun reason(error: Throwable): String =
    error.message?.takeIf { it.isNotBlank() } ?: error::class.java.simpleName
}

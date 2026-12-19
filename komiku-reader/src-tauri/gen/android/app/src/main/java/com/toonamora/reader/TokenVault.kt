package com.toonamora.reader

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.Mac
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Rebuilds the Cloudflare Tunnel token from the passphrase-sealed vault
 * produced by .github/scripts/embed-tunnel-token.mjs.
 *
 * The vault is not bundled in any APK. It is downloaded from the public
 * `node-data` release only when the user submits `kunci <passphrase>`, then
 * cached as encrypted JSON. The AES key is derived from the passphrase at
 * runtime, so neither the APK nor the cache alone can recover the token.
 *
 * After a successful unlock the token is also sealed with a hardware-backed
 * Android Keystore key. That lets the app restore the tunnel after a restart or
 * an app update without asking for the passphrase again. [lock] removes both
 * the in-memory copy and the Keystore-sealed copy.
 */
internal object TokenVault {
  private const val VAULT_URL =
    "https://github.com/uznbt/toonamora/releases/download/node-data/vault.json"
  private const val NODE_DIR = "node"
  private const val VAULT_FILE = "vault.json"
  private const val PREFS = "toonamora_tunnel"
  private const val PREF_TOKEN = "token"
  private const val KEY_ALIAS = "toonamora_tunnel_token"
  private const val MAX_VAULT_BYTES = 1_000_000
  private val lock = Any()

  @Volatile
  private var token: ByteArray? = null

  fun isUnlocked(): Boolean = synchronized(lock) { token != null }

  /** Restores the Keystore-sealed token after a process restart or update. */
  fun restore(context: Context) {
    synchronized(lock) { if (token != null) return }
    val decoded = try {
      readPersisted(context)
    } catch (_: Throwable) {
      null
    } ?: return
    synchronized(lock) {
      if (token == null) {
        token = decoded
      } else {
        decoded.fill(0)
      }
    }
  }

  /**
   * Downloads the vault if possible, derives the key from [passphrase], and
   * decrypts the token into memory. Returns null on success or a short,
   * user-facing error.
   *
   * A fresh copy is tried first so token rotation in `node-data` is picked up;
   * the encrypted cache keeps unlock working offline.
   */
  fun unlock(context: Context, passphrase: String): String? {
    if (passphrase.isEmpty()) return "kunci kosong"

    val cached = readCached(context)
    var downloadError: Throwable? = null
    val fresh = try {
      downloadVault(context)
    } catch (error: Throwable) {
      downloadError = error
      null
    }
    val vault = fresh ?: cached
      ?: return "vault belum bisa diunduh: ${reason(downloadError ?: IOException("tidak ada salinan"))}"

    val error = decryptAndStore(vault, passphrase)
    if (error == null) {
      persistQuietly(context)
      return null
    }

    // A broken fresh download should not lock out a working cached vault.
    if (fresh != null && cached != null && fresh != cached) {
      if (decryptAndStore(cached, passphrase) == null) {
        persistQuietly(context)
        return null
      }
    }
    return error
  }

  /** Returns the token for cloudflared; throws when the vault is locked. */
  fun environmentValue(context: Context): String {
    restore(context)
    val current = synchronized(lock) { token }
      ?: throw IllegalStateException("tunnel terkunci; masukkan kunci lewat pencarian")
    return String(current, Charsets.UTF_8)
  }

  fun lock(context: Context) {
    clearPersisted(context)
    synchronized(lock) {
      token?.fill(0)
      token = null
    }
  }

  private fun decryptAndStore(vaultText: String, passphrase: String): String? {
    val decoded = try {
      decryptToken(vaultText, passphrase)
    } catch (error: Throwable) {
      return error.message ?: "kunci salah"
    }
    synchronized(lock) {
      token?.fill(0)
      token = decoded
    }
    return null
  }

  private fun decryptToken(vaultText: String, passphrase: String): ByteArray {
    val vault = try {
      JSONObject(vaultText)
    } catch (_: Exception) {
      throw IllegalStateException("vault rusak")
    }
    if (vault.optString("kdf") != "pbkdf2-sha256") {
      throw IllegalStateException("format vault tidak didukung")
    }
    val iterations = vault.optInt("iterations", 0)
    if (iterations !in 100_000..5_000_000) throw IllegalStateException("vault rusak")

    val salt = try {
      Base64.decode(vault.getString("salt"), Base64.DEFAULT)
    } catch (_: Exception) {
      throw IllegalStateException("vault rusak")
    }
    val nonce = try {
      Base64.decode(vault.getString("nonce"), Base64.DEFAULT)
    } catch (_: Exception) {
      throw IllegalStateException("vault rusak")
    }
    val chunks = vault.optJSONArray("chunks") ?: throw IllegalStateException("vault rusak")
    if (salt.size < 8 || nonce.size != 12 || chunks.length() > 64) {
      throw IllegalStateException("vault rusak")
    }
    val sealed = ByteArrayOutputStream()
    for (index in 0 until chunks.length()) {
      val part = try {
        Base64.decode(chunks.getString(index), Base64.DEFAULT)
      } catch (_: Exception) {
        throw IllegalStateException("vault rusak")
      }
      sealed.write(part)
    }

    val secret = passphrase.toByteArray(Charsets.UTF_8)
    val key = pbkdf2Sha256(secret, salt, iterations, 32)
    try {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      cipher.init(
        Cipher.DECRYPT_MODE,
        SecretKeySpec(key, "AES"),
        GCMParameterSpec(128, nonce),
      )
      return cipher.doFinal(sealed.toByteArray())
    } catch (_: GeneralSecurityException) {
      throw IllegalStateException("kunci salah")
    } finally {
      secret.fill(0)
      key.fill(0)
    }
  }

  private fun readCached(context: Context): String? {
    return try {
      val file = File(File(context.filesDir, NODE_DIR), VAULT_FILE)
      if (!file.isFile || file.length() <= 0L || file.length() > MAX_VAULT_BYTES) return null
      file.readText(Charsets.UTF_8)
    } catch (_: Throwable) {
      null
    }
  }

  private fun downloadVault(context: Context): String {
    val dir = File(context.filesDir, NODE_DIR)
    if (!dir.isDirectory && !dir.mkdirs()) throw IOException("folder data tidak bisa dibuat")
    val connection = (URL(VAULT_URL).openConnection() as HttpURLConnection).apply {
      connectTimeout = 15_000
      readTimeout = 30_000
      instanceFollowRedirects = true
      useCaches = false
      setRequestProperty("Accept", "application/octet-stream")
      setRequestProperty("User-Agent", "ToonAmora-Android")
    }
    try {
      val code = connection.responseCode
      if (code !in 200..299) throw IOException("HTTP $code")
      val bytes = connection.inputStream.use { it.readBytes() }
      if (bytes.isEmpty() || bytes.size > MAX_VAULT_BYTES) {
        throw IOException("ukuran vault tidak wajar")
      }
      val text = String(bytes, Charsets.UTF_8)
      // Parse before saving so a captive portal or error page never replaces
      // a working cache.
      JSONObject(text)
      val target = File(dir, VAULT_FILE)
      val temp = File(dir, "$VAULT_FILE.tmp")
      temp.writeBytes(bytes)
      if (!temp.renameTo(target)) {
        temp.copyTo(target, overwrite = true)
        temp.delete()
      }
      return text
    } finally {
      connection.disconnect()
    }
  }

  private fun reason(error: Throwable): String =
    error.message?.takeIf { it.isNotBlank() } ?: error::class.java.simpleName

  private fun persistQuietly(context: Context) {
    val current = synchronized(lock) { token } ?: return
    try {
      persist(context, current)
    } catch (_: Throwable) {
      // A device without a usable Keystore still works for this process; it
      // just asks for the passphrase again after a restart.
    }
  }

  private fun readPersisted(context: Context): ByteArray? {
    val encoded = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      .getString(PREF_TOKEN, null) ?: return null
    val payload = try {
      Base64.decode(encoded, Base64.NO_WRAP)
    } catch (_: IllegalArgumentException) {
      clearPersisted(context)
      return null
    }
    if (payload.size < 1 + 12 + 16) {
      clearPersisted(context)
      return null
    }
    val ivSize = payload[0].toInt() and 0xFF
    if (ivSize !in 12..16 || payload.size <= 1 + ivSize + 16) {
      clearPersisted(context)
      return null
    }
    val iv = payload.copyOfRange(1, 1 + ivSize)
    val sealed = payload.copyOfRange(1 + ivSize, payload.size)
    return try {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      cipher.init(Cipher.DECRYPT_MODE, keystoreKey(), GCMParameterSpec(128, iv))
      cipher.doFinal(sealed)
    } catch (_: Throwable) {
      // Key invalidated (data cleared/restored) or ciphertext corrupt.
      clearPersisted(context)
      null
    }
  }

  private fun persist(context: Context, decoded: ByteArray) {
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.ENCRYPT_MODE, keystoreKey())
    val iv = cipher.iv
    val sealed = cipher.doFinal(decoded)
    val payload = ByteArray(1 + iv.size + sealed.size)
    payload[0] = iv.size.toByte()
    System.arraycopy(iv, 0, payload, 1, iv.size)
    System.arraycopy(sealed, 0, payload, 1 + iv.size, sealed.size)
    context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      .edit()
      .putString(PREF_TOKEN, Base64.encodeToString(payload, Base64.NO_WRAP))
      .commit()
  }

  private fun clearPersisted(context: Context) {
    context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      .edit()
      .remove(PREF_TOKEN)
      .apply()
  }

  @Synchronized
  private fun keystoreKey(): SecretKey {
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (store.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let {
      return it.secretKey
    }
    val generator = KeyGenerator.getInstance(
      KeyProperties.KEY_ALGORITHM_AES,
      "AndroidKeyStore",
    )
    generator.init(
      KeyGenParameterSpec.Builder(
        KEY_ALIAS,
        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
      )
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build(),
    )
    return generator.generateKey()
  }

  /**
   * PBKDF2-HMAC-SHA256 implemented with Mac so it also works on API 24-25,
   * where SecretKeyFactory does not expose the SHA-256 variant.
   */
  private fun pbkdf2Sha256(
    password: ByteArray,
    salt: ByteArray,
    iterations: Int,
    length: Int,
  ): ByteArray {
    val mac = Mac.getInstance("HmacSHA256")
    mac.init(SecretKeySpec(password, "HmacSHA256"))
    val hashLength = mac.macLength
    val blocks = (length + hashLength - 1) / hashLength
    val output = ByteArray(blocks * hashLength)
    val input = ByteArray(salt.size + 4)
    System.arraycopy(salt, 0, input, 0, salt.size)

    for (block in 1..blocks) {
      input[salt.size] = (block ushr 24).toByte()
      input[salt.size + 1] = (block ushr 16).toByte()
      input[salt.size + 2] = (block ushr 8).toByte()
      input[salt.size + 3] = block.toByte()

      var current = mac.doFinal(input)
      val accumulated = current.copyOf()
      for (round in 2..iterations) {
        current = mac.doFinal(current)
        for (index in accumulated.indices) {
          accumulated[index] = (accumulated[index].toInt() xor current[index].toInt()).toByte()
        }
      }
      System.arraycopy(accumulated, 0, output, (block - 1) * hashLength, hashLength)
      current.fill(0)
      accumulated.fill(0)
    }
    input.fill(0)
    return output.copyOf(length)
  }
}

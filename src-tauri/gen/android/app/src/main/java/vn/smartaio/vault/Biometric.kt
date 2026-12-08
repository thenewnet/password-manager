package vn.smartaio.vault

import android.app.Activity
import android.app.Application
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Mở kho bằng vân tay hoặc khuôn mặt.
 *
 * Khoá kho được mã hoá bằng một khoá nằm trong Android Keystore; phần cứng chỉ cho dùng khoá đó
 * ngay sau khi nhận đúng sinh trắc học, nên chép file ra ngoài cũng không mở được.
 */
object Biometric {
  private const val ALIAS = "vault-unlock"
  private const val IV_BYTES = 12

  private fun file(context: Context) = File(context.noBackupFilesDir, "biometric.bin")

  fun isAvailable(context: Context) =
    Build.VERSION.SDK_INT >= 30 &&
      context.getSystemService(BiometricManager::class.java)
        .canAuthenticate(BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS

  fun isEnabled(context: Context) = file(context).exists() && isAvailable(context)

  fun disable(context: Context) {
    file(context).delete()
    runCatching { keyStore().deleteEntry(ALIAS) }
  }

  /** Cất khoá của kho đang mở. */
  fun enable(activity: Activity, done: (String?) -> Unit) {
    if (!isAvailable(activity)) return done("Hãy thêm vân tay hoặc khuôn mặt trong Cài đặt của máy trước.")
    try {
      disable(activity)
      val cipher = cipher().apply { init(Cipher.ENCRYPT_MODE, createKey()) }
      prompt(activity, "Bật mở khoá bằng sinh trắc học", cipher, { done(it) }) { ready ->
        val token = Native.ask("export_token").getString("token")
        file(activity).writeBytes(ready.iv + ready.doFinal(token.toByteArray()))
        done(null)
      }
    } catch (e: GeneralSecurityException) {
      done("Máy này không tạo được khoá bảo mật.")
    }
  }

  /** `done(null)` khi kho đã mở, ngược lại là lý do. */
  fun unlock(activity: Activity, done: (String?) -> Unit) {
    val changed = "Vân tay trên máy hoặc mật khẩu chính đã thay đổi. Hãy nhập mật khẩu chính rồi bật lại."
    try {
      val saved = file(activity).readBytes()
      val key = keyStore().getKey(ALIAS, null) as SecretKey? ?: throw GeneralSecurityException()
      val cipher = cipher().apply {
        init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, saved, 0, IV_BYTES))
      }
      prompt(activity, "Mở khoá Smart Vault", cipher, { done(it) }) { ready ->
        val token = String(ready.doFinal(saved, IV_BYTES, saved.size - IV_BYTES))
        try {
          Native.ask("unlock_token", "token" to token)
          done(null)
        } catch (e: Native.Failure) {
          if (e.code != "wrong_password") return@prompt done(e.message)
          disable(activity)
          done(changed)
        }
      }
    } catch (e: GeneralSecurityException) {
      // Android huỷ khoá khi có thêm vân tay mới.
      disable(activity)
      done(changed)
    } catch (e: java.io.IOException) {
      done("Chưa bật mở khoá bằng sinh trắc học.")
    }
  }

  private fun keyStore() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  private fun cipher() = Cipher.getInstance("AES/GCM/NoPadding")

  private fun createKey(): SecretKey {
    val spec = KeyGenParameterSpec.Builder(
      ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
    )
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .setUserAuthenticationRequired(true)
      .setInvalidatedByBiometricEnrollment(true)
    if (Build.VERSION.SDK_INT >= 30) {
      spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
    }
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
      .apply { init(spec.build()) }
      .generateKey()
  }

  private fun prompt(
    activity: Activity,
    title: String,
    cipher: Cipher,
    failed: (String) -> Unit,
    ready: (Cipher) -> Unit,
  ) {
    if (Build.VERSION.SDK_INT < 30) return failed("Cần Android 11 trở lên.")
    val main = activity.mainExecutor
    val cancel = CancellationSignal()
    // Rời màn hình thì huỷ, không để hộp hỏi vân tay đè lên ứng dụng khác.
    val watcher = object : Application.ActivityLifecycleCallbacks {
      override fun onActivityStopped(activity: Activity) = cancel.cancel()
      override fun onActivityCreated(activity: Activity, state: Bundle?) = Unit
      override fun onActivityStarted(activity: Activity) = Unit
      override fun onActivityResumed(activity: Activity) = Unit
      override fun onActivityPaused(activity: Activity) = Unit
      override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
      override fun onActivityDestroyed(activity: Activity) = Unit
    }
    activity.registerActivityLifecycleCallbacks(watcher)
    val finished = { activity.unregisterActivityLifecycleCallbacks(watcher) }
    BiometricPrompt.Builder(activity)
      .setTitle(title)
      .setAllowedAuthenticators(BIOMETRIC_STRONG)
      .setConfirmationRequired(false)
      .setNegativeButton("Dùng mật khẩu chính", main) { _, _ ->
        finished()
        failed("")
      }
      .build()
      .authenticate(
        BiometricPrompt.CryptoObject(cipher), cancel, main,
        object : BiometricPrompt.AuthenticationCallback() {
          override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
            finished()
            try {
              ready(result.cryptoObject!!.cipher!!)
            } catch (e: Exception) {
              failed(e.message ?: "Không mở được khoá bảo mật.")
            }
          }

          override fun onAuthenticationError(code: Int, message: CharSequence) {
            finished()
            val cancelled = code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED ||
              code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
            failed(if (cancelled) "" else message.toString())
          }
        },
      )
  }
}

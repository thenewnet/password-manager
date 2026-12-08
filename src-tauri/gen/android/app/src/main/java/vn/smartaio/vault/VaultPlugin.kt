package vn.smartaio.vault

import android.app.Activity
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.os.PersistableBundle
import android.provider.OpenableColumns
import android.provider.Settings
import android.view.autofill.AutofillManager
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/** Những việc giao diện cần mà chỉ Android làm được. Chỉ Rust gọi, trang web bên trong không gọi thẳng. */
@TauriPlugin
class VaultPlugin(private val activity: Activity) : Plugin(activity) {

  // ---------- Vân tay, tự điền ----------

  @Command
  fun info(invoke: Invoke) {
    val autofill = activity.getSystemService(AutofillManager::class.java)
    invoke.resolve(
      JSObject()
        .put("biometricAvailable", Biometric.isAvailable(activity))
        .put("biometricEnabled", Biometric.isEnabled(activity))
        .put("autofillEnabled", autofill?.hasEnabledAutofillServices() == true),
    )
  }

  private fun finish(invoke: Invoke, problem: String?) =
    if (problem == null) invoke.resolve() else invoke.reject(problem)

  @Command
  fun setBiometric(invoke: Invoke) {
    if (invoke.getArgs().getBoolean("on")) {
      Biometric.enable(activity) { finish(invoke, it) }
    } else {
      Biometric.disable(activity)
      invoke.resolve()
    }
  }

  @Command
  fun unlockBiometric(invoke: Invoke) = Biometric.unlock(activity) { finish(invoke, it) }

  @Command
  fun openAutofillSettings(invoke: Invoke) {
    val intent = Intent(Settings.ACTION_REQUEST_SET_AUTOFILL_SERVICE, Uri.parse("package:${activity.packageName}"))
    startActivityForResult(invoke, intent, "autofillChosen")
  }

  @ActivityCallback
  fun autofillChosen(invoke: Invoke, @Suppress("UNUSED_PARAMETER") result: ActivityResult) = invoke.resolve()

  // ---------- Clipboard ----------

  private val clipboard get() = activity.getSystemService(ClipboardManager::class.java)

  @Command
  fun copy(invoke: Invoke) {
    val args = invoke.getArgs()
    val clip = ClipData.newPlainText("Smart Vault", args.getString("text"))
    if (args.getBoolean("sensitive")) {
      // Để Android 13 trở lên không hiện mật khẩu trong ô xem trước.
      clip.description.extras = PersistableBundle().apply {
        putBoolean(
          if (android.os.Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE
          else "android.content.extra.IS_SENSITIVE",
          true,
        )
      }
    }
    clipboard.setPrimaryClip(clip)
    invoke.resolve()
  }

  @Command
  fun clearClipboard(invoke: Invoke) {
    clipboard.clearPrimaryClip()
    invoke.resolve()
  }

  // ---------- File ----------

  @Command
  fun pickFiles(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
      .addCategory(Intent.CATEGORY_OPENABLE)
      .setType("*/*") // Android không biết kiểu của .agekey hay id_ed25519
      .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, invoke.getArgs().getBoolean("multiple"))
    startActivityForResult(invoke, intent, "filesPicked")
  }

  @ActivityCallback
  fun filesPicked(invoke: Invoke, result: ActivityResult) {
    val data = result.data.takeIf { result.resultCode == Activity.RESULT_OK }
    val clip = data?.clipData
    val uris = if (clip != null) List(clip.itemCount) { clip.getItemAt(it).uri } else listOfNotNull(data?.data)
    open(invoke, uris, "r")
  }

  @Command
  fun saveFile(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
      .addCategory(Intent.CATEGORY_OPENABLE)
      .setType("application/octet-stream")
      .putExtra(Intent.EXTRA_TITLE, invoke.getArgs().getString("name"))
    startActivityForResult(invoke, intent, "filePlaced")
  }

  @ActivityCallback
  fun filePlaced(invoke: Invoke, result: ActivityResult) =
    open(invoke, listOfNotNull(result.data?.data.takeIf { result.resultCode == Activity.RESULT_OK }), "wt")

  /** Trao fd cho Rust; từ đó Rust chịu trách nhiệm đóng. File trên mạng có thể mở chậm nên chạy nền. */
  private fun open(invoke: Invoke, uris: List<Uri>, mode: String) {
    Thread {
      val opened = uris.map { uri ->
        runCatching { nameOf(uri) to activity.contentResolver.openFileDescriptor(uri, mode)!! }
      }
      if (opened.any { it.isFailure }) {
        opened.forEach { it.getOrNull()?.second?.close() }
        invoke.reject("Không mở được file này.")
      } else {
        val files = JSArray()
        for (file in opened) {
          val (name, descriptor) = file.getOrThrow()
          files.put(JSObject().put("name", name).put("fd", descriptor.detachFd()))
        }
        invoke.resolve(JSObject().put("files", files))
      }
    }.start()
  }

  private fun nameOf(uri: Uri): String =
    activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
      if (it.moveToFirst()) it.getString(0) else null
    } ?: uri.lastPathSegment ?: "file"
}

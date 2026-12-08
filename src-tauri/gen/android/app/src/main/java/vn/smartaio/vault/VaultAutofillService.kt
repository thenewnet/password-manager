package vn.smartaio.vault

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.Dataset
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.SaveCallback
import android.service.autofill.SaveInfo
import android.service.autofill.SaveRequest
import android.util.Log
import android.view.autofill.AutofillId
import android.view.autofill.AutofillValue
import android.widget.RemoteViews
import org.json.JSONObject

/** Màn hình của hệ thống hỏi mã PIN của máy: không gợi ý và không bao giờ đề nghị lưu. */
private val SYSTEM = setOf("android", "com.android.settings", "com.android.systemui")

class VaultAutofillService : AutofillService() {
  override fun onCreate() {
    super.onCreate()
    Native.prepare(this)
  }

  override fun onFillRequest(request: FillRequest, cancel: CancellationSignal, callback: FillCallback) {
    val structure = request.fillContexts.last().structure
    val form = LoginForm.parse(structure)
    if (form == null || form.packageName == packageName || form.packageName in SYSTEM) return callback.onSuccess(null)
    val target = form.target(this) ?: return callback.onSuccess(null)
    val status = Native.ask("status")
    if (!status.getBoolean("exists")) return callback.onSuccess(null)
    val fields = Fields(form.username?.id, form.password?.id)
    callback.onSuccess(
      if (status.getBoolean("unlocked")) fields.response(this, target)
      else FillResponse.Builder()
        .setAuthentication(
          form.ids,
          UnlockActivity.intent(this, target, fields, forResponse = true).intentSender,
          row(this, "Mở khoá Smart Vault", "để điền mật khẩu"),
        )
        .apply { fields.saveInfo()?.let(::setSaveInfo) }
        .build(),
    )
  }

  override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) {
    val forms = request.fillContexts.mapNotNull { LoginForm.parse(it.structure) }
    val last = forms.lastOrNull { !it.password?.value.isNullOrEmpty() }
    val target = last?.target(this) ?: return callback.onFailure("Không đọc được tài khoản trên màn hình này.")
    // Đăng nhập nhiều bước: tên đăng nhập nằm ở màn hình trước.
    val username = forms.asReversed()
      .filter { it.packageName == last.packageName }
      .firstNotNullOfOrNull { it.username?.value?.takeIf(String::isNotEmpty) }
      .orEmpty()
    val password = last.password!!.value
    if (Native.ask("status").getBoolean("unlocked")) {
      try {
        Native.ask("save", "target" to target, "username" to username, "password" to password)
        callback.onSuccess()
      } catch (e: Native.Failure) {
        callback.onFailure(e.message)
      }
    } else {
      callback.onSuccess(UnlockActivity.saveIntent(this, target, username, password).intentSender)
    }
  }
}

/** Một dòng trong danh sách gợi ý. */
fun row(context: Context, title: String, note: String) =
  RemoteViews(context.packageName, R.layout.autofill_row).apply {
    setTextViewText(R.id.title, title)
    setTextViewText(R.id.note, note)
  }

class Fields(val username: AutofillId?, val password: AutofillId?) {
  fun dataset(context: Context, account: Account): Dataset {
    val view = row(context, account.username.ifEmpty { account.title }, account.title)
    val data = Dataset.Builder()
    username?.let { data.setValue(it, AutofillValue.forText(account.username), view) }
    password?.let { data.setValue(it, AutofillValue.forText(account.password), view) }
    return data.build()
  }

  fun saveInfo(): SaveInfo? {
    val password = password ?: return null
    val info = SaveInfo.Builder(
      SaveInfo.SAVE_DATA_TYPE_USERNAME or SaveInfo.SAVE_DATA_TYPE_PASSWORD, arrayOf(password),
    )
    username?.let { info.setOptionalIds(arrayOf(it)) }
    return info.setFlags(SaveInfo.FLAG_SAVE_ON_ALL_VIEWS_INVISIBLE).build()
  }

  /** Các tài khoản khớp, cộng một dòng để tự tìm. Kho phải đang mở. */
  fun response(context: Context, target: JSONObject, first: Account? = null): FillResponse {
    val found = first?.let(::listOf) ?: Account.list(Native.ask("find", "target" to target))
    // Kịch bản thử đọc dòng này; bản phát hành không ghi gì.
    if (BuildConfig.DEBUG) Log.i("VAULT", "target=$target found=${found.map { it.username }}")
    val response = FillResponse.Builder()
    for (account in found) response.addDataset(dataset(context, account))
    val view = row(context, "Tìm trong Smart Vault", "chọn tài khoản khác")
    val search = Dataset.Builder()
    listOfNotNull(username, password).forEach { search.setValue(it, null, view) }
    search.setAuthentication(UnlockActivity.intent(context, target, this, forResponse = false).intentSender)
    response.addDataset(search.build())
    saveInfo()?.let(response::setSaveInfo)
    return response.build()
  }

  fun writeTo(intent: Intent): Intent = intent.putExtra("username", username).putExtra("password", password)

  companion object {
    @Suppress("DEPRECATION")
    fun readFrom(intent: Intent) =
      Fields(intent.getParcelableExtra("username"), intent.getParcelableExtra("password"))
  }
}

private var nextRequest = 0

/** Hệ thống cần ghi thêm dữ liệu vào intent nên phải MUTABLE; intent luôn chỉ đích danh màn hình của ta. */
fun pending(context: Context, intent: Intent): PendingIntent {
  val mutable = if (android.os.Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
  return PendingIntent.getActivity(context, ++nextRequest, intent, PendingIntent.FLAG_CANCEL_CURRENT or mutable)
}

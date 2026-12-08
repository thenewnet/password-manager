package vn.smartaio.vault

import android.annotation.SuppressLint
import android.app.assist.AssistStructure
import android.app.assist.AssistStructure.ViewNode
import android.content.Context
import android.content.pm.PackageManager
import android.text.InputType
import android.util.Base64
import android.view.View
import android.view.autofill.AutofillId
import java.security.MessageDigest
import org.json.JSONObject

/** Trình duyệt được tin khi khai báo tên miền. Ứng dụng khác có thể khai bừa nên bỏ qua. */
private val BROWSERS = setOf(
  "com.android.chrome", "com.chrome.beta", "com.chrome.dev", "com.chrome.canary", "org.chromium.chrome",
  "com.microsoft.emmx", "com.microsoft.emmx.beta", "com.brave.browser", "com.brave.browser_beta",
  "org.mozilla.firefox", "org.mozilla.firefox_beta", "org.mozilla.fenix", "org.mozilla.focus",
  "com.sec.android.app.sbrowser", "com.opera.browser", "com.opera.mini.native", "com.vivaldi.browser",
  "com.duckduckgo.mobile.android", "com.coccoc.trinhduyet",
) + if (BuildConfig.DEBUG) setOf("vn.smartaio.vault.test") else emptySet()

private val USER_HINT = Regex("user|e-?mail|login|account|phone|mobile|tai.?khoan|dang.?nhap|dien.?thoai|sdt", RegexOption.IGNORE_CASE)
private val NOT_USER = Regex("search|tim.?kiem|otp|captcha|coupon", RegexOption.IGNORE_CASE)

/** Ô đăng nhập tìm được trên màn hình của ứng dụng khác. */
class LoginForm private constructor(
  val packageName: String,
  private val webOrigin: String?,
  val username: Field?,
  val password: Field?,
) {
  class Field(val id: AutofillId, val value: String)

  val ids get() = listOfNotNull(username?.id, password?.id).toTypedArray()

  /** Nơi đang điền, để Rust so với các mục đã lưu. `null` nếu không xác định được ứng dụng. */
  fun target(context: Context): JSONObject? {
    val packages = context.packageManager
    val link = "android://${certificate(packages, packageName) ?: return null}@$packageName"
    val label = runCatching {
      packages.getApplicationLabel(packages.getApplicationInfo(packageName, 0)).toString()
    }.getOrDefault("")
    return JSONObject()
      .put("url", webOrigin.takeIf { packageName in BROWSERS } ?: JSONObject.NULL)
      .put("link", link)
      .put("label", label)
  }

  companion object {
    private class Node(val id: AutofillId, val origin: String?, val value: String, val isPassword: Boolean, val isUser: Boolean, val focused: Boolean)

    fun parse(structure: AssistStructure): LoginForm? {
      val nodes = mutableListOf<Node>()
      for (i in 0 until structure.windowNodeCount) collect(structure.getWindowNodeAt(i).rootViewNode, null, nodes)
      // Trang có khung nhúng: chỉ lấy các ô cùng nguồn với ô đang chọn.
      val anchor = nodes.find { it.focused } ?: nodes.find { it.isPassword } ?: return null
      val same = nodes.filter { it.origin == anchor.origin }
      val passwordAt = same.indexOfFirst { it.isPassword }
      val password = same.getOrNull(passwordAt)
      val before = if (password == null) same else same.subList(0, passwordAt)
      val user = before.lastOrNull { it.isUser } ?: if (password != null) before.lastOrNull() else null
      if (password == null && user == null) return null
      return LoginForm(
        structure.activityComponent.packageName, anchor.origin,
        user?.let { Field(it.id, it.value) }, password?.let { Field(it.id, it.value) },
      )
    }

    private fun collect(node: ViewNode, parentOrigin: String?, out: MutableList<Node>) {
      val domain = node.webDomain?.takeIf { it.isNotEmpty() }
      val origin = if (domain != null) "${node.webScheme ?: "https"}://$domain" else parentOrigin
      read(node, origin)?.let(out::add)
      for (i in 0 until node.childCount) collect(node.getChildAt(i), origin, out)
    }

    private fun read(node: ViewNode, origin: String?): Node? {
      val id = node.autofillId ?: return null
      if (node.visibility != View.VISIBLE) return null
      val html = node.htmlInfo?.takeIf { it.tag.equals("input", true) }
        ?.attributes?.associate { it.first.lowercase() to (it.second ?: "") }
      // Trình duyệt không khai báo isEnabled cho ô trong trang, nên chỉ xét với ô gốc của Android.
      if (html == null && (!node.isEnabled || node.autofillType != View.AUTOFILL_TYPE_TEXT)) return null

      val type = html?.get("type")?.lowercase() ?: "text"
      val hints = (node.autofillHints.orEmpty().toList() + html?.get("autocomplete").orEmpty().split(' '))
        .map { it.lowercase() }
      val words = listOfNotNull(node.idEntry, node.hint, html?.get("name"), html?.get("id"), html?.get("placeholder")).joinToString(" ")
      val isPassword = if (html != null) type == "password" else isPasswordInput(node.inputType) || "password" in hints
      if (hints.any { "otp" in it || it == "one-time-code" }) return null
      if (!isPassword && (type !in setOf("text", "email", "tel") || NOT_USER.containsMatchIn(words))) return null
      if (html == null && !isPassword && node.inputType == 0 && hints.none { it.isNotEmpty() }) return null

      val isUser = !isPassword && (
        type == "email" || hints.any { it == "username" || "email" in it || it == "phone" } || USER_HINT.containsMatchIn(words)
      )
      val value = node.autofillValue?.takeIf { it.isText }?.textValue ?: node.text ?: ""
      return Node(id, origin, value.toString(), isPassword, isUser, node.isFocused)
    }

    private fun isPasswordInput(type: Int): Boolean {
      val variation = type and InputType.TYPE_MASK_VARIATION
      return when (type and InputType.TYPE_MASK_CLASS) {
        InputType.TYPE_CLASS_TEXT -> variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
          variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD ||
          variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
        else -> false
      }
    }

    @SuppressLint("PackageManagerGetSignatures")
    private fun certificate(packages: PackageManager, name: String): String? {
      val info = runCatching { packages.getPackageInfo(name, PackageManager.GET_SIGNING_CERTIFICATES) }.getOrNull()
      val signer = info?.signingInfo?.apkContentsSigners?.firstOrNull() ?: return null
      val hash = MessageDigest.getInstance("SHA-256").digest(signer.toByteArray())
      return Base64.encodeToString(hash, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)
    }
  }
}

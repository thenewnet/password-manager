package vn.smartaio.vault

import android.content.Context
import org.json.JSONObject

/** Cửa vào lõi Rust. Xem `src-tauri/src/platform/android.rs`. */
object Native {
  init {
    System.loadLibrary("smart_vault_lib")
  }

  @JvmStatic private external fun start(base: String)
  @JvmStatic private external fun call(request: String): String

  /** Gọi nhiều lần không sao; phải gọi trước mọi yêu cầu. */
  fun prepare(context: Context) = start(context.noBackupFilesDir.path)

  class Failure(val code: String, message: String) : Exception(message)

  fun ask(type: String, vararg args: Pair<String, Any?>): JSONObject {
    val request = JSONObject().put("type", type)
    for ((key, value) in args) request.put(key, value)
    val reply = JSONObject(call(request.toString()))
    if (reply.has("error")) throw Failure(reply.getString("error"), reply.optString("message"))
    return reply
  }
}

data class Account(val id: String, val title: String, val username: String, val password: String) {
  constructor(json: JSONObject) : this(
    json.getString("id"), json.getString("title"), json.getString("username"), json.optString("password"),
  )

  companion object {
    fun list(reply: JSONObject): List<Account> {
      val items = reply.getJSONArray("items")
      return List(items.length()) { Account(items.getJSONObject(it)) }
    }
  }
}

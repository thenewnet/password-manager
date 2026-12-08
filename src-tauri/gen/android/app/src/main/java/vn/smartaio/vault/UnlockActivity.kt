package vn.smartaio.vault

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.Editable
import android.text.TextWatcher
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.autofill.AutofillManager
import android.view.inputmethod.EditorInfo
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.ListView
import android.widget.TextView
import org.json.JSONObject

/** Màn hình nhỏ hiện lên khi tự điền: mở khoá kho, rồi chọn tài khoản nếu cần. */
class UnlockActivity : Activity() {
  private lateinit var target: JSONObject
  private lateinit var fields: Fields
  private val mode get() = intent.getStringExtra(MODE)

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    Native.prepare(this)
    if (!BuildConfig.DEBUG) {
      window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
    }
    setResult(RESULT_CANCELED)
    target = JSONObject(intent.getStringExtra(TARGET) ?: return finish())
    fields = Fields.readFrom(intent)
    if (Native.ask("status").getBoolean("unlocked")) return unlocked()
    showPassword()
    if (savedInstanceState == null && Biometric.isEnabled(this)) askBiometric()
  }

  private fun askBiometric() = Biometric.unlock(this) { problem ->
    if (problem == null) unlocked() else showProblem(problem)
  }

  private fun showProblem(text: String) {
    val view = findViewById<TextView>(R.id.problem) ?: return
    view.text = text
    view.visibility = if (text.isEmpty()) View.GONE else View.VISIBLE
  }

  private fun showPassword() {
    setContentView(R.layout.unlock)
    val password = findViewById<EditText>(R.id.password)
    val open = findViewById<Button>(R.id.open)
    // Không nhận chạm khi có cửa sổ khác phủ lên.
    open.filterTouchesWhenObscured = true
    open.setOnClickListener {
      open.isEnabled = false
      val text = password.text.toString()
      Thread {
        val problem = runCatching { Native.ask("unlock", "password" to text) }.exceptionOrNull()
        runOnUiThread {
          if (isDestroyed) return@runOnUiThread
          open.isEnabled = true
          if (problem == null) unlocked() else {
            password.selectAll()
            showProblem(problem.message.orEmpty())
          }
        }
      }.start()
    }
    password.setOnEditorActionListener { _, action, _ ->
      (action == EditorInfo.IME_ACTION_DONE).also { if (it) open.performClick() }
    }
  }

  private fun unlocked() {
    when (mode) {
      SAVE -> save()
      FILL_ONE -> showSearch()
      else -> if (Account.list(Native.ask("find", "target" to target)).isEmpty()) showSearch()
      else answer(fields.response(this, target))
    }
  }

  private fun save() {
    try {
      Native.ask(
        "save", "target" to target,
        "username" to intent.getStringExtra(USERNAME), "password" to intent.getStringExtra(PASSWORD),
      )
      finish()
    } catch (e: Native.Failure) {
      showProblem(e.message.orEmpty())
    }
  }

  private fun answer(result: android.os.Parcelable) {
    setResult(RESULT_OK, Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, result))
    finish()
  }

  private fun showSearch() {
    setContentView(R.layout.search)
    val inApp = target.isNull("url")
    findViewById<TextView>(R.id.heading).text =
      if (inApp) "Điền vào ${target.getString("label")}" else "Điền vào ${target.getString("url")}"
    // Trang web thì chỉ điền lần này; ứng dụng thì nhớ lại để lần sau tự gợi ý.
    findViewById<TextView>(R.id.explain).visibility = if (inApp) View.VISIBLE else View.GONE
    val list = findViewById<ListView>(R.id.list)
    val adapter = Accounts()
    list.adapter = adapter
    list.emptyView = findViewById(R.id.empty)
    list.filterTouchesWhenObscured = true
    list.setOnItemClickListener { _, _, position, _ ->
      try {
        val chosen = Account(
          Native.ask("fill", "id" to adapter.getItem(position).id, "target" to target, "remember" to inApp),
        )
        answer(if (mode == FILL_ONE) fields.dataset(this, chosen) else fields.response(this, target, chosen))
      } catch (e: Native.Failure) {
        finish()
      }
    }
    findViewById<EditText>(R.id.query).addTextChangedListener(object : TextWatcher {
      override fun afterTextChanged(text: Editable) = adapter.load(text.toString())
      override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
      override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
    })
    adapter.load("")
  }

  private inner class Accounts : BaseAdapter() {
    private var items = emptyList<Account>()

    fun load(query: String) {
      items = try {
        Account.list(Native.ask("search", "query" to query))
      } catch (e: Native.Failure) {
        emptyList()
      }
      notifyDataSetChanged()
    }

    override fun getCount() = items.size
    override fun getItem(position: Int) = items[position]
    override fun getItemId(position: Int) = position.toLong()
    override fun getView(position: Int, old: View?, parent: ViewGroup): View {
      val view = old ?: layoutInflater.inflate(R.layout.autofill_row, parent, false)
      view.findViewById<TextView>(R.id.title).text = items[position].title
      view.findViewById<TextView>(R.id.note).text = items[position].username
      return view
    }
  }

  companion object {
    private const val MODE = "mode"
    private const val TARGET = "target"
    private const val USERNAME = "save-username"
    private const val PASSWORD = "save-password"
    private const val SAVE = "save"
    private const val FILL_ONE = "one"
    private const val FILL_ALL = "all"

    private fun base(context: Context, target: JSONObject, mode: String) =
      Intent(context, UnlockActivity::class.java).putExtra(MODE, mode).putExtra(TARGET, target.toString())

    fun intent(context: Context, target: JSONObject, fields: Fields, forResponse: Boolean): PendingIntent =
      pending(context, fields.writeTo(base(context, target, if (forResponse) FILL_ALL else FILL_ONE)))

    fun saveIntent(context: Context, target: JSONObject, username: String, password: String): PendingIntent =
      pending(context, base(context, target, SAVE).putExtra(USERNAME, username).putExtra(PASSWORD, password))
  }
}

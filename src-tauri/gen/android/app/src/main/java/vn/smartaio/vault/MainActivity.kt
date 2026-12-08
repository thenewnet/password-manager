package vn.smartaio.vault

import android.os.Bundle
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    Native.prepare(this)
    enableEdgeToEdge()
    // Không cho chụp màn hình và không hiện nội dung trong danh sách ứng dụng gần đây.
    if (!BuildConfig.DEBUG) {
      window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
    }
    super.onCreate(savedInstanceState)
    findViewById<View>(android.R.id.content).avoidSystemBars()
  }
}

/** Chừa chỗ cho thanh trạng thái, thanh điều hướng và bàn phím. */
fun View.avoidSystemBars() {
  setOnApplyWindowInsetsListener { view, insets ->
    if (android.os.Build.VERSION.SDK_INT >= 30) {
      val bars = insets.getInsets(
        WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime(),
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsets.CONSUMED
    } else {
      @Suppress("DEPRECATION")
      view.setPadding(
        insets.systemWindowInsetLeft, insets.systemWindowInsetTop,
        insets.systemWindowInsetRight, insets.systemWindowInsetBottom,
      )
      @Suppress("DEPRECATION")
      insets.consumeSystemWindowInsets()
    }
  }
}

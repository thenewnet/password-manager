package vn.smartaio.vault.test;

import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.text.InputType;
import android.util.Log;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import java.io.ByteArrayInputStream;

/** Form đăng nhập: gốc Android, hoặc trang web khi có tham số `web` là địa chỉ. */
public class Form extends Activity {
    private final Handler handler = new Handler();

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(40, 300, 40, 40);
        setContentView(root);
        String url = getIntent().getStringExtra("web");
        if (url != null) {
            WebView web = new WebView(this);
            web.getSettings().setJavaScriptEnabled(true);
            root.addView(web, new LinearLayout.LayoutParams(-1, -1));
            byte[] page = ("<!doctype html><meta name=viewport content='width=device-width'><body><form action=/vao>"
                + "<input id=u type=email name=email style='display:block;font-size:24px;margin:20px 0'>"
                + "<input id=p type=password name=pw style='display:block;font-size:24px'></form>").getBytes();
            // Trả nội dung tại chỗ cho địa chỉ thật, để WebView coi trang đúng là của tên miền đó.
            web.setWebViewClient(new WebViewClient() {
                @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
                    return new WebResourceResponse("text/html", "utf-8", new ByteArrayInputStream(page));
                }
            });
            web.loadUrl(url);
            handler.postDelayed(new Runnable() { @Override public void run() {
                web.evaluateJavascript("u.value+'|'+p.value", v -> Log.i("FORM", "web " + v));
                handler.postDelayed(this, 500);
            }}, 500);
            return;
        }
        EditText user = new EditText(this);
        user.setHint("Email");
        user.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS);
        EditText password = new EditText(this);
        password.setHint("Mat khau");
        password.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        Button done = new Button(this);
        done.setText("DANGNHAP");
        done.setOnClickListener(v -> finish());
        // Bàn phím thật đưa chữ vào ô theo cách này. Phím giả của adb đi đường khác và hay bị danh
        // sách gợi ý nuốt mất một phím.
        Button typed = new Button(this);
        typed.setText("GONHAP");
        typed.setOnClickListener(v -> {
            user.setText("moi@example.com");
            password.setText("Pw-moi-123");
        });
        root.addView(user);
        root.addView(password);
        root.addView(done);
        root.addView(typed);
        handler.postDelayed(new Runnable() { @Override public void run() {
            Log.i("FORM", "app \"" + user.getText() + "|" + password.getText() + "\"");
            handler.postDelayed(this, 500);
        }}, 500);
    }

    @Override protected void onDestroy() {
        handler.removeCallbacksAndMessages(null);
        super.onDestroy();
    }
}

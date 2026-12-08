package vn.smartaio.vault.test;

import android.app.Activity;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;
import java.net.HttpURLConnection;
import java.net.URL;

/** Đóng vai trình duyệt trong bước đăng nhập Google: gọi về ứng dụng với một mã giả. */
public class Browser extends Activity {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        Uri uri = getIntent().getData();
        Log.i("BROWSER", "host=" + uri.getHost());
        String back = uri.getQueryParameter("redirect_uri");
        if (back == null) return;
        String url = back + "/?code=ma-gia&state=" + uri.getQueryParameter("state");
        new Thread(() -> {
            try {
                Thread.sleep(3000);
                int code = ((HttpURLConnection) new URL(url).openConnection()).getResponseCode();
                Log.i("BROWSER", "callback=" + code);
            } catch (Exception e) {
                Log.i("BROWSER", "callback=" + e);
            }
        }).start();
    }
}

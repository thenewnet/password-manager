"""Chạy thử bản Android trên máy ảo: python3 e2e/android/run.py <app-debug.apk> <test.apk> <thư-mục-ảnh>

Giao diện được điều khiển qua DevTools của WebView (chỉ bản debug mở), phần hệ thống qua adb.
"""
import base64, html, itertools, json, pathlib, re, subprocess, sys, time, urllib.request

import websocket

APK, TEST, SHOTS = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
SHOTS.mkdir(parents=True, exist_ok=True)
PKG, PW = "vn.smartaio.vault", "correct-horse-battery"
SITE = "https://portal.example.com"


def adb(*a, check=True):
    r = subprocess.run(["adb", *a], capture_output=True, text=True, timeout=120)
    if check and r.returncode: raise RuntimeError(f"adb {a}: {r.stdout}{r.stderr}")
    return r.stdout


def sh(cmd, check=True): return adb("shell", cmd, check=check)
def step(t): print("✓", t, flush=True)


def shot(name):
    time.sleep(1)
    png = subprocess.run(["adb", "exec-out", "screencap", "-p"], capture_output=True).stdout
    (SHOTS / f"{name}.png").write_bytes(png)


def until(f, what, t=30):
    end, last = time.time() + t, None
    while time.time() < end:
        try:
            v = f()
            if v: return v
        except Exception as e: last = e
        time.sleep(0.5)
    raise AssertionError(f"chờ mãi không thấy: {what} ({last!r})")


# ---------- Giao diện trong WebView ----------
class Page:
    def __init__(self):
        pid = until(lambda: sh(f"pidof {PKG}").strip(), "ứng dụng chạy")
        adb("forward", "tcp:9333", f"localabstract:webview_devtools_remote_{pid}")
        info = until(lambda: [p for p in json.load(urllib.request.urlopen("http://127.0.0.1:9333/json")) if p["type"] == "page"], "DevTools")[0]
        self.ws = websocket.create_connection(info["webSocketDebuggerUrl"], suppress_origin=True, timeout=90)
        self.ids = itertools.count(1)

    def js(self, code):
        i = next(self.ids)
        self.ws.send(json.dumps({"id": i, "method": "Runtime.evaluate", "params": {"expression": code, "awaitPromise": True, "returnByValue": True, "userGesture": True}}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get("id") == i:
                r = m["result"]
                if "exceptionDetails" in r: raise RuntimeError(r["exceptionDetails"])
                return r["result"].get("value")

    def invoke(self, cmd, **args):
        r = self.js(f"window.__TAURI_INTERNALS__.invoke({json.dumps(cmd)},{json.dumps(args)}).then(v=>({{v}}),e=>({{e}}))")
        if "e" in r: raise RuntimeError(r["e"])
        return r.get("v")

    def text(self): return self.js("document.body.innerText")
    def see(self, t, s=30): until(lambda: t in self.text(), t, s)

    def click(self, t):
        until(lambda: self.js(f"(()=>{{const b=[...document.querySelectorAll('button')].find(b=>b.checkVisibility()&&!b.disabled&&(b.innerText.includes({json.dumps(t)})||b.ariaLabel==={json.dumps(t)}));b?.click();return !!b}})()"), f"nút {t}")


# ---------- Màn hình hệ thống ----------
def nodes():
    # --windows để thấy cả danh sách gợi ý, vốn là cửa sổ riêng.
    for flags in ("--windows", ""):
        sh("rm -f /sdcard/ui.xml", check=False)
        sh(f"uiautomator dump {flags} /sdcard/ui.xml", check=False)
        xml = sh("cat /sdcard/ui.xml", check=False)
        if "<node" in xml: break
    out = []
    for tag in re.findall(r"<node [^>]*>", xml):
        a = {k: html.unescape(v) for k, v in re.findall(r'([\w-]+)="([^"]*)"', tag)}
        b = list(map(int, re.findall(r"-?\d+", a.get("bounds", "0 0 0 0"))))
        out.append((a.get("text") or a.get("content-desc") or "", a, ((b[0] + b[2]) // 2, (b[1] + b[3]) // 2)))
    return out


def find(pattern): return next((n for n in nodes() if re.search(pattern, n[0])), None)


def tap(pattern, t=25):
    n = until(lambda: find(pattern), f"trên màn hình: {pattern}", t)
    sh(f"input tap {n[2][0]} {n[2][1]}")


def type_text(text):
    """Gõ từng chữ: máy ảo chậm làm rơi phím nếu gửi cả chuỗi."""
    for c in text: sh(f"input text '{c}'")


def foreground(): return sh("dumpsys activity activities | grep -E 'topResumedActivity|ResumedActivity' | head -1", check=False)


class Form:
    """Form trong ứng dụng giả. Đọc vị trí ô trước rồi mới chạm, vì uiautomator làm danh sách gợi ý biến mất."""

    def __init__(self, web=None):
        sh("am force-stop vn.smartaio.vault.test"); sh("logcat -c")
        sh("am start -W -n vn.smartaio.vault.test/.Form" + (f" --es web {web}" if web else "")); time.sleep(3)
        self.boxes = until(lambda: [n for n in nodes() if n[1].get("class") == "android.widget.EditText" and "vault.test" in n[1].get("package", "")], "ô nhập")
        self.row = int(re.findall(r"\d+", sh("wm density"))[-1]) * 56 // 160

    def focus(self):
        x, y = self.boxes[0][2]; sh(f"input tap {x} {y}"); time.sleep(3)

    def choose(self, index):
        """Chạm dòng thứ `index` trong danh sách gợi ý, nằm ngay dưới ô."""
        left, _, _, bottom = map(int, re.findall(r"\d+", self.boxes[0][1]["bounds"]))
        sh(f"input tap {left + 150} {bottom + self.row * index + self.row // 2}"); time.sleep(1)

    def filled(self, value): until(lambda: f'"{value}"' in sh("logcat -d -s FORM:I"), f"form có {value}", 15)


def offered():
    """Các tài khoản dịch vụ tự điền vừa đưa ra."""
    line = until(lambda: [l for l in sh("logcat -d -s VAULT:I").splitlines() if "found=" in l], "dịch vụ tự điền trả lời")[-1]
    print("   ", line.split("VAULT")[-1].strip(), flush=True)
    return [x for x in line.split("found=[")[1].rstrip("]").split(", ") if x]


def main():
    adb("install", "-r", "-g", APK); adb("install", "-r", TEST)
    sh(f"settings put secure autofill_service {PKG}/.VaultAutofillService")
    # Máy ảo chậm hay hiện hộp "không phản hồi" của ứng dụng khác, che mất màn hình đang thử.
    sh("settings put global hide_error_dialogs 1"); sh("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS", check=False)
    sh("cmd autofill set log_level debug", check=False)
    sh("settings put secure show_ime_with_hard_keyboard 0")
    sh(f"am start -W -n {PKG}/.MainActivity")
    page = Page()
    page.see("Quét mã QR"); shot("01-thiet-lap")
    step("mở ứng dụng")

    # Đăng nhập Google với client giả: chứng minh mở trình duyệt, nhận lượt gọi về khi ở nền,
    # và kết nối TLS tới Google thật (Google trả lời client không tồn tại).
    for browser in ("com.android.chrome", "org.chromium.webview_shell"): sh(f"pm disable-user --user 0 {browser}", check=False)
    folder = page.invoke("accept_invite", text='smart-vault:' + json.dumps({"client": {"id": "1-e2e.apps.googleusercontent.com", "secret": "x"}, "folder": {"id": "f", "name": "Kho"}}))
    assert folder["name"] == "Kho"
    try: page.invoke("google_login"); raise AssertionError("client giả mà đăng nhập được")
    except RuntimeError as e: assert "Client ID hoặc Client secret không đúng" in str(e), e
    assert "callback=200" in sh("logcat -d -s BROWSER:I")
    sh("input keyevent 4"); sh(f"am start -W -n {PKG}/.MainActivity")
    step("luồng đăng nhập Google tới được máy chủ Google")

    store = f"/data/user/0/{PKG}/files/store"
    sh(f"run-as {PKG} mkdir -p {store}")
    page.invoke("use_folder", path=store)
    code = page.invoke("create_vault", password=PW); assert len(code) == 39
    blank = dict(host="", port="", notes="", tags=[], fields=[])
    portal = page.invoke("save_entry", id=None, data=dict(blank, kind="login", title="Portal", username="trung@example.com", password="Pw-portal-1", url=SITE))
    page.invoke("save_entry", id=None, data=dict(blank, kind="server", title="VPS Hostinger", username="root", password="x", url="", host="203.0.113.10", tags=["production"]))
    page.js("location.reload()"); time.sleep(2); page = Page()
    page.see("VPS Hostinger"); shot("02-danh-sach")
    page.click("VPS Hostinger"); page.see("ssh root@203.0.113.10"); shot("03-chi-tiet")
    page.click("Chép mật khẩu"); page.see("Clipboard tự xoá")
    sh("input keyevent 4"); time.sleep(1)
    assert PKG in foreground() and page.js("document.querySelector('.pane-open')===null"), "Back phải về danh sách"
    page.click("Cài đặt"); page.see("Đang bật"); shot("04-cai-dat"); sh("input keyevent 4"); time.sleep(1)
    assert page.js("document.querySelector('dialog')===null") and PKG in foreground()
    page.click("Thêm"); page.see("Thêm mục mới"); shot("05-them"); page.see("Thêm mục mới", 1); sh("input keyevent 4"); time.sleep(1)
    step("giao diện điện thoại, clipboard, nút Back")

    # Chọn file qua trình chọn của Android.
    key = SHOTS / "prod.agekey"; key.write_text("# public key: age1androidtest\nAGE-SECRET-KEY-1ANDROID\n")
    adb("push", str(key), "/sdcard/Download/prod.agekey"); key.unlink()
    page.click("VPS Hostinger"); page.click("Chọn file .agekey")
    time.sleep(3)
    if not find(r"^prod\.agekey$"):
        tap("Show roots|Hiển thị"); tap(r"^Downloads?$")
    tap(r"^prod\.agekey$")
    page.see("age1androidtest"); page.click("Xem prod.agekey"); page.see("AGE-SECRET-KEY-1ANDROID"); shot("06-file")
    sh("input keyevent 4"); time.sleep(1)
    page.click("Lưu prod.agekey ra máy"); tap("^(SAVE|Save|LƯU|Lưu)$"); page.see("Đã lưu prod.agekey")
    saved = sh("cat /sdcard/Download/prod*.agekey", check=False)
    assert saved.count("AGE-SECRET-KEY-1ANDROID") >= 1, saved
    sh("input keyevent 4")
    step("thêm và lưu file khoá")

    # Trang web đúng địa chỉ.
    f = Form(SITE + "/login"); f.focus(); shot("07-goi-y-web")
    assert offered() == ["trung@example.com"]
    f.choose(0); f.filled("trung@example.com|Pw-portal-1")
    step("tự điền trang web")
    f = Form("https://portal.example.org/login"); f.focus()
    assert offered() == [], "tên miền khác không được gợi ý"
    step("tên miền khác không được gợi ý")

    # Ứng dụng gốc: lần đầu tự chọn, lần sau gợi ý sẵn.
    f = Form(); f.focus(); assert offered() == []
    f.choose(0); until(lambda: find("Điền vào App Thu"), "màn chọn"); shot("08-chon-tai-khoan")
    tap("^Portal$"); f.filled("trung@example.com|Pw-portal-1")
    f = Form(); f.focus(); assert offered() == ["trung@example.com"]
    f.choose(0); f.filled("trung@example.com|Pw-portal-1")
    assert "android://" in page.invoke("get_entry_data", id=portal)["url"]
    step("tự điền trong ứng dụng và ghi nhớ")

    # Đăng nhập tài khoản mới thì hỏi lưu.
    f = Form(); button, typed = find("DANGNHAP"), find("GONHAP")
    f.focus(); assert offered() == ["trung@example.com"]
    sh(f"input tap {typed[2][0]} {typed[2][1]}"); time.sleep(1)
    sh(f"input tap {typed[2][0]} {typed[2][1]}")  # lần chạm đầu có thể chỉ đóng danh sách gợi ý
    f.filled("moi@example.com|Pw-moi-123")
    sh(f"input tap {button[2][0]} {button[2][1]}"); time.sleep(2); shot("09-hoi-luu"); tap("^(Save|SAVE|Lưu|LƯU)$")
    until(lambda: any(i["username"] == "moi@example.com" for i in page.invoke("list_entries")), "mục mới")
    step("lưu tài khoản mới")

    # Kho khoá.
    page.invoke("lock_command")
    f = Form(SITE + "/login"); f.focus(); shot("10-kho-khoa")
    assert "found=" not in sh("logcat -d -s VAULT:I"), "kho khoá mà vẫn đọc được tài khoản"
    f.choose(0); until(lambda: find("Mật khẩu chính"), "màn mở khoá")
    box = find("Mật khẩu chính")[2]; sh(f"input tap {box[0]} {box[1]}"); type_text("sai-mat-khau-nhe"); tap("^Mở khoá$"); until(lambda: find("không đúng"), "báo sai"); shot("11-mo-khoa")
    type_text(PW); tap("^Mở khoá$"); time.sleep(3)
    assert offered() == ["trung@example.com"]; f.choose(0); f.filled("trung@example.com|Pw-portal-1")
    step("kho khoá thì phải mở khoá mới điền")

    biometric(page)
    print("Xong", flush=True)


def enroll():
    """Thêm vân tay giả cho máy ảo. Các bước trong Cài đặt khác nhau theo bản Android nên dò theo chữ."""
    print("   ", sh("locksettings set-pin 1111", check=False).strip())
    print("   ", sh("am start -W -a android.settings.FINGERPRINT_ENROLL", check=False).strip()[:300], flush=True)
    seen = ""
    end = time.time() + 150
    while time.time() < end:
        time.sleep(1.5)
        texts = nodes()
        now = str([n[0][:60] for n in texts if n[0] and "systemui" not in n[1].get("package", "")])
        if now != seen: print("    vân tay:", now[:500], flush=True); seen = now
        if next((n for n in texts if re.search("Fingerprint added", n[0], re.I)), None):
            tap("(?i)^done$"); return True
        if next((n for n in texts if re.search("(?i)PIN", n[0]) and "EditText" in n[1].get("class", "")), None) or any(re.search("(?i)(re-?)?enter your (device )?PIN|confirm your PIN", n[0]) for n in texts):
            sh("input text 1111"); sh("input keyevent 66"); continue
        b = next((n for n in texts if re.fullmatch("(?i)(i agree|agree|more|next|start|continue|got it|ok)", n[0].strip())), None)
        if b: sh(f"input tap {b[2][0]} {b[2][1]}")
        else: adb("emu", "finger", "touch", "1", check=False); time.sleep(0.4); adb("emu", "finger", "remove", "1", check=False)
    return False


def biometric(page):
    if not enroll():
        raise AssertionError("không thêm được vân tay giả trên máy ảo")
    finger = lambda: (adb("emu", "finger", "touch", "1"), time.sleep(0.5), adb("emu", "finger", "remove", "1", check=False))
    sh(f"am start -W -n {PKG}/.MainActivity"); time.sleep(2); page = Page()
    # Thêm vân tay mất vài phút, kho có thể đã tự khoá.
    if page.invoke("status")["phase"] == "locked": page.invoke("unlock", password=PW)
    page.see("VPS Hostinger")
    assert page.invoke("phone_info")["biometric_available"]
    page.js("window.__r=null;window.__TAURI_INTERNALS__.invoke('set_biometric',{on:true}).then(()=>window.__r='ok',e=>window.__r=JSON.stringify(e));0")
    time.sleep(3); shot("12-van-tay"); finger(); until(lambda: page.js("window.__r"), "bật vân tay"); assert page.js("window.__r") == "ok", page.js("window.__r")
    page.invoke("lock_command"); page.click("Mở bằng vân tay"); time.sleep(3); finger(); page.see("VPS Hostinger")
    step("bật và mở bằng vân tay")

    page.invoke("lock_command")
    f = Form(SITE + "/login"); f.focus(); f.choose(0); time.sleep(3); finger(); time.sleep(3)
    assert offered() == ["trung@example.com"]; f.choose(0); f.filled("trung@example.com|Pw-portal-1")
    step("mở bằng vân tay ngay lúc tự điền")

    sh(f"am start -W -n {PKG}/.MainActivity"); page.see("VPS Hostinger")
    page.invoke("change_password", current=PW, password="another-long-password")
    page.invoke("lock_command"); page.click("Mở bằng vân tay"); time.sleep(3); finger(); page.see("mật khẩu chính đã thay đổi")
    assert not page.invoke("phone_info")["biometric_enabled"]
    step("đổi mật khẩu chính thì vân tay hết hiệu lực")


try: main()
except BaseException:
    shot("loi"); print("Màn hình lúc lỗi:", [n[0] for n in nodes() if n[0]], foreground(), flush=True)
    print(sh("logcat -b crash -d | tail -40", check=False), sh("logcat -d | grep -E 'ActivityTaskManager|ActivityManager.*vault|chromium' | cut -c1-250 | tail -30", check=False))
    print(sh("logcat -d -t 2000 | grep -iE 'FATAL|AndroidRuntime|RustStd|autofill' | grep -v Dumper | cut -c1-300 | tail -60", check=False))
    print(sh("dumpsys autofill | cut -c1-300 | head -120", check=False)); raise

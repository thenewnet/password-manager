"""Chạy thử ứng dụng thật cùng tiện ích thật (Linux).

Cần: webkit2gtk-driver, xvfb, dbus, `cargo install tauri-driver`, `pip install selenium playwright`.
    npx tauri build --debug --no-bundle
    dbus-run-session -- xvfb-run -a -s "-screen 0 1280x900x24" python3 e2e/run.py [thư-mục-ảnh]
"""
import http.server, json, os, pathlib, re, shutil, subprocess, sys, tempfile, threading, time

ROOT = pathlib.Path(__file__).resolve().parent.parent
SHOTS = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else None
HOME = pathlib.Path(tempfile.mkdtemp(prefix="smart-vault-e2e-"))
BIN = ROOT / "target/debug/smart-vault"
PW = "bốn từ không liên quan"
os.environ.update(HOME=str(HOME), XDG_CONFIG_HOME=str(HOME / ".config"), XDG_DATA_HOME=str(HOME / ".local/share"))
DRIVE = HOME / "Google Drive"
(DRIVE / "Ảnh").mkdir(parents=True)
(HOME / ".config/chromium").mkdir(parents=True)

from playwright.sync_api import sync_playwright
from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.common.options import ArgOptions
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.support.ui import WebDriverWait


class Pages(http.server.BaseHTTPRequestHandler):
    LOGIN = "<form method=post action=/done><input name=email type=email><input name=pw type=password><button>Vào</button></form>"
    BODY = {
        "/login": LOGIN,
        "/signup": "<form method=post action=/done><input name=email type=email><input id=a type=password autocomplete=new-password><input id=b type=password autocomplete=new-password><button>Tạo</button></form>",
        "/spa": "<div id=r></div><script>setTimeout(()=>{r.innerHTML=`%s`},900)</script>" % LOGIN,
        "/frame": "<iframe src='http://127.0.0.1:%d/login'></iframe>",
    }

    def do_GET(self):
        body = self.BODY.get(self.path, "<h1>Xin chào</h1>")
        if self.path == "/frame":
            body = body % self.server.server_port
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(("<!doctype html><meta charset=utf-8><body>" + body).encode())

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        self.do_GET()

    def log_message(self, *a): pass


server = http.server.ThreadingHTTPServer(("0.0.0.0", 0), Pages)
threading.Thread(target=server.serve_forever, daemon=True).start()
SITE = f"http://127.0.0.1:{server.server_port}"

driver_proc = subprocess.Popen(["tauri-driver"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(1.5)


def open_app():
    o = ArgOptions()
    o.set_capability("browserName", "wry")
    o.set_capability("tauri:options", {"application": str(BIN)})
    return webdriver.Remote("http://127.0.0.1:4444", options=o)


app = open_app()


def wait(f, what, t=20):
    return WebDriverWait(app, t, ignored_exceptions=(Exception,)).until(lambda d: f(), f"chờ: {what}")


def xp(path): return app.find_element(By.XPATH, path)
def button(text): return wait(lambda: next(b for b in app.find_elements(By.XPATH, f"//button[contains(normalize-space(.), '{text}')]") if b.is_displayed() and b.is_enabled()), text)
def click(text): button(text).click()
def labelled(text): return wait(lambda: app.find_element(By.ID, xp(f"//label[normalize-space(.)='{text}']").get_attribute("for")), text)
def icon(label): wait(lambda: xp(f"//button[@aria-label='{label}']"), label).click()
def see(text, t=20): wait(lambda: text in app.execute_script("return document.body.textContent"), text, t)


def shot(name):
    if SHOTS:
        time.sleep(0.4)
        app.save_screenshot(str(SHOTS / f"{name}.png"))


def invoke(cmd, **args):
    r = app.execute_async_script(
        "const d=arguments[arguments.length-1];window.__TAURI_INTERNALS__.invoke(arguments[0],arguments[1]).then(v=>d({v}),e=>d({e}))", cmd, args)
    assert "e" not in r, r
    return r.get("v")


def step(text): print("✓", text, flush=True)


try:
    # ---------- Thiết lập ----------
    see("Chọn nơi cất kho")
    see(str(DRIVE))
    shot("1-thiet-lap")
    click("Đăng nhập thẳng Google"); see("Desktop app"); shot("2-google"); click("Qua thư mục trên máy")
    click(str(DRIVE))
    see("Đặt mật khẩu chính")
    labelled("Mật khẩu chính").send_keys(PW)
    labelled("Nhập lại mật khẩu chính").send_keys(PW)
    shot("3-mat-khau")
    click("Tạo kho")
    see("Cất mã khôi phục")
    code = "-".join(s.text for s in app.find_elements(By.CSS_SELECTOR, "[data-testid=recovery] span"))
    assert re.fullmatch(r"([0-9A-Z]{4}-){7}[0-9A-Z]{4}", code), code
    shot("4-ma-khoi-phuc")
    xp("//input[@type='checkbox']").click()
    click("Tiếp tục")
    see("Kho đang trống")
    store = DRIVE / "Smart Vault"
    assert (store / "keyring.json").exists()
    step("thiết lập, kho nằm trong thư mục Google Drive")

    # ---------- Thêm VPS và file khoá ----------
    click("Thêm máy chủ")
    labelled("Tên").send_keys("VPS Hostinger")
    labelled("Địa chỉ IP hoặc tên miền").send_keys("203.0.113.10")
    labelled("Cổng SSH").send_keys("2222")
    labelled("Tên đăng nhập").send_keys("root")
    click("Tạo"); time.sleep(0.5); shot("5-them-may-chu"); click("Dùng mật khẩu này")
    labelled("Nhãn").send_keys("production")
    click("Lưu")
    see("ssh -p 2222 root@203.0.113.10")
    key = HOME / "prod.agekey"
    key.write_text("# created: 2026-12-08T00:00:00Z\n# public key: age1e2etestpublickey\nAGE-SECRET-KEY-1E2ETEST\n")
    vps = next(i for i in invoke("list_entries") if i["title"] == "VPS Hostinger")["id"]
    invoke("add_files", id=vps, paths=[str(key)])
    # Giả lập sự kiện kéo thả mà hệ điều hành gửi tới: thả lên danh sách thì tạo mục mới.
    drop = lambda kind, **p: invoke("plugin:event|emit", event=f"tauri://drag-{kind}", payload=p)
    drop("over", position={"x": 300, "y": 300}); see("Tạo mục mới từ file này"); shot("5b-keo-tha")
    drop("drop", paths=[str(key)], position={"x": 300, "y": 300}); see("Đã tạo mục mới")
    invoke("sync_now")
    app.refresh()
    click("VPS Hostinger")
    see("age1e2etestpublickey")
    icon("Hiện mật khẩu"); wait(lambda: "•" not in app.find_element(By.CSS_SELECTOR, ".secret").text, "hiện")
    icon("Ẩn mật khẩu")
    icon("Chép mật khẩu"); see("Clipboard tự xoá sau 30 giây")
    shot("6-may-chu")
    icon("Xem prod.agekey"); see("AGE-SECRET-KEY-1E2ETEST"); click("Đóng")
    names = sorted(p.name for p in store.iterdir())
    assert sum(n.startswith("file-") for n in names) == 2, names
    blob = b"".join(p.read_bytes() for p in store.iterdir())
    for s in (b"AGE-SECRET", b"Hostinger", b"prod.agekey", b"203.0.113.10"):
        assert s not in blob, s
    step("thêm VPS, đính .agekey, Drive không lộ gì")

    # ---------- Tìm kiếm không dấu, sửa, lịch sử ----------
    s = xp("//input[@type='search']"); s.send_keys("hostin prod"); see("VPS Hostinger"); s.send_keys(Keys.CONTROL, "a"); s.send_keys(Keys.DELETE)
    click("Sửa"); t = labelled("Ghi chú"); t.send_keys("Đã đổi cổng"); click("Lưu"); see("Đã đổi cổng"); see("Lịch sử (1)")
    step("tìm kiếm, sửa, lịch sử")

    # ---------- Khoá, mở ----------
    click("Khoá kho"); see("Mở khoá Smart Vault"); shot("7-khoa")
    labelled("Mật khẩu chính").send_keys("sai mật khẩu nhé", Keys.ENTER); see("Mật khẩu chính không đúng")
    time.sleep(0.5); shot("7b-sai")
    labelled("Mật khẩu chính").send_keys(PW, Keys.ENTER); see("VPS Hostinger")
    step("khoá và mở khoá")

    # ---------- Tiện ích ----------
    invoke("save_entry", id=None, data=dict(kind="login", title="Portal", username="trung@smartaio.vn", password="Pw-portal-1", url=SITE, host="", port="", notes="", tags=[], fields=[]))
    click("Cài đặt"); click("Cài tiện ích"); see("Load unpacked"); shot("8-cai-dat"); icon("Đóng")
    ext = HOME / ".local/share/vn.smartaio.vault/browser-extension"
    assert (ext / "manifest.json").exists()

    with sync_playwright() as p:
        ctx = p.chromium.launch_persistent_context(
            str(HOME / ".config/chromium"), channel="chromium", headless=False,
            args=[f"--disable-extensions-except={ext}", f"--load-extension={ext}", "--no-sandbox"], env=dict(os.environ))
        for _ in range(50):
            con = next((t for t in ctx.pages if "connect.html" in t.url), None)
            if con: break
            ctx.pages[0].wait_for_timeout(200)
        con.click("#action")
        see("Cho phép trình duyệt này?")
        con.wait_for_selector("#code:visible")
        assert con.inner_text("#code") == app.find_element(By.CSS_SELECTOR, ".pair-code").text
        shot("9-ket-noi")
        click("Cho phép")
        con.wait_for_selector("#title:text-is('Đã kết nối')")
        step("ghép trình duyệt, mã hai bên trùng nhau")

        page = ctx.new_page()
        for path in ("/login", "/spa"):
            page.goto(SITE + path)
            page.wait_for_function("document.querySelector('[name=pw]')?.value === 'Pw-portal-1'", timeout=8000)
            assert page.input_value("[name=email]") == "trung@smartaio.vn"
        step("tự điền khi mở trang, kể cả form hiện sau")

        page.goto(SITE.replace("127.0.0.1", "localhost") + "/login"); time.sleep(2)
        assert page.input_value("[name=pw]") == ""
        page.goto(SITE.replace("127.0.0.1", "localhost") + "/frame"); time.sleep(2)
        assert page.frames[1].input_value("[name=pw]") == ""
        step("không điền ở địa chỉ khác và khung nhúng lạ")

        # Đăng nhập bằng mật khẩu mới: hỏi cập nhật. Panel nằm trong shadow DOM đóng nên bấm theo toạ độ.
        def panel():
            page.wait_for_selector("smart-vault-panel", state="attached", timeout=8000); time.sleep(0.4)
            return page.evaluate("(()=>{const r=document.querySelector('smart-vault-panel').getBoundingClientRect();return [r.x,r.y,r.width,r.height]})()")
        page.goto(SITE + "/login"); page.wait_for_function("document.querySelector('[name=pw]').value !== ''")
        page.fill("[name=pw]", "Pw-portal-2"); page.click("button")
        x, y, w, h = panel()
        if SHOTS: page.screenshot(path=str(SHOTS / "10-hoi-luu.png"))
        page.mouse.click(x + 50, y + h - 32)
        page.wait_for_selector("smart-vault-panel", state="detached")
        items = [i for i in invoke("list_entries") if i["title"] == "Portal"]
        assert len(items) == 1 and invoke("get_entry_data", id=items[0]["id"])["password"] == "Pw-portal-2"
        step("hỏi và cập nhật mật khẩu vừa đổi")

        # Tài khoản thứ hai: lưu mới, rồi phải chọn trong danh sách.
        page.goto(SITE + "/login"); page.wait_for_function("document.querySelector('[name=pw]').value !== ''")
        page.fill("[name=email]", "admin@smartaio.vn"); page.fill("[name=pw]", "Pw-admin"); page.click("button")
        x, y, w, h = panel(); page.mouse.click(x + 35, y + h - 32); page.wait_for_selector("smart-vault-panel", state="detached")
        page.goto(SITE + "/login"); time.sleep(2)
        assert page.input_value("[name=pw]") == "", "hai tài khoản thì không được tự đoán"
        page.click("[name=email]"); x, y, w, h = panel()
        if SHOTS: page.screenshot(path=str(SHOTS / "11-chon-tai-khoan.png"))
        page.mouse.click(x + 60, y + 25)
        page.wait_for_function("document.querySelector('[name=pw]').value === 'Pw-admin'")
        step("lưu tài khoản mới, chọn giữa nhiều tài khoản")

        page.goto(SITE + "/signup"); page.click("#a"); x, y, w, h = panel(); page.mouse.click(x + 60, y + 25)
        page.wait_for_function("document.querySelector('#a').value.length === 20 && document.querySelector('#a').value === document.querySelector('#b').value")
        step("tạo mật khẩu mạnh ở form đăng ký")

        click("Khoá kho"); see("Mở khoá Smart Vault")
        page.goto(SITE + "/login"); time.sleep(1.5)
        assert page.input_value("[name=pw]") == ""
        page.click("[name=email]"); panel()
        step("kho khoá thì không điền, chỉ gợi ý mở khoá")
        ctx.close()

    # ---------- Máy thứ hai ----------
    app.quit(); time.sleep(1)
    shutil.rmtree(HOME / ".local/share/vn.smartaio.vault")
    app = open_app()
    see("Chọn nơi cất kho"); click(str(DRIVE)); see("Mở kho đã có")
    click("Quên mật khẩu")
    labelled("Mã khôi phục").send_keys(code.lower())
    labelled("Mật khẩu chính").send_keys("mật khẩu đặt lại 2"); labelled("Nhập lại mật khẩu chính").send_keys("mật khẩu đặt lại 2")
    click("Đặt mật khẩu mới và mở"); see("VPS Hostinger")
    click("VPS Hostinger"); see("age1e2etestpublickey"); icon("Xem prod.agekey"); see("AGE-SECRET-KEY-1E2ETEST")
    step("máy mới mở kho từ Drive bằng mã khôi phục, đọc được file khoá")
    print("Tất cả đều đạt")
except Exception:
    if SHOTS: app.save_screenshot(str(SHOTS / "loi.png"))
    raise
finally:
    try: app.quit()
    except Exception: pass
    driver_proc.terminate()
    shutil.rmtree(HOME, ignore_errors=True)

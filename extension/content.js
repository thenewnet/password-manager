// Tìm ô đăng nhập trên trang, gợi ý tài khoản, điền và hỏi lưu.

(() => {
  const USER_HINT = /user|email|e-mail|login|account|phone|mobile|tai.?khoan|dang.?nhap|dien.?thoai|sdt/i;
  const NOT_USER = /search|tim.?kiem|otp|captcha|coupon|newsletter/i;
  const send = (type, data = {}) =>
    // Tiện ích vừa được cập nhật thì trang cũ mất kết nối; bỏ qua cho tới khi tải lại trang.
    chrome.runtime?.id
      ? chrome.runtime.sendMessage({ type, ...data }).then((r) => r ?? {}, () => ({ error: "gone" }))
      : Promise.resolve({ error: "gone" });

  // ---------- Nhận diện ô ----------

  function visible(el) {
    const r = el.getBoundingClientRect();
    return (
      r.width > 20 && r.height > 8 && !el.disabled && !el.readOnly &&
      el.checkVisibility({ opacityProperty: true, visibilityProperty: true })
    );
  }

  const hints = (el) => [el.name, el.id, el.placeholder, el.getAttribute("aria-label")].join(" ");
  const auto = (el) => (el.autocomplete || "").split(/\s+/);
  const inputs = () => [...document.querySelectorAll("input")].filter(visible);
  const isPassword = (el) => el.type === "password" && !auto(el).includes("one-time-code");
  const isText = (el) => ["text", "email", "tel"].includes(el.type) && !NOT_USER.test(hints(el));
  const isUser = (el) => isText(el) && (auto(el).includes("username") || el.type === "email" || USER_HINT.test(hints(el)));

  // Nhóm các ô thuộc cùng form với `el`; trang không dùng <form> thì lấy cả trang.
  const group = (el) => inputs().filter((i) => i.form === el.form);

  function analyze(el) {
    const all = group(el);
    const passwords = all.filter(isPassword);
    const isNew = (p) => auto(p).includes("new-password");
    const current =
      passwords.find((p) => auto(p).includes("current-password")) ??
      (passwords.length === 1 && !isNew(passwords[0]) ? passwords[0] : null) ??
      (passwords.length === 3 ? passwords[0] : null);
    const first = passwords[0];
    const before = first ? all.slice(0, all.indexOf(first)).filter(isText) : all.filter(isText);
    const user = before.findLast(isUser) ?? (first ? before.at(-1) : undefined) ?? null;
    return { user, current, fresh: passwords.filter((p) => p !== current) };
  }

  const relevant = (el) =>
    el instanceof HTMLInputElement && visible(el) && (isPassword(el) || analyze(el).user === el);

  // ---------- Điền ----------

  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;

  function write(el, value) {
    if (!el || !value) return;
    // Gọi setter gốc để React, Vue nhận ra thay đổi.
    setter.call(el, value);
    el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertReplacementText" }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  async function fill(el, id) {
    const reply = await send("fill", { id });
    if (reply.error) return;
    const { user, current } = analyze(el);
    write(user, reply.username);
    write(current, reply.password);
  }

  // ---------- Giao diện nhỏ trên trang, nằm trong shadow DOM đóng ----------

  const STYLE = `
    :host { all: initial; }
    * { box-sizing: border-box; font: 14px/1.4 "Be Vietnam Pro", system-ui, sans-serif; }
    .box { background: #fff; color: #10303b; border: 1px solid #b9c9cd; border-radius: 10px;
      box-shadow: 0 8px 28px rgb(16 48 59 / .22); overflow: hidden; }
    button { display: block; width: 100%; border: 0; background: none; color: inherit; text-align: left;
      padding: 9px 14px; cursor: pointer; }
    button:hover, button:focus-visible { background: #e8f0f1; outline: none; }
    b { font-weight: 600; display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    small { font-size: 12.5px; color: #4d6a73; display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .ask { padding: 16px; width: 360px; }
    .ask p { margin: 4px 0 14px; color: #4d6a73; overflow-wrap: anywhere; }
    .row { display: flex; gap: 8px; }
    .row button { width: auto; border-radius: 7px; padding: 7px 12px; }
    .row .main { background: #f4b92a; font-weight: 600; }
    .row .main:hover { background: #e5aa18; }
    .row .last { margin-left: auto; color: #4d6a73; }`;

  function panel(position) {
    const host = document.createElement("smart-vault-panel");
    const root = host.attachShadow({ mode: "closed" });
    const style = document.createElement("style");
    style.textContent = STYLE;
    const box = document.createElement("div");
    box.className = "box";
    root.append(style, box);
    const base = "all:initial!important;position:fixed!important;margin:0!important;padding:0!important;border:0!important;" +
      "background:none!important;overflow:visible!important;z-index:2147483647!important;color-scheme:light!important;";
    host.style.cssText = base + position;
    host.popover = "manual"; // lớp trên cùng, không bị hộp thoại của trang che
    document.documentElement.append(host);
    host.showPopover();
    return { host, box };
  }

  function button(box, title, note, act) {
    const el = document.createElement("button");
    el.type = "button";
    const b = document.createElement("b");
    b.textContent = title;
    el.append(b);
    if (note) {
      const s = document.createElement("small");
      s.textContent = note;
      el.append(s);
    }
    el.addEventListener("mousedown", (e) => e.preventDefault()); // giữ con trỏ ở ô đang gõ
    // Chỉ nhận cú bấm thật của người dùng, không nhận lệnh click() do trang tạo ra.
    el.addEventListener("click", (e) => e.isTrusted && act());
    box.append(el);
    return el;
  }

  let menu = null;
  function closeMenu() {
    menu?.host.remove();
    menu = null;
  }

  async function openMenu(el) {
    const found = await send("find");
    closeMenu();
    if (document.activeElement !== el) return;
    const { fresh } = analyze(el);
    const creating = fresh.includes(el);
    const items = found.items ?? [];
    const locked = found.error === "locked" || found.error === "not_running";
    if (!locked && (found.error || (!items.length && !creating))) return;

    const r = el.getBoundingClientRect();
    const width = Math.min(Math.max(r.width, 240), 360);
    const left = Math.max(8, Math.min(r.left, innerWidth - width - 8));
    const below = r.bottom + 260 < innerHeight || r.top < 260;
    menu = panel(
      `width:${width}px!important;left:${left}px!important;right:auto!important;` +
        (below
          ? `top:${r.bottom + 4}px!important;bottom:auto!important;`
          : `top:auto!important;bottom:${innerHeight - r.top + 4}px!important;`),
    );
    const { box } = menu;
    if (locked) {
      button(box, "Mở khoá Smart Vault", "để điền mật khẩu cho trang này", () => {
        closeMenu();
        send("open");
      });
      return;
    }
    if (creating) {
      button(box, "Dùng mật khẩu mạnh", "Smart Vault tạo và hỏi lưu sau khi bạn gửi form", async () => {
        closeMenu();
        const { password } = await send("generate");
        for (const p of fresh) write(p, password);
      });
    } else {
      for (const item of items.slice(0, 6)) {
        button(box, item.username || item.title, item.username ? item.title : "", () => {
          closeMenu();
          fill(el, item.id);
        });
      }
    }
  }

  document.addEventListener("focusin", (e) => {
    const el = e.composedPath()[0];
    if (relevant(el)) openMenu(el);
    else closeMenu();
  }, true);
  document.addEventListener("click", (e) => {
    const el = e.composedPath()[0];
    if (!menu && el === document.activeElement && relevant(el)) openMenu(el);
  }, true);
  document.addEventListener("focusout", closeMenu, true);
  document.addEventListener("input", (e) => e.isTrusted && closeMenu(), true);
  document.addEventListener("keydown", (e) => e.key === "Escape" && closeMenu(), true);
  addEventListener("scroll", closeMenu, true);
  addEventListener("resize", closeMenu);

  // ---------- Tự điền khi form xuất hiện ----------

  const tried = new WeakSet();
  let paused = false;

  async function autoFill() {
    if (paused) return;
    const target = inputs().find((el) => {
      if (tried.has(el)) return false;
      if (isPassword(el)) return analyze(el).current === el;
      return auto(el).includes("username") && analyze(el).user === el;
    });
    if (!target) return;
    tried.add(target);
    const found = await send("find");
    // Chỉ tự điền khi đúng máy chủ và không phải đoán giữa nhiều tài khoản.
    // Ứng dụng đang khoá thì chờ tới khi người dùng quay lại trang mới thử tiếp.
    if (found.error) {
      tried.delete(target);
      paused = true;
      return;
    }
    const exact = (found.items ?? []).filter((i) => i.exact);
    const { user, current } = analyze(target);
    if (found.autoFill && exact.length === 1 && !user?.value && !current?.value) {
      await fill(target, exact[0].id);
    }
  }

  let timer;
  const later = () => {
    clearTimeout(timer);
    timer = setTimeout(autoFill, 250);
  };
  new MutationObserver(later).observe(document.documentElement, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["type", "class", "style", "hidden"],
  });
  addEventListener("focus", () => {
    paused = false;
    later();
  });
  later();

  // ---------- Hỏi lưu sau khi đăng nhập ----------

  let lastUser = "";
  let captured = "";

  function capture(el) {
    const all = el ? inputs().filter((i) => i.form === el) : inputs();
    const password = all.find((i) => isPassword(i) && i.value);
    if (!password) {
      // Đăng nhập nhiều bước: nhớ tên đăng nhập của bước trước.
      lastUser = all.find((i) => isUser(i) && i.value)?.value ?? lastUser;
      return;
    }
    const { user, fresh } = analyze(password);
    const value = (fresh.find((p) => p.value) ?? password).value;
    const username = user?.value || lastUser;
    const key = JSON.stringify([username, value]);
    if (key === captured) return;
    captured = key;
    send("capture", { username, password: value }).then(() => setTimeout(offer, 2500));
  }

  document.addEventListener("submit", (e) => capture(e.target), true);
  document.addEventListener("keydown", (e) => {
    if (e.isTrusted && e.key === "Enter" && e.target instanceof HTMLInputElement) capture(e.target.form);
  }, true);
  document.addEventListener("click", (e) => {
    const b = e.isTrusted && e.target instanceof Element && e.target.closest("button, input[type=submit], [role=button]");
    if (b) capture(b.form ?? b.closest("form"));
  }, true);

  let asking = false;
  async function offer() {
    // Form đăng nhập vẫn còn nghĩa là có thể sai mật khẩu, chưa nên hỏi.
    if (asking || window !== top || inputs().some(isPassword)) return;
    asking = true;
    const { offer: data } = await send("pending");
    if (!data) return void (asking = false);
    const { host, box } = panel("top:16px!important;right:16px!important;left:auto!important;bottom:auto!important;");
    box.classList.add("ask");
    const title = document.createElement("b");
    title.textContent = data.update ? "Cập nhật mật khẩu trong Smart Vault?" : "Lưu mật khẩu vào Smart Vault?";
    const text = document.createElement("p");
    text.textContent = data.username ? `${data.username} tại ${data.host}` : data.host;
    const row = document.createElement("div");
    row.className = "row";
    box.append(title, text, row);
    const decide = async (choice) => {
      const reply = await send("decide", { choice });
      asking = false;
      if (reply.error) {
        text.textContent = reply.message ?? "Không lưu được. Hãy mở Smart Vault rồi đăng nhập lại.";
        row.remove();
        setTimeout(() => host.remove(), 5000);
      } else host.remove();
    };
    button(row, data.update ? "Cập nhật" : "Lưu", "", () => decide("save")).className = "main";
    button(row, "Để sau", "", () => decide("later"));
    button(row, "Không hỏi nữa", "", () => decide("never")).className = "last";
  }
  setTimeout(offer, 1200);
})();

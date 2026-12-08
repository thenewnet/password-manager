const $ = (id) => document.getElementById(id);
const send = (type, data) => chrome.runtime.sendMessage({ type, ...data });

function show(text, action, act) {
  $("text").textContent = text;
  $("action").hidden = !action;
  if (!action) return;
  $("action").textContent = action;
  $("action").onclick = async () => {
    await act();
    window.close();
  };
}

const openApp = () => send("open");
const openConnect = () => chrome.tabs.create({ url: "connect.html" });

(async () => {
  const status = await send("status");
  if (status.error === "not_installed") return show("Chưa kết nối với ứng dụng trên máy.", "Xem cách kết nối", openConnect);
  if (status.error === "not_running") return show("Ứng dụng Smart Vault chưa mở.", "Mở Smart Vault", openApp);
  if (!status.unlocked) return show("Kho đang khoá.", "Mở khoá", openApp);
  if (!status.paired) return show("Trình duyệt này chưa được cho phép.", "Kết nối", openConnect);

  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const { items = [] } = tab?.url ? await send("find", { url: tab.url }) : {};
  show(
    items.length ? "Tài khoản cho trang này. Bấm vào ô đăng nhập trên trang để điền." : "Bấm vào ô đăng nhập trên trang để xem tài khoản phù hợp.",
    "Mở Smart Vault",
    openApp,
  );
  $("items").hidden = !items.length;
  for (const item of items) {
    const li = document.createElement("li");
    const b = document.createElement("b");
    const span = document.createElement("span");
    b.textContent = item.title;
    span.textContent = item.username;
    li.append(b, span);
    $("items").append(li);
  }
})();

chrome.storage.local.get({ autoFill: true }).then(({ autoFill }) => ($("auto").checked = autoFill));
$("auto").onchange = () => chrome.storage.local.set({ autoFill: $("auto").checked });

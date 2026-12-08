const $ = (id) => document.getElementById(id);
const send = (type, data) => chrome.runtime.sendMessage({ type, ...data });

function browserName() {
  const brands = navigator.userAgentData?.brands.map((b) => b.brand) ?? [];
  const name = brands.find((b) => !/not.*brand/i.test(b) && b !== "Chromium") ?? "Chromium";
  return `${name} trên ${navigator.userAgentData?.platform || "máy này"}`;
}

// Giống hệt short_code() trong bridge.rs.
async function shortCode(token) {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(`code:${token}`));
  return String(new DataView(hash).getUint32(0) % 1_000_000).padStart(6, "0");
}

function done() {
  $("title").textContent = "Đã kết nối";
  $("text").textContent = "Mở một trang đăng nhập để thử. Bạn có thể đóng tab này.";
  $("code").hidden = true;
  $("action").hidden = true;
}

const PROBLEMS = {
  not_installed: "Chưa tìm thấy ứng dụng. Mở Smart Vault, vào Cài đặt, phần Tự điền trên trình duyệt, bấm Cài tiện ích rồi thử lại.",
  not_running: "Đang mở Smart Vault. Mở khoá kho rồi bấm Kết nối lần nữa.",
  locked: "Kho đang khoá. Mở khoá trong Smart Vault rồi bấm Kết nối lần nữa.",
};

async function connect() {
  $("action").disabled = true;
  $("code").textContent = await shortCode(await send("token"));
  $("code").hidden = false;
  $("text").textContent = "Smart Vault đang hiện một yêu cầu. Nếu mã trùng với mã dưới đây, bấm Cho phép.";
  const reply = await send("pair", { browser: browserName() });
  $("action").disabled = false;
  if (reply.paired) return done();
  if (reply.error === "not_running") send("open");
  $("code").hidden = true;
  $("text").textContent = PROBLEMS[reply.error] ?? reply.message ?? "Chưa kết nối được. Hãy thử lại.";
}

$("action").onclick = connect;
$("text").textContent = "Sau khi kết nối, tài khoản đã lưu sẽ được điền vào đúng trang web của nó.";
send("status").then((s) => s.paired && done());

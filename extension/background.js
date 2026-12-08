// Trung gian giữa trang web và ứng dụng Smart Vault. Không giữ mật khẩu nào lâu dài.

const HOST = "vn.smartaio.vault";
const CAPTURE_TTL = 2 * 60 * 1000;

async function token() {
  const saved = await chrome.storage.local.get("token");
  if (saved.token) return saved.token;
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  const value = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  await chrome.storage.local.set({ token: value });
  return value;
}

async function ask(message) {
  try {
    return await chrome.runtime.sendNativeMessage(HOST, { token: await token(), ...message });
  } catch {
    // Ứng dụng chưa cài hoặc chưa bật phần kết nối trình duyệt.
    return { error: "not_installed" };
  }
}

async function settings() {
  return { autoFill: true, ignored: [], ...(await chrome.storage.local.get(["autoFill", "ignored"])) };
}

// Địa chỉ luôn lấy từ trình duyệt, không tin nội dung trang tự khai.
// Khung nhúng khác nguồn với trang chính thì không được điền.
function frameUrl(sender) {
  if (!sender.tab || !sender.url) return null;
  const url = new URL(sender.url);
  if (sender.frameId !== 0) {
    const top = sender.tab.url && new URL(sender.tab.url);
    if (!top || top.origin !== url.origin) return null;
  }
  return url.href;
}

const captureKey = (tabId) => `capture-${tabId}`;

const fromPage = {
  async find(_, url) {
    const [reply, { autoFill }] = await Promise.all([ask({ type: "find", url }), settings()]);
    return { ...reply, autoFill };
  },
  fill: ({ id }, url) => ask({ type: "fill", url, id }),
  generate: () => ask({ type: "generate" }),
  open: () => ask({ type: "open" }),

  // Trang vừa gửi form. Giữ tạm trong bộ nhớ để hỏi lưu sau khi trang chuyển.
  async capture({ username, password }, url, tabId) {
    const { ignored } = await settings();
    if (!password || ignored.includes(new URL(url).origin)) return {};
    await chrome.storage.session.set({
      [captureKey(tabId)]: { url, username, password, at: Date.now() },
    });
    return {};
  },

  async pending(_, __, tabId) {
    const key = captureKey(tabId);
    const capture = (await chrome.storage.session.get(key))[key];
    if (!capture) return {};
    const drop = () => chrome.storage.session.remove(key);
    if (Date.now() - capture.at > CAPTURE_TTL) return drop(), {};
    const { url, username, password } = capture;
    const { result, error } = await ask({ type: "check", url, username, password });
    if (error) return {};
    if (result === "known") return drop(), {};
    return { offer: { update: result === "update", username, host: new URL(url).host } };
  },

  async decide({ choice }, _, tabId) {
    const key = captureKey(tabId);
    const capture = (await chrome.storage.session.get(key))[key];
    await chrome.storage.session.remove(key);
    if (!capture) return {};
    if (choice === "never") {
      const { ignored } = await settings();
      await chrome.storage.local.set({ ignored: [...ignored, new URL(capture.url).origin] });
    }
    if (choice !== "save") return {};
    const { url, username, password } = capture;
    return ask({ type: "save", url, username, password });
  },
};

const fromExtension = {
  status: () => ask({ type: "status" }),
  open: () => ask({ type: "open" }),
  pair: ({ browser }) => ask({ type: "pair", browser }),
  find: ({ url }) => ask({ type: "find", url }),
  token,
};

chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id) return;
  const internal = sender.url?.startsWith(chrome.runtime.getURL(""));
  const handlers = internal ? fromExtension : fromPage;
  if (!Object.hasOwn(handlers, message.type)) return;
  const url = internal ? null : frameUrl(sender);
  if (!internal && !url) {
    respond({ error: "frame" });
    return;
  }
  handlers[message.type](message, url, sender.tab?.id).then(respond, () => respond({ error: "internal" }));
  return true;
});

chrome.tabs.onRemoved.addListener((id) => chrome.storage.session.remove(captureKey(id)));

chrome.runtime.onInstalled.addListener(({ reason }) => {
  if (reason === "install") chrome.tabs.create({ url: "connect.html" });
});

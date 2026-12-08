import "@fontsource/be-vietnam-pro/400.css";
import "@fontsource/be-vietnam-pro/500.css";
import "@fontsource/be-vietnam-pro/600.css";
import "@fontsource/jetbrains-mono/400.css";
import "./style.css";
import { listen } from "@tauri-apps/api/event";
import { StrictMode, useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { api, errorText, isPhone, type Pair, type Status } from "./api";
import { Locked, Setup } from "./Entry";
import { Button, Dialog, FeedbackProvider } from "./ui";
import { Vault } from "./Vault";

function PairDialog() {
  const [pair, setPair] = useState<Pair | null>(null);
  useEffect(() => {
    api.pendingPair().then(setPair);
    const stop = listen<Pair | null>("pair", (e) => setPair(e.payload));
    return () => void stop.then((f) => f());
  }, []);
  if (!pair) return null;
  const answer = (allow: boolean) => { api.answerPair(pair.code, allow); setPair(null); };
  return (
    <Dialog title="Cho phép trình duyệt này?" onClose={() => answer(false)}>
      <p><strong>{pair.browser}</strong> muốn lấy và lưu mật khẩu cho các trang web bạn mở. Chỉ cho phép nếu trình duyệt đang hiện đúng mã này:</p>
      <div className="pair-code mono">{pair.code}</div>
      <footer><Button onClick={() => answer(false)}>Từ chối</Button><Button look="main" onClick={() => answer(true)}>Cho phép</Button></footer>
    </Dialog>
  );
}

function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");
  const refresh = useCallback(() => void api.status().then(setStatus, (e) => setError(errorText(e))), []);
  useEffect(() => {
    // Đang thiết lập thì chỉ người dùng mới kết thúc được, không thì mất màn hình mã khôi phục.
    const follow = () =>
      void api.status().then((next) => setStatus((now) => (now?.phase === "setup" ? now : next)), () => {});
    refresh();
    const stops = [listen("locked", follow), listen("unlocked", follow)];
    // Điện thoại: quay lại ứng dụng thì kiểm tra khoá và lấy thay đổi mới.
    const shown = () => {
      if (document.visibilityState !== "visible") return;
      follow();
      api.syncNow();
    };
    if (isPhone) document.addEventListener("visibilitychange", shown);
    let last = 0;
    const active = () => {
      if (Date.now() - last > 10_000) { last = Date.now(); api.activity(); }
    };
    const events = ["pointerdown", "pointermove", "keydown", "wheel"];
    events.forEach((e) => addEventListener(e, active, { passive: true }));
    return () => {
      stops.forEach((s) => s.then((f) => f()));
      document.removeEventListener("visibilitychange", shown);
      events.forEach((e) => removeEventListener(e, active));
    };
  }, [refresh]);

  const opened = useRef(false);
  if (status?.phase === "unlocked") opened.current = true;

  if (error) return <div className="empty"><h1>Không mở được Smart Vault</h1><p>{error}</p></div>;
  if (!status) return null;
  if (status.phase === "setup") return <Setup status={status} onDone={refresh} />;
  if (status.phase === "locked") return <Locked askNow={!opened.current} onDone={refresh} />;
  return <><Vault status={status} refresh={refresh} />{!isPhone && <PairDialog />}</>;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode><FeedbackProvider><App /></FeedbackProvider></StrictMode>,
);

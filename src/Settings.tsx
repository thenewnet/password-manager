import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import { api, dateTime, isPhone, type Browser, type PhoneInfo, type Status } from "./api";
import { RecoveryCode } from "./Entry";
import { StoragePicker } from "./Storage";
import { Button, Dialog, Field, NewPassword, PasswordInput, useFeedback, useTask } from "./ui";

function Browsers() {
  const [list, setList] = useState<Browser[]>([]);
  const [path, setPath] = useState("");
  const { toast } = useFeedback();
  const [busy, run] = useTask();
  const load = useCallback(() => api.browsers().then(setList, () => {}), []);
  useEffect(() => {
    load();
    const stop = listen("paired", load);
    return () => void stop.then((f) => f());
  }, [load]);
  return (
    <section>
      <h2>Tự điền trên trình duyệt</h2>
      <p>Dùng được với Chrome, Edge, Brave và các trình duyệt cùng nhân Chromium.</p>
      {list.map((b) => (
        <div className="setting" key={b.id}>
          <span><strong>{b.name}</strong><br />Kết nối {dateTime(b.paired_at)}</span>
          <Button onClick={() => run(async () => { await api.removeBrowser(b.id); await load(); toast("Đã ngắt kết nối"); })}>Ngắt kết nối</Button>
        </div>
      ))}
      {path ? (
        <ol className="steps">
          <li>Trong trình duyệt, mở <code className="mono">chrome://extensions</code> (Edge: <code className="mono">edge://extensions</code>) và bật Developer mode.</li>
          <li>Bấm Load unpacked rồi chọn thư mục vừa mở:<br />
            <button type="button" className="link mono" title="Chép đường dẫn" onClick={() => run(async () => { await api.copyText(path); toast("Đã chép đường dẫn"); })}>{path}</button>
          </li>
          <li>Tiện ích mở trang kết nối. Bấm Kết nối, đối chiếu mã rồi bấm Cho phép ở đây.</li>
        </ol>
      ) : (
        <div><Button busy={busy} onClick={() => run(async () => setPath(await api.installExtension()))}>Cài tiện ích</Button></div>
      )}
    </section>
  );
}

function Phones() {
  const [qr, setQr] = useState<string | null>();
  const [busy, run] = useTask();
  return (
    <section>
      <h2>Điện thoại</h2>
      {qr ? (
        <>
          <p>Trong Smart Vault trên điện thoại, bấm Quét mã QR. Điện thoại vẫn cần đăng nhập Google và nhập mật khẩu chính.</p>
          <img className="qr" alt="Mã QR để thiết lập điện thoại" src={`data:image/svg+xml;utf8,${encodeURIComponent(qr)}`} />
          <div><Button onClick={() => setQr(undefined)}>Ẩn mã</Button></div>
        </>
      ) : qr === null ? (
        <p>Điện thoại chỉ mở được kho lưu bằng cách đăng nhập thẳng Google. Bấm Đổi nơi lưu ở trên, chọn Đăng nhập thẳng Google, rồi quay lại đây.</p>
      ) : (
        <div className="setting"><span>Dùng cùng kho này trên điện thoại Android.</span>
          <Button busy={busy} onClick={() => run(async () => setQr(await api.phoneQr()))}>Hiện mã QR</Button></div>
      )}
    </section>
  );
}

function ThisPhone() {
  const [info, setInfo] = useState<PhoneInfo | null>(null);
  const [busy, run] = useTask();
  const load = useCallback(() => api.phoneInfo().then(setInfo, () => {}), []);
  useEffect(() => void load(), [load]);
  if (!info) return null;
  const biometric = (on: boolean) => run(async () => { try { await api.setBiometric(on); } finally { await load(); } });
  return (
    <section>
      <h2>Điện thoại này</h2>
      <div className="setting"><span>Tự điền trong ứng dụng và trình duyệt</span>
        {info.autofill_enabled ? <strong>Đang bật</strong> : <Button busy={busy} onClick={() => run(async () => { await api.openAutofillSettings(); await load(); })}>Bật</Button>}
      </div>
      <p className="hint">Với Chrome, mở thêm Cài đặt của Chrome, mục Dịch vụ tự động điền, chọn tự động điền bằng dịch vụ khác.</p>
      <div className="setting"><span>Mở khoá bằng vân tay hoặc khuôn mặt</span>
        {info.biometric_available
          ? <Button busy={busy} onClick={() => biometric(!info.biometric_enabled)}>{info.biometric_enabled ? "Tắt" : "Bật"}</Button>
          : <span className="hint">Cần Android 11 và đã thêm vân tay trong máy</span>}
      </div>
    </section>
  );
}

export function Settings({ status, onChanged, onClose }: { status: Status; onChanged: () => void; onClose: () => void }) {
  const [view, setView] = useState<"main" | "storage" | "password" | "recovery">("main");
  const [current, setCurrent] = useState("");
  const [fresh, setFresh] = useState("");
  const [code, setCode] = useState("");
  const [lockAfter, setLockAfter] = useState(status.auto_lock_minutes);
  const [clear, setClear] = useState(status.clipboard_seconds);
  const { toast, confirm } = useFeedback();
  const [busy, run] = useTask();
  const back = () => { setView("main"); setCurrent(""); setFresh(""); setCode(""); };
  const s = status.storage;

  if (view === "storage")
    return (
      <Dialog wide title="Đổi nơi lưu" onClose={back}>
        <p>Toàn bộ kho được chép sang nơi mới. Bản ở nơi cũ giữ nguyên, bạn tự xoá nếu không cần nữa. Các máy khác cũng phải đổi sang nơi mới.</p>
        {busy ? <p>Đang chép kho…</p> : <StoragePicker builtIn={status.built_in_google} onChosen={() => run(async () => {
          await api.changeStorage();
          toast("Đã đổi nơi lưu");
          onChanged();
          back();
        })} />}
      </Dialog>
    );
  if (view === "password")
    return (
      <Dialog title="Đổi mật khẩu chính" onClose={back}>
        <form className="stack" onSubmit={(e) => { e.preventDefault(); run(async () => { await api.changePassword(current, fresh); toast("Đã đổi mật khẩu chính"); back(); }); }}>
          <Field label="Mật khẩu hiện tại">{(id) => <PasswordInput id={id} value={current} onChange={(e) => setCurrent(e.target.value)} />}</Field>
          <NewPassword onReady={setFresh} />
          <footer><Button onClick={back}>Huỷ</Button><Button type="submit" look="main" busy={busy} disabled={!current || !fresh}>Đổi mật khẩu</Button></footer>
        </form>
      </Dialog>
    );
  if (view === "recovery")
    return (
      <Dialog title="Tạo mã khôi phục mới" onClose={back}>
        {code ? <RecoveryCode code={code} onDone={back} /> : (
          <form className="stack" onSubmit={(e) => { e.preventDefault(); run(async () => setCode(await api.newRecoveryCode(current))); }}>
            <p>Mã cũ sẽ không dùng được nữa.</p>
            <Field label="Mật khẩu chính">{(id) => <PasswordInput id={id} value={current} onChange={(e) => setCurrent(e.target.value)} autoFocus />}</Field>
            <footer><Button onClick={back}>Huỷ</Button><Button type="submit" look="main" busy={busy} disabled={!current}>Tạo mã mới</Button></footer>
          </form>
        )}
      </Dialog>
    );

  const savePreferences = (a: number, c: number) => {
    setLockAfter(a);
    setClear(c);
    run(async () => { await api.setPreferences(a, c); onChanged(); });
  };
  return (
    <Dialog wide title="Cài đặt" onClose={onClose}>
      <div className="settings">
        <section>
          <h2>Nơi lưu</h2>
          <div className="setting">
            <span>{s?.type === "google" ? <><strong>{s.folder.name}</strong> trên Google Drive<br />{s.email}</> : <strong className="path">{s?.path}</strong>}</span>
            <div className="row">
              {s?.type === "google" && <Button busy={busy} onClick={() => run(async () => { await api.reconnectGoogle(); toast("Đã kết nối lại Google"); onChanged(); })}>Đăng nhập lại</Button>}
              <Button onClick={() => setView("storage")}>Đổi nơi lưu</Button>
            </div>
          </div>
        </section>
        {isPhone ? <ThisPhone /> : <><Browsers /><Phones /></>}
        <section>
          <h2>Bảo mật</h2>
          <div className="setting"><label htmlFor="lock">Tự khoá khi không dùng</label>
            <select id="lock" value={lockAfter} onChange={(e) => savePreferences(+e.target.value, clear)}>
              {[1, 5, 10, 30, 60, 240].map((m) => <option key={m} value={m}>{m < 60 ? `${m} phút` : `${m / 60} giờ`}</option>)}
            </select>
          </div>
          <div className="setting"><label htmlFor="clip">Xoá mật khẩu khỏi clipboard sau</label>
            <select id="clip" value={clear} onChange={(e) => savePreferences(lockAfter, +e.target.value)}>
              {[10, 30, 60, 120].map((n) => <option key={n} value={n}>{n} giây</option>)}
            </select>
          </div>
          <div className="setting"><span>Mật khẩu chính</span><Button onClick={() => setView("password")}>Đổi mật khẩu</Button></div>
          <div className="setting"><span>Mã khôi phục</span><Button onClick={() => setView("recovery")}>Tạo mã mới</Button></div>
        </section>
        <section>
          <h2>Máy này</h2>
          <div className="setting"><span>Xoá bản lưu trên máy này. Bản trên Drive vẫn còn.</span>
            <Button look="danger" onClick={() => run(async () => {
              if (await confirm("Gỡ kho khỏi máy này?", "Bạn sẽ cần mật khẩu chính hoặc mã khôi phục để mở lại từ Google Drive. Thay đổi chưa kịp đồng bộ sẽ mất.", "Gỡ khỏi máy này")) {
                await api.forget();
                onChanged();
              }
            })}>Gỡ kho</Button>
          </div>
        </section>
      </div>
    </Dialog>
  );
}

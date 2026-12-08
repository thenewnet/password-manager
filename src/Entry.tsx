import { ArrowLeft, Copy, Download, Fingerprint } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { useBack } from "./back";
import { api, isPhone, type Chosen, type Status } from "./api";
import { StoragePicker } from "./Storage";
import { Button, Field, NewPassword, PasswordInput, useFeedback, useTask } from "./ui";

function Gate({ title, children, onBack }: { title: string; children: ReactNode; onBack?: () => void }) {
  return (
    <div className="gate">
      <aside className="gate-side" aria-hidden>
        <svg viewBox="0 0 320 560">
          {[["#7C9BDD", 105, 250, -3], ["#F4B92A", 70, 30, 8], ["#3FA7A0", 170, 110, -5], ["#E2694A", 250, 10, 4]].map(
            ([color, x, y, turn]) => (
              <g key={String(color)} transform={`translate(${x} ${y}) rotate(${turn})`}>
                <path d="M0-400V22" stroke="#6E97A3" strokeWidth="2.5" />
                <circle cy="30" r="15" fill="none" stroke="#B7CCD2" strokeWidth="5" />
                <path d="M-18 42h36l20 22v108a14 14 0 0 1-14 14h-48a14 14 0 0 1-14-14V64z" fill={String(color)} />
                <circle cy="62" r="8" fill="#123C4A" />
                <path d="M-20 104h40M-20 122h26" stroke="#123C4A" strokeWidth="7" strokeLinecap="round" opacity=".75" />
              </g>
            ),
          )}
        </svg>
      </aside>
      <main className="gate-main">
        <div className="stack">
          {onBack && <Button look="quiet" className="back" onClick={onBack}><ArrowLeft size={18} /> Quay lại</Button>}
          <h1>{title}</h1>
          {children}
        </div>
      </main>
    </div>
  );
}

export function RecoveryCode({ code, onDone }: { code: string; onDone: () => void }) {
  const [kept, setKept] = useState(false);
  const { toast } = useFeedback();
  const [, run] = useTask();
  const text = `Mã khôi phục Smart Vault\n\n${code}\n\nAi có mã này và truy cập được thư mục lưu trữ đều mở được kho.\nIn ra hoặc cất ở nơi an toàn, đừng để chung trong Google Drive.\n`;
  return (
    <div className="stack">
      <p>
        Quên mật khẩu chính thì đây là cách duy nhất để mở lại kho. Không ai, kể cả nhà phát triển, khôi phục giúp bạn
        được.
      </p>
      <div className="recovery mono" data-testid="recovery">{code.split("-").map((g, i) => <span key={i}>{g}</span>)}</div>
      <div className="row">
        <Button onClick={() => run(async () => { if (await api.saveText("smart-vault-ma-khoi-phuc.txt", text)) toast("Đã lưu mã khôi phục"); })}>
          <Download size={18} /> Lưu ra file
        </Button>
        <Button onClick={() => run(async () => { await api.copyText(code); toast("Đã chép mã khôi phục"); })}>
          <Copy size={18} /> Chép
        </Button>
      </div>
      <label className="check">
        <input type="checkbox" checked={kept} onChange={(e) => setKept(e.target.checked)} />
        Tôi đã cất mã này ở nơi an toàn, ngoài máy tính này
      </label>
      <div><Button look="main" disabled={!kept} onClick={onDone}>Tiếp tục</Button></div>
    </div>
  );
}

/** Nhập mật khẩu hoặc mã khôi phục, dùng cho cả mở khoá lẫn thêm máy mới. */
function OpenForm({ action, open, recover }: {
  action: string;
  open: (password: string) => Promise<void>;
  recover: (code: string, password: string) => Promise<void>;
}) {
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [fresh, setFresh] = useState("");
  const [lost, setLost] = useState(false);
  const [busy, run] = useTask();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    const form = e.currentTarget as HTMLFormElement;
    run(async () => {
      try {
        await (lost ? recover(code, fresh) : open(password));
      } catch (error) {
        // Chọn sẵn nội dung cũ để gõ lại được ngay.
        form.querySelector("input")?.select();
        throw error;
      }
    });
  };
  return (
    <form className="stack" onSubmit={submit}>
      {lost ? (
        <>
          <Field label="Mã khôi phục">
            {(id) => <input id={id} className="mono" value={code} onChange={(e) => setCode(e.target.value)} placeholder="XXXX-XXXX-XXXX-…" spellCheck={false} />}
          </Field>
          <NewPassword onReady={setFresh} />
        </>
      ) : (
        <Field label="Mật khẩu chính">
          {(id) => <PasswordInput id={id} value={password} onChange={(e) => setPassword(e.target.value)} autoFocus />}
        </Field>
      )}
      <div className="row">
        <Button type="submit" look="main" busy={busy} disabled={lost ? !code || !fresh : !password}>
          {busy ? "Đang mở…" : lost ? "Đặt mật khẩu mới và mở" : action}
        </Button>
        <Button look="quiet" onClick={() => setLost(!lost)}>{lost ? "Dùng mật khẩu chính" : "Quên mật khẩu"}</Button>
      </div>
    </form>
  );
}

export function Setup({ status, onDone }: { status: Status; onDone: () => void }) {
  const [chosen, setChosen] = useState<Chosen | null>(null);
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [busy, run] = useTask();
  const back = () => setChosen(null);
  useBack(!!chosen && !code, back);

  if (code) return <Gate title="Cất mã khôi phục"><RecoveryCode code={code} onDone={onDone} /></Gate>;
  if (!chosen)
    return (
      <Gate title="Chọn nơi cất kho trên Google Drive của bạn">
        <p>Mọi thứ được mã hoá trên máy này trước khi lưu. Google chỉ thấy các file không đọc được.</p>
        <StoragePicker builtIn={status.built_in_google} onChosen={setChosen} />
      </Gate>
    );
  if (chosen.has_vault)
    return (
      <Gate title="Mở kho đã có" onBack={back}>
        <p>Thư mục <strong>{chosen.label}</strong> đã có một kho. Nhập mật khẩu chính bạn dùng trên máy kia.</p>
        <OpenForm action="Mở kho"
          open={async (p) => { await api.joinVault(p); onDone(); }}
          recover={async (c, p) => { await api.joinWithRecovery(c, p); onDone(); }} />
      </Gate>
    );
  return (
    <Gate title="Đặt mật khẩu chính" onBack={back}>
      <p>Đây là mật khẩu duy nhất bạn cần nhớ. Kho sẽ nằm ở <strong>{chosen.label}</strong>.</p>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); run(async () => setCode(await api.createVault(password))); }}>
        <NewPassword onReady={setPassword} />
        <div><Button type="submit" look="main" busy={busy} disabled={!password}>{busy ? "Đang tạo kho…" : "Tạo kho"}</Button></div>
      </form>
    </Gate>
  );
}

/** `askNow`: hỏi vân tay ngay. Người dùng vừa tự bấm khoá thì không hỏi. */
export function Locked({ askNow, onDone }: { askNow: boolean; onDone: () => void }) {
  const { confirm } = useFeedback();
  const [, run] = useTask();
  const [biometric, setBiometric] = useState(false);
  const asked = useRef(false);
  const byBiometric = () => run(async () => { await api.unlockBiometric(); onDone(); });
  useEffect(() => {
    if (!isPhone || asked.current) return;
    asked.current = true;
    api.phoneInfo().then((info) => {
      setBiometric(info.biometric_enabled);
      if (info.biometric_enabled && askNow && document.visibilityState === "visible") byBiometric();
    }, () => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // Quay lại ứng dụng thì hỏi luôn.
  useEffect(() => {
    if (!biometric) return;
    let left = 0;
    const change = () => {
      if (document.visibilityState === "hidden") left = Date.now();
      else if (left && Date.now() - left > 1000) byBiometric();
    };
    document.addEventListener("visibilitychange", change);
    return () => document.removeEventListener("visibilitychange", change);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [biometric]);
  return (
    <Gate title="Mở khoá Smart Vault">
      {biometric && <Button look="main" onClick={byBiometric}><Fingerprint size={20} /> Mở bằng vân tay hoặc khuôn mặt</Button>}
      <OpenForm action="Mở khoá"
        open={async (p) => { await api.unlock(p); onDone(); }}
        recover={async (c, p) => { await api.unlockWithRecovery(c, p); onDone(); }} />
      <Button look="quiet" className="back" onClick={() => run(async () => {
        if (await confirm("Gỡ kho khỏi máy này?",
          "Bản trên Google Drive vẫn còn và mở lại được bằng mật khẩu chính. Thay đổi chưa kịp đồng bộ từ máy này sẽ mất.",
          "Gỡ khỏi máy này")) { await api.forget(); onDone(); }
      })}>Dùng kho khác</Button>
    </Gate>
  );
}

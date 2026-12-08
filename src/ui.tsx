import { Eye, EyeOff, FileKey2, Globe, Server, StickyNote, X } from "lucide-react";
import {
  createContext, useCallback, useContext, useEffect, useId, useRef, useState,
  type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode,
} from "react";
import { useBack } from "./back";
import { errorText, MIN_PASSWORD, type Kind } from "./api";

export const KINDS: Record<Kind, { label: string; plural: string; icon: typeof Globe }> = {
  login: { label: "Đăng nhập web", plural: "Đăng nhập web", icon: Globe },
  server: { label: "Máy chủ, VPS", plural: "Máy chủ, VPS", icon: Server },
  key: { label: "File khoá", plural: "File khoá", icon: FileKey2 },
  note: { label: "Ghi chú", plural: "Ghi chú", icon: StickyNote },
};

/** Thẻ treo chìa khoá, màu theo loại. */
export function KeyTag({ kind, large }: { kind: Kind; large?: boolean }) {
  const Icon = KINDS[kind].icon;
  return (
    <span className={`tag tag-${kind}${large ? " tag-large" : ""}`} aria-hidden>
      <Icon size={large ? 24 : 16} strokeWidth={2.1} />
    </span>
  );
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & { look?: "main" | "plain" | "danger" | "quiet"; busy?: boolean };

export function Button({ look = "plain", busy, disabled, className = "", ...rest }: ButtonProps) {
  return <button type="button" {...rest} disabled={disabled || busy} aria-busy={busy} className={`btn btn-${look} ${className}`} />;
}

export function IconButton({ label, ...rest }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return <button type="button" {...rest} className="icon-btn" aria-label={label} title={label} />;
}

export function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      {children(id)}
      {hint && <p className="hint">{hint}</p>}
    </div>
  );
}

export function PasswordInput(props: InputHTMLAttributes<HTMLInputElement>) {
  const [shown, setShown] = useState(false);
  return (
    <span className="with-icon">
      <input {...props} type={shown ? "text" : "password"} spellCheck={false} autoComplete="off" className="mono" />
      <IconButton label={shown ? "Ẩn" : "Hiện"} onClick={() => setShown(!shown)}>
        {shown ? <EyeOff size={18} /> : <Eye size={18} />}
      </IconButton>
    </span>
  );
}

/** Hai ô mật khẩu mới; gọi onReady với giá trị hợp lệ hoặc chuỗi rỗng. */
export function NewPassword({ onReady }: { onReady: (value: string) => void }) {
  const [first, setFirst] = useState("");
  const [again, setAgain] = useState("");
  const length = [...first].length;
  const ok = length >= MIN_PASSWORD && first === again;
  useEffect(() => onReady(ok ? first : ""), [ok, first, onReady]);
  return (
    <>
      <Field
        label="Mật khẩu chính"
        hint={
          length > 0 && length < MIN_PASSWORD
            ? `Còn thiếu ${MIN_PASSWORD - length} ký tự.`
            : "Ít nhất 12 ký tự. Bốn, năm từ không liên quan nhau vừa dễ nhớ vừa khó đoán."
        }
      >
        {(id) => <PasswordInput id={id} value={first} onChange={(e) => setFirst(e.target.value)} autoFocus />}
      </Field>
      <Field label="Nhập lại mật khẩu chính" hint={again && first !== again ? "Hai lần nhập chưa giống nhau." : undefined}>
        {(id) => <PasswordInput id={id} value={again} onChange={(e) => setAgain(e.target.value)} />}
      </Field>
    </>
  );
}

export function Dialog({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useBack(true, onClose);
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  return (
    <dialog ref={ref} aria-labelledby={id} className={wide ? "wide" : ""} onCancel={(e) => { e.preventDefault(); onClose(); }}>
      <header>
        <h2 id={id}>{title}</h2>
        <IconButton label="Đóng" onClick={onClose}><X size={20} /></IconButton>
      </header>
      {children}
    </dialog>
  );
}

// ---------- Thông báo và hỏi xác nhận ----------

interface Toast { id: number; text: string; bad: boolean }
interface Question { title: string; text: string; action: string; resolve: (yes: boolean) => void }
interface Feedback {
  toast: (text: string) => void;
  fail: (e: unknown) => void;
  confirm: (title: string, text: string, action: string) => Promise<boolean>;
}

const Context = createContext<Feedback | null>(null);
export const useFeedback = () => useContext(Context)!;

export function FeedbackProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [question, setQuestion] = useState<Question | null>(null);
  const next = useRef(0);
  const push = useCallback((text: string, bad: boolean) => {
    const id = next.current++;
    setToasts((t) => [...t.slice(-2), { id, text, bad }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), bad ? 7000 : 3000);
  }, []);
  const [value] = useState<Feedback>(() => ({
    toast: (text) => push(text, false),
    fail: (e) => push(errorText(e), true),
    confirm: (title, text, action) => new Promise((resolve) => setQuestion({ title, text, action, resolve })),
  }));
  const answer = (yes: boolean) => {
    question?.resolve(yes);
    setQuestion(null);
  };
  return (
    <Context value={value}>
      {children}
      {question && (
        <Dialog title={question.title} onClose={() => answer(false)}>
          <p>{question.text}</p>
          <footer>
            <Button onClick={() => answer(false)}>Huỷ</Button>
            <Button look="danger" onClick={() => answer(true)}>{question.action}</Button>
          </footer>
        </Dialog>
      )}
      <div className="toasts" role="status">
        {toasts.map((t) => <div key={t.id} className={t.bad ? "toast bad" : "toast"}>{t.text}</div>)}
      </div>
    </Context>
  );
}

/** Chạy một thao tác, báo lỗi nếu có, và cho biết đang bận. */
export function useTask() {
  const { fail } = useFeedback();
  const [busy, setBusy] = useState(false);
  const run = useCallback(async (f: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await f();
    } catch (e) {
      // Lời nhắn rỗng nghĩa là người dùng tự bấm huỷ.
      if (errorText(e)) fail(e);
    } finally {
      setBusy(false);
    }
  }, [fail]);
  return [busy, run] as const;
}

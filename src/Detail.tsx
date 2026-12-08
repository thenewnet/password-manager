import { ClipboardCopy, Copy, Download, ExternalLink, Eye, EyeOff, FileText, Paperclip, Pencil, RotateCcw, Terminal, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { api, isPhone, dateTime, fileSize, type Detail as Data, type FileInfo, type FileKind } from "./api";
import { Button, Dialog, IconButton, KeyTag, KINDS, useFeedback, useTask } from "./ui";

const FILE_KINDS: Record<FileKind, string> = {
  age: "Khoá age", ssh: "Khoá SSH", pem: "Khoá hoặc chứng chỉ PEM", env: "Biến môi trường",
  kubeconfig: "Kubeconfig", putty: "Khoá PuTTY", other: "File",
};

function Line({ label, children, actions }: { label: string; children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="line">
      <dt>{label}</dt>
      <dd>{children}</dd>
      <div className="line-actions">{actions}</div>
    </div>
  );
}

function useCopy() {
  const { toast } = useFeedback();
  const [, run] = useTask();
  return {
    text: (value: string, what: string) => run(async () => { await api.copyText(value); toast(`Đã chép ${what}`); }),
    secret: (f: () => Promise<number>, what: string) =>
      run(async () => { const s = await f(); toast(`Đã chép ${what}. Clipboard tự xoá sau ${s} giây`); }),
  };
}

function Secret({ id, field, label }: { id: string; field: number | null; label: string }) {
  const [value, setValue] = useState<string | null>(null);
  const copy = useCopy();
  const [, run] = useTask();
  useEffect(() => {
    if (value === null) return;
    const t = setTimeout(() => setValue(null), 30_000);
    return () => clearTimeout(t);
  }, [value]);
  return (
    <Line label={label} actions={
      <>
        <IconButton label={value === null ? `Hiện ${label.toLowerCase()}` : `Ẩn ${label.toLowerCase()}`}
          onClick={() => (value === null ? run(async () => setValue(await api.reveal(id, field))) : setValue(null))}>
          {value === null ? <Eye size={18} /> : <EyeOff size={18} />}
        </IconButton>
        <IconButton label={`Chép ${label.toLowerCase()}`} onClick={() => copy.secret(() => api.copySecret(id, field), label.toLowerCase())}>
          <Copy size={18} />
        </IconButton>
      </>
    }>
      <span className="mono secret">{value ?? "••••••••••••"}</span>
    </Line>
  );
}

function FileRow({ file, readOnly, onChanged }: { file: FileInfo; readOnly: boolean; onChanged: () => void }) {
  const [preview, setPreview] = useState<string | null>(null);
  const copy = useCopy();
  const { toast, confirm } = useFeedback();
  const [, run] = useTask();
  return (
    <li className="file">
      <div className="file-info">
        <strong>{file.name}</strong>
        <span>{FILE_KINDS[file.kind]}, {fileSize(file.size)}, thêm {dateTime(file.created_at)}</span>
        {file.public_key && (
          <button type="button" className="link mono" title="Chép khoá công khai" onClick={() => copy.text(file.public_key!, "khoá công khai")}>
            {file.public_key}
          </button>
        )}
      </div>
      <div className="line-actions">
        <IconButton label={`Xem ${file.name}`} onClick={() => run(async () => {
          const text = await api.previewFile(file.id);
          if (text === null) toast("File này không phải dạng chữ. Hãy lưu ra máy để mở.");
          else setPreview(text);
        })}><FileText size={18} /></IconButton>
        <IconButton label={`Chép nội dung ${file.name}`} onClick={() => copy.secret(() => api.copyFile(file.id), "nội dung file")}><ClipboardCopy size={18} /></IconButton>
        <IconButton label={`Lưu ${file.name} ra máy`} onClick={() => run(async () => { if (await api.exportFile(file.id)) toast(`Đã lưu ${file.name}`); })}><Download size={18} /></IconButton>
        {!readOnly && (
          <IconButton label={`Xoá ${file.name}`} onClick={() => run(async () => {
            if (await confirm(`Xoá ${file.name}?`, "File bị xoá khỏi mọi máy và khỏi Google Drive, không lấy lại được từ Smart Vault.", "Xoá file")) {
              await api.deleteFile(file.id);
              onChanged();
            }
          })}><Trash2 size={18} /></IconButton>
        )}
      </div>
      {preview !== null && (
        <Dialog wide title={file.name} onClose={() => setPreview(null)}>
          <pre className="mono preview">{preview}</pre>
          <footer><Button look="main" onClick={() => setPreview(null)}>Đóng</Button></footer>
        </Dialog>
      )}
    </li>
  );
}

function sshCommand(d: Data["data"]) {
  const port = d.port && d.port !== "22" ? ` -p ${d.port}` : "";
  return `ssh${port} ${d.username ? `${d.username}@` : ""}${d.host}`;
}

export function Detail({ id, version, onEdit, onChanged }: { id: string; version: number; onEdit: () => void; onChanged: () => void }) {
  const [item, setItem] = useState<Data | null>(null);
  const { toast, confirm, fail } = useFeedback();
  const [busy, run] = useTask();
  const copy = useCopy();
  const load = useCallback(() => api.get(id).then(setItem, (e) => { setItem(null); fail(e); onChanged(); }), [id, fail, onChanged]);
  useEffect(() => void load(), [load, version]);
  if (!item || item.id !== id) return null;

  const d = item.data;
  const changed = (text: string) => { toast(text); onChanged(); };
  // Bản Android ghi ứng dụng đã liên kết thành android://chứng-chỉ@tên.gói trong cùng ô địa chỉ.
  const addresses = d.url.split(/[,\s]+/).filter(Boolean);
  const apps = addresses.filter((a) => a.startsWith("android://")).map((a) => a.split("@")[1]);
  const sites = addresses.filter((a) => !a.startsWith("android://"));
  const firstUrl = sites[0] ?? "";
  const href = /^https?:\/\//.test(firstUrl) ? firstUrl : `https://${firstUrl}`;
  const plain = (label: string, value: string, extra?: ReactNode) => value && (
    <Line label={label} actions={<>{extra}<IconButton label={`Chép ${label.toLowerCase()}`} onClick={() => copy.text(value, label.toLowerCase())}><Copy size={18} /></IconButton></>}>
      {value}
    </Line>
  );

  return (
    <article className="detail">
      <header>
        <KeyTag kind={d.kind} large />
        <div className="detail-title">
          <h1>{d.title}</h1>
          <p>{KINDS[d.kind].label}, sửa {dateTime(item.updated_at)}</p>
        </div>
        {item.trashed ? (
          <div className="row">
            <Button busy={busy} onClick={() => run(async () => { await api.setTrashed(id, false); changed("Đã khôi phục"); })}><RotateCcw size={18} /> Khôi phục</Button>
            <Button look="danger" busy={busy} onClick={() => run(async () => {
              if (await confirm(`Xoá vĩnh viễn ${d.title}?`, "Mục này, lịch sử và mọi file đính kèm bị xoá trên tất cả các máy. Không thể hoàn tác.", "Xoá vĩnh viễn")) {
                await api.purge(id);
                changed("Đã xoá vĩnh viễn");
              }
            })}>Xoá vĩnh viễn</Button>
          </div>
        ) : (
          <div className="row">
            <Button onClick={onEdit}><Pencil size={18} /> Sửa</Button>
            <IconButton label="Chuyển vào thùng rác" onClick={() => run(async () => { await api.setTrashed(id, true); changed("Đã chuyển vào thùng rác"); })}><Trash2 size={18} /></IconButton>
          </div>
        )}
      </header>

      <dl>
        {plain("Địa chỉ máy chủ", d.host && d.port ? `${d.host}:${d.port}` : d.host)}
        {plain("Tên đăng nhập", d.username)}
        {item.has_password && <Secret key={`p${item.updated_at}`} id={id} field={null} label="Mật khẩu" />}
        {plain("Trang web", sites.join(", "), <IconButton label="Mở trang web" onClick={() => run(() => api.openUrl(href))}><ExternalLink size={18} /></IconButton>)}
        {apps.length > 0 && <Line label="Ứng dụng Android">{apps.join(", ")}</Line>}
        {d.host && (
          <Line label="Lệnh SSH" actions={<IconButton label="Chép lệnh SSH" onClick={() => copy.text(sshCommand(d), "lệnh SSH")}><Terminal size={18} /></IconButton>}>
            <code className="mono">{sshCommand(d)}</code>
          </Line>
        )}
        {d.fields.map((f, i) => f.secret
          ? <Secret key={`${i}-${item.updated_at}`} id={id} field={i} label={f.label || "Trường bí mật"} />
          : <div key={i} className="contents">{plain(f.label || "Trường khác", f.value)}</div>)}
        {d.notes && <Line label="Ghi chú"><span className="notes">{d.notes}</span></Line>}
        {d.tags.length > 0 && <Line label="Nhãn">{d.tags.join(", ")}</Line>}
      </dl>

      <section>
        <h2>File đính kèm</h2>
        {item.files.length > 0 && <ul className="files">{item.files.map((f) => <FileRow key={f.id} file={f} readOnly={item.trashed} onChanged={onChanged} />)}</ul>}
        {!item.trashed && (
          <button type="button" className="drop-hint" disabled={busy} onClick={() => run(async () => {
            if (await api.attachPicked(id)) changed("Đã thêm file");
          })}>
            <Paperclip size={18} /> {isPhone ? "Chọn file .agekey, khoá SSH, .pem, .env" : "Kéo file .agekey, khoá SSH, .pem, .env vào đây hoặc bấm để chọn"}
          </button>
        )}
      </section>

      {item.history.length > 0 && (
        <details className="history">
          <summary>Lịch sử ({item.history.length})</summary>
          <ul>
            {item.history.map((r) => (
              <li key={`${r.stamp.at}${r.stamp.device}`}>
                <div><strong>{dateTime(r.stamp.at)}</strong><span>{r.title}{r.username && `, ${r.username}`}</span></div>
                <div className="line-actions">
                  {r.has_password && <Button look="quiet" onClick={() => copy.secret(() => api.copySecret(id, null, r.stamp), "mật khẩu cũ")}>Chép mật khẩu</Button>}
                  {!item.trashed && <Button look="quiet" onClick={() => run(async () => { await api.restore(id, r.stamp); changed("Đã dùng lại bản cũ"); })}>Dùng lại bản này</Button>}
                </div>
              </li>
            ))}
          </ul>
        </details>
      )}
    </article>
  );
}

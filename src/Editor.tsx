import { Plus, RefreshCw, Trash2, WandSparkles } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api, type EntryData, type GeneratorOptions, type Kind } from "./api";
import { Button, Field, IconButton, KeyTag, KINDS, PasswordInput, useFeedback, useTask } from "./ui";

const EMPTY: EntryData = { kind: "login", title: "", username: "", password: "", url: "", host: "", port: "", notes: "", tags: [], fields: [] };

function Generator({ onUse }: { onUse: (p: string) => void }) {
  const [opt, setOpt] = useState<GeneratorOptions>({ length: 20, uppercase: true, digits: true, symbols: true, readable: false });
  const [value, setValue] = useState("");
  const { fail } = useFeedback();
  const roll = useCallback(() => api.generate(opt).then(setValue, fail), [opt, fail]);
  useEffect(() => void roll(), [roll]);
  const toggle = (key: "uppercase" | "digits" | "symbols" | "readable", label: string) => (
    <label className="check"><input type="checkbox" checked={opt[key]} onChange={(e) => setOpt({ ...opt, [key]: e.target.checked })} />{label}</label>
  );
  return (
    <div className="generator">
      <div className="generated"><output className="mono">{value}</output><IconButton label="Tạo mật khẩu khác" onClick={roll}><RefreshCw size={18} /></IconButton></div>
      <label className="range">Độ dài {opt.length}
        <input type="range" min={8} max={64} value={opt.length} onChange={(e) => setOpt({ ...opt, length: +e.target.value })} />
      </label>
      <div className="checks">{toggle("uppercase", "Chữ hoa")}{toggle("digits", "Số")}{toggle("symbols", "Ký hiệu")}{toggle("readable", "Bỏ ký tự dễ nhầm")}</div>
      <div><Button onClick={() => onUse(value)}>Dùng mật khẩu này</Button></div>
    </div>
  );
}

export function Editor({ id, kind, onSaved, onCancel }: { id: string | null; kind: Kind; onSaved: (id: string) => void; onCancel: () => void }) {
  const [data, setData] = useState<EntryData | null>(id ? null : { ...EMPTY, kind });
  const [tags, setTags] = useState("");
  const [making, setMaking] = useState(false);
  const { toast, fail } = useFeedback();
  const [busy, run] = useTask();
  useEffect(() => {
    if (id) api.getData(id).then((d) => { setData(d); setTags(d.tags.join(", ")); }, (e) => { fail(e); onCancel(); });
  // Chỉ nạp một lần: đồng bộ nền không được ghi đè những gì đang gõ.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);
  if (!data) return null;

  const set = (patch: Partial<EntryData>) => setData({ ...data, ...patch });
  const setField = (i: number, patch: object) => set({ fields: data.fields.map((f, n) => (n === i ? { ...f, ...patch } : f)) });
  const input = (key: "title" | "username" | "url" | "host" | "port", label: string, props: object = {}, hint?: string) => (
    <Field label={label} hint={hint}>
      {(fid) => <input id={fid} value={data[key]} onChange={(e) => set({ [key]: e.target.value })} spellCheck={false} autoComplete="off" {...props} />}
    </Field>
  );
  const save = () => run(async () => {
    const clean = {
      ...data,
      tags: [...new Set(tags.split(",").map((t) => t.trim()).filter(Boolean))],
      fields: data.fields.filter((f) => f.label || f.value),
    };
    const saved = await api.save(id, clean);
    toast("Đã lưu");
    onSaved(saved);
  });
  const { kind: k } = data;

  return (
    <form className="editor" onSubmit={(e) => { e.preventDefault(); save(); }}>
      <header>
        <h1>{id ? "Sửa mục" : "Thêm mục mới"}</h1>
        <div className="row"><Button onClick={onCancel}>Huỷ</Button><Button type="submit" look="main" busy={busy} disabled={!data.title.trim()}>Lưu</Button></div>
      </header>
      <div className="kinds" role="radiogroup" aria-label="Loại mục">
        {(Object.keys(KINDS) as Kind[]).map((x) => (
          <button key={x} type="button" role="radio" aria-checked={k === x} onClick={() => set({ kind: x })}><KeyTag kind={x} />{KINDS[x].label}</button>
        ))}
      </div>
      {input("title", "Tên", { autoFocus: !id, placeholder: { login: "GitHub", server: "VPS Hostinger", key: "Khoá age production", note: "Ghi chú wifi" }[k] })}
      {k === "server" && <div className="pair">{input("host", "Địa chỉ IP hoặc tên miền")}{input("port", "Cổng SSH", { placeholder: "22", inputMode: "numeric" })}</div>}
      {k !== "note" && k !== "key" && input("username", "Tên đăng nhập")}
      {k !== "note" && (
        <Field label={k === "key" ? "Mật khẩu của khoá (passphrase), nếu có" : "Mật khẩu"}>
          {(fid) => (
            <div className="row nowrap">
              <PasswordInput id={fid} value={data.password} onChange={(e) => set({ password: e.target.value })} />
              <Button aria-expanded={making} onClick={() => setMaking(!making)}><WandSparkles size={18} /> Tạo</Button>
            </div>
          )}
        </Field>
      )}
      {making && k !== "note" && <Generator onUse={(password) => { set({ password }); setMaking(false); }} />}
      {(k === "login" || k === "server") && input("url", k === "server" ? "Trang quản trị" : "Trang web", { placeholder: "https://" },
        "Tiện ích trình duyệt dùng địa chỉ này để tự điền. Nhiều địa chỉ thì cách nhau bằng dấu phẩy.")}
      <Field label="Ghi chú">{(fid) => <textarea id={fid} rows={k === "note" ? 10 : 4} value={data.notes} onChange={(e) => set({ notes: e.target.value })} />}</Field>
      <Field label="Nhãn" hint="Cách nhau bằng dấu phẩy, ví dụ: production, khách hàng">{(fid) => <input id={fid} value={tags} onChange={(e) => setTags(e.target.value)} />}</Field>
      {data.fields.map((f, i) => (
        <div className="custom" key={i}>
          <input aria-label="Tên trường" placeholder="Tên trường" value={f.label} onChange={(e) => setField(i, { label: e.target.value })} />
          {f.secret
            ? <PasswordInput aria-label="Giá trị" placeholder="Giá trị" value={f.value} onChange={(e) => setField(i, { value: e.target.value })} />
            : <input aria-label="Giá trị" placeholder="Giá trị" value={f.value} onChange={(e) => setField(i, { value: e.target.value })} />}
          <label className="check"><input type="checkbox" checked={f.secret} onChange={(e) => setField(i, { secret: e.target.checked })} />Bí mật</label>
          <IconButton label="Bỏ trường này" onClick={() => set({ fields: data.fields.filter((_, n) => n !== i) })}><Trash2 size={18} /></IconButton>
        </div>
      ))}
      <div><Button look="quiet" onClick={() => set({ fields: [...data.fields, { label: "", value: "", secret: true }] })}><Plus size={18} /> Thêm trường, ví dụ API token</Button></div>
    </form>
  );
}

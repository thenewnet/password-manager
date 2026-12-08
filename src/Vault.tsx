import { listen, TauriEvent } from "@tauri-apps/api/event";
import { AlertTriangle, ArrowLeft, Check, FilePlus2, Layers, Lock, Paperclip, Plus, RefreshCw, Search, Settings as Gear, Tag, Trash2 } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useBack } from "./back";
import { ago, api, isPhone, fold, type Kind, type Status, type Summary, type SyncStatus } from "./api";
import { Detail } from "./Detail";
import { Editor } from "./Editor";
import { Settings } from "./Settings";
import { Button, KeyTag, KINDS, useFeedback, useTask } from "./ui";

type Filter = { by: "all" } | { by: "trash" } | { by: "kind"; kind: Kind } | { by: "tag"; tag: string };
interface Drop { paths: string[]; position: { x: number; y: number } }

function SyncLine({ sync, google, onReconnected }: { sync: SyncStatus; google: boolean; onReconnected: () => void }) {
  const [busy, run] = useTask();
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), 30_000);
    return () => clearInterval(t);
  }, []);
  const problem = sync.state === "error" ? sync.message : sync.warnings[0];
  if (problem)
    return (
      <div className="sync bad">
        <AlertTriangle size={18} /><span>{problem}</span>
        {sync.code === "auth_expired" && google
          ? <Button busy={busy} onClick={() => run(async () => { await api.reconnectGoogle(); onReconnected(); })}>{busy ? "Đang chờ đăng nhập…" : "Kết nối lại"}</Button>
          : <Button onClick={() => run(api.syncNow)}>Thử lại</Button>}
      </div>
    );
  return (
    <button type="button" className="sync" title="Đồng bộ ngay" onClick={() => run(api.syncNow)}>
      {sync.state === "running" ? <RefreshCw size={18} className="spin" /> : <Check size={18} />}
      <span>{sync.state === "running" ? "Đang đồng bộ" : sync.at ? `Đã đồng bộ ${ago(sync.at)}` : "Chưa đồng bộ"}</span>
    </button>
  );
}

export function Vault({ status, refresh }: { status: Status; refresh: () => void }) {
  const [items, setItems] = useState<Summary[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [version, setVersion] = useState(0);
  const [filter, setFilter] = useState<Filter>({ by: "all" });
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ id: string | null; kind: Kind } | null>(null);
  const [settings, setSettings] = useState(false);
  const [sync, setSync] = useState(status.sync);
  const [dragging, setDragging] = useState<"new" | "attach" | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const paneRef = useRef<HTMLElement>(null);
  const { toast, fail } = useFeedback();
  const [, run] = useTask();

  const reload = useCallback(() => {
    api.list().then((list) => { setItems(list); setLoaded(true); setVersion((v) => v + 1); }, () => {});
  }, []);
  useEffect(reload, [reload]);
  useEffect(() => {
    const stops = [listen<SyncStatus>("sync", (e) => setSync(e.payload)), listen("changed", reload)];
    return () => stops.forEach((s) => s.then((f) => f()));
  }, [reload]);

  const current = items.find((i) => i.id === selected) ?? null;
  useBack(!!current, () => setSelected(null));
  useBack(!!editing, () => setEditing(null));
  const canAttach = !!current && !current.trashed && !editing;

  // Thả file: lên mục đang mở thì đính vào mục đó, chỗ khác thì tạo mục mới.
  useEffect(() => {
    if (editing || settings) return;
    const zone = (p: Drop["position"]) => {
      const left = paneRef.current?.getBoundingClientRect().left ?? Infinity;
      return canAttach && p.x / devicePixelRatio >= left ? "attach" as const : "new" as const;
    };
    const move = (e: { payload: Drop }) => setDragging(zone(e.payload.position));
    const stops = [
      listen<Drop>(TauriEvent.DRAG_ENTER, move),
      listen<Drop>(TauriEvent.DRAG_OVER, move),
      listen(TauriEvent.DRAG_LEAVE, () => setDragging(null)),
      listen<Drop>(TauriEvent.DRAG_DROP, async (e) => {
        setDragging(null);
        const attach = zone(e.payload.position) === "attach";
        if (!e.payload.paths.length) return;
        try {
          const id = await api.addFiles(attach ? selected : null, e.payload.paths);
          toast(attach ? "Đã thêm file" : "Đã tạo mục mới");
          if (!attach) { setFilter({ by: "all" }); setQuery(""); }
          setSelected(id);
          reload();
        } catch (err) { fail(err); }
      }),
    ];
    return () => stops.forEach((s) => s.then((f) => f()));
  }, [canAttach, selected, editing, settings, reload, toast, fail]);

  const start = useCallback((kind: Kind) => setEditing({ id: null, kind }), []);
  const kindForNew: Kind = filter.by === "kind" ? filter.kind : "login";
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || document.querySelector("dialog[open]")) return;
      const act = { f: () => searchRef.current?.focus(), n: () => !editing && start(kindForNew), l: () => run(api.lock) }[e.key.toLowerCase()];
      if (act) { e.preventDefault(); act(); }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [editing, kindForNew, start, run]);

  const live = useMemo(() => items.filter((i) => !i.trashed), [items]);
  const tags = useMemo(() => [...new Set(live.flatMap((i) => i.tags))].sort((a, b) => a.localeCompare(b, "vi")), [live]);
  const shown = useMemo(() => {
    const words = fold(query).split(/\s+/).filter(Boolean);
    return (filter.by === "trash" ? items.filter((i) => i.trashed) : live)
      .filter((i) => filter.by === "kind" ? i.kind === filter.kind : filter.by === "tag" ? i.tags.includes(filter.tag) : true)
      .filter((i) => {
        const text = fold([i.title, i.username, i.host, i.url, ...i.tags, ...i.files].join(" "));
        return words.every((w) => text.includes(w));
      })
      .sort((a, b) => a.title.localeCompare(b.title, "vi", { numeric: true }));
  }, [items, live, filter, query]);

  const nav = (f: Filter, label: string, icon: React.ReactNode, count: number) => (
    <button key={label} type="button" aria-current={JSON.stringify(f) === JSON.stringify(filter)} onClick={() => setFilter(f)}>
      {icon}<span>{label}</span><em>{count || ""}</em>
    </button>
  );

  return (
    <div className={current || editing ? "vault pane-open" : "vault"}>
      <nav className="side" aria-label="Danh mục">
        <div className="filters">
        {nav({ by: "all" }, "Tất cả", <Layers size={18} />, live.length)}
        {(Object.keys(KINDS) as Kind[]).map((k) => {
          const Icon = KINDS[k].icon;
          return nav({ by: "kind", kind: k }, KINDS[k].plural, <Icon size={18} />, live.filter((i) => i.kind === k).length);
        })}
        {tags.length > 0 && <div className="side-group" role="group" aria-label="Nhãn">
          {tags.map((t) => nav({ by: "tag", tag: t }, t, <Tag size={18} />, live.filter((i) => i.tags.includes(t)).length))}
        </div>}
        <div className="side-group">{nav({ by: "trash" }, "Thùng rác", <Trash2 size={18} />, items.length - live.length)}</div>
        </div>
        <div className="side-end">
          <SyncLine sync={sync} google={status.storage?.type === "google"} onReconnected={refresh} />
          <button type="button" onClick={() => setSettings(true)}><Gear size={18} /><span>Cài đặt</span></button>
          <button type="button" onClick={() => run(api.lock)} title="Ctrl+L"><Lock size={18} /><span>Khoá kho</span></button>
        </div>
      </nav>

      <section className="list" aria-label="Danh sách mục">
        <div className="list-top">
          <label className="search"><Search size={18} /><input ref={searchRef} type="search" placeholder="Tìm kiếm" aria-label="Tìm kiếm" value={query} onChange={(e) => setQuery(e.target.value)} /></label>
          <Button look="main" title="Ctrl+N" disabled={!!editing} onClick={() => start(kindForNew)}><Plus size={18} /> Thêm</Button>
        </div>
        <ul>
          {shown.map((i) => (
            <li key={i.id}>
              <button type="button" aria-current={i.id === selected && !editing} disabled={!!editing} onClick={() => setSelected(i.id)}>
                <KeyTag kind={i.kind} />
                <span className="item-text"><strong>{i.title}</strong><span>{[i.username, i.host].filter(Boolean).join(" @ ") || i.files[0] || i.url || KINDS[i.kind].label}</span></span>
                {i.files.length > 0 && <Paperclip size={15} aria-label={`${i.files.length} file`} />}
              </button>
            </li>
          ))}
        </ul>
        {loaded && !live.length && filter.by !== "trash" && <div className="none only-narrow"><p>Kho đang trống. Bấm Thêm để cất mật khẩu hoặc file khoá đầu tiên.</p></div>}
        {loaded && !shown.length && (live.length > 0 || filter.by === "trash") && <p className="none">{query ? `Không có mục nào khớp "${query}".` : filter.by === "trash" ? "Thùng rác trống." : "Chưa có mục nào ở đây."}</p>}
      </section>

      <main className="pane" ref={paneRef}>
        {editing ? (
          <Editor key={editing.id ?? "new"} id={editing.id} kind={editing.kind} onCancel={() => setEditing(null)}
            onSaved={(id) => { setEditing(null); setSelected(id); reload(); }} />
        ) : current ? (<>
          <Button look="quiet" className="only-narrow" onClick={() => setSelected(null)}><ArrowLeft size={20} /> Danh sách</Button>
          <Detail key={current.id} id={current.id} version={version} onEdit={() => setEditing({ id: current.id, kind: current.kind })} onChanged={reload} /></>
        ) : loaded && (
          <div className="empty">
            <FilePlus2 size={40} strokeWidth={1.5} />
            <h1>{live.length ? "Chọn một mục để xem" : "Kho đang trống"}</h1>
            <p>{isPhone ? "Thêm mật khẩu ở đây, hoặc đăng nhập một ứng dụng rồi chọn lưu." : "Kéo thả file khoá như .agekey, id_ed25519 hoặc .pem vào cửa sổ để cất ngay."}</p>
            {!live.length && <div className="row"><Button onClick={() => start("login")}>Thêm mật khẩu web</Button><Button onClick={() => start("server")}>Thêm máy chủ</Button></div>}
          </div>
        )}
      </main>

      {dragging && <div className={`dropping ${dragging}`}><strong>{dragging === "attach" ? `Đính vào ${current?.title}` : "Tạo mục mới từ file này"}</strong></div>}
      {settings && <Settings status={status} onClose={() => setSettings(false)} onChanged={refresh} />}
    </div>
  );
}

import { ExternalLink, Folder, FolderOpen, LogIn } from "lucide-react";
import { useEffect, useState } from "react";
import { api, type Chosen, type DriveFolder } from "./api";
import { Button, Field, useTask } from "./ui";

const CONSOLE = "https://console.cloud.google.com";

function Guide({ onReady }: { onReady: () => void }) {
  const [, run] = useTask();
  const link = (path: string, text: string) => (
    <button type="button" className="link" onClick={() => run(() => api.openUrl(CONSOLE + path))}>
      {text} <ExternalLink size={14} />
    </button>
  );
  return (
    <>
      <p>
        Google yêu cầu mỗi ứng dụng có một mã nhận diện. Bạn tạo mã này một lần, miễn phí, mất khoảng năm phút. Mã là
        của riêng bạn nên không ai khác đứng giữa bạn và Drive.
      </p>
      <ol className="steps">
        <li>{link("/projectcreate", "Tạo một project")} và đặt tên bất kỳ, ví dụ Smart Vault.</li>
        <li>{link("/apis/library/drive.googleapis.com", "Mở trang Google Drive API")} rồi bấm Enable.</li>
        <li>
          {link("/auth/overview", "Thiết lập màn hình đăng nhập")}: điền tên ứng dụng, email của bạn, chọn External.
        </li>
        <li>
          {link("/auth/audience", "Mở trang Audience")} và bấm Publish app. Nếu nút này bị mờ, thêm email của bạn vào
          Test users; khi đó Google sẽ bắt đăng nhập lại sau mỗi 7 ngày.
        </li>
        <li>
          {link("/auth/clients/create", "Tạo OAuth client")}, chọn loại <strong>Desktop app</strong>, rồi tải file JSON.
        </li>
      </ol>
      <Button look="main" onClick={() => run(async () => { if (await api.pickGoogleClient()) onReady(); })}>
        Chọn file JSON vừa tải
      </Button>
    </>
  );
}

function GoogleStorage({ builtIn, onChosen }: { builtIn: boolean; onChosen: (c: Chosen) => void }) {
  const [ready, setReady] = useState(builtIn);
  const [account, setAccount] = useState<{ email: string; folders: DriveFolder[] } | null>(null);
  const [name, setName] = useState("Smart Vault");
  const [busy, run] = useTask();

  if (account)
    return (
      <>
        <p>Đã đăng nhập {account.email}.</p>
        {account.folders.length > 0 && (
          <div className="choices">
            <h3>Dùng thư mục đã có</h3>
            {account.folders.map((f) => (
              <button key={f.id} type="button" className="choice" disabled={busy}
                onClick={() => run(async () => onChosen(await api.googleUseFolder(f.id, f.name)))}>
                <Folder size={20} /> <span>{f.name}</span>
              </button>
            ))}
          </div>
        )}
        <Field label={account.folders.length ? "Hoặc tạo thư mục mới" : "Tên thư mục trên Drive"}
          hint="Tạo xong, bạn có thể chuyển thư mục tới chỗ khác trong Drive mà không cần thiết lập lại.">
          {(id) => <input id={id} value={name} onChange={(e) => setName(e.target.value)} />}
        </Field>
        <Button look="main" busy={busy} disabled={!name.trim()}
          onClick={() => run(async () => onChosen(await api.googleUseFolder(null, name)))}>
          Tạo thư mục
        </Button>
      </>
    );
  if (!ready) return <Guide onReady={() => setReady(true)} />;
  return (
    <>
      <p>
        Trình duyệt sẽ mở trang đăng nhập Google. Smart Vault chỉ xin quyền với những file do chính nó tạo, không xem
        được phần còn lại trong Drive của bạn.
      </p>
      <div className="row">
        <Button look="main" busy={busy} onClick={() => run(async () => setAccount(await api.googleLogin()))}>
          <LogIn size={18} /> {busy ? "Đang chờ bạn đăng nhập…" : "Đăng nhập Google"}
        </Button>
        {busy && <Button onClick={() => api.googleCancel()}>Huỷ</Button>}
        {!busy && !builtIn && <Button look="quiet" onClick={() => setReady(false)}>Chọn file JSON khác</Button>}
      </div>
    </>
  );
}

export function StoragePicker({ builtIn, onChosen }: { builtIn: boolean; onChosen: (c: Chosen) => void }) {
  const [way, setWay] = useState<"folder" | "google">("folder");
  const [folders, setFolders] = useState<string[] | null>(null);
  const [busy, run] = useTask();
  useEffect(() => {
    api.suggestFolders().then(setFolders, () => setFolders([]));
  }, []);
  const use = (path: string) => run(async () => onChosen(await api.useFolder(path)));

  return (
    <div className="stack">
      <div className="switch" role="radiogroup" aria-label="Cách lưu lên Google Drive">
        {([["folder", "Qua thư mục trên máy", "Dễ nhất, cần cài Google Drive cho máy tính"],
           ["google", "Đăng nhập thẳng Google", "Không cần cài thêm gì"]] as const).map(([id, title, note]) => (
          <button key={id} type="button" role="radio" aria-checked={way === id} onClick={() => setWay(id)}>
            <strong>{title}</strong><span>{note}</span>
          </button>
        ))}
      </div>
      {way === "google" ? <GoogleStorage builtIn={builtIn} onChosen={onChosen} /> : (
        <>
          {folders && folders.length > 0 ? (
            <div className="choices">
              <h3>Tìm thấy Google Drive trên máy này</h3>
              {folders.map((path) => (
                <button key={path} type="button" className="choice" disabled={busy} onClick={() => use(path)}>
                  <Folder size={20} /> <span>{path}</span>
                </button>
              ))}
            </div>
          ) : folders && (
            <p>
              Chưa thấy Google Drive trên máy này.{" "}
              <button type="button" className="link" onClick={() => run(() => api.openUrl("https://www.google.com/drive/download/"))}>
                Tải Google Drive cho máy tính <ExternalLink size={14} />
              </button>
              , hoặc tự chọn thư mục nếu bạn đã cài.
            </p>
          )}
          <Button busy={busy} onClick={() => run(async () => {
            const path = await api.pickFolder();
            if (path) onChosen(await api.useFolder(path));
          })}>
            <FolderOpen size={18} /> Chọn thư mục khác
          </Button>
          <p className="hint">Nếu thư mục đang chứa thứ khác, Smart Vault tạo một thư mục con tên Smart Vault trong đó.</p>
        </>
      )}
    </div>
  );
}

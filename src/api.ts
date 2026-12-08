import { invoke } from "@tauri-apps/api/core";

export type Kind = "login" | "server" | "key" | "note";
export type FileKind = "age" | "ssh" | "pem" | "env" | "kubeconfig" | "putty" | "other";
export interface Stamp { at: number; device: string }
export interface Field { label: string; value: string; secret: boolean }
export interface EntryData {
  kind: Kind; title: string; username: string; password: string; url: string;
  host: string; port: string; notes: string; tags: string[]; fields: Field[];
}
export interface Summary {
  id: string; kind: Kind; title: string; username: string; host: string; url: string;
  tags: string[]; files: string[]; trashed: boolean; updated_at: number;
}
export interface FileInfo {
  id: string; name: string; size: number; kind: FileKind; public_key: string | null; created_at: number;
}
export interface Revision { stamp: Stamp; title: string; username: string; has_password: boolean; trashed: boolean }
export interface Detail {
  id: string; data: EntryData; has_password: boolean; trashed: boolean; updated_at: number;
  files: FileInfo[]; history: Revision[];
}
export type Storage =
  | { type: "folder"; path: string }
  | { type: "google"; folder: DriveFolder; email: string };
export interface DriveFolder { id: string; name: string }
export interface SyncStatus {
  state: "" | "running" | "ok" | "error"; at: number | null; code: string | null; message: string | null; warnings: string[];
}
export interface Status {
  platform: "desktop" | "android"; phase: "setup" | "locked" | "unlocked"; storage: Storage | null; auto_lock_minutes: number;
  clipboard_seconds: number; sync: SyncStatus; built_in_google: boolean;
}
export interface PhoneInfo { biometric_available: boolean; biometric_enabled: boolean; autofill_enabled: boolean }
export interface Chosen { label: string; has_vault: boolean }
export interface Pair { code: string; browser: string }
export interface Browser { id: string; name: string; paired_at: number }
export interface GeneratorOptions { length: number; uppercase: boolean; digits: boolean; symbols: boolean; readable: boolean }

export const api = {
  status: () => invoke<Status>("status"),
  activity: () => invoke<void>("activity"),
  suggestFolders: () => invoke<string[]>("suggest_folders"),
  pickFolder: () => invoke<string | null>("pick_folder"),
  useFolder: (path: string) => invoke<Chosen>("use_folder", { path }),
  pickGoogleClient: () => invoke<string | null>("pick_google_client"),
  googleLogin: () => invoke<{ email: string; folders: DriveFolder[] }>("google_login"),
  googleCancel: () => invoke<void>("google_cancel"),
  googleUseFolder: (id: string | null, name: string) => invoke<Chosen>("google_use_folder", { id, name }),
  createVault: (password: string) => invoke<string>("create_vault", { password }),
  joinVault: (password: string) => invoke<void>("join_vault", { password }),
  joinWithRecovery: (code: string, password: string) => invoke<void>("join_with_recovery", { code, password }),
  unlock: (password: string) => invoke<void>("unlock", { password }),
  unlockWithRecovery: (code: string, password: string) => invoke<void>("unlock_with_recovery", { code, password }),
  lock: () => invoke<void>("lock_command"),
  changeStorage: () => invoke<void>("change_storage"),
  reconnectGoogle: () => invoke<void>("reconnect_google"),
  forget: () => invoke<void>("forget_vault"),
  list: () => invoke<Summary[]>("list_entries"),
  get: (id: string) => invoke<Detail>("get_entry", { id }),
  getData: (id: string) => invoke<EntryData>("get_entry_data", { id }),
  save: (id: string | null, data: EntryData) => invoke<string>("save_entry", { id, data }),
  setTrashed: (id: string, trashed: boolean) => invoke<void>("set_trashed", { id, trashed }),
  purge: (id: string) => invoke<void>("purge_entry", { id }),
  restore: (id: string, stamp: Stamp) => invoke<void>("restore_revision", { id, stamp }),
  reveal: (id: string, field: number | null) => invoke<string>("reveal_secret", { id, field }),
  copySecret: (id: string, field: number | null, stamp: Stamp | null = null) =>
    invoke<number>("copy_secret", { id, field, stamp }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  attachPicked: (id: string | null) => invoke<string | null>("attach_picked", { id }),
  addFiles: (id: string | null, paths: string[]) => invoke<string>("add_files", { id, paths }),
  previewFile: (id: string) => invoke<string | null>("preview_file", { id }),
  copyFile: (id: string) => invoke<number>("copy_file", { id }),
  exportFile: (id: string) => invoke<boolean>("export_file", { id }),
  deleteFile: (id: string) => invoke<void>("delete_file", { id }),
  generate: (options: GeneratorOptions) => invoke<string>("generate_password", { options }),
  saveText: (name: string, text: string) => invoke<boolean>("save_text", { name, text }),
  changePassword: (current: string, password: string) => invoke<void>("change_password", { current, password }),
  newRecoveryCode: (password: string) => invoke<string>("new_recovery_code", { password }),
  setPreferences: (autoLockMinutes: number, clipboardSeconds: number) =>
    invoke<void>("set_preferences", { autoLockMinutes, clipboardSeconds }),
  syncNow: () => invoke<void>("sync_now"),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  installExtension: () => invoke<string>("install_extension"),
  browsers: () => invoke<Browser[]>("list_browsers"),
  removeBrowser: (id: string) => invoke<void>("remove_browser", { id }),
  pendingPair: () => invoke<Pair | null>("pending_pair"),
  phoneQr: () => invoke<string | null>("phone_qr"),
  acceptInvite: (text: string) => invoke<DriveFolder>("accept_invite", { text }),
  phoneInfo: () => invoke<PhoneInfo>("phone_info"),
  setBiometric: (on: boolean) => invoke<void>("set_biometric", { on }),
  unlockBiometric: () => invoke<void>("unlock_biometric"),
  openAutofillSettings: () => invoke<void>("open_autofill_settings"),
  answerPair: (code: string, allow: boolean) => invoke<void>("answer_pair", { code, allow }),
};

export const errorText = (e: unknown) =>
  typeof e === "object" && e !== null && "message" in e ? String(e.message) : String(e);

export const MIN_PASSWORD = 12;

export function ago(ms: number): string {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return "vừa xong";
  if (s < 3600) return `${Math.floor(s / 60)} phút trước`;
  if (s < 86400) return `${Math.floor(s / 3600)} giờ trước`;
  return new Date(ms).toLocaleDateString("vi-VN");
}

export const dateTime = (ms: number) =>
  new Date(ms).toLocaleString("vi-VN", { dateStyle: "short", timeStyle: "short" });

export const fileSize = (n: number) =>
  n < 1024 ? `${n} byte` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`;

/** Bỏ dấu để gõ "may chu" vẫn tìm ra "Máy chủ". */
export const fold = (s: string) =>
  s.normalize("NFD").replace(/\p{M}/gu, "").replace(/đ/g, "d").replace(/Đ/g, "D").toLowerCase();

export const isPhone = /Android/.test(navigator.userAgent);

// Typed wrappers around the app's Rust commands.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface AttachmentInfo {
  name: string;
  size: number;
}

export interface EntrySummary {
  id: string;
  title: string;
  username: string;
  urls: string[];
  tags: string[];
  group: string[];
  has_password: boolean;
  has_otp: boolean;
  attachments: AttachmentInfo[];
  in_trash: boolean;
  trashed_at: string | null;
  modified: string | null;
}

/** A password worth changing: why, never the password. */
export interface PasswordProblem {
  id: string;
  weak: "short" | "common" | "personal" | "simple" | null;
  /** ids of other accounts with the same password */
  same_as: string[];
}

export interface CustomField {
  name: string;
  value: string;
  protected: boolean;
}

export interface EntryData {
  title: string;
  username: string;
  password: string;
  urls: string[];
  notes: string;
  tags: string[];
  fields: CustomField[];
  otp: string;
}

export interface HistoryItem {
  index: number;
  modified: string | null;
  title: string;
  username: string;
  password_differs: boolean;
}

export interface Status {
  text: string;
  pending: number;
  offline: boolean;
  error: string | null;
  /** "auth" | "repo" | "tls" | "rollback" | "offline" | "key" | "other" */
  error_kind?: string | null;
  remote?: boolean;
  last_sync?: string | null;
}

/** "ready": the sign-in reaches the repository; "install": the GitHub App is not installed on it yet */
export type GitHubAccess = "ready" | "install";

/** a GitHub App as github.com shows it: github.com/apps/<slug>, "<name>" */
export interface GitHubApp {
  slug: string;
  name: string;
}

/** what update_check found; `why` when this copy cannot update itself */
export interface UpdateCheck {
  supported: boolean;
  why?: "unsigned" | "package";
  update: { version: string; date: string | null } | null;
}

export interface AppInfo {
  /** ⇧⌥Space types a login into another app (macOS, Windows) */
  can_type?: boolean;
  /** false: another program holds ⌥Space / ⇧⌥Space (type: null where typing is not supported) */
  shortcuts?: { quick: boolean; type: boolean | null } | null;
  /** the running version, e.g. "0.4.0" */
  version: string;
  check_updates: boolean;
  /** null: this copy updates itself; "unsigned": built without the update key; "package": Linux .deb/.rpm */
  updates_unsupported: "source" | "unsigned" | "package" | null;
  initialized: boolean;
  unlocked: boolean;
  touch_id_available: boolean;
  /** "Touch ID" on a Mac, "Windows Hello" on Windows */
  biometry_name?: string;
  quick_unlock: boolean;
  quick_unlock_usable: boolean;
  quick_unlock_mode?: string | null;
  device_name: string;
  remote: string | null;
  github_connected: boolean;
  github_client_id: string | null;
  /** the built-in GitHub App; null: this build has none */
  github_app: GitHubApp | null;
  backup_due: boolean;
  last_backup: string | null;
  last_backup_path: string | null;
  lock_reason: string | null;
  /** the screen is locked or the computer sleeps: no Touch ID prompt by itself */
  away?: boolean;
  trash_days: number;
  status: Status;
  settings: { autolock_minutes: number; lock_with_screen: boolean; clipboard_seconds: number; sync_interval_minutes: number };
  db_file: string;
  /** the vault in use (several vaults: work, family…) */
  vault: { id: string; name: string };
  several_vaults: boolean;
}

/** A vault on this computer. */
export interface VaultSummary {
  id: string;
  name: string;
  initialized: boolean;
  touch_id: boolean;
  /** owner/repo (or a git address); null: not synced */
  repo: string | null;
  branch: string | null;
  /** changes exist only on this computer: removing it would lose them */
  only_here: boolean;
}

export interface VaultsList {
  current: string;
  vaults: VaultSummary[];
}

/** The vaults (branches) in a repository; `connected`: its name here. */
export interface RemoteVaults {
  repo: string;
  vaults: { id: string; connected: string | null }[];
}

/** What an import did (or, in a preview, would do). Counts only, no contents. */
export interface ImportReport {
  source: string;
  source_name: string;
  total: number;
  added: number;
  duplicates: number;
  /** same site and login as an entry in the database, another password: both kept */
  changed: number;
  attachments: number;
  folders: string[];
  notices: string[];
  /** the file is not encrypted and is worth deleting */
  plaintext: boolean;
}

export type ImportPreview = { needs_password: true } | { needs_password: false; report: ImportReport };

export interface Pairing {
  client_id: string;
  name: string;
  created: string;
}

/** The `sandiq` command bundled with the app (Settings → Terminal). */
/** An environment's servers (sandiq server add) and the last push from this computer. */
export interface EnvServers {
  env: string;
  servers: { label: string; dir: string; compose: string | null; at: string | null; error: string | null }[];
  /** the list in the entry does not read */
  problem: string | null;
}

export interface PushResult {
  env: string | null;
  id?: string;
  results: { label: string; ok: boolean; error: string | null }[];
  error?: string;
}

/** Where ⇧⌥Space types: the app that was in front, and the entries that fit it. */
export interface TypeTarget {
  supported: boolean;
  /** macOS: the Accessibility permission */
  permitted: boolean;
  app: string | null;
  site: string | null;
  suggestions: EntrySummary[];
}

export type TypeWhat = "login" | "username" | "password" | "totp";

export type CliStatus =
  | { supported: false }
  | { supported: true; path: string; state: "no" | "yes" | "outdated" | "other"; on_path: boolean };

export function emptyEntry(): EntryData {
  return { title: "", username: "", password: "", urls: [], notes: "", tags: [], fields: [], otp: "" };
}

export const api = {
  info: () => invoke<AppInfo>("app_info"),
  activity: () => invoke<void>("activity"),
  checkMasterPassword: (password: string) => invoke<string | null>("check_master_password", { password }),
  create: (password: string, repo: string | null) => invoke<void>("create_vault", { password, repo }),
  clone: (repo: string, password: string) => invoke<void>("clone_vault", { repo, password }),
  importFile: (path: string, password: string, repo: string | null) =>
    invoke<void>("import_vault", { path, password, repo }),
  unlock: (password: string) => invoke<void>("unlock", { password }),
  unlockTouchId: () => invoke<void>("unlock_touch_id"),
  lock: () => invoke<void>("lock"),
  /** Turning Touch ID on needs the master password. */
  setQuickUnlock: (enabled: boolean, password: string | null = null) => invoke<void>("set_quick_unlock", { enabled, password }),
  entries: (query: string | null, trash = false) => invoke<EntrySummary[]>("entries", { query, trash }),
  recent: () => invoke<EntrySummary[]>("recent"),
  /** For display: password, hidden fields and the 2FA secret come back empty. */
  entry: (id: string) => invoke<{ summary: EntrySummary; data: EntryData }>("entry", { id }),
  /** Everything, secrets included: only for the editor. */
  entryForEdit: (id: string) => invoke<{ summary: EntrySummary; data: EntryData }>("entry_for_edit", { id }),
  /** One secret, when the person presses «Показать»: "password" or "field:<name>". */
  revealField: (id: string, field: string) => invoke<string>("reveal_field", { id, field }),
  revealHistoryPassword: (id: string, index: number) => invoke<string>("reveal_history_password", { id, index }),
  syncKeepLocal: () => invoke<unknown>("sync_keep_local"),
  saveEntry: (id: string | null, data: EntryData, group: string | null) =>
    invoke<string>("save_entry", { id, data, group }),
  deleteEntry: (id: string) => invoke<void>("delete_entry", { id }),
  restoreEntry: (id: string) => invoke<void>("restore_entry", { id }),
  history: (id: string) => invoke<HistoryItem[]>("history", { id }),
  historyVersion: (id: string, index: number) => invoke<EntryData>("history_version", { id, index }),
  restoreVersion: (id: string, index: number) => invoke<void>("restore_version", { id, index }),
  copyField: (id: string, field: string) => invoke<number>("copy_field", { id, field }),
  copyText: (text: string) => invoke<number>("copy_text", { text }),
  totp: (id: string) => invoke<{ code: string; remaining: number; period: number }>("totp_code", { id }),
  generate: (req: unknown) => invoke<{ password: string; bits: number }>("generate", { req }),
  addAttachment: (id: string, path: string) => invoke<void>("add_attachment", { id, path }),
  saveAttachment: (id: string, name: string, path: string) => invoke<void>("save_attachment", { id, name, path }),
  removeAttachment: (id: string, name: string) => invoke<void>("remove_attachment", { id, name }),
  syncNow: () => invoke<unknown>("sync_now"),
  syncWithNewPassword: (password: string) => invoke<unknown>("sync_with_new_password", { password }),
  status: () => invoke<Status>("status"),
  setRemote: (repo: string) => invoke<void>("set_remote", { repo }),
  /** clientId: the person's own GitHub App; null: the built-in one */
  githubDeviceStart: (clientId: string | null) =>
    invoke<{ user_code: string; verification_uri: string; expires_in: number; copied: boolean; opened: boolean }>(
      "github_device_start",
      { clientId },
    ),
  githubDeviceWait: () => invoke<{ access: GitHubAccess; expires_in: number | null }>("github_device_wait"),
  githubDeviceCancel: () => invoke<void>("github_device_cancel"),
  updateCheck: () => invoke<UpdateCheck>("update_check"),
  updateInstall: () => invoke<void>("update_install"),
  githubAccess: () => invoke<GitHubAccess>("github_access"),
  githubOpen: (page: "device" | "install" | "apps" | "new-app" | "new-token" | "releases") => invoke<void>("github_open", { page }),
  githubSetToken: (token: string) => invoke<void>("github_set_token", { token }),
  githubLogout: () => invoke<void>("github_logout"),
  githubRepos: () => invoke<string[]>("github_repos"),
  backup: (dir: string) => invoke<string>("backup", { dir }),
  importPreview: (path: string, password: string | null, group: string | null) =>
    invoke<ImportPreview>("import_preview", { path, password, group }),
  importApply: (path: string, password: string | null, group: string | null) =>
    invoke<ImportReport>("import_apply", { path, password, group }),
  importRemoveFile: (path: string) => invoke<void>("import_remove_file", { path }),
  updateSettings: (patch: Record<string, unknown>) => invoke<void>("update_settings", { patch }),
  changeMasterPassword: (current: string, next: string) =>
    invoke<void>("change_master_password", { current, new: next }),
  pairingAnswer: (request: number, accept: boolean) => invoke<void>("pairing_answer", { request, accept }),
  pairings: () => invoke<Pairing[]>("pairings"),
  pairingRequests: () => invoke<{ request: number; name: string; code: string }[]>("pairing_requests"),
  unpair: (clientId: string) => invoke<void>("unpair", { clientId }),
  installBrowserHost: () => invoke<string[]>("install_browser_host"),
  vaultsList: () => invoke<VaultsList>("vaults_list"),
  vaultSwitch: (id: string) => invoke<void>("vault_switch", { id }),
  vaultCreate: (name: string, password: string, repo: string | null, local: boolean) =>
    invoke<{ id: string; name: string }>("vault_create", { name, password, repo, local }),
  vaultRemoteList: (repo: string | null) => invoke<RemoteVaults>("vault_remote_list", { repo }),
  vaultConnect: (repo: string | null, id: string, password: string) =>
    invoke<{ id: string; name: string }>("vault_connect", { repo, id, password }),
  vaultRename: (id: string, name: string) => invoke<void>("vault_rename", { id, name }),
  vaultRemove: (id: string) => invoke<void>("vault_remove", { id }),
  cliStatus: () => invoke<CliStatus>("cli_status"),
  cliInstall: () => invoke<CliStatus>("cli_install"),
  cliRemove: () => invoke<CliStatus>("cli_remove"),
  envServers: (id: string) => invoke<EnvServers | null>("env_servers", { id }),
  envPush: (id: string) => invoke<PushResult>("env_push", { id }),
  counts: () => invoke<{ all: number; trash: number }>("counts"),
  passwordProblems: () => invoke<PasswordProblem[]>("password_problems"),
  snoozeBackup: (days = 7) => invoke<void>("snooze_backup", { days }),
  openInMain: (query: string) => invoke<void>("open_in_main", { query }),
  hideQuick: () => invoke<void>("hide_quick"),
  typeTarget: () => invoke<TypeTarget>("type_target"),
  typePermission: () => invoke<boolean>("type_permission"),
  typeEntry: (id: string, what: TypeWhat) => invoke<void>("type_entry", { id, what }),
  showMain: () => invoke<void>("show_main"),
  /** This page has loaded and listens to events (a window made just now waits for it). */
  pageReady: () => invoke<void>("page_ready"),
  /** The main window holds unsaved changes: closing it only hides it. */
  mainDirty: (dirty: boolean) => invoke<void>("main_dirty", { dirty }),
};

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return String(e);
}

/** Tell the app the user is active (auto-lock timer), at most every 15 s. */
export function trackActivity(): void {
  let last = 0;
  const ping = () => {
    const now = Date.now();
    if (now - last > 15_000) {
      last = now;
      api.activity().catch(() => {});
    }
  };
  for (const ev of ["mousemove", "keydown", "mousedown", "wheel"]) {
    window.addEventListener(ev, ping, { passive: true });
  }
}

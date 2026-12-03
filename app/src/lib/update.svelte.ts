// New versions from inside the app: a check on GitHub once a day (if the
// person allows it), a card in the sidebar, «Обновить» — download, signature
// check, install, restart (the Rust side, update.rs).

import { api, errorText, on } from "./api";

const CHECKED_KEY = "sandiq.updateCheckedAt";
const FOUND_KEY = "sandiq.updateFound";
const SEEN_KEY = "sandiq.version";
const DAY = 24 * 60 * 60 * 1000;

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    /* storage unavailable: the next check happens on the next launch */
  }
}

/** a > b for versions like "0.4.0" */
export function newer(a: string, b: string): boolean {
  const pa = a.split(/[.+-]/).map((x) => parseInt(x, 10) || 0);
  const pb = b.split(/[.+-]/).map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < 3; i++) if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) > (pb[i] ?? 0);
  return false;
}

export const updates = $state<{
  checking: boolean;
  /** when the last check answered */
  checked: Date | null;
  /** the newer version GitHub has, if any */
  available: string | null;
  installing: boolean;
  /** download progress, percent */
  progress: number | null;
  error: string;
  /** «Позже» on the sidebar card: hidden until the next launch */
  dismissed: boolean;
}>({ checking: false, checked: null, available: null, installing: false, progress: null, error: "", dismissed: false });

/** Set by the main window: install after the usual «unsaved changes» question. */
export const updateActions: { requestInstall: (() => void) | null } = { requestInstall: null };

export async function checkUpdates(): Promise<void> {
  if (updates.checking || updates.installing) return;
  updates.checking = true;
  updates.error = "";
  try {
    const r = await api.updateCheck();
    updates.available = r.update?.version ?? null;
    updates.checked = new Date();
    write(CHECKED_KEY, String(Date.now()));
    write(FOUND_KEY, updates.available);
  } catch (e) {
    updates.error = errorText(e);
  } finally {
    updates.checking = false;
  }
}

/**
 * A check 15 s after the main window opens and then every hour, whenever the
 * last one is a day old — or found a version (the window reloads on every lock,
 * and the card should come back). `allowed` reads the current setting.
 */
export function scheduleChecks(allowed: () => boolean): () => void {
  const due = () => {
    if (!allowed() || updates.checking || updates.installing) return;
    const last = Number(read(CHECKED_KEY) || 0);
    if (Date.now() - last > DAY || read(FOUND_KEY)) checkUpdates();
  };
  const first = setTimeout(due, 15_000);
  const every = setInterval(due, 60 * 60 * 1000);
  return () => {
    clearTimeout(first);
    clearInterval(every);
  };
}

/** Downloads, checks and installs the update; the app restarts. Returns only on failure. */
export async function installUpdate(): Promise<void> {
  if (updates.installing) return;
  updates.installing = true;
  updates.progress = null;
  updates.error = "";
  const off = await on<number>("update://progress", (p) => (updates.progress = p));
  try {
    await api.updateInstall();
  } catch (e) {
    updates.error = errorText(e);
  } finally {
    off();
    updates.installing = false;
  }
}

/** The version this launch runs, if it is newer than the one seen last time (i.e. the app was updated). */
export function updatedTo(version: string): string | null {
  const seen = read(SEEN_KEY);
  write(SEEN_KEY, version);
  if (seen && newer(version, seen)) {
    write(FOUND_KEY, null);
    return version;
  }
  return null;
}

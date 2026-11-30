// Credentials from a submitted login form, kept in the background's memory
// until the user answers the "Сохранить пароль?" bar. Never written anywhere.

export interface Offer {
  kind: 'new' | 'changed';
  entry?: string;
  title?: string;
  /** Sandiq could not compare yet: checked again when the person saves. */
  blocked?: 'locked' | 'app-not-running';
}

export interface PendingSave {
  token: string;
  tabId: number;
  /** URL of the frame the form was submitted in. */
  url: string;
  /** URL of the tab at submit time: the offer is shown only on this host. */
  topUrl: string;
  username: string;
  password: string;
  createdAt: number;
  /** Result of save-check; null when there is nothing to offer. */
  check: Promise<Offer | null>;
}

export interface PendingOptions {
  /** How long after submit the bar is shown again on the next page load. */
  showWindowMs?: number;
  /** How long after submit "Сохранить" still works. */
  decideWindowMs?: number;
  /** The same credentials again within this time are the same submit. */
  dedupeMs?: number;
  now?: () => number;
}

function randomToken(): string {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

export class PendingSaves {
  private byTab = new Map<number, PendingSave>();
  private timers = new Map<number, ReturnType<typeof setTimeout>>();
  readonly showWindowMs: number;
  readonly decideWindowMs: number;
  readonly dedupeMs: number;
  private now: () => number;

  constructor(opts: PendingOptions = {}) {
    this.showWindowMs = opts.showWindowMs ?? 30_000;
    this.decideWindowMs = opts.decideWindowMs ?? 180_000;
    this.dedupeMs = opts.dedupeMs ?? 5_000;
    this.now = opts.now ?? Date.now;
  }

  /** True when this is the same submit seen a moment ago (click + submit + Enter). */
  isDuplicate(tabId: number, url: string, username: string, password: string): boolean {
    const p = this.get(tabId);
    return (
      !!p &&
      p.url === url &&
      p.username === username &&
      p.password === password &&
      this.now() - p.createdAt < this.dedupeMs
    );
  }

  add(
    tabId: number,
    data: { url: string; topUrl?: string; username: string; password: string },
    check: (p: PendingSave) => Promise<Offer | null>,
  ): PendingSave {
    this.clear(tabId);
    const p: PendingSave = {
      token: randomToken(),
      tabId,
      url: data.url,
      topUrl: data.topUrl ?? data.url,
      username: data.username,
      password: data.password,
      createdAt: this.now(),
      check: Promise.resolve(null),
    };
    p.check = check(p).catch(() => null);
    this.byTab.set(tabId, p);
    const t = setTimeout(() => this.clear(tabId, p.token), this.decideWindowMs);
    (t as { unref?: () => void }).unref?.();
    this.timers.set(tabId, t);
    return p;
  }

  /** The pending save of a tab while "Сохранить" can still be pressed. */
  get(tabId: number): PendingSave | undefined {
    const p = this.byTab.get(tabId);
    if (p && this.now() - p.createdAt >= this.decideWindowMs) {
      this.clear(tabId);
      return undefined;
    }
    return p;
  }

  /** The pending save to show on a freshly loaded page of the tab (within the show window). */
  forPageLoad(tabId: number): PendingSave | undefined {
    const p = this.get(tabId);
    return p && this.now() - p.createdAt < this.showWindowMs ? p : undefined;
  }

  /** Removes and returns the pending save if `token` is the current one. */
  take(tabId: number, token: string): PendingSave | undefined {
    const p = this.get(tabId);
    if (!p || p.token !== token) return undefined;
    this.detach(tabId);
    return p;
  }

  /** Puts back a save that failed (e.g. the vault was locked), keeping its deadline. */
  restore(p: PendingSave): void {
    if (this.byTab.has(p.tabId)) return;
    if (this.now() - p.createdAt >= this.decideWindowMs) return;
    this.byTab.set(p.tabId, p);
    const t = setTimeout(() => this.clear(p.tabId, p.token), this.decideWindowMs - (this.now() - p.createdAt));
    (t as { unref?: () => void }).unref?.();
    this.timers.set(p.tabId, t);
  }

  private detach(tabId: number): void {
    this.byTab.delete(tabId);
    const t = this.timers.get(tabId);
    if (t) clearTimeout(t);
    this.timers.delete(tabId);
  }

  clear(tabId: number, token?: string): void {
    const p = this.byTab.get(tabId);
    if (!p || (token && p.token !== token)) return;
    this.detach(tabId);
    PendingSaves.wipe(p);
  }

  /** JS strings cannot be overwritten; this drops the references. */
  static wipe(p: PendingSave): void {
    p.password = '';
    p.username = '';
  }

  size(): number {
    return this.byTab.size;
  }
}

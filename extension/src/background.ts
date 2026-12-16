// Background service worker: the only place that talks to Sandiq.
// One Native Messaging port to app.sandiq.host (sandiq-native-host), keys in
// chrome.storage.local, pending "save password?" credentials in memory only.
import { VaultClient, VaultError, type PortLike, type StoredState, type ConnectionState } from './lib/client.ts';
import { PendingSaves, type Offer, type PendingSave } from './lib/pending.ts';
import {
  HOST_NAME,
  type ActionResult,
  type ContentCommand,
  type ContentRequest,
  type EntrySummary,
  type Failure,
  type PopupRequest,
  type PopupState,
  type SaveOffer,
} from './lib/messages.ts';

const STORAGE_KEY = 'vault';

function nativePort(): PortLike {
  const port = chrome.runtime.connectNative(HOST_NAME);
  return {
    postMessage: (m) => port.postMessage(m),
    disconnect: () => port.disconnect(),
    onMessage: { addListener: (cb) => port.onMessage.addListener((m: unknown) => cb(m)) },
    onDisconnect: {
      addListener: (cb) => port.onDisconnect.addListener(() => cb(chrome.runtime.lastError?.message)),
    },
  };
}

const client = new VaultClient({
  connect: nativePort,
  store: {
    async load() {
      const v = (await chrome.storage.local.get(STORAGE_KEY))[STORAGE_KEY];
      return (v as StoredState | undefined) ?? null;
    },
    async save(s) {
      // keys and IDs only
      const { secret, pub, clientId, appPub } = s;
      await chrome.storage.local.set({ [STORAGE_KEY]: { secret, pub, clientId, appPub } });
    },
  },
});

const pending = new PendingSaves();

// The extension's key pair lives in storage.local: keep it away from content
// scripts (only the worker and extension pages may read it).
void chrome.storage.local.setAccessLevel?.({ accessLevel: 'TRUSTED_CONTEXTS' })?.catch(() => undefined);

// ---------- helpers ----------

function failure(e: unknown): Failure {
  if (e instanceof VaultError) {
    switch (e.code) {
      case 'app-not-running':
      case 'host-missing':
      case 'host-forbidden':
      case 'host-failed':
      case 'not-paired':
      case 'pairing':
      case 'locked':
        return { status: e.code as Failure['status'] };
      default:
        return { status: 'error', code: e.code, message: e.message };
    }
  }
  return { status: 'error', code: 'internal', message: String(e) };
}

interface Page {
  url: string;
  top_url: string;
  ancestors: string[];
  tabId: number;
  frameId: number;
}

/**
 * URLs of the frame that sent the message and of its tab, from the browser,
 * never from the page. The frame chain comes from our content script
 * (`location.ancestorOrigins`, which the page cannot change).
 */
function pageOf(sender: chrome.runtime.MessageSender, msg?: { ancestors?: unknown }): Page {
  const url = sender.url;
  const top = sender.tab?.url;
  const tabId = sender.tab?.id;
  if (!url || !top || tabId === undefined || tabId < 0 || sender.frameId === undefined) {
    throw new VaultError('bad-request', 'нет адреса страницы');
  }
  if (!/^https?:/i.test(url) || !/^https?:/i.test(top)) throw new VaultError('bad-request', 'страница не http(s)');
  // A sandboxed document (CSP sandbox, <iframe sandbox>) has an opaque origin:
  // it is not the site its URL names.
  let urlOrigin = '';
  try {
    urlOrigin = new URL(url).origin;
  } catch {
    /* refused below */
  }
  if (sender.origin !== undefined && (sender.origin === 'null' || sender.origin !== urlOrigin)) {
    throw new VaultError('frame-not-allowed', 'изолированная страница');
  }
  const raw = msg?.ancestors;
  const ancestors = Array.isArray(raw) ? raw.slice(0, 32).map((a) => String(a)) : [];
  if (sender.frameId !== 0 && !Array.isArray(raw)) throw new VaultError('frame-not-allowed', 'нет цепочки фреймов');
  return { url, top_url: top, ancestors, tabId, frameId: sender.frameId };
}

/** The page part of a request to the app. */
function pageArgs(page: Page): Record<string, unknown> {
  return { url: page.url, top_url: page.top_url, ancestors: page.ancestors };
}

function isFromContentScript(sender: chrome.runtime.MessageSender): boolean {
  return sender.id === chrome.runtime.id && !!sender.tab && !!sender.url && /^https?:/i.test(sender.url);
}

function isFromExtensionPage(sender: chrome.runtime.MessageSender): boolean {
  return sender.id === chrome.runtime.id && !!sender.url && sender.url.startsWith(chrome.runtime.getURL(''));
}

function entriesOf(reply: any): EntrySummary[] {
  const list = Array.isArray(reply?.entries) ? reply.entries : [];
  return list.map((e: any) => ({
    id: String(e.id ?? ''),
    title: String(e.title ?? ''),
    username: String(e.username ?? ''),
    match: String(e.match ?? ''),
    host: String(e.host ?? ''),
    has_otp: e.has_otp === true,
  }));
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
}

/** `host[:port]` exactly as in the URL (no www stripping). */
function exactHost(url: string): string {
  try {
    return new URL(url).host.toLowerCase();
  } catch {
    return '';
  }
}

// A page could submit forms in a loop to test guesses: at most a few save
// checks per tab and minute.
const SAVE_CHECKS_PER_MINUTE = 5;
const saveChecks = new Map<number, number[]>();

function saveCheckAllowed(tabId: number): boolean {
  const now = Date.now();
  const recent = (saveChecks.get(tabId) ?? []).filter((t) => now - t < 60_000);
  if (recent.length >= SAVE_CHECKS_PER_MINUTE) {
    saveChecks.set(tabId, recent);
    return false;
  }
  recent.push(now);
  saveChecks.set(tabId, recent);
  return true;
}

function browserName(): string {
  const brands = (navigator as Navigator & { userAgentData?: { brands: { brand: string }[] } }).userAgentData?.brands ?? [];
  const names = brands.map((b) => b.brand);
  if (names.includes('Microsoft Edge') || /Edg\//.test(navigator.userAgent)) return 'Edge';
  if (names.includes('Google Chrome')) return 'Chrome';
  return 'Chromium';
}

/** Whether the frame may use the vault: same site as the tab, all the way up (the app decides, by the Public Suffix List). */
async function frameOk(page: Page): Promise<boolean> {
  const r = await client.request('lookup', pageArgs(page));
  return r.frame_ok === true;
}

function publicOffer(p: PendingSave, offer: Offer): SaveOffer {
  return {
    token: p.token,
    kind: offer.kind,
    site: exactHost(p.url),
    title: offer.title,
    username: p.username,
    ...(offer.blocked ? { blocked: offer.blocked } : {}),
  };
}

/** Sandiq's answer to save-check as an offer; null when there is nothing to offer. */
function offerOf(r: any): Offer | null {
  if (r.state === 'new') return { kind: 'new' };
  if (r.state === 'changed' && typeof r.entry === 'string') {
    return { kind: 'changed', entry: r.entry, title: typeof r.title === 'string' ? r.title : undefined };
  }
  return null;
}

/** Locked or not running: the save can still be offered and checked later. */
function blockedReason(e: unknown): Offer['blocked'] | null {
  if (e instanceof VaultError && e.code === 'locked') return 'locked';
  if (e instanceof VaultError && e.code === 'app-not-running') return 'app-not-running';
  return null;
}

// ---------- save password ----------

async function onSubmitted(msg: { username: string; password: string; ancestors?: string[] }, sender: chrome.runtime.MessageSender) {
  const page = pageOf(sender, msg);
  const username = String(msg.username ?? '').slice(0, 1024);
  const password = String(msg.password ?? '');
  if (!password || password.length > 4096) return { status: 'ok' };
  if (pending.isDuplicate(page.tabId, page.url, username, password)) return { status: 'ok' };
  // only forms of the tab's own site; checked before anything is replaced, so
  // a foreign frame cannot cancel the page's own offer. The top frame is the
  // tab's own page; a frame needs the app (locked: no offer from frames).
  if (page.frameId !== 0 && !(await frameOk(page).catch(() => false))) return { status: 'ok' };
  if (!saveCheckAllowed(page.tabId)) return { status: 'ok' };
  const p = pending.add(page.tabId, { url: page.url, topUrl: page.top_url, username, password }, async (ps) => {
    try {
      const r = await client.request('save-check', {
        ...pageArgs(page),
        url: ps.url,
        username: ps.username,
        password: ps.password,
      });
      return offerOf(r);
    } catch (e) {
      // locked or not running: offer anyway (the page learns nothing from
      // it) and compare when the person presses «Сохранить»
      const blocked = blockedReason(e);
      if (blocked) return { kind: 'new', blocked };
      throw e;
    }
  });
  const offer = await p.check;
  if (!offer) {
    pending.clear(page.tabId, p.token);
    return { status: 'ok' };
  }
  // show it now; if the page is navigating away, the next page asks with page-ready
  void showOfferInTab(p, offer);
  return { status: 'ok' };
}

async function showOfferInTab(p: PendingSave, offer: Offer): Promise<void> {
  try {
    const tab = await chrome.tabs.get(p.tabId);
    // only while the tab is on the host it was on at submit time
    if (!tab.url || exactHost(tab.url) !== exactHost(p.topUrl)) return;
    const cmd: ContentCommand = { type: 'show-save-bar', offer: publicOffer(p, offer) };
    await chrome.tabs.sendMessage(p.tabId, cmd, { frameId: 0 });
  } catch {
    /* tab gone or navigating: page-ready will show it */
  }
}

async function onPageReady(sender: chrome.runtime.MessageSender): Promise<{ offer: SaveOffer | null }> {
  const page = pageOf(sender);
  if (page.frameId !== 0) return { offer: null };
  const p = pending.forPageLoad(page.tabId);
  if (!p) return { offer: null };
  const offer = await p.check;
  if (!offer || pending.get(page.tabId) !== p) return { offer: null };
  // only on the host the tab was on at submit time (a page elsewhere, even
  // on the same site, could have produced the "submit"); the tab left it:
  // forget it
  if (exactHost(p.topUrl) !== exactHost(page.top_url)) {
    pending.clear(page.tabId, p.token);
    return { offer: null };
  }
  return { offer: publicOffer(p, offer) };
}

async function onSaveDecision(msg: { token: string; save: boolean }, sender: chrome.runtime.MessageSender) {
  const page = pageOf(sender);
  if (page.frameId !== 0) throw new VaultError('bad-request', 'не главный фрейм');
  const p = pending.take(page.tabId, String(msg.token));
  if (!p) return { status: 'error', code: 'expired', message: 'время истекло' };
  if (!msg.save) {
    PendingSaves.wipe(p);
    return { status: 'ok' };
  }
  try {
    let offer = await p.check;
    if (!offer) return { status: 'error', code: 'expired' };
    if (exactHost(p.topUrl) !== exactHost(page.top_url)) throw new VaultError('frame-not-allowed');
    const args: Record<string, unknown> = { url: p.url, top_url: page.top_url, username: p.username, password: p.password };
    if (offer.blocked) {
      // offered while Sandiq was locked or not running: compare now
      const checked = offerOf(await client.request('save-check', args));
      if (!checked) {
        PendingSaves.wipe(p);
        return { status: 'ok', same: true };
      }
      offer = checked;
      p.check = Promise.resolve(checked);
    }
    if (offer.kind === 'changed' && offer.entry) args.entry = offer.entry;
    const r = await client.request('save', args);
    PendingSaves.wipe(p);
    return { status: 'ok', entry: r.entry, kind: offer.kind };
  } catch (e) {
    const f = failure(e);
    if (f.status === 'locked' || f.status === 'app-not-running') pending.restore(p);
    else PendingSaves.wipe(p);
    return f;
  }
}

// ---------- content script requests ----------

async function handleContent(msg: ContentRequest, sender: chrome.runtime.MessageSender): Promise<unknown> {
  switch (msg.type) {
    case 'lookup': {
      const page = pageOf(sender, msg);
      const r = await client.request('lookup', pageArgs(page));
      return {
        status: 'ok',
        entries: r.frame_ok === true ? entriesOf(r) : [],
        insecure: r.insecure === true,
        frameOk: r.frame_ok === true,
      };
    }
    case 'fill': {
      const page = pageOf(sender, msg);
      const args: Record<string, unknown> = { entry: String(msg.entry), ...pageArgs(page) };
      if (msg.confirmInsecure === true) args.confirm_insecure = true;
      const r = await client.request('fill', args);
      return { status: 'ok', username: String(r.username ?? ''), password: String(r.password ?? '') };
    }
    case 'totp': {
      const page = pageOf(sender, msg);
      const args: Record<string, unknown> = { entry: String(msg.entry), ...pageArgs(page) };
      if (msg.confirmInsecure === true) args.confirm_insecure = true;
      const r = await client.request('totp', args);
      return { status: 'ok', code: String(r.code ?? ''), remaining: Number(r.remaining ?? 0) };
    }
    case 'unlock': {
      const r = await client.request('unlock');
      return { status: 'ok', locked: r.locked === true };
    }
    case 'status':
      return await client.connectionState();
    case 'submitted':
      return await onSubmitted(msg, sender);
    case 'page-ready':
      return await onPageReady(sender);
    case 'save-decision':
      return await onSaveDecision(msg, sender);
    default:
      throw new VaultError('bad-request', 'неизвестное сообщение');
  }
}

// ---------- popup requests ----------

async function tabUrl(tabId: number): Promise<string | undefined> {
  try {
    return (await chrome.tabs.get(tabId)).url;
  } catch {
    return undefined;
  }
}

async function popupState(tabId?: number): Promise<PopupState> {
  const cs: ConnectionState = await client.connectionState();
  if (cs.state !== 'unlocked') return cs as PopupState;
  const url = tabId !== undefined ? await tabUrl(tabId) : undefined;
  if (!url || !/^https?:/i.test(url)) return { state: 'unlocked', site: null, entries: [], insecure: false };
  try {
    const r = await client.request('lookup', { url, top_url: url });
    return { state: 'unlocked', site: hostOf(url), entries: entriesOf(r), insecure: r.insecure === true };
  } catch (e) {
    const f = failure(e);
    return f.status === 'error' ? { state: 'error', code: f.code, message: f.message } : ({ state: f.status } as PopupState);
  }
}

/** Asks the tab's top frame first, then every frame (a same-site login frame). */
async function actInTab(tabId: number, cmd: ContentCommand): Promise<ActionResult> {
  let r: ActionResult | undefined;
  try {
    r = await chrome.tabs.sendMessage(tabId, cmd, { frameId: 0 });
  } catch {
    return { done: false, reason: 'no-content-script' };
  }
  if (r && !r.done && r.reason === 'no-fields' && (cmd.type === 'do-fill' || cmd.type === 'do-totp')) {
    try {
      const again = await chrome.tabs.sendMessage(tabId, { ...cmd, broadcast: true });
      if (again) r = again;
    } catch {
      /* keep the first answer */
    }
  }
  return r ?? { done: false, reason: 'no-fields' };
}

async function handlePopup(msg: PopupRequest): Promise<unknown> {
  switch (msg.type) {
    case 'popup-state':
      return await popupState(msg.tabId);
    case 'pair-start': {
      const h = await client.startPairing(browserName());
      return { code: h.code };
    }
    case 'pair-wait': {
      const h = client.currentPairing();
      if (!h) return { state: (await client.isPaired()) ? 'paired' : 'not-paired' };
      try {
        return { state: (await h.done) ? 'paired' : 'refused' };
      } catch (e) {
        return { state: 'error', ...failure(e) };
      }
    }
    case 'popup-unlock': {
      const r = await client.request('unlock');
      return { status: 'ok', locked: r.locked === true };
    }
    case 'popup-fill':
      return await actInTab(msg.tabId, { type: 'do-fill', entry: String(msg.entry) });
    case 'popup-totp':
      return await actInTab(msg.tabId, { type: 'do-totp', entry: String(msg.entry) });
    default:
      throw new VaultError('bad-request', 'неизвестное сообщение');
  }
}

const POPUP_TYPES = new Set(['popup-state', 'pair-start', 'pair-wait', 'popup-unlock', 'popup-fill', 'popup-totp']);

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (!msg || typeof msg !== 'object' || typeof msg.type !== 'string') return false;
  let work: Promise<unknown>;
  if (isFromExtensionPage(sender) && POPUP_TYPES.has(msg.type)) {
    work = handlePopup(msg as PopupRequest);
  } else if (isFromContentScript(sender)) {
    work = handleContent(msg as ContentRequest, sender);
  } else {
    return false;
  }
  work.then(sendResponse, (e) => sendResponse(failure(e)));
  return true;
});

// ---------- keyboard commands ----------

async function runCommand(name: string, tab?: chrome.tabs.Tab): Promise<void> {
  if (name !== 'fill-login' && name !== 'insert-totp') return;
  let target = tab;
  if (!target?.id) [target] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  if (!target?.id) return;
  const cmd: ContentCommand = { type: 'command', name };
  // every frame gets it; only the frame that has focus acts
  await chrome.tabs.sendMessage(target.id, cmd).catch(() => undefined);
}

chrome.commands.onCommand.addListener((name, tab) => {
  void runCommand(name, tab);
});

chrome.tabs.onRemoved.addListener((tabId) => {
  pending.clear(tabId);
  saveChecks.delete(tabId);
});

declare const __SANDIQ_E2E__: boolean;

// For the end-to-end tests only (headless Chromium does not deliver keyboard
// shortcuts): the same path as chrome.commands. Release builds leave it out.
if (__SANDIQ_E2E__) (globalThis as { sandiqRunCommand?: typeof runCommand }).sandiqRunCommand = runCommand;

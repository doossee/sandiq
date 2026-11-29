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

// ---------- helpers ----------

function failure(e: unknown): Failure {
  if (e instanceof VaultError) {
    switch (e.code) {
      case 'app-not-running':
      case 'host-missing':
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

/** URLs of the frame that sent the message and of its tab, from the browser, never from the page. */
function pageOf(sender: chrome.runtime.MessageSender): { url: string; top_url: string; tabId: number; frameId: number } {
  const url = sender.url;
  const top = sender.tab?.url;
  const tabId = sender.tab?.id;
  if (!url || !top || tabId === undefined || tabId < 0 || sender.frameId === undefined) {
    throw new VaultError('bad-request', 'нет адреса страницы');
  }
  if (!/^https?:/i.test(url) || !/^https?:/i.test(top)) throw new VaultError('bad-request', 'страница не http(s)');
  return { url, top_url: top, tabId, frameId: sender.frameId };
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

function browserName(): string {
  const brands = (navigator as Navigator & { userAgentData?: { brands: { brand: string }[] } }).userAgentData?.brands ?? [];
  const names = brands.map((b) => b.brand);
  if (names.includes('Microsoft Edge') || /Edg\//.test(navigator.userAgent)) return 'Edge';
  if (names.includes('Google Chrome')) return 'Chrome';
  return 'Chromium';
}

/** Whether `a` and `b` are the same site (the app decides, by the Public Suffix List). */
async function sameSite(a: string, b: string): Promise<boolean> {
  const r = await client.request('lookup', { url: a, top_url: b });
  return r.frame_ok === true;
}

function publicOffer(p: PendingSave, offer: Offer): SaveOffer {
  return { token: p.token, kind: offer.kind, site: hostOf(p.url), title: offer.title, username: p.username };
}

// ---------- save password ----------

async function onSubmitted(msg: { username: string; password: string }, sender: chrome.runtime.MessageSender) {
  const page = pageOf(sender);
  const username = String(msg.username ?? '').slice(0, 1024);
  const password = String(msg.password ?? '');
  if (!password || password.length > 4096) return { status: 'ok' };
  if (pending.isDuplicate(page.tabId, page.url, username, password)) return { status: 'ok' };
  const p = pending.add(page.tabId, { url: page.url, username, password }, async (ps) => {
    // only forms of the tab's own site (not a foreign frame)
    if (!(await sameSite(page.url, page.top_url))) return null;
    const r = await client.request('save-check', {
      url: ps.url,
      top_url: page.top_url,
      username: ps.username,
      password: ps.password,
    });
    if (r.state === 'new') return { kind: 'new' };
    if (r.state === 'changed' && typeof r.entry === 'string') {
      return { kind: 'changed', entry: r.entry, title: typeof r.title === 'string' ? r.title : undefined };
    }
    return null;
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
    if (!tab.url || !(await sameSite(p.url, tab.url))) return;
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
  // only on a page of the same site as the form; the tab left the site: forget it
  if (!(await sameSite(p.url, page.top_url).catch(() => false))) {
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
    const offer = await p.check;
    if (!offer) return { status: 'error', code: 'expired' };
    if (!(await sameSite(p.url, page.top_url))) throw new VaultError('frame-not-allowed');
    const args: Record<string, unknown> = { url: p.url, top_url: page.top_url, username: p.username, password: p.password };
    if (offer.kind === 'changed' && offer.entry) args.entry = offer.entry;
    const r = await client.request('save', args);
    PendingSaves.wipe(p);
    return { status: 'ok', entry: r.entry };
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
      const page = pageOf(sender);
      const r = await client.request('lookup', { url: page.url, top_url: page.top_url });
      return {
        status: 'ok',
        entries: r.frame_ok === true ? entriesOf(r) : [],
        insecure: r.insecure === true,
        frameOk: r.frame_ok === true,
      };
    }
    case 'fill': {
      const page = pageOf(sender);
      const args: Record<string, unknown> = { entry: String(msg.entry), url: page.url, top_url: page.top_url };
      if (msg.confirmInsecure === true) args.confirm_insecure = true;
      const r = await client.request('fill', args);
      return { status: 'ok', username: String(r.username ?? ''), password: String(r.password ?? '') };
    }
    case 'totp': {
      const page = pageOf(sender);
      const args: Record<string, unknown> = { entry: String(msg.entry), url: page.url, top_url: page.top_url };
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

chrome.tabs.onRemoved.addListener((tabId) => pending.clear(tabId));

// For the end-to-end tests (headless Chromium does not deliver keyboard
// shortcuts): the same path as chrome.commands. Reachable only from the
// extension's own worker context.
(globalThis as { sandiqRunCommand?: typeof runCommand }).sandiqRunCommand = runCommand;

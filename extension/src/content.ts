// Content script (all frames). Finds login fields, shows the Sandiq icon in
// them, fills only on a user action (icon + choice, keyboard shortcut, popup),
// and offers to save credentials after a login form is submitted.
import {
  credentialsOf,
  findLoginGroups,
  findOtpTarget,
  findStandaloneUsernameFields,
  groupOf,
  isInput,
  isSubmitControl,
  splitCodeFields,
  type LoginGroup,
} from './lib/forms.ts';
import { setCodeValue, setFieldValue } from './lib/fill.ts';
import type {
  ActionResult,
  ContentCommand,
  ContentRequest,
  EntrySummary,
  FillReply,
  LookupReply,
  SaveOffer,
  TotpReply,
} from './lib/messages.ts';
import { PageUi, type MenuContent } from './content/ui.ts';

declare global {
  interface Window {
    __sandiqExtensionLoaded?: boolean;
  }
}

const TEXT = {
  noEntries: 'Нет записей для этого сайта',
  noOtpEntries: 'Нет кода 2FA для этого сайта',
  foreignFrame: 'Это окно другого сайта внутри страницы — подставлять сюда нельзя.',
  locked: 'Sandiq заблокирован.',
  unlock: 'Разблокировать Sandiq',
  unlocking: 'Введите мастер-пароль в окне Sandiq…',
  notPaired: 'Браузер не подключён к Sandiq. Нажмите на значок Sandiq на панели браузера и выберите «Подключить».',
  pairing: 'Подтвердите подключение в окне Sandiq.',
  appNotRunning: 'Приложение Sandiq не запущено.',
  hostMissing: 'Не установлен компонент sandiq-native-host (см. README расширения).',
  insecureNote: 'Страница открыта без HTTPS',
  insecureConfirm:
    'Эта страница открыта без защищённого соединения (http://). Пароль могут перехватить. Всё равно подставить?',
  noOtpField: 'Не найдено поле для кода 2FA',
  error: 'Ошибка Sandiq',
  otherHost: (entryHost: string, pageHost: string) =>
    `Эта запись сохранена для ${entryHost}, а вы на ${pageHost}.\n\n` +
    'Это другой адрес того же сайта. Подставляйте, только если доверяете этой странице.',
};

/**
 * Origins of the frames above this one. Chromium fills it in; the page cannot
 * change it. The app requires every one of them to be on the tab's site.
 */
function ancestors(): string[] {
  const list = (location as Location & { ancestorOrigins?: DOMStringList }).ancestorOrigins;
  return list ? Array.from(list) : [];
}

function main(): void {
  if (window.__sandiqExtensionLoaded) return;
  window.__sandiqExtensionLoaded = true;

  const ui = new PageUi(document);
  const isTop = window === window.top;
  let groups: LoginGroup[] = [];
  let alive = true;

  // ---------- messaging ----------

  async function send<T>(msg: ContentRequest): Promise<T> {
    try {
      return (await chrome.runtime.sendMessage(msg)) as T;
    } catch (e) {
      if (!chrome.runtime?.id) shutdown(); // extension reloaded: this script is orphaned
      return { status: 'error', code: 'internal', message: String(e) } as T;
    }
  }

  function shutdown(): void {
    alive = false;
    observer.disconnect();
    ui.destroy();
  }

  function failureText(r: { status?: string; code?: string; message?: string }): string {
    switch (r.status) {
      case 'locked':
        return TEXT.locked;
      case 'not-paired':
        return TEXT.notPaired;
      case 'pairing':
        return TEXT.pairing;
      case 'app-not-running':
        return TEXT.appNotRunning;
      case 'host-missing':
        return TEXT.hostMissing;
      default:
        return `${TEXT.error}: ${r.code ?? r.message ?? r.status ?? 'нет ответа'}`;
    }
  }

  // ---------- scanning ----------

  function scan(): void {
    if (!alive) return;
    groups = findLoginGroups(document);
    const fields = new Set<HTMLInputElement>();
    for (const g of groups) {
      if (g.password) {
        fields.add(g.password);
        if (g.username) fields.add(g.username);
      }
    }
    for (const u of findStandaloneUsernameFields(document)) fields.add(u);
    ui.syncIcons(fields, (field) => void openMenu(field, 'fill', false));
  }

  // throttled, not debounced: a page that never stops mutating still gets scanned
  let scanTimer: ReturnType<typeof setTimeout> | undefined;
  function scheduleScan(): void {
    if (scanTimer !== undefined) return;
    scanTimer = setTimeout(() => {
      scanTimer = undefined;
      scan();
    }, 250);
  }

  /** Whether a mutated node is or contains an <input> (other changes cannot add login fields). */
  function touchesInputs(n: Node): boolean {
    if (n.nodeType !== 1) return false;
    const e = n as Element;
    return e.tagName === 'INPUT' || e.getElementsByTagName('input').length > 0;
  }

  const observer = new MutationObserver((records) => {
    for (const r of records) {
      const relevant =
        r.type === 'attributes'
          ? touchesInputs(r.target)
          : Array.from(r.addedNodes).some(touchesInputs) || Array.from(r.removedNodes).some(touchesInputs);
      if (relevant) {
        scheduleScan();
        return;
      }
    }
  });
  observer.observe(document.documentElement, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ['type', 'style', 'class', 'hidden', 'disabled', 'autocomplete'],
  });
  document.addEventListener('focusin', (e) => isInput(e.target) && scheduleScan(), true);

  /** The login group to fill: the one around `field`, else the first on the page. */
  function targetGroup(field: HTMLInputElement | null): { group: LoginGroup | null; username: HTMLInputElement | null } {
    groups = findLoginGroups(document);
    const g = groupOf(groups, field);
    if (g) return { group: g, username: g.username };
    if (field && field.type !== 'password') return { group: null, username: field }; // standalone username
    const first = groups.find((x) => x.password) ?? null;
    if (first) return { group: first, username: first.username };
    const standalone = findStandaloneUsernameFields(document)[0] ?? null;
    return { group: null, username: standalone };
  }

  // ---------- filling ----------

  async function fill(entry: string, anchor: HTMLInputElement | null, insecure: boolean): Promise<ActionResult> {
    const { group, username } = targetGroup(anchor);
    const password = group?.password ?? null;
    if (!password && !username) return { done: false, reason: 'no-fields' };
    let confirmed = false;
    if (insecure) {
      if (!window.confirm(TEXT.insecureConfirm)) return { done: false, reason: 'cancelled' };
      confirmed = true;
    }
    let r = await send<FillReply>({ type: 'fill', entry, confirmInsecure: confirmed, ancestors: ancestors() });
    if (r.status === 'error' && r.code === 'insecure-needs-confirmation' && !confirmed) {
      if (!window.confirm(TEXT.insecureConfirm)) return { done: false, reason: 'cancelled' };
      r = await send<FillReply>({ type: 'fill', entry, confirmInsecure: true, ancestors: ancestors() });
    }
    if (r.status !== 'ok') {
      showMessage(anchor ?? password ?? username, failureText(r));
      return { done: false, reason: r.status === 'error' ? (r.code ?? 'error') : r.status };
    }
    if (username && r.username) setFieldValue(username, r.username);
    if (password && r.password) setFieldValue(password, r.password);
    ui.hideMenu();
    return { done: true };
  }

  async function insertTotp(entry: string, target: HTMLInputElement): Promise<ActionResult> {
    let r = await send<TotpReply>({ type: 'totp', entry, ancestors: ancestors() });
    if (r.status === 'error' && r.code === 'insecure-needs-confirmation') {
      if (!window.confirm(TEXT.insecureConfirm)) return { done: false, reason: 'cancelled' };
      r = await send<TotpReply>({ type: 'totp', entry, confirmInsecure: true, ancestors: ancestors() });
    }
    if (r.status !== 'ok') {
      showMessage(target, failureText(r));
      return { done: false, reason: r.status === 'error' ? (r.code ?? 'error') : r.status };
    }
    setCodeValue(splitCodeFields(target, r.code.length) ?? [target], r.code);
    ui.hideMenu();
    return { done: true };
  }

  function showMessage(anchor: HTMLInputElement | null, message: string): void {
    ui.showMenu(anchor, { message });
  }

  // ---------- the menu ----------

  // entries the user already allowed on this page although they were saved
  // for another host of the site
  const allowedHere = new Set<string>();

  /**
   * An entry saved for another host of the same site (`app.example.com` vs
   * `example.com`) is used only after a native confirmation that names both
   * hosts: a page there may be someone else's (a user-content subdomain, a
   * hijacked one), and the browser's own dialog cannot be hidden by the page.
   */
  function sameSiteAllowed(e: EntrySummary): boolean {
    if (e.match === 'exact_host' || allowedHere.has(e.id)) return true;
    if (!window.confirm(TEXT.otherHost(e.host || '?', location.host))) return false;
    allowedHere.add(e.id);
    return true;
  }

  /**
   * Looks up entries for this frame and shows them under `anchor`. With
   * `autoPick` (keyboard shortcut) a single match saved for this very host is
   * used right away.
   */
  async function openMenu(anchor: HTMLInputElement | null, mode: 'fill' | 'totp', autoPick: boolean): Promise<ActionResult> {
    ui.showMenu(anchor, { loading: true });
    const r = await send<LookupReply>({ type: 'lookup', ancestors: ancestors() });
    if (r.status !== 'ok') {
      renderFailure(anchor, mode, r, autoPick);
      return { done: false, reason: r.status };
    }
    if (!r.frameOk) {
      ui.showMenu(anchor, { message: TEXT.foreignFrame });
      return { done: false, reason: 'frame-not-allowed' };
    }
    const entries: EntrySummary[] = mode === 'totp' ? r.entries.filter((e) => e.has_otp) : r.entries;
    const choose = async (id: string): Promise<ActionResult> => {
      const e = entries.find((x) => x.id === id);
      if (!e || !sameSiteAllowed(e)) return { done: false, reason: 'cancelled' };
      if (mode === 'fill') return fill(id, anchor, r.insecure);
      const target = anchor ?? findOtpTarget(document);
      if (!target) {
        showMessage(null, TEXT.noOtpField);
        return { done: false, reason: 'no-fields' };
      }
      return insertTotp(id, target);
    };
    if (autoPick && entries.length === 1 && entries[0]!.match === 'exact_host') return choose(entries[0]!.id);
    const content: MenuContent = {
      // an entry for another host of the site says which one
      items: entries.map((e) => ({
        id: e.id,
        title: e.title,
        subtitle: e.username,
        host: e.match === 'exact_host' ? undefined : e.host,
      })),
      message: entries.length ? undefined : mode === 'totp' ? TEXT.noOtpEntries : TEXT.noEntries,
      note: r.insecure && mode === 'fill' ? TEXT.insecureNote : undefined,
      onChoose: (id) => void choose(id),
    };
    ui.showMenu(anchor, content, autoPick);
    return { done: false, reason: entries.length ? 'menu' : 'no-entries' };
  }

  function renderFailure(
    anchor: HTMLInputElement | null,
    mode: 'fill' | 'totp',
    r: { status: string; code?: string; message?: string },
    autoPick: boolean,
  ): void {
    if (r.status !== 'locked') {
      ui.showMenu(anchor, { message: failureText(r) });
      return;
    }
    ui.showMenu(
      anchor,
      {
        message: TEXT.locked,
        action: {
          label: TEXT.unlock,
          run: () => void unlockAndRetry(anchor, mode, autoPick),
        },
      },
      autoPick,
    );
  }

  async function unlockAndRetry(anchor: HTMLInputElement | null, mode: 'fill' | 'totp', autoPick: boolean): Promise<void> {
    ui.showMenu(anchor, { message: TEXT.unlocking });
    await send({ type: 'unlock' });
    // wait for the user to unlock in the app, then show the entries
    for (let i = 0; i < 60 && ui.isMenuOpen(); i++) {
      const s = await send<{ state?: string; status?: string }>({ type: 'status' });
      if (s?.state === 'unlocked') {
        void openMenu(anchor, mode, autoPick);
        return;
      }
      if (s?.state !== 'locked') {
        ui.showMenu(anchor, { message: failureText({ status: s?.state ?? s?.status }) });
        return;
      }
      await new Promise((res) => setTimeout(res, 1500));
    }
  }

  // ---------- commands from the background (keyboard shortcut, popup) ----------

  function focusedField(): HTMLInputElement | null {
    const a = document.activeElement;
    return isInput(a) ? a : null;
  }

  /** hasFocus() is also true for the parents of a focused frame; skip those. */
  function frameHasOwnFocus(): boolean {
    if (!document.hasFocus()) return false;
    const a = document.activeElement;
    return !(a && (a.tagName === 'IFRAME' || a.tagName === 'FRAME'));
  }

  function hasLoginFields(): boolean {
    const { group, username } = targetGroup(null);
    return !!(group?.password || username);
  }

  chrome.runtime.onMessage.addListener((msg: ContentCommand, sender, sendResponse) => {
    if (sender.id !== chrome.runtime.id || !alive) return false;
    let work: Promise<ActionResult> | null = null;
    switch (msg?.type) {
      case 'command': {
        // sent to every frame; only the frame that holds the focus acts
        if (!frameHasOwnFocus()) return false;
        if (msg.name === 'fill-login') {
          const f = focusedField();
          let anchor = f && groupOf(findLoginGroups(document), f) ? f : null;
          if (!anchor && f && findStandaloneUsernameFields(document).includes(f)) anchor = f;
          if (!anchor) {
            const t = targetGroup(null);
            anchor = t.group?.password ?? t.username;
          }
          if (!anchor) return false;
          work = openMenu(anchor, 'fill', true);
        } else if (msg.name === 'insert-totp') {
          const target = findOtpTarget(document);
          if (!target) {
            if (!isTop) return false;
            showMessage(null, TEXT.noOtpField);
            work = Promise.resolve({ done: false, reason: 'no-fields' });
          } else {
            work = openMenu(target, 'totp', true);
          }
        }
        break;
      }
      case 'do-fill': {
        if (!hasLoginFields()) {
          if (msg.broadcast) return false; // let a frame with a form answer
          sendResponse({ done: false, reason: 'no-fields' });
          return false;
        }
        work = fill(msg.entry, focusedField(), location.protocol === 'http:');
        break;
      }
      case 'do-totp': {
        const target = findOtpTarget(document);
        if (!target) {
          if (msg.broadcast) return false;
          sendResponse({ done: false, reason: 'no-fields' });
          return false;
        }
        work = insertTotp(msg.entry, target);
        break;
      }
      case 'show-save-bar': {
        if (isTop) showSaveBar(msg.offer);
        sendResponse({ done: isTop });
        return false;
      }
      default:
        return false;
    }
    if (!work) return false;
    work.then(sendResponse, (e) => sendResponse({ done: false, reason: String(e) }));
    return true;
  });

  // ---------- save password ----------

  let lastSubmitted = '';
  let lastSubmittedAt = 0;

  function onPossibleSubmit(from: Element | null): void {
    if (!alive || !from) return;
    groups = findLoginGroups(document);
    let group = groupOf(groups, from);
    if (!group && from.tagName === 'FORM') group = groups.find((g) => g.form === from) ?? null;
    if (!group && !(from as HTMLFormElement).form) {
      // a button outside any form: the only login group of the page
      const loose = groups.filter((g) => !g.form);
      if (loose.length === 1) group = loose[0]!;
    }
    if (!group) return;
    // a real user action must be behind it: page script alone cannot make
    // Sandiq compare or offer to save credentials
    if ((navigator as Navigator & { userActivation?: { isActive: boolean } }).userActivation?.isActive !== true) return;
    const creds = credentialsOf(group);
    if (!creds) return;
    const key = `${creds.username}\u0000${creds.password}`;
    if (key === lastSubmitted && Date.now() - lastSubmittedAt < 3000) return;
    lastSubmitted = key;
    lastSubmittedAt = Date.now();
    void send({ type: 'submitted', username: creds.username, password: creds.password, ancestors: ancestors() });
    // keep the copy only as long as the de-duplication needs it
    setTimeout(() => {
      if (Date.now() - lastSubmittedAt >= 3000) lastSubmitted = '';
    }, 3100);
  }

  document.addEventListener('submit', (e) => onPossibleSubmit(e.target as Element), true);
  document.addEventListener(
    'click',
    (e) => {
      if (!e.isTrusted || ui.owns(e.target)) return;
      const t = e.target as Element | null;
      const control = t?.closest?.('button, input[type="submit"], input[type="image"], input[type="button"], [role="button"]');
      if (!control) return;
      const all = findLoginGroups(document);
      const g = groupOf(all, control) ?? (all.length === 1 && !all[0]!.form ? all[0]! : null);
      if (isSubmitControl(control, g)) onPossibleSubmit(control);
    },
    true,
  );
  document.addEventListener(
    'keydown',
    (e) => {
      if (!e.isTrusted || e.key !== 'Enter' || !isInput(e.target)) return;
      const g = groupOf(findLoginGroups(document), e.target);
      if (g) onPossibleSubmit(e.target);
    },
    true,
  );

  function showSaveBar(offer: SaveOffer): void {
    const text =
      offer.kind === 'changed'
        ? `Обновить пароль для ${offer.title || offer.site}?`
        : `Сохранить пароль для ${offer.site}?`;
    ui.showBar({
      text,
      // always the host the form was on
      detail: [offer.username, offer.site].filter(Boolean).join(' · '),
      onSave: () => void decide(offer, true),
      onDismiss: () => void decide(offer, false),
    });
  }

  async function decide(offer: SaveOffer, save: boolean): Promise<void> {
    if (!save) {
      ui.hideBar();
      await send({ type: 'save-decision', token: offer.token, save: false });
      return;
    }
    ui.setBarStatus('Сохранение…');
    const r = await send<{ status: string; code?: string }>({ type: 'save-decision', token: offer.token, save: true });
    if (r.status === 'ok') {
      ui.setBarStatus(offer.kind === 'changed' ? 'Пароль обновлён' : 'Пароль сохранён в Sandiq', 2500);
    } else if (r.status === 'locked') {
      ui.setBarStatus(TEXT.locked, undefined, {
        label: TEXT.unlock,
        run: async () => {
          await send({ type: 'unlock' });
          showSaveBar(offer); // the background kept the credentials; Save works after unlocking
        },
      });
    } else if (r.status === 'error' && r.code === 'expired') {
      ui.setBarStatus('Время истекло. Войдите ещё раз, чтобы сохранить пароль.', 4000);
    } else {
      ui.setBarStatus(failureText(r), 5000);
    }
  }

  // ---------- start ----------

  scan();
  if (isTop) {
    void send<{ offer: SaveOffer | null }>({ type: 'page-ready' }).then((r) => {
      if (r && 'offer' in r && r.offer) showSaveBar(r.offer);
    });
  }
}

main();

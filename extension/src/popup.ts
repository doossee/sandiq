// Toolbar popup: connection state, pairing, unlock, entries for the current tab.
import type { ActionResult, EntrySummary, PopupRequest, PopupState } from './lib/messages.ts';

const view = document.getElementById('view') as HTMLElement;
const siteEl = document.getElementById('site') as HTMLElement;
const params = new URLSearchParams(location.search);
// Opened as a page with ?tabId=… (tests, or a pinned tab), not as the toolbar popup.
const asPage = params.has('tabId');

let pollTimer: ReturnType<typeof setTimeout> | undefined;

async function send<T>(msg: PopupRequest): Promise<T> {
  try {
    return (await chrome.runtime.sendMessage(msg)) as T;
  } catch (e) {
    return { state: 'error', status: 'error', message: String(e) } as T;
  }
}

async function tabId(): Promise<number | undefined> {
  const p = params.get('tabId');
  if (p) return Number(p);
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  return tab?.id;
}

function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string> = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else e.setAttribute(k, v);
  }
  for (const c of children) e.append(c);
  return e;
}

function button(label: string, onClick: () => void, primary = false, id?: string): HTMLButtonElement {
  const b = h('button', { type: 'button', ...(primary ? { class: 'primary' } : {}), ...(id ? { id } : {}) }, label);
  b.addEventListener('click', onClick);
  return b;
}

function show(...nodes: Node[]): void {
  view.replaceChildren(...nodes);
}

function statusLine(): HTMLElement {
  return h('p', { id: 'status', class: 'muted' });
}

function setStatus(text: string, cls = 'muted'): void {
  const s = document.getElementById('status');
  if (s) {
    s.className = cls;
    s.textContent = text;
  }
}

const FAILURE_TEXT: Record<string, string> = {
  'no-fields': 'На странице не найдено подходящих полей.',
  'no-content-script': 'Обновите страницу и попробуйте снова.',
  cancelled: '',
  locked: 'Sandiq заблокирован.',
  'not-paired': 'Браузер не подключён к Sandiq.',
  'app-not-running': 'Приложение Sandiq не запущено.',
  'frame-not-allowed': 'Это окно другого сайта — подставлять нельзя.',
  'url-mismatch': 'Запись не для этого сайта.',
};

async function refresh(): Promise<void> {
  clearTimeout(pollTimer);
  const id = await tabId();
  const st = await send<PopupState>({ type: 'popup-state', tabId: id });
  render(st, id);
}

function render(st: PopupState, id: number | undefined): void {
  siteEl.textContent = '';
  switch (st?.state) {
    case 'app-not-running':
      show(
        h('h2', {}, 'Sandiq не запущен'),
        h('p', {}, 'Запустите приложение Sandiq на этом компьютере и нажмите «Повторить».'),
        button('Повторить', () => void refresh(), true),
      );
      return;
    case 'host-missing':
      show(
        h('h2', {}, 'Нет связи с Sandiq'),
        h('p', {}, 'Не установлен компонент sandiq-native-host. Запустите install-host.sh из папки расширения (см. README).'),
        button('Повторить', () => void refresh()),
      );
      return;
    case 'not-paired':
      show(
        h('h2', {}, 'Браузер не подключён'),
        h('p', {}, 'Подключите этот браузер к Sandiq, чтобы подставлять пароли и коды.'),
        button('Подключить', () => void pair(), true, 'pair'),
      );
      return;
    case 'pairing':
      showCode(st.code);
      void waitForPairing();
      return;
    case 'locked':
      show(
        h('h2', {}, 'Sandiq заблокирован'),
        h('p', {}, 'Разблокируйте Sandiq, чтобы увидеть записи для этого сайта.'),
        button('Разблокировать Sandiq', () => void unlock(), true, 'unlock'),
        statusLine(),
      );
      return;
    case 'unlocked':
      renderEntries(st, id);
      return;
    default: {
      const s = st as { code?: string; message?: string } | undefined;
      show(
        h('h2', {}, 'Ошибка'),
        h('p', {}, `Sandiq ответил ошибкой: ${s?.code ?? s?.message ?? 'нет ответа'}`),
        button('Повторить', () => void refresh()),
      );
    }
  }
}

function renderEntries(st: Extract<PopupState, { state: 'unlocked' }>, id: number | undefined): void {
  siteEl.textContent = st.site ?? '';
  if (!st.site || id === undefined) {
    show(h('p', { class: 'muted' }, 'На этой странице подставлять нечего.'));
    return;
  }
  const nodes: Node[] = [];
  if (st.insecure) nodes.push(h('p', { class: 'warn' }, 'Страница без HTTPS: перед подстановкой будет запрошено подтверждение.'));
  if (!st.entries.length) {
    nodes.push(h('p', { class: 'muted', id: 'empty' }, 'Нет записей для этого сайта'));
  } else {
    const list = h('ul', { class: 'entries' });
    for (const e of st.entries) list.append(entryRow(e, id));
    nodes.push(list);
  }
  nodes.push(statusLine());
  show(...nodes);
}

function entryRow(e: EntrySummary, id: number): HTMLElement {
  const actions = h('div', { class: 'entry-actions' });
  actions.append(button('Заполнить', () => void act('popup-fill', id, e.id), true));
  if (e.has_otp) actions.append(button('Вставить код', () => void act('popup-totp', id, e.id)));
  return h(
    'li',
    { 'data-entry': e.id },
    h(
      'div',
      { class: 'entry-text' },
      h('div', { class: 'entry-title' }, e.title || '(без названия)'),
      h('div', { class: 'entry-user' }, e.username || '—'),
      // saved for another host of the same site: say which
      ...(e.match !== 'exact_host' && e.host ? [h('div', { class: 'entry-host' }, `сохранено для ${e.host}`)] : []),
    ),
    actions,
  );
}

async function act(type: 'popup-fill' | 'popup-totp', id: number, entry: string): Promise<void> {
  setStatus(type === 'popup-fill' ? 'Заполнение…' : 'Вставка кода…');
  const r = await send<ActionResult & { status?: string }>({ type, tabId: id, entry });
  if (r?.done) {
    setStatus(type === 'popup-fill' ? 'Заполнено' : 'Код вставлен', 'ok');
    if (!asPage) setTimeout(() => window.close(), 500);
    return;
  }
  const reason = r?.reason ?? r?.status ?? 'error';
  setStatus(FAILURE_TEXT[reason] ?? `Не получилось: ${reason}`, 'warn');
}

// ---------- pairing ----------

function showCode(code: string): void {
  show(
    h('h2', {}, 'Подключение к Sandiq'),
    h('p', {}, 'Сверьте код с окном Sandiq на компьютере и нажмите там «Подключить».'),
    h('div', { class: 'code', id: 'pair-code' }, code),
    h('p', { class: 'muted', id: 'status' }, 'Ждём подтверждения в Sandiq…'),
  );
}

async function pair(): Promise<void> {
  show(h('p', { class: 'muted' }, 'Подключение…'));
  const r = await send<{ code?: string; status?: string; message?: string }>({ type: 'pair-start' });
  if (!r || typeof r.code !== 'string' || !/^\d{6}$/.test(r.code)) {
    const failed = r?.status && r.status !== 'error' ? ({ state: r.status } as PopupState) : { state: 'error' as const, message: r?.message };
    render(failed, await tabId());
    return;
  }
  showCode(r.code);
  await waitForPairing();
}

async function waitForPairing(): Promise<void> {
  const w = await send<{ state: string }>({ type: 'pair-wait' });
  if (w?.state === 'paired') {
    show(h('p', { class: 'ok', id: 'paired' }, 'Браузер подключён к Sandiq'));
    setTimeout(() => void refresh(), 800);
  } else if (w?.state === 'refused') {
    show(
      h('h2', {}, 'Подключение отклонено'),
      h('p', {}, 'В окне Sandiq нажали «Отмена» или коды не совпали.'),
      button('Попробовать ещё раз', () => void pair(), true),
    );
  } else {
    void refresh();
  }
}

// ---------- unlock ----------

async function unlock(): Promise<void> {
  setStatus('Введите мастер-пароль в окне Sandiq…');
  await send({ type: 'popup-unlock' });
  const started = Date.now();
  const poll = async () => {
    const id = await tabId();
    const st = await send<PopupState>({ type: 'popup-state', tabId: id });
    if (st?.state === 'locked' && Date.now() - started < 120_000) {
      pollTimer = setTimeout(() => void poll(), 1500);
      return;
    }
    render(st, id);
  };
  pollTimer = setTimeout(() => void poll(), 1000);
}

void refresh();

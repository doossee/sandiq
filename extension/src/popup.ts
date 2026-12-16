// Toolbar popup: connection state, pairing, unlock, entries for the current tab.
import type { ActionResult, EntrySummary, PopupRequest, PopupState } from './lib/messages.ts';
import { SANDIQ_EXTENSION_IDS } from './lib/ids.ts';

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
  'frame-not-allowed': 'Это окно другого сайта — заполнять его нельзя.',
  'url-mismatch': 'Запись не для этого сайта.',
  'insecure-needs-confirmation': 'Страница без HTTPS: заполнение не подтверждено.',
};

/** Known error codes in words, with the next step; the code itself goes last, small. */
const ERROR_TEXT: Record<string, string> = {
  timeout: 'Sandiq не отвечает. Проверьте, что приложение открыто, и повторите.',
  disconnected: 'Связь с Sandiq прервалась. Проверьте, что приложение открыто, и повторите.',
  internal: 'Что-то пошло не так в расширении. Повторите; если не поможет — перезапустите Sandiq.',
  'bad-reply': 'Sandiq ответил непонятно. Обновите расширение и приложение до одной версии.',
  'bad-request': 'Sandiq не понял запрос. Обновите расширение и приложение до одной версии.',
  error: 'Нет связи с фоновой частью расширения. Закройте и откройте это окно.',
};

function errorText(code: string | undefined): string {
  return (code && ERROR_TEXT[code]) || ERROR_TEXT.timeout!;
}

/** Retry with visible feedback: the screen says it is checking. */
function retry(): void {
  show(h('p', { class: 'muted', role: 'status' }, 'Проверяем…'));
  void refresh();
}

const IS_MAC = /Mac/i.test(navigator.platform);
const IS_WINDOWS = /Win/i.test(navigator.platform);

/** This copy's ID, for "which extension is this?" when the app will not let it in. */
function idLine(): HTMLElement {
  return h('p', { class: 'muted small' }, `ID расширения: ${chrome.runtime.id}`);
}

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
        button('Повторить', retry, true),
      );
      return;
    case 'host-missing':
      show(
        h('h2', {}, 'Нет связи с Sandiq'),
        h(
          'p',
          {},
          'Браузер не знает, как связаться с приложением. Откройте Sandiq → Настройки → Браузеры → «Зарегистрировать в браузерах» и нажмите «Повторить».',
        ),
        h(
          'p',
          { class: 'muted small' },
          'Sandiq регистрируется в Chrome, Edge, Chromium, Brave и Vivaldi.' +
            (IS_WINDOWS ? '' : ' Или запустите install-host.sh из папки расширения.'),
        ),
        idLine(),
        button('Повторить', retry, true),
      );
      return;
    case 'host-forbidden': {
      // the browser found Sandiq, but its registration does not list this copy
      const ours = SANDIQ_EXTENSION_IDS.includes(chrome.runtime.id);
      show(
        h('h2', {}, 'Эта копия расширения не допущена'),
        ours
          ? h(
              'p',
              {},
              'Sandiq знает это расширение с версии 0.5.5. Обновите приложение, затем Настройки → Браузеры → «Зарегистрировать в браузерах» и «Повторить».',
            )
          : h(
              'p',
              {},
              'Sandiq пускает только своё расширение: из Chrome Web Store или из файла sandiq-extension_<версия>.zip со страницы выпусков. У этой копии другой ID — так бывает, если распаковать файл …_chrome-web-store.zip: он только для загрузки в магазин. Удалите эту копию и поставьте нужную.',
            ),
        idLine(),
        button('Повторить', retry, true),
      );
      return;
    }
    case 'host-failed':
      show(
        h('h2', {}, 'Не удалось запустить связь с Sandiq'),
        h(
          'p',
          {},
          IS_MAC
            ? 'Браузер нашёл Sandiq, но не смог запустить его программу связи. Так бывает, если приложение переместили, удалили или запустили прямо с образа диска. Перенесите Sandiq в «Программы», откройте его оттуда, затем Настройки → Браузеры → «Зарегистрировать в браузерах».'
            : 'Браузер нашёл Sandiq, но не смог запустить его программу связи. Так бывает, если приложение переместили или удалили. Установите Sandiq заново, затем Настройки → Браузеры → «Зарегистрировать в браузерах».',
        ),
        idLine(),
        button('Повторить', retry, true),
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
      const s = st as { code?: string; message?: string; status?: string } | undefined;
      const code = s?.code ?? s?.status;
      show(
        h('h2', {}, 'Не получилось'),
        h('p', {}, errorText(code)),
        h('p', { class: 'muted small' }, `Код: ${code ?? 'нет ответа'}${s?.message && s.message !== code ? ` — ${s.message}` : ''}`),
        button('Повторить', retry, true),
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
    nodes.push(
      h('p', { class: 'muted', id: 'empty' }, 'Нет записей для этого сайта'),
      h('p', { class: 'muted small' }, `Найти любую запись — быстрый поиск Sandiq: ${IS_MAC ? '⌥ Space' : 'Alt+Space'}`),
    );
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
      h('div', { class: 'entry-title', title: e.title || '' }, e.title || '(без названия)'),
      h('div', { class: 'entry-user', title: e.username || '' }, e.username || '—'),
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
  setStatus(FAILURE_TEXT[reason] ?? `${errorText(reason)} (${reason})`, 'warn');
}

// ---------- pairing ----------

function showCode(code: string): void {
  show(
    h('h2', {}, 'Подключение к Sandiq'),
    h('p', {}, 'Сверьте код с окном Sandiq на компьютере. Если он такой же — нажмите там «Коды совпадают — подключить».'),
    // grouped like in the app: 123 456
    h('div', { class: 'code', id: 'pair-code', 'aria-label': `Код ${code.split('').join(' ')}` }, `${code.slice(0, 3)} ${code.slice(3)}`),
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
      h('p', {}, 'В окне Sandiq нажали «Не подключать» или не ответили вовремя.'),
      button('Попробовать ещё раз', () => void pair(), true),
    );
  } else {
    void refresh();
  }
}

// ---------- unlock ----------

async function unlock(): Promise<void> {
  const b = document.getElementById('unlock') as HTMLButtonElement | null;
  if (b) b.disabled = true;
  setStatus('Разблокируйте Sandiq в его окне — паролем или Touch ID…');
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

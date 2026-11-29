// In-page UI: field icons, the entry menu and the "save password?" bar.
// Everything lives in one closed shadow root on a zero-size fixed host, so the
// page can neither read it nor have its layout changed by it. All handlers
// ignore events the page synthesised (isTrusted).

export interface MenuItem {
  id: string;
  title: string;
  subtitle: string;
}

export interface MenuContent {
  loading?: boolean;
  items?: MenuItem[];
  message?: string;
  note?: string;
  action?: { label: string; run: () => void };
  onChoose?: (id: string) => void;
}

export interface BarContent {
  text: string;
  detail?: string;
  onSave: () => void;
  onDismiss: () => void;
}

const LOGO = `<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="2" y="2" width="20" height="20" rx="5" fill="#1d4ed8"/><path d="M8 11V9a4 4 0 0 1 8 0v2" fill="none" stroke="#fff" stroke-width="2"/><rect x="6.5" y="11" width="11" height="8" rx="1.5" fill="#fff"/><circle cx="12" cy="14.6" r="1.4" fill="#1d4ed8"/></svg>`;

const CSS = `
:host { all: initial; }
* { box-sizing: border-box; font-family: system-ui, -apple-system, "Segoe UI", Roboto, Arial, sans-serif; }
.icon { position: fixed; display: none; align-items: center; justify-content: center; width: 20px; height: 20px;
  padding: 0; margin: 0; border: 0; border-radius: 5px; background: transparent; cursor: pointer;
  pointer-events: auto; opacity: .9; }
.icon:hover, .icon:focus-visible { opacity: 1; background: rgba(29, 78, 216, .12); outline: none; }
.icon svg { width: 16px; height: 16px; display: block; }
.panel { position: fixed; pointer-events: auto; background: #fff; color: #111827; border: 1px solid #d1d5db;
  border-radius: 10px; box-shadow: 0 10px 30px rgba(0,0,0,.18); font-size: 13px; line-height: 1.35; }
.menu { min-width: 240px; max-width: 360px; padding: 6px; }
.head { display: flex; align-items: center; gap: 6px; padding: 4px 6px 6px; font-size: 12px; font-weight: 600; color: #374151; }
.head svg { width: 16px; height: 16px; }
.item { display: block; width: 100%; text-align: left; border: 0; background: transparent; padding: 7px 8px;
  border-radius: 6px; cursor: pointer; color: inherit; font: inherit; }
.item:hover, .item:focus { background: #eff6ff; outline: none; }
.t { display: block; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.u { display: block; font-size: 12px; color: #6b7280; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.msg { padding: 6px 8px; color: #374151; }
.note { padding: 2px 8px 6px; color: #b45309; font-size: 12px; }
.btn { font: inherit; font-weight: 600; border-radius: 6px; padding: 6px 12px; cursor: pointer; border: 1px solid #d1d5db;
  background: #fff; color: #111827; }
.btn.primary { background: #1d4ed8; border-color: #1d4ed8; color: #fff; }
.btn:focus-visible { outline: 2px solid #93c5fd; outline-offset: 1px; }
.menu .btn { margin: 4px 8px 6px; }
.bar { top: 12px; right: 12px; width: 340px; max-width: calc(100vw - 24px); padding: 12px 14px; }
.bar .text { font-size: 14px; font-weight: 600; margin: 6px 0 2px; word-wrap: break-word; }
.bar .detail { color: #6b7280; font-size: 12px; margin-bottom: 10px; word-wrap: break-word; }
.bar .actions { display: flex; gap: 8px; justify-content: flex-end; }
.bar .status { color: #047857; font-weight: 600; }
.spin { display: inline-block; width: 12px; height: 12px; border: 2px solid #93c5fd; border-top-color: transparent;
  border-radius: 50%; animation: s .8s linear infinite; vertical-align: -2px; margin-right: 6px; }
@keyframes s { to { transform: rotate(360deg); } }
@media (prefers-color-scheme: dark) {
  .panel { background: #1f2937; color: #f3f4f6; border-color: #374151; }
  .head, .msg { color: #d1d5db; }
  .u, .bar .detail { color: #9ca3af; }
  .item:hover, .item:focus { background: #374151; }
  .btn { background: #374151; color: #f3f4f6; border-color: #4b5563; }
  .btn.primary { background: #2563eb; border-color: #2563eb; }
  .note { color: #fbbf24; }
  .bar .status { color: #34d399; }
}
`;

const HOST_STYLE = [
  'all: initial',
  'position: fixed',
  'top: 0',
  'left: 0',
  'width: 0',
  'height: 0',
  'margin: 0',
  'padding: 0',
  'border: 0',
  'overflow: visible',
  'display: block',
  'pointer-events: none',
  'z-index: 2147483647',
  'transform: none',
  'filter: none',
]
  .map((d) => `${d} !important`)
  .join('; ');

function el<K extends keyof HTMLElementTagNameMap>(
  doc: Document,
  tag: K,
  cls?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const e = doc.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function trusted(handler: (e: Event) => void): (e: Event) => void {
  return (e) => {
    if (!e.isTrusted) return;
    e.preventDefault();
    e.stopPropagation();
    handler(e);
  };
}

export class PageUi {
  private readonly doc: Document;
  private host: HTMLElement | null = null;
  private root: ShadowRoot | null = null;
  private icons = new Map<HTMLInputElement, HTMLButtonElement>();
  private menu: HTMLDivElement | null = null;
  private menuAnchor: HTMLInputElement | null = null;
  private bar: HTMLDivElement | null = null;
  private barTimer: ReturnType<typeof setTimeout> | undefined;
  private onIcon: (field: HTMLInputElement) => void = () => {};
  private rafPending = false;
  private resizeObserver: ResizeObserver | null = null;
  private interval: ReturnType<typeof setInterval> | undefined;

  constructor(doc: Document) {
    this.doc = doc;
  }

  private ensureRoot(): ShadowRoot {
    if (this.root && this.host) {
      if (!this.host.isConnected) this.doc.documentElement.appendChild(this.host);
      return this.root;
    }
    const host = this.doc.createElement('sandiq-extension-ui');
    host.setAttribute('style', HOST_STYLE);
    const root = host.attachShadow({ mode: 'closed' });
    const style = this.doc.createElement('style');
    style.textContent = CSS;
    root.appendChild(style);
    this.doc.documentElement.appendChild(host);
    this.host = host;
    this.root = root;
    const w = this.doc.defaultView!;
    w.addEventListener('scroll', () => this.schedule(), { capture: true, passive: true });
    w.addEventListener('resize', () => this.schedule(), { passive: true });
    this.doc.addEventListener(
      'pointerdown',
      (e) => {
        if (this.menu && !e.composedPath().includes(host)) this.hideMenu();
      },
      true,
    );
    this.doc.addEventListener(
      'keydown',
      (e) => {
        if (e.key === 'Escape' && this.menu) this.hideMenu();
      },
      true,
    );
    if (typeof ResizeObserver !== 'undefined') this.resizeObserver = new ResizeObserver(() => this.schedule());
    // fields move without scroll/resize events too (layout shifts, animations)
    this.interval = setInterval(() => this.reposition(), 700);
    return root;
  }

  /** Whether `node` is (inside) this UI. */
  owns(node: EventTarget | null): boolean {
    return !!node && node === this.host;
  }

  // ---------- icons ----------

  syncIcons(fields: Set<HTMLInputElement>, onIcon: (field: HTMLInputElement) => void): void {
    this.onIcon = onIcon;
    for (const [field, icon] of this.icons) {
      if (!fields.has(field) || !field.isConnected) {
        icon.remove();
        this.icons.delete(field);
        this.resizeObserver?.unobserve(field);
      }
    }
    if (!fields.size && !this.root) return;
    const root = this.ensureRoot();
    for (const field of fields) {
      if (this.icons.has(field)) continue;
      const b = el(this.doc, 'button', 'icon');
      b.type = 'button';
      b.title = 'Sandiq';
      b.setAttribute('aria-label', 'Sandiq: выбрать запись');
      b.tabIndex = -1;
      b.innerHTML = LOGO; // static markup
      b.addEventListener('mousedown', (e) => e.isTrusted && e.preventDefault());
      b.addEventListener('click', trusted(() => this.onIcon(field)));
      root.appendChild(b);
      this.icons.set(field, b);
      this.resizeObserver?.observe(field);
    }
    this.reposition();
  }

  private schedule(): void {
    if (this.rafPending) return;
    this.rafPending = true;
    requestAnimationFrame(() => {
      this.rafPending = false;
      this.reposition();
    });
  }

  reposition(): void {
    const vw = this.doc.documentElement.clientWidth || this.doc.defaultView!.innerWidth;
    const vh = this.doc.documentElement.clientHeight || this.doc.defaultView!.innerHeight;
    for (const [field, icon] of this.icons) {
      const r = field.getBoundingClientRect();
      const visible =
        field.isConnected && r.width >= 40 && r.height >= 14 && r.bottom > 0 && r.right > 0 && r.top < vh && r.left < vw;
      const shown = visible && (field as Element & { checkVisibility?: () => boolean }).checkVisibility?.() !== false;
      if (!shown) {
        icon.style.display = 'none';
        continue;
      }
      const size = Math.max(14, Math.min(20, r.height - 4));
      icon.style.display = 'flex';
      icon.style.width = `${size}px`;
      icon.style.height = `${size}px`;
      icon.style.left = `${Math.round(r.right - size - 6)}px`;
      icon.style.top = `${Math.round(r.top + (r.height - size) / 2)}px`;
    }
    if (this.menu && this.menuAnchor) this.placeMenu();
  }

  // ---------- menu ----------

  menuAnchorField(): HTMLInputElement | null {
    return this.menu ? this.menuAnchor : null;
  }

  isMenuOpen(): boolean {
    return !!this.menu;
  }

  showMenu(anchor: HTMLInputElement | null, content: MenuContent, focusFirst = false): void {
    const root = this.ensureRoot();
    this.menu?.remove();
    const menu = el(this.doc, 'div', 'panel menu');
    menu.setAttribute('role', 'menu');
    const head = el(this.doc, 'div', 'head');
    head.innerHTML = LOGO; // static markup
    head.appendChild(this.doc.createTextNode('Sandiq'));
    menu.appendChild(head);
    if (content.loading) {
      const m = el(this.doc, 'div', 'msg');
      m.appendChild(el(this.doc, 'span', 'spin'));
      m.appendChild(this.doc.createTextNode('Загрузка…'));
      menu.appendChild(m);
    }
    if (content.note) menu.appendChild(el(this.doc, 'div', 'note', content.note));
    const buttons: HTMLButtonElement[] = [];
    for (const item of content.items ?? []) {
      const b = el(this.doc, 'button', 'item');
      b.type = 'button';
      b.setAttribute('role', 'menuitem');
      b.appendChild(el(this.doc, 'span', 't', item.title || '(без названия)'));
      b.appendChild(el(this.doc, 'span', 'u', item.subtitle || '—'));
      b.addEventListener('click', trusted(() => content.onChoose?.(item.id)));
      buttons.push(b);
      menu.appendChild(b);
    }
    if (content.message) menu.appendChild(el(this.doc, 'div', 'msg', content.message));
    if (content.action) {
      const a = el(this.doc, 'button', 'btn primary', content.action.label);
      a.type = 'button';
      const run = content.action.run;
      a.addEventListener('click', trusted(() => run()));
      buttons.push(a);
      menu.appendChild(a);
    }
    menu.addEventListener('keydown', (e) => {
      if (!e.isTrusted) return;
      const i = buttons.indexOf(this.root?.activeElement as HTMLButtonElement);
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        const next = buttons[(i + (e.key === 'ArrowDown' ? 1 : buttons.length - 1)) % buttons.length];
        next?.focus();
      }
    });
    root.appendChild(menu);
    this.menu = menu;
    this.menuAnchor = anchor;
    this.placeMenu();
    if (focusFirst) buttons[0]?.focus();
  }

  private placeMenu(): void {
    const menu = this.menu;
    if (!menu) return;
    const w = this.doc.defaultView!;
    const vw = this.doc.documentElement.clientWidth || w.innerWidth;
    const vh = this.doc.documentElement.clientHeight || w.innerHeight;
    if (!this.menuAnchor) {
      menu.style.top = '12px';
      menu.style.right = '12px';
      menu.style.left = 'auto';
      return;
    }
    const r = this.menuAnchor.getBoundingClientRect();
    const width = Math.min(360, Math.max(240, r.width));
    menu.style.width = `${width}px`;
    const left = Math.max(8, Math.min(r.left, vw - width - 8));
    const h = menu.offsetHeight || 120;
    const below = r.bottom + 4;
    const top = below + h > vh && r.top - h - 4 > 0 ? r.top - h - 4 : below;
    menu.style.left = `${Math.round(left)}px`;
    menu.style.top = `${Math.round(top)}px`;
  }

  hideMenu(): void {
    this.menu?.remove();
    this.menu = null;
    this.menuAnchor = null;
  }

  // ---------- save bar ----------

  showBar(content: BarContent): void {
    const root = this.ensureRoot();
    this.hideBar();
    const bar = el(this.doc, 'div', 'panel bar');
    bar.setAttribute('role', 'dialog');
    bar.setAttribute('aria-label', 'Sandiq');
    const head = el(this.doc, 'div', 'head');
    head.style.padding = '0';
    head.innerHTML = LOGO; // static markup
    head.appendChild(this.doc.createTextNode('Sandiq'));
    bar.appendChild(head);
    bar.appendChild(el(this.doc, 'div', 'text', content.text));
    if (content.detail) bar.appendChild(el(this.doc, 'div', 'detail', content.detail));
    const actions = el(this.doc, 'div', 'actions');
    const save = el(this.doc, 'button', 'btn primary', 'Сохранить');
    save.type = 'button';
    save.addEventListener('click', trusted(() => content.onSave()));
    const later = el(this.doc, 'button', 'btn', 'Не сейчас');
    later.type = 'button';
    later.addEventListener('click', trusted(() => content.onDismiss()));
    actions.append(later, save);
    bar.appendChild(actions);
    root.appendChild(bar);
    this.bar = bar;
  }

  /** Replaces the bar's buttons with a status line; hides the bar after `hideAfterMs`. */
  setBarStatus(text: string, hideAfterMs?: number, action?: { label: string; run: () => void }): void {
    const bar = this.bar;
    if (!bar) return;
    const actions = bar.querySelector('.actions');
    if (actions) {
      actions.textContent = '';
      const s = el(this.doc, 'span', 'status', text);
      actions.appendChild(s);
      if (action) {
        const b = el(this.doc, 'button', 'btn', action.label);
        b.type = 'button';
        b.addEventListener('click', trusted(() => action.run()));
        actions.appendChild(b);
      }
    }
    clearTimeout(this.barTimer);
    if (hideAfterMs) this.barTimer = setTimeout(() => this.hideBar(), hideAfterMs);
  }

  isBarShown(): boolean {
    return !!this.bar;
  }

  hideBar(): void {
    clearTimeout(this.barTimer);
    this.bar?.remove();
    this.bar = null;
  }

  destroy(): void {
    clearInterval(this.interval);
    this.resizeObserver?.disconnect();
    this.host?.remove();
    this.host = null;
    this.root = null;
    this.icons.clear();
    this.menu = null;
    this.bar = null;
  }
}

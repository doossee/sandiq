// In-page UI: field icons, the entry menu and the "save password?" bar.
// Everything lives in one closed shadow root on a zero-size fixed host, so the
// page can neither read it nor have its layout changed by it. All handlers
// ignore events the page synthesised (isTrusted).
//
// The page can still style the host element or cover it (clickjacking: an
// invisible Sandiq menu under a decoy). So a click counts only when the
// browser itself reports the button as visible — IntersectionObserver v2:
// not covered by anything, no opacity, filter or transform on it or any
// ancestor — and has done so for a moment, the host's style is untouched and
// the click really landed on Sandiq.

export interface MenuItem {
  id: string;
  title: string;
  subtitle: string;
  /** Shown for entries saved for another host of the site. */
  host?: string;
}

export interface MenuContent {
  /** A spinner; with a string, that text instead of «Загрузка…». */
  loading?: boolean | string;
  items?: MenuItem[];
  message?: string;
  note?: string;
  action?: { label: string; run: () => void };
  onChoose?: (id: string) => void;
}

export interface BarContent {
  text: string;
  detail?: string;
  /** A warning line under the detail (e.g. Sandiq is locked). */
  note?: string;
  onSave: () => void;
  onDismiss: () => void;
}

export interface BarAction {
  label: string;
  run: () => void;
  primary?: boolean;
}

export interface BarStatus {
  kind?: 'busy' | 'ok' | 'error';
  /** Replaces the question («Сохранить пароль…?») with the outcome. */
  title?: string;
  hideAfterMs?: number;
  actions?: BarAction[];
}

// the app's icon: a white keyhole on its blue gradient (as scripts/icon.mjs draws it)
const LOGO = `<svg viewBox="0 0 24 24" aria-hidden="true"><defs><linearGradient id="sandiq-logo-g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#205ca6"/><stop offset="1" stop-color="#324282"/></linearGradient></defs><rect x="2" y="2" width="20" height="20" rx="4.5" fill="url(#sandiq-logo-g)"/><circle cx="12" cy="10.16" r="2.93" fill="#fff"/><path d="M10.4 12.6h3.2l.73 4.36H9.67z" fill="#fff"/></svg>`;

const CSS = `
:host { all: initial; }
* { box-sizing: border-box; font-family: system-ui, -apple-system, "Segoe UI", Roboto, Arial, sans-serif; }
.icon { position: fixed; display: none; align-items: center; justify-content: center; width: 24px; height: 24px;
  padding: 0; margin: 0; border: 0; border-radius: 6px; background: transparent; cursor: pointer;
  pointer-events: auto; }
.icon:hover, .icon:focus-visible { opacity: 1; background: rgba(29, 78, 216, .12); outline: none; }
.icon svg { width: 16px; height: 16px; display: block; pointer-events: none; }
.panel { position: fixed; pointer-events: auto; background: #fff; color: #111827; border: 1px solid #d1d5db;
  border-radius: 10px; box-shadow: 0 10px 30px rgba(0,0,0,.18); font-size: 13px; line-height: 1.35; }
.menu { min-width: 240px; max-width: 360px; padding: 6px; }
.head { display: flex; align-items: center; gap: 6px; padding: 4px 6px 6px; font-size: 12px; font-weight: 600; color: #374151; }
.head svg { width: 16px; height: 16px; }
.item { display: block; width: 100%; text-align: left; border: 0; background: transparent; padding: 7px 8px;
  border-radius: 6px; cursor: pointer; color: inherit; font: inherit; }
.item:hover, .item:focus { background: #eff6ff; outline: none; }
.item:focus-visible { outline: 2px solid #1d4ed8; outline-offset: -2px; }
.t { display: block; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.u { display: block; font-size: 12px; color: #4b5563; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.h { display: block; font-size: 11px; color: #b45309; overflow-wrap: anywhere; }
.msg { padding: 6px 8px; color: #374151; }
.note { padding: 2px 8px 6px; color: #b45309; font-size: 12px; }
.btn { font: inherit; font-weight: 600; border-radius: 6px; padding: 6px 12px; cursor: pointer; border: 1px solid #9ca3af;
  background: #fff; color: #111827; }
.btn.primary { background: #1d4ed8; border-color: #1d4ed8; color: #fff; }
.btn:focus-visible { outline: 2px solid #1d4ed8; outline-offset: 2px; }
.menu .btn { margin: 4px 8px 6px; }
.bar { top: 12px; right: 12px; width: 340px; max-width: calc(100vw - 24px); padding: 12px 14px; }
.bar .text { font-size: 14px; font-weight: 600; margin: 6px 0 2px; word-wrap: break-word; }
.bar .detail { color: #4b5563; font-size: 12px; margin-bottom: 10px; word-wrap: break-word; }
.bar .warn { color: #b45309; font-size: 12px; margin: -4px 0 10px; }
.bar .actions { display: flex; flex-wrap: wrap; gap: 8px; justify-content: flex-end; }
.bar .status { font-weight: 600; margin: 0 0 8px; }
.bar .status:empty { display: none; }
.bar .status.ok { color: #047857; }
.bar .status.error { color: #b45309; }
.bar .status.busy { color: #4b5563; font-weight: 400; }
.spin { display: inline-block; width: 12px; height: 12px; border: 2px solid #1d4ed8; border-top-color: transparent;
  border-radius: 50%; animation: s .8s linear infinite; vertical-align: -2px; margin-right: 6px; }
@keyframes s { to { transform: rotate(360deg); } }
@media (prefers-reduced-motion: reduce) { .spin { animation-duration: 2.4s; } }
@media (prefers-color-scheme: dark) {
  .panel { background: #1f2937; color: #f3f4f6; border-color: #374151; }
  .head, .msg { color: #d1d5db; }
  .u, .bar .detail { color: #9ca3af; }
  .item:hover, .item:focus { background: #2b3648; }
  .item:focus-visible, .btn:focus-visible { outline-color: #93c5fd; }
  .btn { background: #374151; color: #f3f4f6; border-color: #6b7280; }
  .btn.primary { background: #2563eb; border-color: #2563eb; }
  .note, .h, .bar .warn, .bar .status.error { color: #fbbf24; }
  .bar .status.ok { color: #34d399; }
  .bar .status.busy { color: #d1d5db; }
  .spin { border-color: #93c5fd; border-top-color: transparent; }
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

/** How long a button must have been visible before a click on it counts. */
export const MIN_VISIBLE_MS = 400;

const HAS_IO_V2 =
  typeof IntersectionObserver !== 'undefined' &&
  typeof IntersectionObserverEntry !== 'undefined' &&
  'isVisible' in IntersectionObserverEntry.prototype;

/** Host styles the page could use to hide or distort the UI. */
function hostLooksIntact(host: HTMLElement, win: Window): boolean {
  if (host.getAttribute('style') !== HOST_STYLE) return false;
  const cs = win.getComputedStyle(host);
  return (
    cs.opacity === '1' &&
    cs.visibility === 'visible' &&
    cs.display === 'block' &&
    (cs.filter === 'none' || cs.filter === '') &&
    (cs.transform === 'none' || cs.transform === '') &&
    (cs.clipPath === 'none' || cs.clipPath === '') &&
    (cs.mixBlendMode === 'normal' || cs.mixBlendMode === '')
  );
}

type Placed = { field: HTMLInputElement; icon: HTMLButtonElement; r: DOMRect };

/**
 * Whether the field can be seen: laid out, not `visibility: hidden` and not
 * transparent (opacity 0 on it or above it) — a page may keep a field it hides
 * that way, and an icon over nothing is confusing.
 */
function seen(field: HTMLInputElement): boolean {
  const f = field as Element & { checkVisibility?: (o?: object) => boolean };
  return (
    f.checkVisibility?.({ opacityProperty: true, checkOpacity: true, visibilityProperty: true, checkVisibilityCSS: true }) !==
    false
  );
}

/** How much of the smaller of two boxes lies inside the other (0–1). */
export function overlap(a: DOMRectReadOnly, b: DOMRectReadOnly): number {
  const w = Math.min(a.right, b.right) - Math.max(a.left, b.left);
  const h = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
  if (w <= 0 || h <= 0) return 0;
  const smaller = Math.min(a.width * a.height, b.width * b.height);
  return smaller > 0 ? (w * h) / smaller : 0;
}

/** Of two overlapping fields, the one a click in their common part reaches. */
function top(a: Placed, b: Placed): Placed {
  const x = (Math.max(a.r.left, b.r.left) + Math.min(a.r.right, b.r.right)) / 2;
  const y = (Math.max(a.r.top, b.r.top) + Math.min(a.r.bottom, b.r.bottom)) / 2;
  const root = a.field.getRootNode() as Document | ShadowRoot;
  const stack = typeof root.elementsFromPoint === 'function' ? root.elementsFromPoint(x, y) : [];
  const ia = stack.indexOf(a.field);
  const ib = stack.indexOf(b.field);
  if (ia >= 0 && (ib < 0 || ia < ib)) return a;
  if (ib >= 0) return b;
  return a.field.ownerDocument.activeElement === b.field ? b : a;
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
  private visibility: IntersectionObserver | null = null;
  /** When each button was last reported visible without interruption. */
  private visibleSince = new WeakMap<Element, number>();
  private hostWatch: MutationObserver | null = null;

  constructor(doc: Document) {
    this.doc = doc;
  }

  /** Starts tracking whether `el` is really visible (see the top comment). */
  private track(el: Element): void {
    if (!this.visibility && HAS_IO_V2) {
      this.visibility = new IntersectionObserver(
        (entries) => {
          for (const e of entries) {
            const visible = (e as IntersectionObserverEntry & { isVisible?: boolean }).isVisible === true && e.isIntersecting;
            if (!visible) this.visibleSince.delete(e.target);
            else if (!this.visibleSince.has(e.target)) this.visibleSince.set(e.target, e.time);
          }
        },
        { threshold: [0, 1], trackVisibility: true, delay: 100 } as IntersectionObserverInit,
      );
    }
    this.visibility?.observe(el);
  }

  private untrack(el: Element): void {
    this.visibility?.unobserve(el);
    this.visibleSince.delete(el);
  }

  /** Whether a click on `el` is one the user could see. */
  private clickAllowed(el: Element, e: Event): boolean {
    const host = this.host;
    const win = this.doc.defaultView;
    if (!host || !win || !host.isConnected || host.parentNode !== this.doc.documentElement) return false;
    if (!hostLooksIntact(host, win)) {
      this.restoreHost();
      return false;
    }
    if (HAS_IO_V2) {
      const since = this.visibleSince.get(el);
      if (since === undefined || win.performance.now() - since < MIN_VISIBLE_MS) return false;
    }
    // a mouse click must have landed on Sandiq itself (keyboard clicks have
    // no position: detail is 0)
    const m = e as MouseEvent;
    if (typeof m.detail === 'number' && m.detail > 0 && (m.clientX || m.clientY)) {
      if (this.doc.elementFromPoint(m.clientX, m.clientY) !== host) return false;
    }
    return true;
  }

  /** A click handler that ignores synthetic and hidden-UI clicks. */
  private guarded(el: Element, handler: () => void): (e: Event) => void {
    this.track(el);
    return (e) => {
      if (!e.isTrusted) return;
      e.preventDefault();
      e.stopPropagation();
      if (!this.clickAllowed(el, e)) return;
      handler();
    };
  }

  private restoreHost(): void {
    const host = this.host;
    if (!host) return;
    if (host.getAttribute('style') !== HOST_STYLE) host.setAttribute('style', HOST_STYLE);
    for (const a of Array.from(host.attributes)) {
      if (a.name !== 'style') host.removeAttribute(a.name);
    }
    if (host.parentNode !== this.doc.documentElement) this.doc.documentElement.appendChild(host);
  }

  private ensureRoot(): ShadowRoot {
    if (this.root && this.host) {
      if (!this.host.isConnected) this.doc.documentElement.appendChild(this.host);
      return this.root;
    }
    const host = this.doc.createElement('sandiq-extension-ui');
    host.setAttribute('style', HOST_STYLE);
    const root = host.attachShadow({ mode: 'closed' });
    // the page may not restyle the host (opacity 0 and the like): put it back
    this.hostWatch = new MutationObserver(() => this.restoreHost());
    this.hostWatch.observe(host, { attributes: true });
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
        this.untrack(icon);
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
      b.addEventListener('click', this.guarded(b, () => this.onIcon(field)));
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
    const shown: Placed[] = [];
    for (const [field, icon] of this.icons) {
      const r = field.getBoundingClientRect();
      const visible =
        field.isConnected && r.width >= 40 && r.height >= 14 && r.bottom > 0 && r.right > 0 && r.top < vh && r.left < vw;
      if (visible && seen(field)) shown.push({ field, icon, r });
      else icon.style.display = 'none';
    }
    // fields on top of each other (a sign-in step that keeps the next field,
    // made invisible, over the first one): one icon, on the field that gets
    // the clicks
    const covered = new Set<HTMLButtonElement>();
    for (let i = 0; i < shown.length; i++) {
      for (let j = i + 1; j < shown.length; j++) {
        const [a, b] = [shown[i]!, shown[j]!];
        if (overlap(a.r, b.r) > 0.5) covered.add((top(a, b) === a ? b : a).icon);
      }
    }
    for (const { icon, r } of shown) {
      if (covered.has(icon)) {
        icon.style.display = 'none';
        continue;
      }
      // a 24 px target (WCAG 2.5.8) around a 16 px logo; in a low field the
      // whole field height
      const size = Math.min(24, Math.max(14, Math.round(r.height)));
      const glyph = Math.min(16, size - 4);
      icon.style.display = 'flex';
      icon.style.width = `${size}px`;
      icon.style.height = `${size}px`;
      const svg = icon.firstElementChild as SVGElement | null;
      if (svg) {
        svg.style.width = `${glyph}px`;
        svg.style.height = `${glyph}px`;
      }
      icon.style.left = `${Math.round(r.right - size - 4)}px`;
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
    this.hideMenu();
    const menu = el(this.doc, 'div', 'panel menu');
    menu.setAttribute('role', 'menu');
    const head = el(this.doc, 'div', 'head');
    head.innerHTML = LOGO; // static markup
    head.appendChild(this.doc.createTextNode('Sandiq'));
    menu.appendChild(head);
    if (content.loading) {
      const m = el(this.doc, 'div', 'msg');
      m.setAttribute('role', 'status');
      m.appendChild(el(this.doc, 'span', 'spin'));
      m.appendChild(this.doc.createTextNode(typeof content.loading === 'string' ? content.loading : 'Загрузка…'));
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
      if (item.host) b.appendChild(el(this.doc, 'span', 'h', `сохранено для ${item.host}`));
      b.addEventListener('click', this.guarded(b, () => content.onChoose?.(item.id)));
      buttons.push(b);
      menu.appendChild(b);
    }
    if (content.message) menu.appendChild(el(this.doc, 'div', 'msg', content.message));
    if (content.action) {
      const a = el(this.doc, 'button', 'btn primary', content.action.label);
      a.type = 'button';
      const run = content.action.run;
      a.addEventListener('click', this.guarded(a, () => run()));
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
    this.menu?.querySelectorAll('button').forEach((b) => this.untrack(b));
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
    bar.setAttribute('aria-labelledby', 'sandiq-bar-text');
    const head = el(this.doc, 'div', 'head');
    head.style.padding = '0';
    head.innerHTML = LOGO; // static markup
    head.appendChild(this.doc.createTextNode('Sandiq'));
    bar.appendChild(head);
    const text = el(this.doc, 'div', 'text', content.text);
    text.id = 'sandiq-bar-text';
    bar.appendChild(text);
    if (content.detail) bar.appendChild(el(this.doc, 'div', 'detail', content.detail));
    if (content.note) bar.appendChild(el(this.doc, 'div', 'warn', content.note));
    // results are announced here (screen readers)
    const status = el(this.doc, 'div', 'status');
    status.setAttribute('role', 'status');
    bar.appendChild(status);
    // Esc in the bar = «Не сейчас»
    bar.addEventListener('keydown', (e) => {
      if (e.isTrusted && e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        content.onDismiss();
      }
    });
    const actions = el(this.doc, 'div', 'actions');
    const save = el(this.doc, 'button', 'btn primary', 'Сохранить');
    save.type = 'button';
    save.addEventListener('click', this.guarded(save, () => content.onSave()));
    const later = el(this.doc, 'button', 'btn', 'Не сейчас');
    later.type = 'button';
    later.addEventListener('click', this.guarded(later, () => content.onDismiss()));
    actions.append(later, save);
    bar.appendChild(actions);
    root.appendChild(bar);
    this.bar = bar;
  }

  /**
   * Shows the outcome in the bar: a status line (busy, success or error), the
   * buttons that make sense now, optionally a new title; hides the bar after
   * `hideAfterMs`.
   */
  setBarStatus(text: string, opts: BarStatus = {}): void {
    const bar = this.bar;
    if (!bar) return;
    if (opts.title) {
      const t = bar.querySelector('.text');
      if (t) t.textContent = opts.title;
      bar.querySelector('.warn')?.remove();
    }
    const status = bar.querySelector('.status');
    if (status) {
      status.className = `status ${opts.kind ?? 'busy'}`;
      status.textContent = text;
    }
    const actions = bar.querySelector('.actions');
    if (actions) {
      actions.querySelectorAll('button').forEach((b) => this.untrack(b));
      actions.textContent = '';
      for (const a of opts.actions ?? []) {
        const b = el(this.doc, 'button', a.primary ? 'btn primary' : 'btn', a.label);
        b.type = 'button';
        b.addEventListener('click', this.guarded(b, () => a.run()));
        actions.appendChild(b);
      }
    }
    clearTimeout(this.barTimer);
    if (opts.hideAfterMs) this.barTimer = setTimeout(() => this.hideBar(), opts.hideAfterMs);
  }

  isBarShown(): boolean {
    return !!this.bar;
  }

  hideBar(): void {
    clearTimeout(this.barTimer);
    this.bar?.querySelectorAll('button').forEach((b) => this.untrack(b));
    this.bar?.remove();
    this.bar = null;
  }

  destroy(): void {
    clearInterval(this.interval);
    this.resizeObserver?.disconnect();
    this.visibility?.disconnect();
    this.visibility = null;
    this.hostWatch?.disconnect();
    this.host?.remove();
    this.host = null;
    this.root = null;
    this.icons.clear();
    this.menu = null;
    this.bar = null;
  }
}

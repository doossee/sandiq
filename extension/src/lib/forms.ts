// Finding login fields on a page. Pure DOM code (no chrome.*), tested with jsdom.

export interface DetectOptions {
  /** Check the layout box too (off in jsdom, which has no layout). */
  checkLayout?: boolean;
}

/** One login (or sign-up / change-password) form on the page. */
export interface LoginGroup {
  /** <form>, or null when the fields are not inside a form. */
  form: HTMLFormElement | null;
  /** All visible password fields of the group, in document order. */
  passwords: HTMLInputElement[];
  /** The field to fill with the stored password (the current password); null on sign-up forms. */
  password: HTMLInputElement | null;
  /** Fields for a new password (sign-up, change password), in document order. */
  newPasswords: HTMLInputElement[];
  username: HTMLInputElement | null;
}

const USER_RE =
  /user|login|logon|e-?mail|mail|account|acct|identifier|phone|mobile|tel|nick|uname|логин|пользовател|почт|телефон|имя/i;
const SEARCH_RE = /search|query|^q$|поиск|найти/i;
const OTP_RE = /one[-_ ]?time|otp|totp|2fa|mfa|two[-_ ]?factor|verification|verify|auth(entication)?[-_ ]?code|security[-_ ]?code|sms[-_ ]?code|код/i;
const NEW_PW_RE = /new|confirm|repeat|retype|again|verify|re-?enter|second|нов|повтор|подтвер|ещё|еще/i;
const CURRENT_PW_RE = /current|old|existing|текущ|стар/i;
const LOGIN_BUTTON_RE = /log\s?in|sign\s?in|sign\s?on|submit|continue|next|enter|войти|вход|далее|продолжить|отправить|ok/i;

const TEXT_TYPES = new Set(['text', 'email', 'tel']);

function win(el: Element): Window & typeof globalThis {
  return el.ownerDocument.defaultView as Window & typeof globalThis;
}

export function isInput(el: unknown): el is HTMLInputElement {
  return !!el && typeof el === 'object' && (el as Element).nodeType === 1 && (el as Element).tagName === 'INPUT';
}

function autocompleteTokens(input: HTMLInputElement): string[] {
  return (input.getAttribute('autocomplete') || '').toLowerCase().split(/\s+/).filter(Boolean);
}

/** Text the page shows or uses for a field: name, id, placeholder, labels, aria-label. */
export function fieldHints(input: HTMLInputElement): string {
  const parts = [
    input.name,
    input.id,
    input.getAttribute('placeholder'),
    input.getAttribute('aria-label'),
    input.getAttribute('title'),
    input.getAttribute('data-testid'),
  ];
  const labels = input.labels;
  if (labels) for (const l of Array.from(labels)) parts.push(l.textContent);
  const by = input.getAttribute('aria-labelledby');
  if (by) {
    for (const id of by.split(/\s+/)) parts.push(input.ownerDocument.getElementById(id)?.textContent ?? null);
  }
  return parts.filter(Boolean).join(' ').replace(/\s+/g, ' ').trim();
}

export function isVisible(el: Element, opts: DetectOptions = {}): boolean {
  if ((el as HTMLElement).hidden) return false;
  if (isInput(el) && el.type === 'hidden') return false;
  const w = win(el);
  const checkLayout = opts.checkLayout !== false;
  const anyEl = el as Element & { checkVisibility?: (o?: object) => boolean };
  if (checkLayout && typeof anyEl.checkVisibility === 'function') {
    if (!anyEl.checkVisibility({ visibilityProperty: true })) return false;
  } else {
    // no layout engine: walk up for display:none / visibility:hidden
    for (let e: Element | null = el; e && e.nodeType === 1; e = e.parentElement) {
      if ((e as HTMLElement).hidden) return false;
      const st = w.getComputedStyle(e);
      if (st.display === 'none') return false;
      if (e === el && (st.visibility === 'hidden' || st.visibility === 'collapse')) return false;
    }
  }
  if (checkLayout) {
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return false;
  }
  return true;
}

function usable(input: HTMLInputElement, opts: DetectOptions): boolean {
  return !input.disabled && isVisible(input, opts);
}

export function isOtpField(input: HTMLInputElement): boolean {
  if (autocompleteTokens(input).includes('one-time-code')) return true;
  if (!['text', 'tel', 'number', 'password'].includes(input.type)) return false;
  const hints = fieldHints(input);
  if (OTP_RE.test(hints)) return true;
  return /^(code|pin|token)$/i.test(input.name) || /^(code|pin|token)$/i.test(input.id);
}

function isSearchField(input: HTMLInputElement): boolean {
  if (input.type === 'search') return true;
  if (input.closest('[role="search"]')) return true;
  return SEARCH_RE.test(`${input.name} ${input.id} ${input.getAttribute('aria-label') ?? ''}`);
}

function isPasswordField(input: HTMLInputElement): boolean {
  return input.type === 'password' && !autocompleteTokens(input).includes('one-time-code');
}

function isNewPasswordField(input: HTMLInputElement): boolean {
  const ac = autocompleteTokens(input);
  if (ac.includes('new-password')) return true;
  if (ac.includes('current-password')) return false;
  const hints = fieldHints(input);
  return NEW_PW_RE.test(hints) && !CURRENT_PW_RE.test(hints);
}

function isUsernameCandidate(input: HTMLInputElement, opts: DetectOptions): boolean {
  if (!TEXT_TYPES.has(input.type)) return false;
  if (!usable(input, opts)) return false;
  if (isSearchField(input) || isOtpField(input)) return false;
  return true;
}

const DOCUMENT_POSITION_FOLLOWING = 4; // Node.DOCUMENT_POSITION_FOLLOWING, without the global

function precedes(a: Node, b: Node): boolean {
  return (a.compareDocumentPosition(b) & DOCUMENT_POSITION_FOLLOWING) !== 0;
}

/** The username field that belongs to `password` (same form, before it). */
export function findUsernameField(password: HTMLInputElement, opts: DetectOptions = {}): HTMLInputElement | null {
  const scope: ParentNode = password.form ?? password.ownerDocument;
  const all = Array.from(scope.querySelectorAll('input')) as HTMLInputElement[];
  const before = all.filter((i) => i !== password && precedes(i, password) && isUsernameCandidate(i, opts));
  // without a <form> the whole page is the scope: stay inside the closest container that has candidates
  let candidates = before;
  if (!password.form && before.length > 1) {
    for (let box = password.parentElement; box; box = box.parentElement) {
      const near = before.filter((i) => box.contains(i));
      if (near.length) {
        candidates = near;
        break;
      }
    }
  }
  const last = <T>(xs: T[]): T | null => (xs.length ? xs[xs.length - 1]! : null);
  const byAutocomplete = candidates.filter((i) => {
    const ac = autocompleteTokens(i);
    return ac.includes('username') || ac.includes('email');
  });
  if (byAutocomplete.length) return last(byAutocomplete);
  const byHint = candidates.filter((i) => i.type === 'email' || USER_RE.test(fieldHints(i)));
  if (byHint.length) return last(byHint);
  return last(candidates);
}

/** Login, sign-up and change-password forms with at least one visible password field. */
export function findLoginGroups(doc: Document, opts: DetectOptions = {}): LoginGroup[] {
  const groups = new Map<HTMLFormElement | Document, HTMLInputElement[]>();
  for (const input of Array.from(doc.querySelectorAll('input')) as HTMLInputElement[]) {
    if (!isPasswordField(input) || !usable(input, opts)) continue;
    const key = input.form ?? doc;
    const list = groups.get(key) ?? [];
    list.push(input);
    groups.set(key, list);
  }
  const out: LoginGroup[] = [];
  for (const [key, passwords] of groups) {
    let newPasswords = passwords.filter(isNewPasswordField);
    let current = passwords.filter((p) => !newPasswords.includes(p));
    if (!newPasswords.length && passwords.length === 2) {
      // password + confirmation: a sign-up form
      newPasswords = passwords;
      current = [];
    } else if (!newPasswords.length && passwords.length >= 3) {
      // current, new, confirmation
      current = [passwords[0]!];
      newPasswords = passwords.slice(1);
    }
    const password = current.find((p) => autocompleteTokens(p).includes('current-password')) ?? current[0] ?? null;
    out.push({
      form: key === doc ? null : (key as HTMLFormElement),
      passwords,
      password,
      newPasswords,
      username: findUsernameField(password ?? passwords[0]!, opts),
    });
  }
  return out;
}

/**
 * Username fields of forms without a password field (first step of a
 * two-step login): marked with autocomplete="username" (or "email" inside a form).
 */
export function findStandaloneUsernameFields(doc: Document, opts: DetectOptions = {}): HTMLInputElement[] {
  const out: HTMLInputElement[] = [];
  for (const input of Array.from(doc.querySelectorAll('input')) as HTMLInputElement[]) {
    if (!isUsernameCandidate(input, opts)) continue;
    const ac = autocompleteTokens(input);
    const scope: ParentNode = input.form ?? doc;
    const hasPassword = Array.from(scope.querySelectorAll('input')).some(
      (i) => isPasswordField(i as HTMLInputElement) && usable(i as HTMLInputElement, opts),
    );
    if (hasPassword) continue;
    if (ac.includes('username') || (input.form && ac.includes('email') && USER_RE.test(fieldHints(input)))) out.push(input);
  }
  return out;
}

/** The group a field belongs to (as its username or one of its password fields). */
export function groupOf(groups: LoginGroup[], el: Element | null): LoginGroup | null {
  if (!el) return null;
  for (const g of groups) {
    if (g.username === el || g.passwords.includes(el as HTMLInputElement)) return g;
    if (g.form && g.form.contains(el)) return g;
  }
  return null;
}

/** What the user is submitting: the new password if the form sets one, else the current one. */
export function credentialsOf(group: LoginGroup): { username: string; password: string } | null {
  const newPw = group.newPasswords.find((p) => p.value);
  const password = newPw?.value || group.password?.value || group.passwords.find((p) => p.value)?.value || '';
  if (!password) return null;
  return { username: (group.username?.value ?? '').trim(), password };
}

/** Whether a click on `el` most likely submits the login form of `group`. */
export function isSubmitControl(el: Element, group: LoginGroup | null): boolean {
  const tag = el.tagName;
  const type = (el.getAttribute('type') || '').toLowerCase();
  if (tag === 'INPUT') {
    if (type === 'submit' || type === 'image') return true;
    if (type !== 'button') return false;
  }
  if (tag === 'BUTTON') {
    const form = (el as HTMLButtonElement).form;
    if ((type === '' || type === 'submit') && form) return true;
    if (type === 'reset') return false;
  }
  // a JS-driven button: only when its text looks like "log in"
  const text = `${el.textContent ?? ''} ${el.getAttribute('aria-label') ?? ''} ${(el as HTMLInputElement).value ?? ''}`;
  return !!group && LOGIN_BUTTON_RE.test(text);
}

/** The field for a 2FA code: the focused text field, else the first visible OTP-looking field. */
export function findOtpTarget(doc: Document, opts: DetectOptions = {}): HTMLInputElement | null {
  const active = doc.activeElement;
  if (isInput(active) && ['text', 'tel', 'number', 'password'].includes(active.type) && !active.disabled) {
    if (isOtpField(active) || !isPasswordField(active)) return active;
  }
  for (const input of Array.from(doc.querySelectorAll('input')) as HTMLInputElement[]) {
    if (isOtpField(input) && usable(input, opts)) return input;
  }
  return null;
}

/**
 * Code inputs split into one box per digit: the run of single-character
 * inputs that starts at `first`, if it is as long as the code.
 */
export function splitCodeFields(first: HTMLInputElement, length: number, opts: DetectOptions = {}): HTMLInputElement[] | null {
  if (first.maxLength !== 1) return null;
  const scope: ParentNode = first.form ?? first.parentElement?.parentElement ?? first.ownerDocument;
  const all = (Array.from(scope.querySelectorAll('input')) as HTMLInputElement[]).filter(
    (i) => i.maxLength === 1 && usable(i, opts),
  );
  const start = all.indexOf(first);
  if (start < 0 || all.length - start < length) return null;
  return all.slice(start, start + length);
}

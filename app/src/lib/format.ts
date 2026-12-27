// Russian formatting and safe HTML helpers for the UI.
import type { PasswordProblem } from "./api";

const MONTHS_GEN = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];

export function plural(n: number, one: string, few: string, many: string): string {
  const a = n % 10;
  const b = n % 100;
  if (a === 1 && b !== 11) return one;
  if (a >= 2 && a <= 4 && (b < 12 || b > 14)) return few;
  return many;
}

/** Backend times are naive UTC ("2026-11-28T09:12:00"). */
export function parseUtc(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  return new Date(/[zZ]|[+-]\d\d:?\d\d$/.test(iso) ? iso : iso + "Z");
}

const pad2 = (n: number) => (n < 10 ? "0" : "") + n;

export function dateLong(d: Date): string {
  return d.getDate() + " " + MONTHS_GEN[d.getMonth()] + " " + d.getFullYear();
}

export function dateDayMonth(d: Date): string {
  return d.getDate() + " " + MONTHS_GEN[d.getMonth()];
}

export function dateTime(d: Date): string {
  return dateLong(d) + " в " + pad2(d.getHours()) + ":" + pad2(d.getMinutes());
}

/** "удалится 1 декабря, через 2 дня" */
/** Short form for list rows: "до 20 декабря". */
export function purgeShort(trashedAt: string | null, days: number): string {
  const t = parseUtc(trashedAt);
  if (!t) return "в удалённых";
  return "удалится " + dateDayMonth(new Date(t.getTime() + days * 86400000));
}

export function purgeText(trashedAt: string | null, days: number): string {
  const t = parseUtc(trashedAt);
  if (!t) return "в удалённых";
  const purge = new Date(t.getTime() + days * 86400000);
  const left = Math.max(0, Math.ceil((purge.getTime() - Date.now()) / 86400000));
  return "удалится " + dateDayMonth(purge) + ", через " + left + " " + plural(left, "день", "дня", "дней");
}

export function sizeText(bytes: number): string {
  if (bytes < 1024) return bytes + " Б";
  const kb = bytes / 1024;
  return (kb < 10 ? kb.toFixed(1) : String(Math.round(kb))).replace(".", ",") + " КБ";
}

export function esc(s: string): string {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

/** Escaped HTML that may wrap after . @ + / ? = _ : - & instead of mid-word. */
export function breakable(s: string): string {
  return esc(s).replace(/([.@+/?=_:-]|&amp;)/g, "$1<wbr>");
}

export function splitUrl(u: string): { host: string; rest: string } {
  const m = /^([a-z]+:\/\/)?([^/?#]+)(.*)$/i.exec(u);
  return m ? { host: m[2], rest: m[3] } : { host: u, rest: "" };
}

export function norm(s: string): string {
  return String(s).toLowerCase().replace(/ё/g, "е");
}

/** Escaped HTML with the first occurrence of `q` wrapped in <mark>. */
export function highlight(text: string, q: string): string {
  if (!q) return esc(text);
  const i = norm(text).indexOf(norm(q));
  if (i < 0) return esc(text);
  return esc(text.slice(0, i)) + "<mark>" + esc(text.slice(i, i + q.length)) + "</mark>" + esc(text.slice(i + q.length));
}

const RU = "йцукенгшщзхъфывапролджэячсмитьбю";
const EN = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";

/** What a query typed in the Russian layout means in the English one ("пшерги" → "github"). */
export function fromRuLayout(s: string): string {
  return s
    .split("")
    .map((c) => {
      const i = RU.indexOf(c.toLowerCase());
      return i >= 0 ? EN[i] : c;
    })
    .join("");
}

/** If the hits only make sense in the other layout, the corrected query to show and highlight. */
export function layoutFix(query: string, hits: { title: string; username: string; urls: string[] }[]): string | null {
  const q = norm(query.trim());
  if (!q || !/[а-я]/.test(q) || !hits.length) return null;
  const literal = hits.some((h) => norm([h.title, h.username, h.urls.join(" ")].join(" ")).includes(q));
  if (literal) return null;
  const alt = fromRuLayout(q);
  return hits.some((h) => norm([h.title, h.username, h.urls.join(" ")].join(" ")).includes(alt)) ? alt : null;
}

/** Shortcut check by physical key, so ⌘F works in the Russian layout too. */
export function isKey(e: KeyboardEvent, code: string): boolean {
  return e.code === code;
}

/** Why a password is worth changing: one line under the entry's name. */
export function problemShort(p: PasswordProblem): string {
  const same = p.same_as.length ? `Повтор: ещё ${p.same_as.length} ${plural(p.same_as.length, "запись", "записи", "записей")}` : "";
  const weak = p.weak ? { short: "Короткий", common: "Известное сочетание", personal: "Легко угадать", simple: "Слишком простой" }[p.weak] : "";
  return [weak, weak ? same.toLowerCase() : same].filter(Boolean).join(" · ");
}

export function problemText(weak: NonNullable<PasswordProblem["weak"]>): string {
  return {
    short: "Пароль короче 8 символов — его можно подобрать.",
    common: "В пароле известное сочетание, вроде «qwerty» или «12345», и почти ничего кроме него.",
    personal: "Пароль почти целиком состоит из логина или названия — их знают и без вас.",
    simple: "Пароль слишком простой: одни цифры, буквы одного вида или мало разных символов.",
  }[weak];
}

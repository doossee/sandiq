// Monogram avatars: a letter on a colour picked from the site (or title), so the same
// site always looks the same. No favicons are fetched: that would tell the network
// which sites the vault holds.
import { splitUrl } from "./format";

const PALETTE: [string, string][] = [
  ["#4f9cf9", "#1d6fe0"], // blue
  ["#7b7bf0", "#4b4bc8"], // indigo
  ["#b57be8", "#8a46c9"], // purple
  ["#f272a6", "#d6336c"], // pink
  ["#f47b6f", "#d93a2f"], // red
  ["#f9a64d", "#e0761a"], // orange
  ["#e3b341", "#c08a12"], // yellow
  ["#5cc977", "#2f9e4f"], // green
  ["#4ec3c9", "#16929b"], // teal
  ["#a1a1a8", "#6e6e76"], // grey
];

function hash(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

export function monogram(title: string, urls: string[] = []): { letter: string; background: string } {
  const host = urls[0] ? splitUrl(urls[0]).host.replace(/^www\./, "") : "";
  const key = (host || title || "?").toLowerCase();
  const source = title.trim() || host || "?";
  const letter = (source.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase();
  const [a, b] = PALETTE[hash(key) % PALETTE.length];
  return { letter, background: `linear-gradient(180deg, ${a}, ${b})` };
}

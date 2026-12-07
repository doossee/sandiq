// Several vaults (work, family…): the menu that switches between them. The
// backend locks the vault in use and the page reloads for the other one.
import { api, errorText } from "./api";
import { showMenu, type MenuEntry } from "./contextmenu.svelte";
import { toast } from "./toast.svelte";

/** The vault menu under `anchor`: every vault (the one in use ticked), then «Добавить базу…». */
export async function openVaultMenu(
  anchor: HTMLElement,
  actions: { add: () => void; manage?: () => void; canSwitch?: () => boolean },
): Promise<void> {
  let list;
  try {
    list = await api.vaultsList();
  } catch (e) {
    toast(errorText(e), "error");
    return;
  }
  const r = anchor.getBoundingClientRect();
  const items: MenuEntry[] = list.vaults.map((v) => ({
    text: v.name,
    checked: v.id === list.current,
    action: () => {
      if (v.id === list.current) return;
      if (actions.canSwitch && !actions.canSwitch()) return;
      api.vaultSwitch(v.id).catch((e) => toast(errorText(e), "error"));
    },
  }));
  items.push({ separator: true }, { text: "Добавить базу…", action: actions.add });
  if (actions.manage) items.push({ text: "Настроить базы…", action: actions.manage });
  await showMenu(r.left, r.bottom + 4, items);
}

const NOTE = "sandiq-note";

/** A message for after the reload that switching vaults causes. */
export function noteAfterReload(text: string): void {
  try {
    sessionStorage.setItem(NOTE, text);
  } catch {
    /* no storage: no message */
  }
}

export function takeNoteAfterReload(): string | null {
  try {
    const text = sessionStorage.getItem(NOTE);
    sessionStorage.removeItem(NOTE);
    return text;
  } catch {
    return null;
  }
}

const TILES = ["t-green", "t-orange", "t-purple", "t-indigo", "t-gray"];

/** A vault's colour: blue for the main one, the others by their id. */
export function vaultTile(id: string): string {
  if (id === "main") return "t-blue";
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return TILES[h % TILES.length];
}

/** The letter on a vault's tile. */
export function vaultLetter(name: string): string {
  return (name.trim()[0] ?? "?").toLocaleUpperCase("ru");
}

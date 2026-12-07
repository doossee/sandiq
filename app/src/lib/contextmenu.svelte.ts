// Context menus: the native macOS menu in the app; in the browser preview (no
// native menus) the same items are drawn by ContextMenu.svelte.
import { CheckMenuItem, Menu, MenuItem, PredefinedMenuItem } from "@tauri-apps/api/menu";
import { LogicalPosition } from "@tauri-apps/api/dpi";

export type MenuEntry =
  | { separator: true }
  | { text: string; keys?: string; accelerator?: string; danger?: boolean; enabled?: boolean; checked?: boolean; action: () => void };

export const htmlMenu = $state<{ open: boolean; x: number; y: number; items: MenuEntry[]; returnFocus: HTMLElement | null }>({
  open: false,
  x: 0,
  y: 0,
  items: [],
  returnFocus: null,
});

function nativeAvailable(): boolean {
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __SANDIQ_PREVIEW__?: boolean };
  return !!w.__TAURI_INTERNALS__ && !w.__SANDIQ_PREVIEW__;
}

export async function showMenu(x: number, y: number, items: MenuEntry[]): Promise<void> {
  const returnFocus = document.activeElement as HTMLElement | null;
  if (nativeAvailable()) {
    try {
      const built = await Promise.all(
        items.map((i) =>
          "separator" in i
            ? PredefinedMenuItem.new({ item: "Separator" })
            : i.checked !== undefined
              ? CheckMenuItem.new({ text: i.text, checked: i.checked, enabled: i.enabled ?? true, action: () => i.action() })
              : MenuItem.new({ text: i.text, enabled: i.enabled ?? true, accelerator: i.accelerator, action: () => i.action() }),
        ),
      );
      const menu = await Menu.new({ items: built });
      await menu.popup(new LogicalPosition(x, y));
      return;
    } catch {
      /* fall back to the drawn menu */
    }
  }
  Object.assign(htmlMenu, { open: true, x, y, items, returnFocus });
}

export function closeMenu(restoreFocus = true): void {
  const f = htmlMenu.returnFocus;
  htmlMenu.open = false;
  htmlMenu.items = [];
  htmlMenu.returnFocus = null;
  if (restoreFocus) f?.focus?.();
}

export const isMac = /Mac/.test(navigator.userAgent);
export const isWindows = /Windows/.test(navigator.userAgent);

/** Shortcut text as written on this system's keyboard: ⌘⇧⌥ on a Mac, Ctrl+Shift+Alt+
 *  elsewhere. `s` is written the Mac way; the app's keys work as Ctrl there. */
export function keys(s: string): string {
  if (isMac) return s;
  return s.replace(/⌘/g, "Ctrl+").replace(/⇧/g, "Shift+").replace(/⌥/g, "Alt+");
}

/** What to say when another program holds Sandiq's shortcuts; null: they work. */
export function shortcutsTaken(s: { quick: boolean; type: boolean | null } | null | undefined): string | null {
  if (!s) return null;
  const taken = [!s.quick && keys("⌥Space"), s.type === false && keys("⇧⌥Space")].filter(Boolean) as string[];
  if (!taken.length) return null;
  const what = taken.length > 1 ? `${taken.join(" и ")} заняты` : `${taken[0]} занято`;
  const where = isWindows ? " (на Windows это часто PowerToys Run)" : "";
  return `${what} другой программой — Sandiq не может их использовать. Освободите сочетание в той программе${where} и перезапустите Sandiq.`;
}

// Marks the page for the native macOS window materials (see tauri.conf.json:
// the main window has an overlay title bar and the sidebar material, the quick
// window is a transparent rounded panel). The browser preview keeps opaque colours.
export function markPlatform(windowKind: "main" | "quick"): void {
  const html = document.documentElement;
  if (windowKind === "quick") html.classList.add("quick-window");
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __SANDIQ_PREVIEW__?: boolean };
  if (w.__TAURI_INTERNALS__ && !w.__SANDIQ_PREVIEW__ && isMac) html.classList.add("vibrant");
}

/** The webview's own context menu (Reload, Inspect…) makes the app feel like a web page.
 *  It stays only where it helps: in text fields and over selected text (Cut, Copy, Paste). */
export function nativeContextMenuOnlyForText(): void {
  document.addEventListener("contextmenu", (e) => {
    const t = e.target as HTMLElement;
    if (t.closest?.("input, textarea, [contenteditable=true]")) return;
    if (window.getSelection()?.toString()) return;
    e.preventDefault();
  });
}

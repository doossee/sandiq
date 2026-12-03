import { invoke } from "@tauri-apps/api/core";

// Marks the page for the native macOS window materials (see tauri.conf.json:
// the main window has an overlay title bar and the sidebar material, the quick
// window is a transparent rounded panel). The browser preview keeps opaque colours.
export function markPlatform(windowKind: "main" | "quick"): void {
  const html = document.documentElement;
  if (windowKind === "quick") html.classList.add("quick-window");
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __SANDIQ_PREVIEW__?: boolean };
  const mac = /Mac/.test(navigator.userAgent);
  if (w.__TAURI_INTERNALS__ && !w.__SANDIQ_PREVIEW__ && mac) {
    html.classList.add("vibrant");
    // the system setting, asked from AppKit: WebKit may not report prefers-reduced-transparency
    invoke<boolean>("reduce_transparency")
      .then((reduce) => {
        if (reduce) html.classList.add("reduce-transparency");
      })
      .catch(() => {});
  }
  // "Reduce transparency" by hand (prototype: ?transparency=reduced or localStorage). The system setting
  // is honoured in CSS through prefers-reduced-transparency; both make every surface opaque.
  let manual = new URLSearchParams(location.search).get("transparency") === "reduced";
  try {
    manual ||= localStorage.getItem("sandiq.transparency") === "reduced";
  } catch {
    /* storage may be unavailable */
  }
  if (manual) html.classList.add("reduce-transparency");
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

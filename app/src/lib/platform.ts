// Marks the page for the native macOS window materials (see tauri.conf.json:
// the main window has an overlay title bar and the sidebar material, the quick
// window is a transparent rounded panel). The browser preview keeps opaque colours.
export function markPlatform(windowKind: "main" | "quick"): void {
  const html = document.documentElement;
  if (windowKind === "quick") html.classList.add("quick-window");
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __SANDIQ_PREVIEW__?: boolean };
  const mac = /Mac/.test(navigator.userAgent);
  if (w.__TAURI_INTERNALS__ && !w.__SANDIQ_PREVIEW__ && mac) html.classList.add("vibrant");
}

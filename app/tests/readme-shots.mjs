// Screenshots for the README: the built UI with the fake backend, at 2x.
//   npm run build && node tests/readme-shots.mjs [outdir]      (default: ../docs/screenshots)
// Then make them small (WebP, needs Python with Pillow):
//   python3 tests/shrink-shots.py ../docs/screenshots
// They come from the browser preview: macOS draws the sidebar and quick-search
// materials and uses SF Pro, so the real app looks a little different.
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
import { createServer } from "node:http";
import { readFileSync, existsSync, mkdirSync } from "node:fs";
import { join, extname } from "node:path";

const dist = new URL("../dist/", import.meta.url).pathname;
const mock = readFileSync(new URL("./mock-tauri.js", import.meta.url), "utf8");
const out = process.argv[2] || new URL("../../docs/screenshots/", import.meta.url).pathname;
mkdirSync(out, { recursive: true });
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const server = createServer((req, res) => {
  const path = join(dist, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!existsSync(path)) {
    res.writeHead(404);
    return res.end();
  }
  res.writeHead(200, { "content-type": types[extname(path)] || "application/octet-stream" });
  res.end(readFileSync(path));
}).listen(0);
const base = `http://127.0.0.1:${server.address().port}`;
// the README shows the Mac app: ⌘ and ⌥ on keys, the Mac's settings (lib/platform.ts)
const MAC_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const browser = await chromium.launch();
const errors = [];
// the sidebar's bottom row opens the app menu (settings, generator, lock…)
async function openAppMenu(page, item) {
  await page.locator(".acct-btn").click();
  await page.getByRole("menuitem", { name: item }).click();
}

async function shot(name, url, { scheme = "light", size = [980, 640], act } = {}) {
  const page = await browser.newPage({ viewport: { width: size[0], height: size[1] }, colorScheme: scheme, deviceScaleFactor: 2, userAgent: process.env.UA || MAC_UA });
  page.on("pageerror", (e) => errors.push(`${name}: ${e.message}`));
  await page.addInitScript(mock);
  // the mock opens with a weekly-backup reminder; README pictures show the calm state
  await page.goto(base + url + (url.includes("?") ? "&" : "?") + "backup=0");
  await page.waitForTimeout(400);
  if (act) await act(page);
  await page.waitForTimeout(350);
  await page.mouse.move(1, 1); // no hover tip in the picture
  await page.waitForTimeout(150);
  await page.screenshot({ path: join(out, `${name}.png`) });
  await page.close();
}

const github = (p) => p.getByRole("option", { name: /GitHub/ }).click();

await shot("main-light", "/index.html?state=main", { act: github });
await shot("main-dark", "/index.html?state=main", { scheme: "dark", act: github });
await shot("quick-search", "/quick.html?state=quick&window=quick", { size: [640, 420], act: (p) => p.keyboard.type("git") });
await shot("unlock", "/index.html?state=locked", {
  act: (p) => p.evaluate(() => window.__mockEmit("vault://unlock-request", { source: "quick" })),
});
await shot("edit", "/index.html?state=main", {
  act: async (p) => {
    await github(p);
    await p.getByRole("button", { name: "Изменить" }).click();
  },
});
await shot("context-menu", "/index.html?state=main", {
  act: async (p) => {
    await github(p);
    const r = await p.getByRole("option", { name: /Hetzner/ }).boundingBox();
    await p.getByRole("option", { name: /Hetzner/ }).click({ button: "right", position: { x: r.width * 0.55, y: r.height * 0.6 } });
  },
});
await shot("settings", "/index.html?state=main", { scheme: "dark", act: (p) => openAppMenu(p, "Настройки") });
await shot("welcome", "/index.html?state=welcome");

await browser.close();
server.close();
if (errors.length) {
  console.error("Page errors:\n" + errors.join("\n"));
  process.exit(1);
}
console.log("ok", out);

// Screenshots of the UI with a fake backend: node tests/screens.mjs <outdir>
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
import { createServer } from "node:http";
import { readFileSync, existsSync, mkdirSync } from "node:fs";
import { join, extname } from "node:path";

const dist = new URL("../dist/", import.meta.url).pathname;
const mock = readFileSync(new URL("./mock-tauri.js", import.meta.url), "utf8");
const out = process.argv[2] || "screens";
mkdirSync(out, { recursive: true });
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const server = createServer((req, res) => {
  const path = join(dist, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!existsSync(path)) { res.writeHead(404); return res.end(); }
  res.writeHead(200, { "content-type": types[extname(path)] || "application/octet-stream" });
  res.end(readFileSync(path));
}).listen(0);
const base = `http://127.0.0.1:${server.address().port}`;
// screens of the Mac app by default; UA=… for another system: ⌘ and ⌥ on keys, the Mac's settings (lib/platform.ts)
const MAC_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const browser = await chromium.launch();
const errors = [];
// the sidebar's bottom row opens the app menu (settings, generator, lock…)
async function openAppMenu(page, item) {
  await page.locator(".acct-btn").click();
  await page.getByRole("menuitem", { name: item }).click();
}

async function shot(name, url, { scheme = "light", size = [980, 640], act } = {}) {
  const page = await browser.newPage({ viewport: { width: size[0], height: size[1] }, colorScheme: scheme, deviceScaleFactor: Number(process.env.DSF || 1), userAgent: process.env.UA || MAC_UA });
  page.on("pageerror", (e) => errors.push(`${name}: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && errors.push(`${name}: ${m.text()}`));
  await page.addInitScript(mock);
  await page.goto(base + url);
  await page.waitForTimeout(300);
  if (act) await act(page);
  await page.waitForTimeout(250);
  await page.screenshot({ path: join(out, `${name}.png`) });
  await page.close();
}

const L = [980, 640];
for (const scheme of ["light", "dark"]) {
  const d = scheme === "dark" ? "-dark" : "";
  await shot("welcome" + d, "/index.html?state=welcome", { scheme });
  await shot("welcome-create" + d, "/index.html?state=welcome", { scheme, act: (p) => p.getByText("Создать новую базу").click() });
  await shot("unlock" + d, "/index.html?state=locked", { scheme });
  await shot("main" + d, "/index.html?state=main", { scheme, act: (p) => p.getByRole("option", { name: /GitHub/ }).click() });
  await shot("main-1280" + d, "/index.html?state=main", { scheme, size: [1280, 800], act: (p) => p.getByRole("option", { name: /GitHub/ }).click() });
  await shot("quick" + d, "/quick.html?state=quick&window=quick", { scheme, size: [640, 420], act: (p) => p.keyboard.type("git") });
  await shot("settings" + d, "/index.html?state=main", { scheme, act: (p) => openAppMenu(p, "Настройки") });
  await shot("quick-recent" + d, "/quick.html?state=quick&window=quick", { scheme, size: [640, 420] });
  await shot("unlock-quick" + d, "/index.html?state=locked", { scheme, act: (p) => p.evaluate(() => window.__mockEmit("vault://unlock-request", { source: "quick" })) });
  await shot("edit" + d, "/index.html?state=main", { scheme, act: async (p) => { await p.getByRole("option", { name: /GitHub/ }).click(); await p.getByRole("button", { name: "Изменить" }).click(); } });
}
await shot("welcome-mismatch", "/index.html?state=welcome", { act: async (p) => {
  await p.getByText("Создать новую базу").click();
  await p.getByLabel("Мастер-пароль", { exact: true }).fill("correct horse battery staple tavern");
  await p.getByLabel("Ещё раз").fill("correct horse battery staple taverm");
  await p.getByLabel("Репозиторий").focus();
} });
await shot("unlock-wrong", "/index.html?state=locked", { act: async (p) => { await p.getByLabel("Мастер-пароль").fill("сщккусе рщкыу"); await p.keyboard.press("Enter"); } });
await shot("unlock-expired", "/index.html?state=locked&touch=expired", { act: (p) => p.evaluate(() => window.__mockEmit("vault://unlock-request", { source: "quick" })) });
await shot("history", "/index.html?state=main", { act: async (p) => { await p.getByRole("option", { name: /GitHub/ }).click(); await p.getByRole("button", { name: /История изменений/ }).click(); } });
await shot("edit-tall", "/index.html?state=main", { size: [980, 1000], act: async (p) => { await p.getByRole("option", { name: /GitHub/ }).click(); await p.getByRole("button", { name: "Изменить" }).click(); } });
await shot("new", "/index.html?state=main", { act: (p) => p.getByRole("button", { name: "Новая запись" }).first().click() });
await shot("generator", "/index.html?state=main", { act: (p) => openAppMenu(p, "Генератор паролей") });
await shot("settings-sync", "/index.html?state=main&status=auth", { act: (p) => p.getByRole("button", { name: "Войти в GitHub заново" }).click() });
await shot("groups", "/index.html?state=main", { act: (p) => p.getByRole("button", { name: /Servers/ }).click() });
await shot("narrow-sidebar", "/index.html?state=main", { size: [760, 520], act: (p) => p.getByRole("button", { name: "Показать разделы" }).click() });
await shot("bin", "/index.html?state=main&bin=1", { act: async (p) => { await p.getByRole("button", { name: /Удалённые/ }).click(); await p.getByRole("option", { name: /Old forum/ }).click(); } });
await shot("weak", "/index.html?state=main&weak=1", { act: async (p) => { await p.getByRole("button", { name: /Слабые и повторы/ }).click(); await p.getByRole("option", { name: /Google/ }).click(); } });
await shot("weak-dark", "/index.html?state=main&weak=1", { scheme: "dark", act: async (p) => { await p.getByRole("button", { name: /Слабые и повторы/ }).click(); await p.getByRole("option", { name: /Сбербанк/ }).click(); } });
await shot("weak-fixed", "/index.html?state=main&weak=1", { act: async (p) => {
  await p.getByRole("button", { name: /Слабые и повторы/ }).click();
  await p.getByRole("option", { name: /Сбербанк/ }).click();
  await p.getByRole("button", { name: "Изменить" }).click();
  await p.keyboard.press("ControlOrMeta+KeyS");
  await p.getByRole("option", { name: /Сбербанк.*Исправлено/ }).waitFor({ timeout: 3000 });
} });
await shot("noresults", "/index.html?state=main&bin=1", { act: (p) => p.getByRole("searchbox").fill("dropbox") });
await shot("offline", "/index.html?state=main&status=offline", { act: (p) => p.getByRole("option", { name: /GitHub/ }).click() });
await shot("error-auth", "/index.html?state=main&status=auth", { act: (p) => p.getByRole("option", { name: /GitHub/ }).click() });
await shot("empty", "/index.html?state=main&data=empty&backup=0", {});
await shot("long", "/index.html?state=main&data=long", { act: (p) => p.getByRole("option").first().click() });
await shot("narrow", "/index.html?state=main&data=long", { size: [720, 480], act: (p) => p.getByRole("option").first().click() });
await shot("pairing", "/index.html?state=main", { act: (p) => p.evaluate(() => window.__mockEmit("vault://pairing", { request: 1, name: "Chrome", code: "482913" })) });
await shot("newpass", "/index.html?state=main", { act: (p) => p.evaluate(() => window.__mockEmit("vault://remote-key-changed", {})) });
await shot("quick-none", "/quick.html?state=quick&window=quick", { size: [640, 420], act: (p) => p.keyboard.type("zzz") });
await shot("quick-no2fa", "/quick.html?state=quick&window=quick", { size: [640, 420], act: async (p) => { await p.keyboard.type("goo"); await p.keyboard.press("Control+KeyT"); } });

await browser.close();
server.close();
if (errors.length) {
  console.error("Page errors:\n" + errors.join("\n"));
  process.exit(1);
}
console.log("ok", out);

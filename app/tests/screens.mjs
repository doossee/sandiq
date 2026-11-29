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
const browser = await chromium.launch();
const errors = [];

async function shot(name, url, { scheme = "light", size = [980, 640], act } = {}) {
  const page = await browser.newPage({ viewport: { width: size[0], height: size[1] }, colorScheme: scheme, deviceScaleFactor: Number(process.env.DSF || 1) });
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

await shot("welcome", "/index.html?state=welcome");
await shot("welcome-create", "/index.html?state=welcome", { act: (p) => p.getByText("Создать новую базу").click() });
await shot("unlock", "/index.html?state=locked&noauto=1");
await shot("main", "/index.html?state=main", { act: (p) => p.getByRole("option", { name: /GitHub/ }).click() });
await shot("main-dark", "/index.html?state=main", { scheme: "dark", act: (p) => p.getByRole("option", { name: /GitHub/ }).click() });
await shot("history", "/index.html?state=main", { act: async (p) => { await p.getByRole("option", { name: /GitHub/ }).click(); await p.getByText("История изменений").click(); } });
await shot("edit", "/index.html?state=main", { size: [980, 900], act: async (p) => { await p.getByRole("option", { name: /GitHub/ }).click(); await p.getByRole("button", { name: "Изменить" }).click(); } });
await shot("new", "/index.html?state=main", { size: [980, 900], act: (p) => p.getByRole("button", { name: "+ Запись" }).click() });
await shot("settings", "/index.html?state=main", { size: [980, 1100], act: (p) => p.getByRole("button", { name: "Настройки" }).click() });
await shot("pairing", "/index.html?state=main", { act: (p) => p.evaluate(() => window.__mockEmit("vault://pairing", { request: 1, name: "Chrome", code: "482913" })) });
await shot("quick", "/quick.html?state=quick&window=quick", { size: [640, 420], act: (p) => p.keyboard.type("git") });
await shot("quick-dark", "/quick.html?state=quick&window=quick", { size: [640, 420], scheme: "dark" });
await shot("narrow", "/index.html?state=main", { size: [720, 560], act: (p) => p.getByRole("option", { name: /Example/ }).click() });

await browser.close();
server.close();
if (errors.length) {
  console.error("Page errors:\n" + errors.join("\n"));
  process.exit(1);
}
console.log("ok", out);

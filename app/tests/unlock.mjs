// When the unlock screen asks for Touch ID by itself, with a fake backend:
//   npm run build && node tests/unlock.mjs
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
import { createServer } from "node:http";
import { readFileSync, existsSync } from "node:fs";
import { join, extname } from "node:path";
import assert from "node:assert/strict";

const dist = new URL("../dist/", import.meta.url).pathname;
const mock = readFileSync(new URL("./mock-tauri.js", import.meta.url), "utf8");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const server = createServer((req, res) => {
  const path = join(dist, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!existsSync(path)) { res.writeHead(404); return res.end(); }
  res.writeHead(200, { "content-type": types[extname(path)] || "application/octet-stream" });
  res.end(readFileSync(path));
}).listen(0);
const base = `http://127.0.0.1:${server.address().port}/index.html?state=locked`;
const browser = await chromium.launch();

async function open(query) {
  const page = await browser.newPage();
  await page.addInitScript(mock);
  await page.goto(base + query);
  await page.getByLabel("Мастер-пароль", { exact: true }).waitFor();
  await page.waitForTimeout(200);
  return page;
}
const asked = (p) => p.evaluate(() => window.__touchAsked || 0);
const emit = (p, event, payload = {}) => p.evaluate(([e, d]) => window.__mockEmit(e, d), [event, payload]);

const tests = {
  "in front, somebody is here: asks once": async () => {
    const p = await open("");
    assert.equal(await asked(p), 1);
    await emit(p, "vault://back");
    await p.waitForTimeout(200);
    assert.equal(await asked(p), 2, "the screen was locked and unlocked: asks again");
  },
  "locked with the screen: waits until it is unlocked": async () => {
    const p = await open("&away=1&reason=screen-locked");
    assert.equal(await asked(p), 0);
    // the browser extension may ask while nobody is here
    await emit(p, "vault://unlock-request", { source: "browser" });
    await p.waitForTimeout(200);
    assert.equal(await asked(p), 0);
    await p.evaluate(() => (window.__mockAway = false));
    await emit(p, "vault://back");
    await p.waitForTimeout(200);
    assert.equal(await asked(p), 1);
  },
  "a shortcut means somebody is here, whatever the system said": async () => {
    const p = await open("&away=1");
    await emit(p, "vault://unlock-request", { source: "quick" });
    await p.waitForTimeout(200);
    assert.equal(await asked(p), 1);
  },
  "a key that no longer fits: says why, offers the password": async () => {
    const p = await open("&touch=stale");
    await p.getByText("Ключ Touch ID не подошёл").waitFor();
    assert.equal(await p.getByRole("button", { name: "Touch ID" }).count(), 0);
    assert.equal(await asked(p), 1);
    assert.ok(await p.getByLabel("Мастер-пароль", { exact: true }).evaluate((e) => e === document.activeElement));
  },
};

let failed = 0;
await Promise.all(
  Object.entries(tests).map(async ([name, run]) => {
    try {
      await run();
      console.log("ok  ", name);
    } catch (e) {
      failed += 1;
      console.log("FAIL", name, "\n", e.message);
    }
  }),
);
await browser.close();
server.close();
process.exit(failed ? 1 : 0);

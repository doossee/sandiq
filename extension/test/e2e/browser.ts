// Playwright helpers: launching Chromium with the extension, and reading /
// clicking the extension's UI, which sits in a closed shadow root that page
// scripts (and Playwright selectors) cannot enter. The DevTools protocol can:
// DOM.getDocument({pierce: true}) includes closed shadow roots.
import { execFileSync } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);

/* eslint-disable @typescript-eslint/no-explicit-any */
export type Page = any;
export type Frame = any;
export type BrowserContext = any;

export const EXTENSION_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
export const DIST = path.join(EXTENSION_DIR, 'dist');

/** Playwright is not a dependency of the extension: use the one installed on the machine. */
export function loadPlaywright(): any | null {
  try {
    return require('playwright');
  } catch {
    return null;
  }
}

export async function launchBrowser(opts: {
  userDataDir: string;
  vaultHome: string;
  nativeHost: string;
  resolverRules: string;
  /** 2 for sharp screenshots (the store pictures) */
  deviceScaleFactor?: number;
}): Promise<{ context: BrowserContext; serviceWorker: any; extensionId: string }> {
  const pw = loadPlaywright();
  // the host manifest goes where Chromium looks for a custom profile: <user-data-dir>/NativeMessagingHosts
  const hostsDir = path.join(opts.userDataDir, 'NativeMessagingHosts');
  mkdirSync(hostsDir, { recursive: true });
  execFileSync(path.join(EXTENSION_DIR, 'install-host.sh'), ['--dir', hostsDir, opts.nativeHost], { stdio: 'ignore' });
  const context = await pw.chromium.launchPersistentContext(opts.userDataDir, {
    channel: 'chromium',
    headless: true,
    ignoreHTTPSErrors: true,
    viewport: { width: 1100, height: 800 },
    deviceScaleFactor: opts.deviceScaleFactor ?? 1,
    env: { ...process.env, SANDIQ_HOME: opts.vaultHome },
    args: [
      `--disable-extensions-except=${DIST}`,
      `--load-extension=${DIST}`,
      `--host-resolver-rules=${opts.resolverRules}`,
      '--ignore-certificate-errors',
      '--no-proxy-server',
    ],
  });
  let [serviceWorker] = context.serviceWorkers();
  if (!serviceWorker) serviceWorker = await context.waitForEvent('serviceworker', { timeout: 15_000 });
  const extensionId = new URL(serviceWorker.url()).host;
  return { context, serviceWorker, extensionId };
}

export interface UiNode {
  nodeId: number;
  tag: string;
  cls: string;
  style: string;
  text: string;
}

function attr(n: any, name: string): string {
  const a: string[] = n.attributes ?? [];
  for (let i = 0; i < a.length; i += 2) if (a[i] === name) return a[i + 1]!;
  return '';
}

function textOf(n: any): string {
  if (n.nodeType === 3) return n.nodeValue ?? '';
  let s = '';
  for (const c of n.children ?? []) s += textOf(c);
  return s;
}

/** Elements inside the extension's shadow root(s) of one frame (not its child frames). */
async function withUi<T>(context: BrowserContext, target: Page | Frame, fn: (nodes: UiNode[], session: any) => Promise<T>): Promise<T> {
  const session = await context.newCDPSession(target);
  try {
    const { root } = await session.send('DOM.getDocument', { depth: -1, pierce: true });
    const out: UiNode[] = [];
    const visit = (n: any, inUi: boolean) => {
      if (inUi && n.nodeType === 1) {
        out.push({ nodeId: n.nodeId, tag: n.localName, cls: attr(n, 'class'), style: attr(n, 'style'), text: textOf(n) });
      }
      for (const c of n.children ?? []) visit(c, inUi);
      for (const s of n.shadowRoots ?? []) visit(s, inUi || n.localName === 'sandiq-extension-ui');
      // n.contentDocument (same-process child frames) is deliberately not visited
    };
    visit(root, false);
    return await fn(out, session);
  } finally {
    await session.detach().catch(() => {});
  }
}

export async function uiNodes(context: BrowserContext, target: Page | Frame): Promise<UiNode[]> {
  return withUi(context, target, async (nodes) => nodes);
}

/** All visible text of the extension's menu / bar in this frame. */
export async function uiText(context: BrowserContext, target: Page | Frame): Promise<string> {
  const nodes = await uiNodes(context, target);
  return nodes
    .filter((n) => /\b(menu|bar)\b/.test(n.cls))
    .map((n) => n.text)
    .join(' | ');
}

export async function waitFor<T>(what: string, fn: () => Promise<T | undefined | null | false>, timeoutMs = 10_000): Promise<T> {
  const end = Date.now() + timeoutMs;
  let last: unknown;
  for (;;) {
    try {
      const v = await fn();
      if (v) return v;
    } catch (e) {
      last = e;
    }
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}${last ? `: ${String(last)}` : ''}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

export async function waitForUiText(context: BrowserContext, target: Page | Frame, text: string, timeoutMs = 10_000): Promise<string> {
  return waitFor(`"${text}" in the Sandiq UI`, async () => {
    const t = await uiText(context, target);
    return t.includes(text) ? t : null;
  }, timeoutMs);
}

/** Number of field icons currently shown in this frame. */
export async function visibleIcons(context: BrowserContext, target: Page | Frame): Promise<number> {
  const nodes = await uiNodes(context, target);
  return nodes.filter((n) => /\bicon\b/.test(n.cls) && /display:\s*flex/.test(n.style)).length;
}

/**
 * The extension ignores clicks on buttons that have not been visibly on
 * screen for a moment (clickjacking protection, src/content/ui.ts). A person
 * needs longer than this to see a button and move to it; the tests wait too.
 */
export const HUMAN_DELAY_MS = 600;

/**
 * Clicks a button of the extension UI in the page's main frame with a real
 * (trusted) mouse event.
 */
export async function clickUi(context: BrowserContext, page: Page, match: (n: UiNode) => boolean): Promise<void> {
  await page.waitForTimeout(HUMAN_DELAY_MS);
  const point = await withUi(context, page, async (nodes, session) => {
    const n = nodes.find((x) => x.tag === 'button' && match(x));
    if (!n) throw new Error(`no such button in the Sandiq UI: ${nodes.map((x) => x.text).join(' / ')}`);
    const { model } = await session.send('DOM.getBoxModel', { nodeId: n.nodeId });
    const q: number[] = model.border;
    return { x: (q[0]! + q[2]! + q[4]! + q[6]!) / 4, y: (q[1]! + q[3]! + q[5]! + q[7]!) / 4 };
  });
  await page.mouse.click(point.x, point.y);
}

/** Clicks the Sandiq icon inside a field (works for fields in child frames too). */
export async function clickFieldIcon(page: Page, field: any): Promise<void> {
  await page.waitForTimeout(HUMAN_DELAY_MS);
  const box = await field.boundingBox();
  if (!box) throw new Error('field not visible');
  const size = Math.max(14, Math.min(20, box.height - 4));
  await page.mouse.click(box.x + box.width - 6 - size / 2, box.y + box.height / 2);
}

/** The tab id of a page, as the extension sees it. */
export async function tabIdOf(serviceWorker: any, page: Page): Promise<number> {
  return serviceWorker.evaluate(async (url: string) => {
    const [tab] = await chrome.tabs.query({ url });
    return tab?.id ?? -1;
  }, page.url());
}

/** Runs a keyboard command through the same code path as chrome.commands. */
export async function runCommand(serviceWorker: any, page: Page, name: 'fill-login' | 'insert-totp'): Promise<void> {
  await serviceWorker.evaluate(
    async ([url, cmd]: [string, string]) => {
      const [tab] = await chrome.tabs.query({ url });
      await (globalThis as any).sandiqRunCommand(cmd, tab);
    },
    [page.url(), name],
  );
}

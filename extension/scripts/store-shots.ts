// Pictures for the Chrome Web Store listing, from the real extension: the built
// dist/ in Chromium, the real sandiq-native-host and the dev app with made-up
// entries on example.com and example.net sites. The app's pairing window comes from the app's
// browser preview (app/dist with app/tests/mock-tauri.js).
//
//   cargo build -p sandiq-bridge --bins          (repo root)
//   (cd app && npm run build)
//   npm run build && node scripts/store-shots.ts [outdir]   (default: store/)
//
// Writes screenshot-1…5.png (1280×800), promo-small.png (440×280),
// promo-marquee.png (1400×560) and icon-128.png. Screenshots and tiles are
// JPEG-free PNGs without transparency, as the store asks.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { DevServer, NATIVE_HOST, REPO_ROOT, binariesBuilt, tempVaultHome } from '../test/helpers/dev-server.ts';
import { startSites, type Handler } from '../test/e2e/sites.ts';
import { DIST, clickFieldIcon, launchBrowser, loadPlaywright, tabIdOf, visibleIcons, waitFor, waitForUiText } from '../test/e2e/browser.ts';
import { iconPng } from './icon.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.resolve(process.argv[2] ?? path.join(root, 'store'));
const appDist = path.join(REPO_ROOT, 'app', 'dist');
const DSF = 2;
const PAGE = { width: 1120, height: 640 };

for (const [ok, why] of [
  [binariesBuilt(), 'run `cargo build -p sandiq-bridge --bins` in the repo root'],
  [!!loadPlaywright(), 'Playwright is not installed'],
  [existsSync(path.join(DIST, 'manifest.json')), 'run `npm run build`'],
  [existsSync(path.join(appDist, 'index.html')), 'run `npm run build` in app/'],
] as const) {
  if (!ok) {
    console.error(why);
    process.exit(1);
  }
}
mkdirSync(out, { recursive: true });

// ---------- the demo sites ----------

const SITE_CSS = `<style>
* { box-sizing: border-box; }
body { margin: 0; font: 15px/1.45 Inter, system-ui, sans-serif; color: #111827; background: #f3f4f6; }
.top { height: 56px; display: flex; align-items: center; gap: 10px; padding: 0 28px; background: #fff; border-bottom: 1px solid #e5e7eb; font-weight: 600; font-size: 17px; }
.logo { width: 28px; height: 28px; border-radius: 8px; display: grid; place-items: center; color: #fff; font-size: 15px; }
.card { width: 400px; margin: 36px auto 0; padding: 32px 32px 28px; background: #fff; border-radius: 14px; box-shadow: 0 1px 2px rgba(0,0,0,.06), 0 8px 24px rgba(0,0,0,.06); }
h1 { margin: 0 0 6px; font-size: 24px; letter-spacing: -0.01em; }
p { margin: 0 0 22px; color: #6b7280; }
label { display: block; margin: 0 0 6px; font-size: 13px; font-weight: 500; color: #374151; }
input { display: block; width: 100%; height: 42px; margin: 0 0 16px; padding: 0 12px; font: inherit; border: 1px solid #d1d5db; border-radius: 8px; background: #fff; }
input.code { font-size: 22px; letter-spacing: .3em; text-align: center; }
button { width: 100%; height: 44px; margin-top: 6px; border: 0; border-radius: 8px; font: inherit; font-weight: 600; color: #fff; }
.mail .logo, .mail button { background: #0f766e; }
.shop .logo, .shop button { background: #c2410c; }
.welcome { text-align: center; }
</style>`;

function sitePage(kind: 'mail' | 'shop', title: string, body: string): string {
  const brand = kind === 'mail' ? ['✉', 'Почта'] : ['◆', 'Магазин'];
  return `<!doctype html><html lang="ru"><head><meta charset="utf-8"><title>${title}</title>${SITE_CSS}</head>
<body class="${kind}"><div class="top"><span class="logo">${brand[0]}</span>${brand[1]}</div>${body}</body></html>`;
}

const MAIL_LOGIN = sitePage(
  'mail',
  'Вход — Почта',
  `<form class="card" action="/login" method="post">
     <h1>Вход в почту</h1>
     <p>Введите адрес и пароль.</p>
     <label for="email">Адрес почты</label>
     <input type="email" id="email" name="email" autocomplete="username">
     <label for="password">Пароль</label>
     <input type="password" id="password" name="password" autocomplete="current-password">
     <button>Войти</button>
   </form>`,
);

const DEMO: Record<string, Handler> = {
  'mail.example.com GET /login': () => ({ html: MAIL_LOGIN }),
  'mail.example.com GET /verify': () => ({
    html: sitePage(
      'mail',
      'Подтверждение входа — Почта',
      `<form class="card" action="/verify" method="post">
         <h1>Подтверждение входа</h1>
         <p>Введите 6-значный код из приложения-аутентификатора.</p>
         <label for="otp">Код</label>
         <input class="code" type="text" id="otp" name="otp" autocomplete="one-time-code" inputmode="numeric" maxlength="6">
         <button>Подтвердить</button>
       </form>`,
    ),
  }),
  // a look-alike address: the saved password must not be offered here
  'mail.example.com.login-check.net GET /login': () => ({ html: MAIL_LOGIN }),
  'shop.example.net GET /signup': () => ({
    html: sitePage(
      'shop',
      'Регистрация — Магазин',
      `<form class="card" action="/signup" method="post">
         <h1>Новый аккаунт</h1>
         <p>Придумайте имя и пароль.</p>
         <label for="user">Имя пользователя</label>
         <input type="text" id="user" name="user" autocomplete="username">
         <label for="pass">Пароль</label>
         <input type="password" id="pass" name="pass" autocomplete="new-password">
         <button>Создать аккаунт</button>
       </form>`,
    ),
  }),
  'shop.example.net POST /signup': () => ({ status: 302, headers: { Location: '/welcome' } }),
  'shop.example.net GET /welcome': () => ({
    html: sitePage(
      'shop',
      'Магазин',
      `<div class="card welcome"><h1>Аккаунт создан</h1><p>Добро пожаловать в Магазин!</p></div>`,
    ),
  }),
};

// ---------- capture ----------

const raw = mkdtempSync(path.join(os.tmpdir(), 'sandiq-store-raw-'));
const shot = (name: string) => path.join(raw, `${name}.png`);
const home = tempVaultHome('sandiq-store-home-');
const userDataDir = mkdtempSync(path.join(os.tmpdir(), 'sandiq-store-profile-'));
const srv = await DevServer.start(home, { SANDIQ_DEV_DEMO: '1', SANDIQ_DEV_PAIR_DELAY_MS: '4000' });
const sites = await startSites(DEMO);
const { context, serviceWorker: sw, extensionId } = await launchBrowser({
  userDataDir,
  vaultHome: home,
  nativeHost: NATIVE_HOST,
  resolverRules: sites.resolverRules,
  deviceScaleFactor: DSF,
});
const pages: string[] = [];
let pairCode = '';
let appDialogWidth = 0;

async function open(url: string, icons = true): Promise<any> {
  const page = await context.newPage();
  await page.setViewportSize(PAGE);
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto(url);
  // a code field gets no icon: the popup and the shortcut insert codes
  if (icons) await waitFor('field icons', async () => (await visibleIcons(context, page)) > 0);
  else await page.waitForTimeout(800);
  pages.push(url);
  return page;
}

/** The popup as the toolbar shows it: its own width, its content's height. */
async function popupShot(tabId: number, name: string, ready: (p: any) => Promise<unknown>, after?: (p: any) => Promise<void>) {
  const popup = await context.newPage();
  await popup.setViewportSize({ width: 340, height: 600 });
  await popup.emulateMedia({ colorScheme: 'light' });
  await popup.goto(`chrome-extension://${extensionId}/popup.html?tabId=${tabId}`);
  await ready(popup);
  await popup.waitForTimeout(300);
  const h = await popup.evaluate(() => Math.ceil(document.body.getBoundingClientRect().height));
  await popup.setViewportSize({ width: 340, height: h });
  await popup.screenshot({ path: shot(name), scale: 'device' });
  if (after) await after(popup);
  await popup.close();
}

try {
  // 1. pairing (needed before anything else): the code the popup shows
  await popupShot(
    0,
    'popup-pair',
    async (p) => {
      await p.click('#pair');
      await p.waitForSelector('#pair-code');
      pairCode = (await p.innerText('#pair-code')).replace(/\s/g, '');
    },
    async (p) => {
      await p.waitForSelector('#paired', { timeout: 20_000 });
    },
  );

  // 2. the field menu on the mail login page
  {
    const page = await open('https://mail.example.com/login');
    await clickFieldIcon(page, page.locator('#password'));
    await waitForUiText(context, page, 'a.petrova@example.org');
    await page.screenshot({ path: shot('page-fill') });
    await page.close();
  }

  // 3. the 2FA page and the popup listing the site's entries
  {
    const page = await open('https://mail.example.com/verify', false);
    const tabId = await tabIdOf(sw, page);
    await popupShot(tabId, 'popup-list', (p) => p.waitForSelector('text=Вставить код'));
    await page.screenshot({ path: shot('page-otp') });
    await page.close();
  }

  // 4. a new account on the shop: the save bar on the next page
  {
    const page = await open('https://shop.example.net/signup', false);
    await page.fill('#user', 'anna.petrova');
    await page.fill('#pass', 'Wq4n-Zr8e-Kd2x');
    await Promise.all([page.waitForURL('https://shop.example.net/welcome'), page.click('button')]);
    await waitForUiText(context, page, 'Сохранить пароль для shop.example.net?');
    await page.waitForTimeout(400);
    await page.screenshot({ path: shot('page-save') });
    await page.close();
  }

  // 5. the look-alike site: nothing is offered
  {
    const page = await open('https://mail.example.com.login-check.net/login');
    await clickFieldIcon(page, page.locator('#password'));
    await waitForUiText(context, page, 'Нет записей для этого сайта');
    await page.screenshot({ path: shot('page-phish') });
    await page.close();
  }
} finally {
  await context.close().catch(() => {});
  await sites.close();
  await srv.stop();
  rmSync(home, { recursive: true, force: true });
  rmSync(userDataDir, { recursive: true, force: true });
}

// 6. the app's pairing window with the same code (the app's browser preview)
const pw = loadPlaywright();
const browser = await pw.chromium.launch();
async function withStatic<T>(dir: string, fn: (base: string) => Promise<T>): Promise<T> {
  const types: Record<string, string> = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };
  const server = http.createServer((req, res) => {
    const file = path.join(dir, decodeURIComponent(new URL(req.url ?? '/', 'http://x').pathname));
    if (!file.startsWith(dir) || !existsSync(file)) return void res.writeHead(404).end();
    res.writeHead(200, { 'content-type': types[path.extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  try {
    return await fn(`http://127.0.0.1:${(server.address() as AddressInfo).port}`);
  } finally {
    server.close();
  }
}
await withStatic(appDist, async (base) => {
  const page = await browser.newPage({ viewport: { width: 980, height: 640 }, colorScheme: 'light', deviceScaleFactor: DSF });
  await page.addInitScript(readFileSync(path.join(REPO_ROOT, 'app', 'tests', 'mock-tauri.js'), 'utf8'));
  await page.goto(`${base}/index.html?state=main`);
  await page.waitForTimeout(400);
  await page.evaluate((code: string) => (window as any).__mockEmit('vault://pairing', { request: 1, name: 'Chrome', code }), pairCode);
  const dialog = page.locator('[role=dialog], [role=alertdialog]');
  await dialog.waitFor();
  // the window's material lets the list behind show through: put a plain backdrop behind it
  await page.addStyleTag({ content: '.modal-backdrop { background: #eceef1 !important; backdrop-filter: none !important; }' });
  await page.waitForTimeout(1500); // «подключить» turns on after a moment
  appDialogWidth = Math.round((await dialog.boundingBox()).width);
  await dialog.screenshot({ path: shot('app-pair') });
  await page.close();
});

// ---------- compose ----------

const img = (name: string) => `data:image/png;base64,${readFileSync(shot(name)).toString('base64')}`;
const icon = `data:image/png;base64,${iconPng(128).toString('base64')}`;
const LOCK = `<svg viewBox="0 0 16 16" width="13" height="13"><path fill="currentColor" d="M5 7V5a3 3 0 0 1 6 0v2h.5A1.5 1.5 0 0 1 13 8.5v5a1.5 1.5 0 0 1-1.5 1.5h-7A1.5 1.5 0 0 1 3 13.5v-5A1.5 1.5 0 0 1 4.5 7zm1.5 0h3V5a1.5 1.5 0 0 0-3 0z"/></svg>`;

const BASE_CSS = `
* { box-sizing: border-box; }
html, body { margin: 0; }
body { width: 100vw; height: 100vh; }
body { font-family: Inter, system-ui, sans-serif; color: #fff; background: linear-gradient(150deg, #1d4ed8 0%, #1e3a8a 100%); overflow: hidden; position: relative; }
.cap { position: absolute; left: 80px; top: 52px; right: 80px; }
.cap h1 { margin: 0; font-size: 42px; font-weight: 700; letter-spacing: -0.02em; line-height: 1.15; }
.cap p { margin: 10px 0 0; font-size: 21px; line-height: 1.4; color: rgba(255,255,255,.82); }
.win { position: absolute; left: 80px; top: 196px; width: 1120px; height: 692px; border-radius: 14px; overflow: hidden; background: #fff; box-shadow: 0 30px 80px rgba(8,20,60,.45), 0 0 0 1px rgba(255,255,255,.12); }
.bar { height: 52px; display: flex; align-items: center; gap: 14px; padding: 0 16px; background: #e9ebef; color: #374151; }
.dots { display: flex; gap: 8px; } .dots i { width: 12px; height: 12px; border-radius: 50%; background: #c9ccd3; display: block; }
.url { flex: 1; height: 32px; display: flex; align-items: center; gap: 8px; padding: 0 14px; border-radius: 16px; background: #fff; font-size: 14px; color: #111827; }
.url svg { color: #6b7280; } .url .path { color: #6b7280; }
.ext { width: 32px; height: 32px; border-radius: 8px; display: grid; place-items: center; }
.ext.on { background: #d5d9e0; } .ext img { width: 18px; height: 18px; }
.page { display: block; width: 1120px; }
.popup { position: absolute; border-radius: 10px; box-shadow: 0 12px 40px rgba(0,0,0,.28), 0 0 0 1px rgba(0,0,0,.08); }
`;

function frame(url: string, page: string, opts: { extOn?: boolean } = {}): string {
  const u = new URL(url);
  return `<div class="win"><div class="bar"><div class="dots"><i></i><i></i><i></i></div>
    <div class="url">${LOCK}<span>${u.host}<span class="path">${u.pathname}</span></span></div>
    <div class="ext${opts.extOn ? ' on' : ''}"><img src="${icon}" alt=""></div></div>
    <img class="page" src="${img(page)}" alt=""></div>`;
}

function slide(title: string, sub: string, body: string): string {
  return `<!doctype html><html><head><meta charset="utf-8"><style>${BASE_CSS}</style></head><body>
    <div class="cap"><h1>${title}</h1><p>${sub}</p></div>${body}</body></html>`;
}

/** The popup hangs under the toolbar icon: right edge near the window's right edge. */
const POPUP_AT = 'left: 846px; top: 244px; width: 340px;';

const slides: Array<[string, string]> = [
  [
    'screenshot-1',
    slide(
      'Логин и пароль — в один клик',
      'Нажмите значок Sandiq в поле и выберите запись: расширение заполнит форму.',
      frame('https://mail.example.com/login', 'page-fill'),
    ),
  ],
  [
    'screenshot-2',
    slide(
      'Коды 2FA — без телефона',
      'Sandiq хранит коды двухфакторной защиты и вставляет текущий код на сайт.',
      frame('https://mail.example.com/verify', 'page-otp', { extOn: true }) +
        `<img class="popup" style="${POPUP_AT}" src="${img('popup-list')}" alt="">`,
    ),
  ],
  [
    'screenshot-3',
    slide(
      'Новые пароли сохраняются сами',
      'После регистрации или смены пароля Sandiq предложит записать его в базу.',
      frame('https://shop.example.net/welcome', 'page-save'),
    ),
  ],
  [
    'screenshot-4',
    slide(
      'Поддельный сайт пароль не получит',
      'Запись подставляется только на том сайте, для которого сохранена.',
      frame('https://mail.example.com.login-check.net/login', 'page-phish'),
    ),
  ],
  [
    'screenshot-5',
    slide(
      'Подключение по коду, без облака',
      'Расширение говорит только с приложением Sandiq на этом компьютере. Пароли — в нём.',
      frame('https://mail.example.com/login', 'page-fill', { extOn: true }).replace(/<img class="page"[^>]*>/, '<div style="height:640px;background:#f3f4f6"></div>') +
        `<img class="popup" style="left: 250px; top: 300px; width: 340px;" src="${img('popup-pair')}" alt="">` +
        `<img class="popup" style="left: 650px; top: 272px; width: ${appDialogWidth}px; border-radius: 14px;" src="${img('app-pair')}" alt="">`,
    ),
  ],
];

async function render(name: string, html: string, width: number, height: number): Promise<void> {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
  await page.setContent(html, { waitUntil: 'load' });
  await page.evaluate(() => document.fonts.ready);
  const file = path.join(out, `${name}.png`);
  await page.screenshot({ path: file });
  await page.close();
  // no transparency: the store refuses PNGs with an alpha channel for these
  execFileSync('python3', ['-I', '-c', 'import sys\nfrom PIL import Image\nf=sys.argv[1]\nImage.open(f).convert("RGB").save(f, optimize=True)', file]);
}

for (const [name, html] of slides) await render(name, html, 1280, 800);

await render(
  'promo-small',
  `<!doctype html><html><head><meta charset="utf-8"><style>${BASE_CSS}
    body { display: flex; flex-direction: column; justify-content: center; padding: 0 36px; }
    .row { display: flex; align-items: center; gap: 16px; } .row img { width: 64px; height: 64px; filter: drop-shadow(0 4px 12px rgba(0,0,0,.3)); }
    .row b { font-size: 40px; letter-spacing: -0.02em; }
    p { margin: 18px 0 0; font-size: 20px; line-height: 1.35; color: rgba(255,255,255,.88); }
  </style></head><body><div class="row"><img src="${icon}" alt=""><b>Sandiq</b></div>
  <p>Пароли и коды 2FA из своего менеджера паролей — прямо на сайте</p></body></html>`,
  440,
  280,
);

await render(
  'promo-marquee',
  `<!doctype html><html><head><meta charset="utf-8"><style>${BASE_CSS}
    .txt { position: absolute; left: 72px; top: 0; bottom: 0; width: 470px; display: flex; flex-direction: column; justify-content: center; }
    .row { display: flex; align-items: center; gap: 18px; } .row img { width: 72px; height: 72px; filter: drop-shadow(0 4px 12px rgba(0,0,0,.3)); }
    .row b { font-size: 48px; letter-spacing: -0.02em; }
    .txt p { margin: 22px 0 0; font-size: 24px; line-height: 1.4; color: rgba(255,255,255,.88); }
    .win { left: 600px; top: 70px; width: 1120px; transform-origin: 0 0; transform: scale(.82); }
  </style></head><body><div class="txt"><div class="row"><img src="${icon}" alt=""><b>Sandiq</b></div>
  <p>Логины, пароли и коды 2FA из приложения Sandiq — в один клик. Без облака: база зашифрована и хранится у вас.</p></div>
  ${frame('https://mail.example.com/login', 'page-fill')}</body></html>`,
  1400,
  560,
);

await browser.close();
writeFileSync(path.join(out, 'icon-128.png'), iconPng(128, 96));
rmSync(raw, { recursive: true, force: true });
console.log(`pairing code ${pairCode}; pages ${pages.join(', ')}`);
console.log(`written to ${out}`);

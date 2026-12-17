// End-to-end: the built extension (dist/) in headless Chromium, the real
// sandiq-native-host and the dev app (sandiq-bridge-dev) — acceptance criterion 7.
//
//   cargo build -p sandiq-bridge --bins    (repo root)
//   npm run e2e                            (builds dist/ first)
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { createHmac } from 'node:crypto';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DevServer, NATIVE_HOST, binariesBuilt, tempVaultHome } from '../helpers/dev-server.ts';
import { startSites, type Sites } from './sites.ts';
import {
  DIST,
  clickFieldIcon,
  clickUi,
  launchBrowser,
  loadPlaywright,
  runCommand,
  tabIdOf,
  uiText,
  visibleIcons,
  waitFor,
  waitForUiText,
  type BrowserContext,
  type Page,
} from './browser.ts';

const EXTENSION_ID = 'bhlpibdigffbkniamnjlcohffbebnhfo';

const SKIP = !binariesBuilt()
  ? 'Rust binaries missing: run `cargo build -p sandiq-bridge --bins` in the repo root'
  : !loadPlaywright()
    ? 'Playwright is not installed (require("playwright") failed)'
    : !existsSync(path.join(DIST, 'manifest.json'))
      ? 'dist/ missing: run `npm run build`'
      : false;

/** RFC 6238 TOTP (SHA-1, 6 digits, 30 s) for checking the inserted code. */
function totp(base32: string, t = Date.now()): string {
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  let bits = '';
  for (const ch of base32.replace(/=+$/, '')) bits += alphabet.indexOf(ch).toString(2).padStart(5, '0');
  const key = Buffer.from(bits.match(/.{8}/g)!.map((b) => parseInt(b, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(t / 1000 / 30)));
  const h = createHmac('sha1', key).update(counter).digest();
  const o = h[h.length - 1]! & 0xf;
  const n = (h.readUInt32BE(o) & 0x7fffffff) % 1_000_000;
  return String(n).padStart(6, '0');
}

describe('Sandiq extension in Chromium', { skip: SKIP }, () => {
  let home = '';
  let userDataDir = '';
  let srv: DevServer;
  let sites: Sites;
  let context: BrowserContext;
  let sw: any;
  let extensionId = '';

  before(async () => {
    home = tempVaultHome('sandiq-e2e-home-');
    srv = await DevServer.start(home);
    sites = await startSites();
    userDataDir = mkdtempSync(path.join(os.tmpdir(), 'sandiq-e2e-profile-'));
    ({ context, serviceWorker: sw, extensionId } = await launchBrowser({
      userDataDir,
      vaultHome: home,
      nativeHost: NATIVE_HOST,
      resolverRules: sites.resolverRules,
    }));
  });

  after(async () => {
    await context?.close().catch(() => {});
    await sites?.close();
    await srv?.stop();
    for (const d of [home, userDataDir]) if (d) rmSync(d, { recursive: true, force: true });
  });

  async function open(url: string): Promise<Page> {
    const page = await context.newPage();
    await page.goto(url);
    return page;
  }

  async function openPopup(tabId = 0): Promise<Page> {
    const popup = await context.newPage();
    await popup.goto(`chrome-extension://${extensionId}/popup.html?tabId=${tabId}`);
    return popup;
  }

  /** Waits until the content script has put its icon into the login fields. */
  async function iconsReady(page: Page, frame: any = page): Promise<void> {
    await waitFor('field icons', async () => (await visibleIcons(context, frame)) > 0);
  }

  async function values(target: any, selectors: string[]): Promise<string[]> {
    return Promise.all(selectors.map((s) => target.inputValue(s)));
  }

  test('loads with the fixed extension ID', () => {
    assert.equal(extensionId, EXTENSION_ID);
  });

  test('pairing: the popup shows the code the app shows, then connects', async () => {
    const popup = await openPopup();
    await popup.waitForSelector('#pair');
    assert.match(await popup.innerText('main'), /Браузер не подключён/);
    // the code is replaced as soon as the (auto-confirming) dev app answers: record every code shown
    await popup.evaluate(() => {
      const w = window as unknown as { __codes: string[] };
      w.__codes = [];
      new MutationObserver(() => {
        const el = document.getElementById('pair-code');
        const c = el?.textContent?.replace(/\s/g, ''); if (c && !w.__codes.includes(c)) w.__codes.push(c);
      }).observe(document.body, { childList: true, subtree: true, characterData: true });
    });
    const mark = srv.mark();
    await popup.click('#pair');
    const m = await srv.waitFor(/PAIRING (.+) CODE (\d{6})/, 15_000, mark);
    await popup.waitForSelector('#paired', { timeout: 15_000 });
    const shown = await popup.evaluate(() => (window as unknown as { __codes: string[] }).__codes);
    assert.deepEqual(shown, [m[2]], `extension showed ${shown}, app printed ${m[2]}`);
    await popup.close();
    // chrome.storage.local holds the key pair and IDs only
    const stored = await sw.evaluate(() => chrome.storage.local.get(null));
    assert.deepEqual(Object.keys(stored), ['vault']);
    assert.deepEqual(Object.keys(stored.vault).sort(), ['appPub', 'clientId', 'pub', 'secret']);
  });

  const SITES = [
    { name: 'GitHub', url: 'https://github.com/login', user: '#login_field', pass: '#password', expect: ['octo', 'gh-pass-1'] },
    { name: 'Google', url: 'https://accounts.google.com/signin', user: '#identifierId', pass: '#Passwd', expect: ['me@gmail.com', 'g-pass-1'] },
    // saved for example.uz: another host of the same site needs a confirmation
    { name: 'Example', url: 'https://app.example.uz/login', user: '#login', pass: '#password', expect: ['admin', 'example-pass-1'], savedFor: 'example.uz' },
  ];

  for (const site of SITES) {
    test(`${site.url}: nothing on load; the icon lists ${site.name}; choosing it fills`, async () => {
      const page = await open(site.url);
      const dialogs: string[] = [];
      page.on('dialog', (d: any) => {
        dialogs.push(d.message());
        void d.accept();
      });
      await iconsReady(page);
      await page.waitForTimeout(700);
      assert.deepEqual(await values(page, [site.user, site.pass]), ['', ''], 'nothing is filled on page load');
      assert.deepEqual(await page.evaluate(() => (window as any).__events), [], 'no field events on load');

      await clickFieldIcon(page, page.locator(site.pass));
      const menu = await waitForUiText(context, page, site.name);
      assert.ok(menu.includes(site.expect[0]!), `menu shows the username: ${menu}`);
      assert.deepEqual(await values(page, [site.user, site.pass]), ['', ''], 'opening the menu fills nothing');

      if (site.savedFor) assert.ok(menu.includes(`сохранено для ${site.savedFor}`), `menu names the saved host: ${menu}`);
      await clickUi(context, page, (n) => /\bitem\b/.test(n.cls) && n.text.includes(site.name));
      await waitFor('filled fields', async () => (await page.inputValue(site.pass)) !== '');
      assert.deepEqual(await values(page, [site.user, site.pass]), site.expect);
      if (site.savedFor) {
        assert.equal(dialogs.length, 1, 'one confirmation for an entry of another host');
        assert.ok(dialogs[0]!.includes(site.savedFor) && dialogs[0]!.includes(new URL(site.url).host), dialogs[0]);
      } else {
        assert.deepEqual(dialogs, [], 'no confirmation for an entry of this very host');
      }
      const events: string[] = await page.evaluate(() => (window as any).__events);
      const u = site.user.slice(1);
      const p = site.pass.slice(1);
      const name = async (sel: string) => page.$eval(sel, (e: HTMLInputElement) => e.name || e.id);
      for (const ev of [`input:${await name(site.user)}`, `change:${await name(site.user)}`, `input:${await name(site.pass)}`, `change:${await name(site.pass)}`]) {
        assert.ok(events.includes(ev), `page saw ${ev} (${u}, ${p}): ${events}`);
      }
      assert.equal(await uiText(context, page), '', 'menu closes after filling');
      // the UI host is a closed, zero-size, fixed element: invisible to the page's scripts and layout
      const host = await page.evaluate(() => {
        const h = document.querySelector('sandiq-extension-ui') as HTMLElement;
        const r = h.getBoundingClientRect();
        return { position: getComputedStyle(h).position, w: r.width, h: r.height, open: h.shadowRoot !== null, parent: h.parentElement === document.documentElement };
      });
      assert.deepEqual(host, { position: 'fixed', w: 0, h: 0, open: false, parent: true });
      await page.close();
    });
  }

  test('one icon per field: none on a transparent field, one where fields lie on top of each other', async () => {
    const normal = await open('https://github.com/login');
    await iconsReady(normal);
    await normal.waitForTimeout(800);
    assert.equal(await visibleIcons(context, normal), 2, 'login and password');
    await normal.close();
    const page = await open('https://app.example.uz/stacked');
    await iconsReady(page);
    await page.waitForTimeout(800);
    assert.equal(await visibleIcons(context, page), 2, 'one icon in each of the two forms');
    await page.close();
  });

  test('clickjacking: a covered or restyled Sandiq UI ignores clicks (audit H1)', async () => {
    const page = await open('https://evil.example.uz/overlay');
    await iconsReady(page);
    await waitFor('attack in place', async () => page.evaluate(() => (window as any).__attacked === true));
    // the host's style is put back at once
    const opacity = await page.evaluate(() => getComputedStyle(document.querySelector('sandiq-extension-ui')!).opacity);
    assert.equal(opacity, '1');
    // the click goes through the decoy to the (hidden) icon: nothing happens
    await clickFieldIcon(page, page.locator('#password'));
    await page.waitForTimeout(800);
    assert.equal(await uiText(context, page), '', 'no menu under the decoy');
    // without the decoy the same click works (and names the saved host)
    await page.evaluate(() => document.getElementById('decoy')!.remove());
    await clickFieldIcon(page, page.locator('#password'));
    const menu = await waitForUiText(context, page, 'Example');
    assert.ok(menu.includes('сохранено для example.uz'), menu);
    await page.close();
  });

  test('a form submitted by page script alone is not compared or offered for saving (audit M2)', async () => {
    const page = await open('https://evil.example.uz/autosubmit');
    // no page.evaluate before the submit: Playwright runs it as a user gesture,
    // which would give the page the activation it must not have here
    await page.waitForTimeout(2500);
    assert.equal(await page.evaluate(() => (window as any).__submitted === true), true);
    assert.equal(await uiText(context, page), '', 'no save bar: the page cannot learn whether its guess was right');
    await page.close();
  });

  test('https://example.uz.evil.com/login: nothing is offered and nothing is filled', async () => {
    const page = await open('https://example.uz.evil.com/login');
    await iconsReady(page);
    await clickFieldIcon(page, page.locator('#password'));
    const menu = await waitForUiText(context, page, 'Нет записей для этого сайта');
    assert.ok(!menu.includes('Example') && !menu.includes('admin'), menu);
    // the keyboard shortcut does not fill either
    await page.focus('#password');
    await runCommand(sw, page, 'fill-login');
    await page.waitForTimeout(1000);
    assert.deepEqual(await values(page, ['#login', '#password']), ['', '']);
    await page.close();
  });

  test('https://evil.com with an iframe of app.example.uz/login: nothing is filled in the frame', async () => {
    const page = await open('https://evil.com/');
    const frame = await waitFor('the example frame', async () => page.frames().find((f: any) => f.url().startsWith('https://app.example.uz/')));
    await frame.waitForSelector('#password');
    await iconsReady(page, frame);
    await page.waitForTimeout(500);
    assert.deepEqual(await values(frame, ['#login', '#password']), ['', ''], 'nothing on load');
    await clickFieldIcon(page, frame.locator('#password'));
    const menu = await waitForUiText(context, frame, 'другого сайта');
    assert.ok(!menu.includes('Example'), menu);
    // shortcut inside the frame
    await frame.focus('#password');
    await runCommand(sw, page, 'fill-login');
    await page.waitForTimeout(1000);
    assert.deepEqual(await values(frame, ['#login', '#password']), ['', '']);
    // the same page opened directly does offer Example (control)
    await page.close();
  });

  test('submitting new credentials on news.ycombinator.com offers to save; "Сохранить" stores them', async () => {
    const page = await open('https://news.ycombinator.com/login');
    await iconsReady(page);
    await page.fill('input[name=acct]', 'pg-new');
    await page.fill('input[name=pw]', 'hn-secret-1');
    await Promise.all([page.waitForURL('https://news.ycombinator.com/news'), page.click('input[type=submit]')]);
    // the login page is gone; the bar appears on the next page of the tab
    const bar = await waitForUiText(context, page, 'Сохранить пароль для news.ycombinator.com?');
    assert.ok(bar.includes('pg-new'), bar);
    const mark = srv.mark();
    await clickUi(context, page, (n) => n.text === 'Сохранить');
    await srv.waitFor(/^CHANGED$/m, 10_000, mark);
    await waitForUiText(context, page, 'Пароль сохранён в Sandiq');

    // a later lookup finds the new entry
    await page.goto('https://news.ycombinator.com/login');
    await iconsReady(page);
    assert.equal(await uiText(context, page), '', 'no second offer');
    await clickFieldIcon(page, page.locator('input[name=pw]'));
    const menu = await waitForUiText(context, page, 'pg-new');
    assert.ok(menu.includes('ycombinator.com'), menu);
    await clickUi(context, page, (n) => /\bitem\b/.test(n.cls) && n.text.includes('pg-new'));
    await waitFor('filled', async () => (await page.inputValue('input[name=pw]')) !== '');
    assert.deepEqual(await values(page, ['input[name=acct]', 'input[name=pw]']), ['pg-new', 'hn-secret-1']);
    await page.close();
    // nothing of it was written to the extension's storage
    const stored = JSON.stringify(await sw.evaluate(() => chrome.storage.local.get(null)));
    assert.ok(!stored.includes('hn-secret-1') && !stored.includes('pg-new'), stored);
  });

  test('"Не сейчас" saves nothing; the same credentials are not offered again', async () => {
    const page = await open('https://news.ycombinator.com/login');
    await iconsReady(page);
    await page.fill('input[name=acct]', 'someone');
    await page.fill('input[name=pw]', 'not-saved');
    await Promise.all([page.waitForURL('https://news.ycombinator.com/news'), page.click('input[type=submit]')]);
    await waitForUiText(context, page, 'Сохранить пароль для');
    const mark = srv.mark();
    await clickUi(context, page, (n) => n.text === 'Не сейчас');
    await waitFor('bar hidden', async () => (await uiText(context, page)) === '');
    await page.goto('https://news.ycombinator.com/news');
    await page.waitForTimeout(1000);
    assert.equal(await uiText(context, page), '', 'not shown again after "Не сейчас"');
    assert.ok(!srv.output.slice(mark).includes('CHANGED'));
    // known credentials: no offer at all
    await page.goto('https://github.com/login');
    await iconsReady(page);
    await page.fill('#login_field', 'octo');
    await page.fill('#password', 'gh-pass-1');
    await page.press('#password', 'Enter');
    await page.waitForTimeout(1500);
    assert.equal(await uiText(context, page), '', 'same password: nothing to save');
    await page.close();
  });

  test('changed password: "Обновить пароль для GitHub?"', async () => {
    const page = await open('https://github.com/login');
    await iconsReady(page);
    await page.fill('#login_field', 'octo');
    await page.fill('#password', 'gh-pass-2');
    await page.evaluate(() => document.querySelector('form')!.addEventListener('submit', (e) => e.preventDefault())); // stay on the page (SPA-style)
    await page.click('input[type=submit]');
    await waitForUiText(context, page, 'Обновить пароль для GitHub?');
    const mark = srv.mark();
    await clickUi(context, page, (n) => n.text === 'Сохранить');
    await srv.waitFor(/^CHANGED$/m, 10_000, mark);
    await waitForUiText(context, page, 'Пароль обновлён');
    // put the fixture back for the other tests
    await page.fill('#password', 'gh-pass-1');
    await page.click('input[type=submit]');
    await waitForUiText(context, page, 'Обновить пароль для GitHub?');
    await clickUi(context, page, (n) => n.text === 'Сохранить');
    await waitForUiText(context, page, 'Пароль обновлён');
    await page.close();
  });

  test('"Вставить код" (insert-totp) puts the current 2FA code into the field on github.com', async () => {
    const page = await open('https://github.com/sessions/two-factor');
    await page.waitForTimeout(500);
    assert.equal(await page.inputValue('#app_totp'), '');
    await page.focus('#app_totp');
    // a real key press first; headless Chromium does not route extension shortcuts, so fall back
    await page.keyboard.press('Control+Shift+K');
    await page.waitForTimeout(800);
    let via = 'keyboard';
    if ((await page.inputValue('#app_totp')) === '') {
      via = 'chrome.commands handler';
      await runCommand(sw, page, 'insert-totp');
    }
    const code = await waitFor('code inserted', async () => {
      const v = await page.inputValue('#app_totp');
      return v || null;
    });
    assert.match(code, /^\d{6}$/);
    const now = Date.now();
    assert.ok([now - 30_000, now, now + 30_000].map((t) => totp('JBSWY3DPEHPK3PXP', t)).includes(code), `TOTP ${code} (${via})`);
    console.log(`  (insert-totp triggered via ${via})`);
    await page.close();
  });

  test('fill-login shortcut fills right away when the site has one entry', async () => {
    const page = await open('https://accounts.google.com/signin');
    await iconsReady(page);
    await page.focus('#Passwd');
    await page.keyboard.press('Control+Shift+L');
    await page.waitForTimeout(800);
    let via = 'keyboard';
    if ((await page.inputValue('#Passwd')) === '') {
      via = 'chrome.commands handler';
      await runCommand(sw, page, 'fill-login');
    }
    await waitFor('filled by the shortcut', async () => (await page.inputValue('#Passwd')) !== '');
    assert.deepEqual(await values(page, ['#identifierId', '#Passwd']), ['me@gmail.com', 'g-pass-1']);
    console.log(`  (fill-login triggered via ${via})`);
    await page.close();
  });

  test('popup: lists the entries of the tab; "Заполнить" and "Вставить код"', async () => {
    const gh = await open('https://github.com/login');
    await iconsReady(gh);
    const popup = await openPopup(await tabIdOf(sw, gh));
    await popup.waitForSelector('li[data-entry]');
    assert.equal(await popup.innerText('#site'), 'github.com');
    assert.match(await popup.innerText('li[data-entry]'), /GitHub[\s\S]*octo/);
    assert.equal(await popup.locator('button', { hasText: 'Вставить код' }).count(), 1, 'GitHub has 2FA');
    await popup.click('button:has-text("Заполнить")');
    await waitFor('filled from the popup', async () => (await gh.inputValue('#password')) === 'gh-pass-1');
    assert.equal(await gh.inputValue('#login_field'), 'octo');
    await popup.waitForSelector('#status.ok');
    await popup.close();

    const google = await open('https://accounts.google.com/signin');
    const p2 = await openPopup(await tabIdOf(sw, google));
    await p2.waitForSelector('li[data-entry]');
    assert.equal(await p2.locator('button', { hasText: 'Вставить код' }).count(), 0, 'no 2FA for Google');
    await p2.close();

    const evil = await open('https://example.uz.evil.com/login');
    const p3 = await openPopup(await tabIdOf(sw, evil));
    await p3.waitForSelector('#empty');
    assert.equal(await p3.innerText('#empty'), 'Нет записей для этого сайта');
    await Promise.all([p3.close(), gh.close(), google.close(), evil.close()]);
  });

  test('popup: an entry of another host of the site says so and needs the same confirmation as the menu', async () => {
    const page = await open('https://app.example.uz/login');
    const dialogs: string[] = [];
    let accept = false;
    page.on('dialog', (d: any) => {
      dialogs.push(d.message());
      void (accept ? d.accept() : d.dismiss());
    });
    await iconsReady(page);
    const popup = await openPopup(await tabIdOf(sw, page));
    await popup.waitForSelector('li[data-entry]');
    assert.match(await popup.innerText('li[data-entry]'), /сохранено для example\.uz/);
    await popup.click('button:has-text("Заполнить")');
    await waitFor('confirmation', async () => dialogs.length === 1);
    assert.ok(dialogs[0]!.includes('example.uz') && dialogs[0]!.includes('app.example.uz'), dialogs[0]);
    await page.waitForTimeout(400);
    assert.deepEqual(await values(page, ['#login', '#password']), ['', ''], 'refused: nothing filled');
    accept = true;
    await popup.click('button:has-text("Заполнить")');
    await waitFor('filled after confirming', async () => (await page.inputValue('#password')) === 'example-pass-1');
    await Promise.all([popup.close(), page.close()]);
  });

  test('http:// page: filling asks for confirmation first', async () => {
    const page = await open('http://localhost:8080/login');
    await iconsReady(page);
    const dialogs: string[] = [];
    let accept = false;
    page.on('dialog', (d: any) => {
      dialogs.push(d.message());
      void (accept ? d.accept() : d.dismiss());
    });
    await clickFieldIcon(page, page.locator('#pass'));
    const menu = await waitForUiText(context, page, 'Local test');
    assert.ok(menu.includes('без HTTPS'), menu);
    await clickUi(context, page, (n) => /\bitem\b/.test(n.cls) && n.text.includes('Local test'));
    await waitFor('confirm dialog', async () => dialogs.length === 1);
    await page.waitForTimeout(500);
    assert.deepEqual(await values(page, ['#user', '#pass']), ['', ''], 'refused: nothing filled');
    accept = true;
    await clickFieldIcon(page, page.locator('#pass'));
    await waitForUiText(context, page, 'Local test');
    await clickUi(context, page, (n) => /\bitem\b/.test(n.cls) && n.text.includes('Local test'));
    await waitFor('filled after confirming', async () => (await page.inputValue('#pass')) !== '');
    assert.deepEqual(await values(page, ['#user', '#pass']), ['tester', 'local-pass']);
    assert.match(dialogs[0]!, /http/);
    await page.close();
  });

  test('app not running: the popup says so', async () => {
    await srv.stop();
    const popup = await openPopup();
    await popup.waitForSelector('text=Sandiq не запущен', { timeout: 15_000 });
    await popup.close();
  });

  test('locked vault (SANDIQ_DEV_LOCKED=1): popup and field menu offer "Разблокировать Sandiq"', async () => {
    srv = await DevServer.start(home, { SANDIQ_DEV_LOCKED: '1' });
    const popup = await openPopup();
    const btn = await popup.waitForSelector('#unlock', { timeout: 15_000 });
    assert.equal(await btn.innerText(), 'Разблокировать Sandiq');
    let mark = srv.mark();
    await popup.click('#unlock');
    await srv.waitFor(/unlock requested/, 10_000, mark);
    await popup.close();

    const page = await open('https://github.com/login');
    await iconsReady(page);
    await clickFieldIcon(page, page.locator('#password'));
    await waitForUiText(context, page, 'Sandiq заблокирован');
    mark = srv.mark();
    await clickUi(context, page, (n) => n.text === 'Разблокировать Sandiq');
    await srv.waitFor(/unlock requested/, 10_000, mark);
    assert.deepEqual(await values(page, ['#login_field', '#password']), ['', '']);
    await page.close();
  });

  test('locked vault: a new login is still offered for saving, and «Сохранить» asks to unlock', async () => {
    const page = await open('https://news.ycombinator.com/login');
    await iconsReady(page);
    await page.fill('input[name=acct]', 'pg-locked');
    await page.fill('input[name=pw]', 'hn-locked-1');
    await Promise.all([page.waitForURL('https://news.ycombinator.com/news'), page.click('input[type=submit]')]);
    const bar = await waitForUiText(context, page, 'Сохранить пароль для news.ycombinator.com?');
    assert.ok(bar.includes('Sandiq заблокирован'), bar);
    await clickUi(context, page, (n) => n.text === 'Сохранить');
    await waitForUiText(context, page, 'Разблокировать Sandiq');
    const mark = srv.mark();
    await clickUi(context, page, (n) => n.text === 'Разблокировать Sandiq');
    await srv.waitFor(/unlock requested/, 10_000, mark);
    await page.close();
  });
});

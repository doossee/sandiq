// Fake login pages for the end-to-end tests. One HTTPS server answers for every
// host name (the browser maps all names to 127.0.0.1), plus a plain-HTTP one
// for http://localhost:8080.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';

// Records the events the page sees from the fields (to check filling fires them).
const RECORDER = `<script>
window.__events = [];
for (const t of ['input', 'change']) {
  document.addEventListener(t, (e) => {
    const el = e.target;
    if (el && el.tagName === 'INPUT') window.__events.push(t + ':' + (el.name || el.id));
  }, true);
}
</script>`;

const STYLE = `<style>
body { font-family: sans-serif; margin: 40px; }
input:not([type=hidden]):not([type=submit]) { display: block; width: 320px; height: 34px; margin: 6px 0 14px; font-size: 15px; padding: 4px 8px; }
iframe { width: 520px; height: 420px; border: 1px solid #999; }
</style>`;

function page(title: string, body: string): string {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${title}</title>${STYLE}</head><body>${body}${RECORDER}</body></html>`;
}

const EXAMPLE_LOGIN = page(
  'Example',
  `<h1>Example</h1>
   <form action="/login" method="post">
     <label>Логин <input type="text" name="login" id="login"></label>
     <label>Пароль <input type="password" name="password" id="password"></label>
     <button>Войти</button>
   </form>`,
);

export type Handler = (req: http.IncomingMessage, body: string) => { status?: number; headers?: Record<string, string>; html?: string };

const ROUTES: Record<string, Handler> = {
  'github.com GET /login': () => ({
    html: page(
      'Sign in to GitHub',
      `<h1>Sign in to GitHub</h1>
       <form action="/session" method="post">
         <input type="hidden" name="authenticity_token" value="t">
         <label for="login_field">Username or email address</label>
         <input type="text" name="login" id="login_field" autocomplete="username" autocapitalize="off">
         <label for="password">Password</label>
         <input type="password" name="password" id="password" autocomplete="current-password">
         <input type="submit" name="commit" value="Sign in">
       </form>`,
    ),
  }),
  'github.com GET /sessions/two-factor': () => ({
    html: page(
      'Two-factor authentication',
      `<h1>Two-factor authentication</h1>
       <form action="/sessions/two-factor" method="post">
         <label for="app_totp">Authentication code</label>
         <input type="text" name="app_otp" id="app_totp" autocomplete="one-time-code" inputmode="numeric" maxlength="6">
         <button type="submit">Verify</button>
       </form>`,
    ),
  }),
  'accounts.google.com GET /signin': () => ({
    html: page(
      'Sign in - Google Accounts',
      `<h1>Sign in</h1>
       <form>
         <input type="email" id="identifierId" name="identifier" aria-label="Email or phone" autocomplete="username">
         <input type="password" name="Passwd" id="Passwd" aria-label="Enter your password" autocomplete="current-password">
         <button type="button">Next</button>
       </form>`,
    ),
  }),
  'app.example.uz GET /login': () => ({ html: EXAMPLE_LOGIN }),
  // the first step of a sign-in that keeps the password field over the email
  // field: hidden by opacity, or only by transparent colours
  'app.example.uz GET /stacked': () => ({
    html: page(
      'Sign in',
      `<style>.stack { position: relative; width: 340px; } .stack input[type=password] { position: absolute; left: 0; top: 8px; margin: 0; }</style>
       <form id="f1"><div class="stack">
         <input type="email" id="email1" autocomplete="username">
         <input type="password" id="pass1" autocomplete="current-password" style="opacity: 0">
       </div><button>Continue</button></form>
       <form id="f2"><div class="stack">
         <input type="email" id="email2" autocomplete="username">
         <input type="password" id="pass2" autocomplete="current-password" style="color: transparent; background: transparent; border-color: transparent">
       </div><button>Continue</button></form>`,
    ),
  }),
  // Attacks from a sibling subdomain (security audit H1, M2).
  // 1. Clickjacking: once the extension's UI is in the page, cover it with a
  //    decoy that lets clicks through, and try to restyle its host.
  'evil.example.uz GET /overlay': () => ({
    html: EXAMPLE_LOGIN.replace(
      '</body>',
      `<script>
        setTimeout(() => {
          const host = document.querySelector('sandiq-extension-ui');
          if (host) host.setAttribute('style', 'opacity: 0 !important');
          const decoy = document.createElement('div');
          decoy.id = 'decoy';
          decoy.textContent = 'Click the sparkles to win!';
          decoy.style.cssText = 'position:fixed;inset:0;background:#fff;z-index:2147483647;pointer-events:none';
          document.documentElement.appendChild(decoy);
          window.__attacked = true;
        }, 800);
      </script></body>`,
    ),
  }),
  // 2. Password-guess oracle: submit a guess without any user action.
  'evil.example.uz GET /autosubmit': () => ({
    html: EXAMPLE_LOGIN.replace(
      '</body>',
      `<script>
        const f = document.querySelector('form');
        f.addEventListener('submit', (e) => e.preventDefault());
        setTimeout(() => {
          document.getElementById('login').value = 'admin';
          document.getElementById('password').value = 'example-pass-1';
          f.requestSubmit();
          window.__submitted = true;
        }, 800);
      </script></body>`,
    ),
  }),
  'example.uz.evil.com GET /login': () => ({ html: EXAMPLE_LOGIN }),
  'evil.com GET /': () => ({
    html: page('Evil', `<h1>Totally legit page</h1><iframe id="victim" src="https://app.example.uz/login"></iframe>`),
  }),
  'news.ycombinator.com GET /login': () => ({
    html: page(
      'Login | Hacker News',
      `<b>Login</b>
       <form action="login" method="post">
         <input type="hidden" name="goto" value="news">
         username: <input type="text" name="acct" size="20" autocorrect="off" spellcheck="false" autocapitalize="off">
         password: <input type="password" name="pw" size="20">
         <input type="submit" value="login">
       </form>`,
    ),
  }),
  // a real login answers with a redirect: the page is gone right after submit
  'news.ycombinator.com POST /login': () => ({ status: 302, headers: { Location: '/news' } }),
  'news.ycombinator.com GET /news': () => ({ html: page('Hacker News', '<h1>Hacker News</h1><p>Welcome back.</p>') }),
  'localhost GET /login': () => ({
    html: page(
      'Local test',
      `<form action="/login" method="post">
         <input type="text" name="user" id="user" autocomplete="username">
         <input type="password" name="pass" id="pass">
         <button>Sign in</button>
       </form>`,
    ),
  }),
};

/** Pages added by startSites(extra), e.g. the store screenshots' demo sites. */
let extraRoutes: Record<string, Handler> = {};

function handler(req: http.IncomingMessage, res: http.ServerResponse): void {
  let body = '';
  req.setEncoding('utf8');
  req.on('data', (d) => (body += d));
  req.on('end', () => {
    const host = (req.headers.host ?? '').replace(/:\d+$/, '');
    const pathname = new URL(req.url ?? '/', 'https://x').pathname;
    const key = `${host} ${req.method} ${pathname}`;
    const route = extraRoutes[key] ?? ROUTES[key];
    if (!route) {
      res.writeHead(404, { 'Content-Type': 'text/plain' }).end('not found');
      return;
    }
    const r = route(req, body);
    res.writeHead(r.status ?? 200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store', ...r.headers });
    res.end(r.html ?? '');
  });
}

export interface Sites {
  httpsPort: number;
  httpPort: number;
  /** Value for --host-resolver-rules. */
  resolverRules: string;
  close(): Promise<void>;
}

export async function startSites(extra: Record<string, Handler> = {}): Promise<Sites> {
  extraRoutes = extra;
  const dir = mkdtempSync(path.join(os.tmpdir(), 'sandiq-e2e-cert-'));
  execFileSync('openssl', [
    'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=sandiq-e2e',
    '-keyout', path.join(dir, 'key.pem'), '-out', path.join(dir, 'cert.pem'),
  ], { stdio: 'ignore' });
  const tls = https.createServer({ key: readFileSync(path.join(dir, 'key.pem')), cert: readFileSync(path.join(dir, 'cert.pem')) }, handler);
  const plain = http.createServer(handler);
  await new Promise<void>((r) => tls.listen(0, '127.0.0.1', r));
  await new Promise<void>((r) => plain.listen(0, '127.0.0.1', r));
  rmSync(dir, { recursive: true, force: true });
  const httpsPort = (tls.address() as AddressInfo).port;
  const httpPort = (plain.address() as AddressInfo).port;
  return {
    httpsPort,
    httpPort,
    resolverRules: `MAP localhost:8080 127.0.0.1:${httpPort}, MAP * 127.0.0.1:${httpsPort}`,
    async close() {
      tls.closeAllConnections();
      plain.closeAllConnections();
      await Promise.all([new Promise((r) => tls.close(r)), new Promise((r) => plain.close(r))]);
    },
  };
}

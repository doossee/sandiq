// The extension's protocol client against the real app side
// (crates/sandiq-bridge, binary sandiq-bridge-dev), directly on the socket and
// through the real sandiq-native-host. Build first:
//   cargo build -p sandiq-bridge --bins
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { rmSync } from 'node:fs';
import { VaultClient, VaultError, type StoredState } from '../../src/lib/client.ts';
import { fromB64, publicKeyOf, toB64 } from '../../src/lib/crypto.ts';
import { DevServer, NATIVE_HOST, binariesBuilt, seedAppKey, tempVaultHome } from '../helpers/dev-server.ts';
import { childProcessPort, unixSocketPort } from '../helpers/socket-port.ts';

const SKIP = binariesBuilt() ? false : 'Rust binaries missing: run `cargo build -p sandiq-bridge --bins` in the repo root';

// Same fixed keys as crypto.test.ts: the app prints the code for them.
const APP_SECRET = Uint8Array.from({ length: 32 }, (_, i) => i + 1);
const CLIENT_SECRET = Uint8Array.from({ length: 32 }, (_, i) => 0x80 + i);

function store(initial: StoredState | null) {
  let s = initial;
  return {
    load: async () => (s ? { ...s } : null),
    save: async (v: StoredState) => {
      s = { ...v };
    },
    get: () => s,
  };
}

describe('interop with sandiq-bridge-dev', { skip: SKIP }, () => {
  let home = '';
  let srv: DevServer;
  let st: ReturnType<typeof store>;
  let client: VaultClient;

  before(async () => {
    home = tempVaultHome();
    seedAppKey(home, APP_SECRET);
    srv = await DevServer.start(home);
    st = store({ secret: toB64(CLIENT_SECRET), pub: toB64(publicKeyOf(CLIENT_SECRET)) });
    client = new VaultClient({ connect: () => unixSocketPort(srv.socket), store: st });
  });

  after(async () => {
    client?.close();
    await srv?.stop();
    if (home) rmSync(home, { recursive: true, force: true });
  });

  test('pairing: the code the extension computes is the code the app shows', async () => {
    const mark = srv.mark();
    const h = await client.startPairing('Chrome');
    assert.equal(await h.done, true);
    const m = await srv.waitFor(/PAIRING (.+) CODE (\d{6})/, 10_000, mark);
    assert.equal(m[1], 'Chrome');
    assert.equal(m[2], h.code);
    assert.equal(h.code, '800393', 'known answer for the fixed keys');
    assert.equal(st.get()!.appPub, toB64(publicKeyOf(APP_SECRET)));
  });

  test('status, lookup, fill and totp decrypt both ways', async () => {
    assert.deepEqual(await client.connectionState(), { state: 'unlocked' });
    const gh = await client.request('lookup', { url: 'https://github.com/login', top_url: 'https://github.com/login' });
    assert.deepEqual(
      gh.entries.map((e: any) => [e.title, e.username, e.match, e.has_otp]),
      [['GitHub', 'octo', 'exact_host', true]],
    );
    assert.equal(gh.insecure, false);
    assert.equal(gh.frame_ok, true);
    const id = gh.entries[0].id;
    const f = await client.request('fill', { entry: id, url: 'https://github.com/login', top_url: 'https://github.com/login' });
    assert.equal(f.username, 'octo');
    assert.equal(f.password, 'gh-pass-1');
    const t = await client.request('totp', { entry: id, url: 'https://github.com/login', top_url: 'https://github.com/login' });
    assert.match(t.code, /^\d{6}$/);
    assert.ok(t.remaining > 0 && t.remaining <= 30);

    const g = await client.request('lookup', { url: 'https://accounts.google.com/signin', top_url: 'https://accounts.google.com/signin' });
    assert.deepEqual(g.entries.map((e: any) => e.title), ['Google']);
    const l = await client.request('lookup', { url: 'https://app.example.uz/login', top_url: 'https://app.example.uz/login' });
    assert.deepEqual(l.entries.map((e: any) => [e.title, e.match]), [['Example', 'same_site']]);
  });

  test('lookalike domains, foreign frames and http are handled by the app', async () => {
    const evil = await client.request('lookup', { url: 'https://example.uz.evil.com/login', top_url: 'https://example.uz.evil.com/login' });
    assert.deepEqual(evil.entries, []);
    const framed = await client.request('lookup', { url: 'https://app.example.uz/login', top_url: 'https://evil.com/' });
    assert.equal(framed.frame_ok, false);
    assert.deepEqual(framed.entries, []);
    const example = (await client.request('lookup', { url: 'https://app.example.uz/login', top_url: 'https://app.example.uz/login' })).entries[0].id;
    await assert.rejects(
      client.request('fill', { entry: example, url: 'https://app.example.uz/login', top_url: 'https://evil.com/' }),
      (e: VaultError) => e.code === 'frame-not-allowed',
    );
    await assert.rejects(
      client.request('fill', { entry: example, url: 'https://example.uz.evil.com/login', top_url: 'https://example.uz.evil.com/login' }),
      (e: VaultError) => e.code === 'url-mismatch',
    );
    const local = await client.request('lookup', { url: 'http://localhost:8080/login', top_url: 'http://localhost:8080/login' });
    assert.equal(local.insecure, true);
    const lid = local.entries[0].id;
    await assert.rejects(
      client.request('fill', { entry: lid, url: 'http://localhost:8080/login', top_url: 'http://localhost:8080/login' }),
      (e: VaultError) => e.code === 'insecure-needs-confirmation',
    );
    const ok = await client.request('fill', {
      entry: lid,
      url: 'http://localhost:8080/login',
      top_url: 'http://localhost:8080/login',
      confirm_insecure: true,
    });
    assert.equal(ok.password, 'local-pass');
  });

  test('save-check and save', async () => {
    const url = 'https://news.ycombinator.com/login';
    const chk = await client.request('save-check', { url, top_url: url, username: 'pg', password: 'hn-1' });
    assert.equal(chk.state, 'new');
    const mark = srv.mark();
    const saved = await client.request('save', { url, top_url: url, username: 'pg', password: 'hn-1' });
    assert.equal(typeof saved.entry, 'string');
    await srv.waitFor(/CHANGED/, 10_000, mark);
    const again = await client.request('save-check', { url, top_url: url, username: 'pg', password: 'hn-1' });
    assert.equal(again.state, 'same');
    const changed = await client.request('save-check', { url, top_url: url, username: 'pg', password: 'hn-2' });
    assert.equal(changed.state, 'changed');
    assert.equal(changed.entry, saved.entry);
    await client.request('save', { url, top_url: url, username: 'pg', password: 'hn-2', entry: changed.entry });
    const f = await client.request('fill', { entry: saved.entry, url, top_url: url });
    assert.equal(f.password, 'hn-2');
  });

  test('the same frames work through the real sandiq-native-host', async () => {
    const hostClient = new VaultClient({
      connect: () => childProcessPort(spawn(NATIVE_HOST, [], { env: { ...process.env, SANDIQ_HOME: home }, stdio: ['pipe', 'pipe', 'inherit'] })),
      store: store(st.get()),
    });
    try {
      assert.deepEqual(await hostClient.connectionState(), { state: 'unlocked' });
      const r = await hostClient.request('lookup', { url: 'https://github.com/', top_url: 'https://github.com/' });
      assert.equal(r.entries[0].title, 'GitHub');
    } finally {
      hostClient.close();
    }
  });

  test('sandiq-native-host without a running app answers app-not-running', async () => {
    const empty = tempVaultHome();
    try {
      const c = new VaultClient({
        connect: () => childProcessPort(spawn(NATIVE_HOST, [], { env: { ...process.env, SANDIQ_HOME: empty }, stdio: ['pipe', 'pipe', 'inherit'] })),
        store: store(st.get()),
      });
      assert.deepEqual(await c.connectionState(), { state: 'app-not-running' });
      c.close();
    } finally {
      rmSync(empty, { recursive: true, force: true });
    }
  });

  test('the app rejects a replayed request', async () => {
    // replay the last request frame the client sent, byte for byte
    const { connect } = await import('node:net');
    const { encodeFrame, frameReader } = await import('../helpers/socket-port.ts');
    const { deriveSession, seal, utf8, open, fromUtf8 } = await import('../../src/lib/crypto.ts');
    const s = st.get()!;
    const { key } = deriveSession(fromB64(s.secret), fromB64(s.appPub!));
    const env = { type: 'msg', client_id: s.clientId, ...seal(key, s.clientId!, 'e2a', utf8(JSON.stringify({ id: 1, ts: Date.now(), cmd: 'status' }))) };
    const sock = connect(srv.socket);
    const replies: any[] = [];
    sock.on('data', frameReader((m) => replies.push(m)));
    sock.write(encodeFrame(env));
    sock.write(encodeFrame(env));
    while (replies.length < 2) await new Promise((r) => setTimeout(r, 20));
    sock.destroy();
    const plain = replies.map((r) => JSON.parse(fromUtf8(open(key, s.clientId!, 'a2e', r.nonce, r.data))));
    assert.equal(plain[0].ok, true);
    assert.equal(plain[1].error, 'replay');
  });
});

describe('interop with a locked vault', { skip: SKIP }, () => {
  test('locked: status says so, lookup is refused, unlock is accepted', async () => {
    const home = tempVaultHome();
    seedAppKey(home, APP_SECRET);
    // create the vault and pair while unlocked, then restart locked
    let srv = await DevServer.start(home);
    const st = store({ secret: toB64(CLIENT_SECRET), pub: toB64(publicKeyOf(CLIENT_SECRET)) });
    let c = new VaultClient({ connect: () => unixSocketPort(srv.socket), store: st });
    try {
      assert.equal(await (await c.startPairing('Chrome')).done, true);
      c.close();
      await srv.stop();
      srv = await DevServer.start(home, { SANDIQ_DEV_LOCKED: '1' });
      c = new VaultClient({ connect: () => unixSocketPort(srv.socket), store: st });
      assert.deepEqual(await c.connectionState(), { state: 'locked' });
      await assert.rejects(c.request('lookup', { url: 'https://github.com/' }), (e: VaultError) => e.code === 'locked');
      const mark = srv.mark();
      const r = await c.request('unlock');
      assert.equal(r.locked, true);
      await srv.waitFor(/unlock requested/, 10_000, mark);
    } finally {
      c.close();
      await srv.stop();
      rmSync(home, { recursive: true, force: true });
    }
  });
});

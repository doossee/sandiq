// VaultClient against a small in-process fake of the app (transport and
// error handling). The real Rust app is exercised in interop.test.ts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { x25519 } from '@noble/curves/ed25519.js';
import { VaultClient, VaultError, type PortLike, type StoredState } from '../../src/lib/client.ts';
import { deriveFromShared, fromB64, fromUtf8, open, seal, toB64, utf8 } from '../../src/lib/crypto.ts';

interface FakeOptions {
  approve?: boolean;
  locked?: boolean;
  notRunning?: boolean;
  /** Called for every decrypted request; return a reply body, or undefined for none. */
  onRequest?: (req: any) => any;
  silent?: boolean;
}

class FakeApp {
  secret = x25519.utils.randomSecretKey();
  pub = x25519.getPublicKey(this.secret);
  clients = new Map<string, Uint8Array>();
  requests: any[] = [];
  frames: any[] = [];
  opts: FakeOptions;
  connections = 0;
  constructor(opts: FakeOptions = {}) {
    this.opts = opts;
  }

  keyFor(clientPub: Uint8Array) {
    return deriveFromShared(x25519.getSharedSecret(this.secret, clientPub), clientPub, this.pub);
  }

  handle(msg: any): any {
    this.frames.push(msg);
    if (this.opts.notRunning) return { type: 'app-not-running', message: 'Sandiq не запущен' };
    if (this.opts.silent) return undefined;
    switch (msg.type) {
      case 'hello':
        return { type: 'hello', v: 1, app_pub: toB64(this.pub) };
      case 'pair': {
        if (!this.opts.approve) return { type: 'pair-result', ok: false };
        const id = `c${this.clients.size + 1}`;
        this.clients.set(id, fromB64(msg.client_pub));
        return { type: 'pair-result', ok: true, client_id: id };
      }
      case 'msg': {
        const cp = this.clients.get(msg.client_id);
        if (!cp) return { type: 'error', error: 'not-paired' };
        const { key } = this.keyFor(cp);
        const req = JSON.parse(fromUtf8(open(key, msg.client_id, 'e2a', msg.nonce, msg.data)));
        this.requests.push(req);
        let body = this.opts.onRequest?.(req);
        if (body === undefined) {
          body = this.opts.locked && req.cmd !== 'status' ? { ok: false, error: 'locked' } : { ok: true, locked: !!this.opts.locked };
        }
        if (body === null) return undefined;
        const reply = { ...body, id: req.id };
        return { type: 'msg', client_id: msg.client_id, ...seal(key, msg.client_id, 'a2e', utf8(JSON.stringify(reply))) };
      }
      default:
        return { type: 'error', error: 'bad-request' };
    }
  }

  port(disconnectReason?: string): PortLike {
    this.connections++;
    const onMsg: Array<(m: any) => void> = [];
    const onDisc: Array<(r?: string) => void> = [];
    let closed = false;
    if (disconnectReason) {
      queueMicrotask(() => onDisc.forEach((l) => l(disconnectReason)));
    }
    return {
      postMessage: (m) => {
        if (closed) throw new Error('disconnected port');
        const copy = JSON.parse(JSON.stringify(m));
        setTimeout(() => {
          const r = this.handle(copy);
          if (r !== undefined && !closed) onMsg.forEach((l) => l(r));
        }, 1);
      },
      disconnect: () => {
        closed = true;
      },
      onMessage: { addListener: (cb) => void onMsg.push(cb) },
      onDisconnect: { addListener: (cb) => void onDisc.push(cb) },
    };
  }
}

function memoryStore(initial: StoredState | null = null) {
  let s = initial ? { ...initial } : null;
  const saves: StoredState[] = [];
  return {
    store: {
      load: async () => (s ? { ...s } : null),
      save: async (v: StoredState) => {
        s = { ...v };
        saves.push({ ...v });
      },
    },
    get: () => s,
    saves,
  };
}

async function pairedClient(app: FakeApp, opts: Partial<ConstructorParameters<typeof VaultClient>[0]> = {}) {
  const mem = memoryStore();
  const c = new VaultClient({ connect: () => app.port(), store: mem.store, ...opts });
  const h = await c.startPairing('Test');
  assert.equal(await h.done, true);
  return { c, mem };
}

test('pairing computes the code locally and stores only keys and ids', async () => {
  const app = new FakeApp({ approve: true });
  const mem = memoryStore();
  const c = new VaultClient({ connect: () => app.port(), store: mem.store });
  const h = await c.startPairing('Chrome');
  assert.match(h.code, /^\d{6}$/);
  assert.equal(c.currentPairing(), h, 'pairing in progress is visible to the popup');
  assert.equal(await h.done, true);
  const saved = mem.get()!;
  assert.deepEqual(Object.keys(saved).sort(), ['appPub', 'clientId', 'pub', 'secret']);
  assert.equal(saved.appPub, toB64(app.pub));
  assert.equal(h.code, app.keyFor(fromB64(saved.pub)).code, 'app and extension show the same code');
  const pair = app.frames.find((f) => f.type === 'pair');
  assert.equal(pair.name, 'Chrome');
  assert.equal(pair.client_pub, saved.pub);
  assert.equal(c.currentPairing(), null);
});

test('refused pairing leaves the client unpaired', async () => {
  const app = new FakeApp({ approve: false });
  const mem = memoryStore();
  const c = new VaultClient({ connect: () => app.port(), store: mem.store });
  const h = await c.startPairing('Chrome');
  assert.equal(await h.done, false);
  assert.equal(await c.isPaired(), false);
  await assert.rejects(c.request('status'), (e: VaultError) => e.code === 'not-paired');
});

test('requests carry id, ts and cmd that arguments cannot override; replies match by id', async () => {
  const app = new FakeApp({ approve: true, onRequest: (r) => ({ ok: true, echo: r.cmd }) });
  const now = 1_700_000_000_000;
  const { c } = await pairedClient(app, { now: () => now });
  const [a, b] = await Promise.all([
    c.request('lookup', { url: 'https://github.com/', id: 999, ts: 1, cmd: 'save' }),
    c.request('status'),
  ]);
  assert.equal(a.echo, 'lookup');
  assert.equal(b.echo, 'status');
  const [ra, rb] = app.requests;
  assert.equal(ra.cmd, 'lookup');
  assert.equal(ra.ts, now);
  assert.equal(ra.url, 'https://github.com/');
  assert.notEqual(ra.id, 999);
  assert.equal(rb.id, ra.id + 1);
  assert.equal(app.frames.filter((f) => f.type === 'hello').length, 1, 'one hello per connection');
});

test('app errors become VaultError codes', async () => {
  const app = new FakeApp({ approve: true });
  const { c } = await pairedClient(app);
  app.opts.locked = true;
  assert.deepEqual(await c.connectionState(), { state: 'locked' });
  await assert.rejects(c.request('lookup', { url: 'https://x/' }), (e: VaultError) => e.code === 'locked');
  app.opts.onRequest = () => ({ ok: false, error: 'url-mismatch', message: 'запись не для этого сайта' });
  await assert.rejects(c.request('fill', {}), (e: VaultError) => e.code === 'url-mismatch');
});

test('not-paired from the app forgets the pairing', async () => {
  const app = new FakeApp({ approve: true });
  const { c, mem } = await pairedClient(app);
  app.clients.clear(); // e.g. removed in the app's settings
  await assert.rejects(c.request('status'), (e: VaultError) => e.code === 'not-paired');
  assert.equal(mem.get()!.clientId, undefined);
  assert.ok(mem.get()!.secret, 'own key pair is kept');
  assert.deepEqual(await c.connectionState(), { state: 'not-paired' });
});

test('a different app key invalidates the pairing (pinned app_pub)', async () => {
  const app = new FakeApp({ approve: true });
  const mem = memoryStore();
  let current = app;
  const c = new VaultClient({ connect: () => current.port(), store: mem.store });
  assert.equal(await (await c.startPairing('x')).done, true);
  const impostor = new FakeApp({ approve: true });
  impostor.clients = app.clients; // knows the client id, but has another key
  current = impostor;
  c.close();
  await assert.rejects(c.request('status'), (e: VaultError) => e.code === 'not-paired');
  assert.equal(impostor.requests.length, 0, 'nothing is sent to an app with another key');
  assert.equal(mem.get()!.clientId, undefined);
});

test('app not running, missing host, timeout', async () => {
  const down = new FakeApp({ notRunning: true });
  const c1 = new VaultClient({ connect: () => down.port(), store: memoryStore().store });
  assert.deepEqual(await c1.connectionState(), { state: 'not-paired' }, 'no pairing: nothing is sent');
  await assert.rejects(c1.startPairing('x'), (e: VaultError) => e.code === 'app-not-running');

  const app = new FakeApp({ approve: true });
  const mem = memoryStore();
  const c2 = new VaultClient({ connect: () => app.port(), store: mem.store });
  await (await c2.startPairing('x')).done;
  app.opts.notRunning = true;
  c2.close();
  assert.deepEqual(await c2.connectionState(), { state: 'app-not-running' });

  const missing = new VaultClient({
    connect: () => app.port('Specified native messaging host not found.'),
    store: mem.store,
  });
  assert.deepEqual(await missing.connectionState(), { state: 'host-missing' });

  const silent = new FakeApp({ approve: true });
  const c3 = new VaultClient({ connect: () => silent.port(), store: mem.store, requestTimeoutMs: 50 });
  silent.opts.silent = true;
  await assert.rejects(c3.request('status'), (e: VaultError) => e.code === 'timeout');
  // a new connection is made for the next request
  const before = silent.connections;
  silent.opts.silent = false;
  await c3.request('status').catch(() => {});
  assert.equal(silent.connections, before + 1);
});

test('a reply that does not decrypt is rejected', async () => {
  const app = new FakeApp({ approve: true });
  const { c } = await pairedClient(app);
  const orig = app.handle.bind(app);
  app.handle = (m: any) => {
    const r = orig(m);
    if (r?.type === 'msg') r.data = toB64(new Uint8Array(fromB64(r.data).length));
    return r;
  };
  await assert.rejects(c.request('status'), (e: VaultError) => e.code === 'bad-reply');
});

test('the key pair is generated once and reused', async () => {
  const app = new FakeApp({ approve: true });
  const mem = memoryStore();
  const c = new VaultClient({ connect: () => app.port(), store: mem.store });
  await Promise.all([c.isPaired(), c.isPaired(), c.isPaired()]);
  assert.equal(mem.saves.length, 1);
  const c2 = new VaultClient({ connect: () => app.port(), store: mem.store });
  await c2.isPaired();
  assert.equal(mem.saves.length, 1);
});

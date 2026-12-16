// VaultClient against a small in-process fake of the app (transport and
// error handling). The real Rust app is exercised in interop.test.ts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { x25519 } from '@noble/curves/ed25519.js';
import { VaultClient, VaultError, type PortLike, type StoredState } from '../../src/lib/client.ts';
import {
  commitment,
  fromB64,
  fromUtf8,
  open,
  pairingCodeFromShared,
  seal,
  sessionKeyFromShared,
  toB64,
  utf8,
} from '../../src/lib/crypto.ts';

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
  pending = new Map<string, { commit: string; nonce: Uint8Array }>();
  codes: string[] = [];
  paired = 0;
  constructor(opts: FakeOptions = {}) {
    this.opts = opts;
  }

  keyFor(clientPub: Uint8Array) {
    return sessionKeyFromShared(x25519.getSharedSecret(this.secret, clientPub), clientPub, this.pub);
  }

  handle(msg: any): any {
    this.frames.push(msg);
    if (this.opts.notRunning) return { type: 'app-not-running', message: 'Sandiq не запущен' };
    if (this.opts.silent) return undefined;
    switch (msg.type) {
      case 'hello':
        return { type: 'hello', v: 2, app_pub: toB64(this.pub) };
      case 'pair': {
        if (this.opts.locked) return { type: 'error', error: 'locked' };
        const nonce = crypto.getRandomValues(new Uint8Array(32));
        this.pending.set(msg.client_pub, { commit: msg.commit, nonce });
        return { type: 'pair-nonce', nonce: toB64(nonce) };
      }
      case 'pair-reveal': {
        const p = this.pending.get(msg.client_pub);
        this.pending.delete(msg.client_pub);
        const cp = fromB64(msg.client_pub);
        const cn = fromB64(msg.nonce);
        if (!p || toB64(commitment(cp, cn)) !== p.commit) return { type: 'pair-result', ok: false, error: 'commitment' };
        this.codes.push(pairingCodeFromShared(x25519.getSharedSecret(this.secret, cp), cp, this.pub, cn, p.nonce));
        if (!this.opts.approve) return { type: 'pair-result', ok: false };
        const id = `c${++this.paired}`;
        this.clients.set(id, cp);
        return { type: 'pair-result', ok: true, client_id: id };
      }
      case 'msg': {
        const cp = this.clients.get(msg.client_id);
        if (!cp) return { type: 'error', error: 'not-paired' };
        const key = this.keyFor(cp);
        const req = JSON.parse(fromUtf8(open(key, msg.client_id, 'e2a', msg.nonce, msg.data)));
        this.requests.push(req);
        let body = this.opts.onRequest?.(req);
        if (body === undefined) {
          body = this.opts.locked && req.cmd !== 'status' ? { ok: false, error: 'locked' } : { ok: true, locked: !!this.opts.locked };
        }
        if (body === null) return undefined;
        const reply = { ...body, id: req.id };
        // bound to the request's nonce
        return { type: 'msg', client_id: msg.client_id, ...seal(key, msg.client_id, 'a2e', utf8(JSON.stringify(reply)), msg.nonce) };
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
  assert.deepEqual(app.codes, [h.code], 'app and extension show the same code');
  const pair = app.frames.find((f) => f.type === 'pair');
  assert.equal(pair.name, 'Chrome');
  assert.equal(pair.client_pub, saved.pub);
  assert.equal(typeof pair.commit, 'string');
  assert.equal(pair.nonce, undefined, 'the nonce is revealed only after the app answered');
  const reveal = app.frames.find((f) => f.type === 'pair-reveal');
  assert.equal(toB64(commitment(fromB64(saved.pub), fromB64(reveal.nonce))), pair.commit);
  assert.equal(c.currentPairing(), null);
});

test('pairing while the vault is locked is refused', async () => {
  const app = new FakeApp({ approve: true, locked: true });
  const c = new VaultClient({ connect: () => app.port(), store: memoryStore().store });
  await assert.rejects(c.startPairing('Chrome'), (e: VaultError) => e.code === 'locked');
  assert.equal(c.currentPairing(), null);
});

test('a recorded reply cannot answer a later request (audit M4)', async () => {
  const app = new FakeApp({ approve: true, onRequest: (r) => (r.cmd === 'fill' ? { ok: true, password: 'bank-password' } : undefined) });
  const { mem } = await pairedClient(app);
  // a relay between extension and app records the reply to a fill...
  let recorded: any = null;
  const orig = app.handle.bind(app);
  app.handle = (m: any) => {
    const r = orig(m);
    if (m.type === 'msg' && !recorded) recorded = r;
    else if (m.type === 'msg' && recorded) return recorded;
    return r;
  };
  const first = new VaultClient({ connect: () => app.port(), store: mem.store });
  assert.equal((await first.request('fill', { url: 'https://bank.example/' })).password, 'bank-password');
  first.close();
  // ...and after a worker restart (request ids start at 1 again) replays it
  const second = new VaultClient({ connect: () => app.port(), store: mem.store });
  await assert.rejects(second.request('fill', { url: 'https://forum.example/' }), (e: VaultError) => e.code === 'bad-reply');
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

test('not-paired from the app is reported; an unauthenticated answer deletes nothing', async () => {
  const app = new FakeApp({ approve: true });
  const { c, mem } = await pairedClient(app);
  const before = mem.get()!.clientId;
  app.clients.clear(); // e.g. removed in the app's settings
  await assert.rejects(c.request('status'), (e: VaultError) => e.code === 'not-paired');
  assert.equal(mem.get()!.clientId, before, 'the stored pairing stays until a new one replaces it');
  assert.deepEqual(await c.connectionState(), { state: 'not-paired' });
  // pairing again replaces it
  assert.equal(await (await c.startPairing('again')).done, true);
  assert.notEqual(mem.get()!.clientId, before);
  assert.deepEqual(await c.connectionState(), { state: 'unlocked' });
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
  assert.equal(mem.get()!.appPub, toB64(app.pub), 'the pinned key is not replaced by an unauthenticated hello');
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

  // a registration that does not list this copy, and one whose program is gone
  const foreign = new VaultClient({
    connect: () => app.port('Access to the specified native messaging host is forbidden.'),
    store: mem.store,
  });
  assert.deepEqual(await foreign.connectionState(), { state: 'host-forbidden' });
  const moved = new VaultClient({
    connect: () => app.port('Failed to start native messaging host.'),
    store: mem.store,
  });
  assert.deepEqual(await moved.connectionState(), { state: 'host-failed' });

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

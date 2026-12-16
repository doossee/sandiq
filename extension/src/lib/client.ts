// The extension side of the Sandiq protocol (docs/browser-protocol.md):
// hello, pairing, encrypted requests over one Native Messaging port.
// Transport-agnostic so the same code runs against the real app in tests.
import {
  commitment,
  fromB64,
  fromUtf8,
  generateKeyPair,
  key32FromB64,
  open,
  pairingCode,
  randomNonce32,
  seal,
  sessionKey,
  toB64,
  utf8,
} from './crypto.ts';

export const PROTOCOL_VERSION = 2;
export const REQUEST_TIMEOUT_MS = 15_000;
export const PAIR_TIMEOUT_MS = 180_000;

/** Error codes from the app plus transport states. */
export type ErrorCode =
  | 'app-not-running'
  | 'host-missing'
  | 'host-forbidden'
  | 'host-failed'
  | 'not-paired'
  | 'pairing'
  | 'locked'
  | 'disconnected'
  | 'timeout'
  | 'bad-reply'
  | 'not-found'
  | 'url-mismatch'
  | 'frame-not-allowed'
  | 'insecure-needs-confirmation'
  | 'bad-request'
  | 'expired'
  | 'replay'
  | 'internal'
  | (string & {});

export class VaultError extends Error {
  readonly code: ErrorCode;
  constructor(code: ErrorCode, message?: string) {
    super(message || code);
    this.code = code;
    this.name = 'VaultError';
  }
}

/** What the client needs from chrome.runtime.Port (or a socket in tests). */
export interface PortLike {
  postMessage(msg: unknown): void;
  disconnect(): void;
  onMessage: { addListener(cb: (msg: any) => void): void };
  /** `reason` is chrome.runtime.lastError?.message at disconnect time. */
  onDisconnect: { addListener(cb: (reason?: string) => void): void };
}

/**
 * Persistent extension state. Only keys and IDs, never usernames or passwords.
 * `appPub` pins the app key seen at pairing time.
 */
export interface StoredState {
  secret: string;
  pub: string;
  clientId?: string;
  appPub?: string;
}

export interface StateStore {
  load(): Promise<StoredState | null>;
  save(state: StoredState): Promise<void>;
}

export interface ClientOptions {
  connect: () => PortLike;
  store: StateStore;
  now?: () => number;
  requestTimeoutMs?: number;
  pairTimeoutMs?: number;
}

interface Inflight {
  id?: number;
  /** Nonce of an encrypted request: its reply is bound to it. */
  nonce?: string;
  resolve: (v: any) => void;
  reject: (e: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

export type ConnectionState =
  | { state: 'unlocked' }
  | { state: 'locked' }
  | { state: 'not-paired' }
  | { state: 'pairing'; code: string }
  | { state: 'app-not-running' }
  | { state: 'host-missing' }
  | { state: 'host-forbidden' }
  | { state: 'host-failed' }
  | { state: 'error'; code: ErrorCode; message?: string };

export interface PairingHandle {
  code: string;
  done: Promise<boolean>;
}

export class VaultClient {
  private readonly opts: Required<ClientOptions>;
  private port: PortLike | null = null;
  private inflight: Inflight[] = [];
  private nextId = 1;
  private statePromise: Promise<StoredState> | null = null;
  private session: { clientId: string; key: Uint8Array } | null = null;
  private hello: Promise<Uint8Array> | null = null;
  private pairing: PairingHandle | null = null;

  constructor(opts: ClientOptions) {
    this.opts = {
      now: Date.now,
      requestTimeoutMs: REQUEST_TIMEOUT_MS,
      pairTimeoutMs: PAIR_TIMEOUT_MS,
      ...opts,
    };
  }

  // ---- persistent keys ----

  private state(): Promise<StoredState> {
    if (!this.statePromise) {
      this.statePromise = (async () => {
        const s = await this.opts.store.load();
        if (s && s.secret && s.pub) return s;
        const kp = generateKeyPair();
        const fresh: StoredState = { secret: toB64(kp.secret), pub: toB64(kp.pub) };
        await this.opts.store.save(fresh);
        return fresh;
      })();
      this.statePromise.catch(() => {
        this.statePromise = null;
      });
    }
    return this.statePromise;
  }

  async isPaired(): Promise<boolean> {
    return Boolean((await this.state()).clientId);
  }

  // ---- transport ----

  private ensurePort(): PortLike {
    if (this.port) return this.port;
    const port = this.opts.connect();
    this.port = port;
    this.hello = null;
    port.onMessage.addListener((msg) => {
      if (this.port === port) this.dispatch(msg);
    });
    port.onDisconnect.addListener((reason) => {
      if (this.port === port) this.dropConnection(reason);
    });
    return port;
  }

  /** Closes the connection and fails everything in flight. */
  private dropConnection(reason?: string): void {
    const port = this.port;
    this.port = null;
    this.hello = null;
    try {
      port?.disconnect();
    } catch {
      /* already gone */
    }
    this.failAll(new VaultError(portFailure(reason), reason));
  }

  private failAll(err: Error): void {
    const all = this.inflight;
    this.inflight = [];
    for (const f of all) {
      clearTimeout(f.timer);
      f.reject(err);
    }
  }

  private settle(f: Inflight, value: any): void {
    clearTimeout(f.timer);
    f.resolve(value);
  }

  /**
   * The app answers frames strictly in order on a connection, so plain replies
   * (hello, pair-result, error) belong to the oldest request in flight.
   * An encrypted reply is bound to its request's nonce: it opens only for
   * that request, so a recorded reply cannot answer a later one.
   */
  private dispatch(msg: any): void {
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'msg') {
      const session = this.session;
      for (const f of this.inflight) {
        if (f.nonce === undefined || !session) continue;
        let reply: any;
        try {
          const plain = open(session.key, session.clientId, 'a2e', String(msg.nonce), String(msg.data), f.nonce);
          reply = JSON.parse(fromUtf8(plain));
          plain.fill(0);
        } catch {
          continue;
        }
        if (reply?.id !== f.id) continue;
        this.inflight.splice(this.inflight.indexOf(f), 1);
        this.settle(f, reply);
        return;
      }
      // nothing it answers: the stream is out of step
      const head = this.inflight.find((f) => f.nonce !== undefined);
      if (head) {
        this.inflight.splice(this.inflight.indexOf(head), 1);
        clearTimeout(head.timer);
        head.reject(new VaultError('bad-reply', 'не удалось расшифровать ответ'));
      }
    } else if (msg.type === 'app-not-running') {
      // the host exits after this answer; do not send anything more on this port
      const port = this.port;
      this.port = null;
      this.hello = null;
      try {
        port?.disconnect();
      } catch {
        /* already gone */
      }
      this.failAll(new VaultError('app-not-running', typeof msg.message === 'string' ? msg.message : undefined));
    } else {
      const f = this.inflight.shift();
      if (f) this.settle(f, msg);
    }
  }

  private send(msg: object, timeoutMs: number, id?: number, nonce?: string): Promise<any> {
    return new Promise((resolve, reject) => {
      let port: PortLike;
      try {
        port = this.ensurePort();
      } catch (e) {
        reject(new VaultError('host-missing', String(e)));
        return;
      }
      const f: Inflight = {
        id,
        nonce,
        resolve,
        reject,
        timer: setTimeout(() => {
          const i = this.inflight.indexOf(f);
          if (i >= 0) this.inflight.splice(i, 1);
          reject(new VaultError('timeout', 'Sandiq не ответил'));
          // the stream is out of step now; start over on the next request
          this.dropConnection('timeout');
        }, timeoutMs),
      };
      this.inflight.push(f);
      try {
        port.postMessage(msg);
      } catch (e) {
        this.dropConnection(String(e));
      }
    });
  }

  /** The app's public key for the current connection (one hello per connection). */
  private appPub(): Promise<Uint8Array> {
    this.ensurePort();
    if (!this.hello) {
      const p = this.send({ type: 'hello', v: PROTOCOL_VERSION }, this.opts.requestTimeoutMs).then((r) => {
        if (r?.type !== 'hello' || typeof r.app_pub !== 'string') {
          throw new VaultError('bad-reply', 'неожиданный ответ на hello');
        }
        if (r.v !== PROTOCOL_VERSION) throw new VaultError('bad-reply', `версия протокола ${r.v}`);
        return key32FromB64(r.app_pub);
      });
      p.catch(() => {
        if (this.hello === p) this.hello = null;
      });
      this.hello = p;
    }
    return this.hello;
  }

  // ---- pairing ----

  /** The pairing in progress, if any (its code is shown until the app answers). */
  currentPairing(): PairingHandle | null {
    return this.pairing;
  }

  /**
   * Pairing (docs/browser-protocol.md): commit to a random nonce, get the
   * app's nonce, compute the 6-digit code, then reveal the nonce. `done`
   * resolves when the user confirms (true) or refuses (false) in the app.
   */
  async startPairing(name: string): Promise<PairingHandle> {
    if (this.pairing) return this.pairing;
    const st = await this.state();
    const appPub = await this.appPub();
    const nonce = randomNonce32();
    const commit = commitment(fromB64(st.pub), nonce);
    const r1 = await this.send(
      { type: 'pair', client_pub: st.pub, commit: toB64(commit), name },
      this.opts.requestTimeoutMs,
    );
    if (r1?.type === 'error') throw new VaultError(r1.error || 'bad-request');
    if (r1?.type !== 'pair-nonce' || typeof r1.nonce !== 'string') {
      throw new VaultError('bad-reply', 'неожиданный ответ на pair');
    }
    const appNonce = fromB64(r1.nonce);
    if (appNonce.length !== 32) throw new VaultError('bad-reply', 'nonce');
    const code = pairingCode(fromB64(st.secret), appPub, nonce, appNonce);
    const reveal = { type: 'pair-reveal', client_pub: st.pub, nonce: toB64(nonce) };
    const done = this.send(reveal, this.opts.pairTimeoutMs).then(async (r) => {
      if (r?.type === 'pair-result' && r.ok === true && typeof r.client_id === 'string' && r.client_id) {
        st.clientId = r.client_id;
        st.appPub = toB64(appPub);
        this.session = null;
        await this.opts.store.save(st);
        return true;
      }
      if (r?.type === 'pair-result') return false;
      throw new VaultError('bad-reply', 'неожиданный ответ на pair');
    });
    const handle: PairingHandle = {
      code,
      done: done.finally(() => {
        if (this.pairing === handle) this.pairing = null;
      }),
    };
    this.pairing = handle;
    handle.done.catch(() => {});
    return handle;
  }

  // ---- encrypted requests ----

  /** Sends one command; resolves with the decrypted reply (`ok: true`) or throws VaultError. */
  async request(cmd: string, args: Record<string, unknown> = {}, timeoutMs?: number): Promise<any> {
    if (this.pairing) throw new VaultError('pairing');
    const st = await this.state();
    if (!st.clientId) throw new VaultError('not-paired');
    const appPub = await this.appPub();
    if (st.appPub && st.appPub !== toB64(appPub)) {
      // A different app key: this pairing does not work with it. The stored
      // pairing is kept (an unauthenticated answer must not delete it); a new
      // pairing replaces it.
      throw new VaultError('not-paired', 'ключ приложения изменился');
    }
    if (!this.session || this.session.clientId !== st.clientId) {
      this.session = { clientId: st.clientId, key: sessionKey(fromB64(st.secret), appPub) };
    }
    const id = this.nextId++;
    const body = { ...args, id, ts: this.opts.now(), cmd };
    const { nonce, data } = seal(this.session.key, this.session.clientId, 'e2a', utf8(JSON.stringify(body)));
    const reply = await this.send(
      { type: 'msg', client_id: this.session.clientId, nonce, data },
      timeoutMs ?? this.opts.requestTimeoutMs,
      id,
      nonce,
    );
    if (reply?.type === 'error') {
      // plain (unauthenticated) answers only report; they change nothing stored
      throw new VaultError(reply.error || 'bad-request');
    }
    if (reply?.ok !== true) {
      throw new VaultError(reply?.error || 'bad-reply', reply?.message);
    }
    return reply;
  }

  /** Overall state for the popup and menus. Never throws. */
  async connectionState(): Promise<ConnectionState> {
    if (this.pairing) return { state: 'pairing', code: this.pairing.code };
    try {
      const r = await this.request('status');
      return { state: r.locked ? 'locked' : 'unlocked' };
    } catch (e) {
      return stateFromError(e);
    }
  }

  /** Closes the native port (tests, shutdown). */
  close(): void {
    this.dropConnection('closed');
  }
}

/**
 * What Chrome's reason for closing the port means (chrome.runtime.lastError):
 * no registration of the host ("…host not found"), a registration that does not
 * list this extension's ID ("Access to … is forbidden"), or a registration whose
 * program cannot be started — the app was moved or removed ("Failed to start …").
 * Anything else, such as the app quitting, is a broken connection.
 */
export function portFailure(reason?: string): ErrorCode {
  const r = reason ?? '';
  if (/forbidden/i.test(r)) return 'host-forbidden';
  if (/not found/i.test(r)) return 'host-missing';
  if (/failed to start/i.test(r)) return 'host-failed';
  return 'disconnected';
}

export function stateFromError(e: unknown): ConnectionState {
  const code: ErrorCode = e instanceof VaultError ? e.code : 'internal';
  switch (code) {
    case 'app-not-running':
    case 'host-missing':
    case 'host-forbidden':
    case 'host-failed':
    case 'not-paired':
    case 'locked':
      return { state: code as 'app-not-running' | 'host-missing' | 'host-forbidden' | 'host-failed' | 'not-paired' | 'locked' };
    default:
      return { state: 'error', code, message: e instanceof Error ? e.message : String(e) };
  }
}

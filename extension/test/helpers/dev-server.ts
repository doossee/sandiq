// Starts crates/sandiq-bridge's dev app (sandiq-bridge-dev) for tests.
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
export const BIN_DIR = path.join(REPO_ROOT, 'target', 'debug');
export const DEV_SERVER = path.join(BIN_DIR, 'sandiq-bridge-dev');
export const NATIVE_HOST = path.join(BIN_DIR, 'sandiq-native-host');

export function binariesBuilt(): boolean {
  return existsSync(DEV_SERVER) && existsSync(NATIVE_HOST);
}

export function tempVaultHome(prefix = 'sandiq-ext-'): string {
  return mkdtempSync(path.join(os.tmpdir(), prefix));
}

/** Pre-seeds the app's X25519 secret so the app key (and pairing code) is deterministic. */
export function seedAppKey(vaultHome: string, secret: Uint8Array): void {
  const dir = path.join(vaultHome, 'browser');
  mkdirSync(dir, { recursive: true });
  writeFileSync(path.join(dir, 'app_key'), secret, { mode: 0o600 });
}

export class DevServer {
  readonly proc: ChildProcess;
  readonly vaultHome: string;
  socket = '';
  /** stdout and stderr, interleaved in arrival order. */
  private log = '';
  private waiters: Array<{ re: RegExp; resolve: (m: RegExpMatchArray) => void; from: number }> = [];

  private constructor(vaultHome: string, env: NodeJS.ProcessEnv) {
    this.vaultHome = vaultHome;
    this.proc = spawn(DEV_SERVER, [], {
      env: { ...process.env, ...env, SANDIQ_HOME: vaultHome },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    const onData = (d: string) => {
      this.log += d;
      this.check();
    };
    this.proc.stdout!.setEncoding('utf8').on('data', onData);
    this.proc.stderr!.setEncoding('utf8').on('data', onData);
  }

  static async start(vaultHome: string, env: NodeJS.ProcessEnv = {}): Promise<DevServer> {
    const s = new DevServer(vaultHome, env);
    const m = await s.waitFor(/^READY (.+)$/m, 60_000, 0);
    s.socket = m[1]!.trim();
    return s;
  }

  get output(): string {
    return this.log;
  }

  /** Current output length: pass it to waitFor to match only newer lines. */
  mark(): number {
    return this.log.length;
  }

  private check(): void {
    for (const w of [...this.waiters]) {
      const m = this.log.slice(w.from).match(w.re);
      if (m) {
        this.waiters.splice(this.waiters.indexOf(w), 1);
        w.resolve(m);
      }
    }
  }

  waitFor(re: RegExp, timeoutMs = 15_000, from = 0): Promise<RegExpMatchArray> {
    const m = this.log.slice(from).match(re);
    if (m) return Promise.resolve(m);
    return new Promise((resolve, reject) => {
      const w = { re, resolve, from };
      this.waiters.push(w);
      setTimeout(() => {
        const i = this.waiters.indexOf(w);
        if (i >= 0) {
          this.waiters.splice(i, 1);
          reject(new Error(`timeout waiting for ${re} in dev server output:\n${this.log}`));
        }
      }, timeoutMs).unref();
    });
  }

  async stop(): Promise<void> {
    if (this.proc.exitCode !== null || this.proc.signalCode !== null) return;
    await new Promise<void>((resolve) => {
      this.proc.once('exit', () => resolve());
      this.proc.kill('SIGTERM');
    });
  }
}

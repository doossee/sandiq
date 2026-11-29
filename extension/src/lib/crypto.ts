// Keys, pairing code and message encryption — docs/browser-protocol.md.
// Must match crates/sandiq-bridge/src/crypto.rs byte for byte.
import { x25519 } from '@noble/curves/ed25519.js';
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import { hkdf } from '@noble/hashes/hkdf.js';
import { sha256 } from '@noble/hashes/sha2.js';
import { randomBytes } from '@noble/hashes/utils.js';

export const KEY_INFO = 'sandiq-browser-v1 key';
export const SAS_INFO = 'sandiq-browser-v1 sas';
export const AAD_PREFIX = 'sandiq-browser-v1';

export type Direction = 'e2a' | 'a2e';

export interface KeyPair {
  secret: Uint8Array;
  pub: Uint8Array;
}

const enc = new TextEncoder();
const dec = new TextDecoder('utf-8', { fatal: true });

export function utf8(s: string): Uint8Array {
  return enc.encode(s);
}

export function fromUtf8(b: Uint8Array): string {
  return dec.decode(b);
}

export function toB64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(s);
}

export function fromB64(b64: string): Uint8Array {
  const s = atob(b64.trim());
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

export function key32FromB64(b64: string): Uint8Array {
  const k = fromB64(b64);
  if (k.length !== 32) throw new Error('key length');
  return k;
}

export function generateKeyPair(): KeyPair {
  const secret = x25519.utils.randomSecretKey();
  return { secret, pub: x25519.getPublicKey(secret) };
}

export function publicKeyOf(secret: Uint8Array): Uint8Array {
  return x25519.getPublicKey(secret);
}

/** Session key and 6-digit pairing code from an already computed X25519 secret. */
export function deriveFromShared(
  shared: Uint8Array,
  clientPub: Uint8Array,
  appPub: Uint8Array,
): { key: Uint8Array; code: string } {
  const salt = new Uint8Array(64);
  salt.set(clientPub, 0);
  salt.set(appPub, 32);
  const key = hkdf(sha256, shared, salt, utf8(KEY_INFO), 32);
  const sas = hkdf(sha256, shared, salt, utf8(SAS_INFO), 4);
  const n = new DataView(sas.buffer, sas.byteOffset, 4).getUint32(0, false);
  const code = String(n % 1_000_000).padStart(6, '0');
  return { key, code };
}

/**
 * Session key and pairing code for the extension side. Throws on a low-order
 * (non-contributory) app key, like the app does on its side.
 */
export function deriveSession(
  clientSecret: Uint8Array,
  appPub: Uint8Array,
): { key: Uint8Array; code: string } {
  const clientPub = x25519.getPublicKey(clientSecret);
  const shared = x25519.getSharedSecret(clientSecret, appPub);
  if (shared.every((b) => b === 0)) throw new Error('weak public key');
  const out = deriveFromShared(shared, clientPub, appPub);
  shared.fill(0);
  return out;
}

export function aad(clientId: string, direction: Direction): Uint8Array {
  return utf8(`${AAD_PREFIX}|${clientId}|${direction}`);
}

/** Encrypts `plaintext`; returns nonce and ciphertext in base64. */
export function seal(
  key: Uint8Array,
  clientId: string,
  direction: Direction,
  plaintext: Uint8Array,
  nonce: Uint8Array = randomBytes(24),
): { nonce: string; data: string } {
  if (nonce.length !== 24) throw new Error('nonce length');
  const ct = xchacha20poly1305(key, nonce, aad(clientId, direction)).encrypt(plaintext);
  return { nonce: toB64(nonce), data: toB64(ct) };
}

/** Decrypts and authenticates; throws on any mismatch. */
export function open(
  key: Uint8Array,
  clientId: string,
  direction: Direction,
  nonceB64: string,
  dataB64: string,
): Uint8Array {
  const nonce = fromB64(nonceB64);
  if (nonce.length !== 24) throw new Error('nonce length');
  return xchacha20poly1305(key, nonce, aad(clientId, direction)).decrypt(fromB64(dataB64));
}

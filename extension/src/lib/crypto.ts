// Keys, pairing code and message encryption — docs/browser-protocol.md.
// Must match crates/sandiq-bridge/src/crypto.rs byte for byte.
import { x25519 } from '@noble/curves/ed25519.js';
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import { hkdf } from '@noble/hashes/hkdf.js';
import { sha256 } from '@noble/hashes/sha2.js';
import { randomBytes } from '@noble/hashes/utils.js';

export const KEY_INFO = 'sandiq-browser-v2 key';
export const SAS_INFO = 'sandiq-browser-v2 sas';
export const COMMIT_INFO = 'sandiq-browser-v2 commit';
export const AAD_PREFIX = 'sandiq-browser-v2';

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

function saltOf(clientPub: Uint8Array, appPub: Uint8Array): Uint8Array {
  const salt = new Uint8Array(64);
  salt.set(clientPub, 0);
  salt.set(appPub, 32);
  return salt;
}

/** Session key from an already computed X25519 secret. */
export function sessionKeyFromShared(shared: Uint8Array, clientPub: Uint8Array, appPub: Uint8Array): Uint8Array {
  return hkdf(sha256, shared, saltOf(clientPub, appPub), utf8(KEY_INFO), 32);
}

/**
 * The 6-digit pairing code. It depends on both keys and both pairing nonces;
 * the extension commits to its nonce before it sees the app's one.
 */
export function pairingCodeFromShared(
  shared: Uint8Array,
  clientPub: Uint8Array,
  appPub: Uint8Array,
  clientNonce: Uint8Array,
  appNonce: Uint8Array,
): string {
  if (clientNonce.length !== 32 || appNonce.length !== 32) throw new Error('nonce length');
  const label = utf8(SAS_INFO);
  const info = new Uint8Array(label.length + 64);
  info.set(label, 0);
  info.set(clientNonce, label.length);
  info.set(appNonce, label.length + 32);
  const sas = hkdf(sha256, shared, saltOf(clientPub, appPub), info, 4);
  const n = new DataView(sas.buffer, sas.byteOffset, 4).getUint32(0, false);
  return String(n % 1_000_000).padStart(6, '0');
}

/** X25519 with the extension's secret; throws on a low-order (non-contributory) app key. */
function sharedWith(clientSecret: Uint8Array, appPub: Uint8Array): Uint8Array {
  const shared = x25519.getSharedSecret(clientSecret, appPub);
  if (shared.every((b) => b === 0)) throw new Error('weak public key');
  return shared;
}

/** Session key for the extension side. */
export function sessionKey(clientSecret: Uint8Array, appPub: Uint8Array): Uint8Array {
  const shared = sharedWith(clientSecret, appPub);
  const key = sessionKeyFromShared(shared, x25519.getPublicKey(clientSecret), appPub);
  shared.fill(0);
  return key;
}

/** Pairing code for the extension side. */
export function pairingCode(
  clientSecret: Uint8Array,
  appPub: Uint8Array,
  clientNonce: Uint8Array,
  appNonce: Uint8Array,
): string {
  const shared = sharedWith(clientSecret, appPub);
  const code = pairingCodeFromShared(shared, x25519.getPublicKey(clientSecret), appPub, clientNonce, appNonce);
  shared.fill(0);
  return code;
}

/** Commitment to the pairing nonce: SHA-256(label ‖ client_pub ‖ nonce). */
export function commitment(clientPub: Uint8Array, clientNonce: Uint8Array): Uint8Array {
  const label = utf8(COMMIT_INFO);
  const buf = new Uint8Array(label.length + 64);
  buf.set(label, 0);
  buf.set(clientPub, label.length);
  buf.set(clientNonce, label.length + 32);
  return sha256(buf);
}

export function randomNonce32(): Uint8Array {
  return randomBytes(32);
}

/**
 * Associated data. `bind` ties a reply to its request: the request's nonce
 * for app→extension messages, empty for requests.
 */
export function aad(clientId: string, direction: Direction, bind = ''): Uint8Array {
  return utf8(`${AAD_PREFIX}|${clientId}|${direction}|${bind}`);
}

/** Encrypts `plaintext`; returns nonce and ciphertext in base64. */
export function seal(
  key: Uint8Array,
  clientId: string,
  direction: Direction,
  plaintext: Uint8Array,
  bind = '',
  nonce: Uint8Array = randomBytes(24),
): { nonce: string; data: string } {
  if (nonce.length !== 24) throw new Error('nonce length');
  const ct = xchacha20poly1305(key, nonce, aad(clientId, direction, bind)).encrypt(plaintext);
  return { nonce: toB64(nonce), data: toB64(ct) };
}

/** Decrypts and authenticates; throws on any mismatch. */
export function open(
  key: Uint8Array,
  clientId: string,
  direction: Direction,
  nonceB64: string,
  dataB64: string,
  bind = '',
): Uint8Array {
  const nonce = fromB64(nonceB64);
  if (nonce.length !== 24) throw new Error('nonce length');
  return xchacha20poly1305(key, nonce, aad(clientId, direction, bind)).decrypt(fromB64(dataB64));
}

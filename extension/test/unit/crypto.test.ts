import { test } from 'node:test';
import assert from 'node:assert/strict';
import { x25519 } from '@noble/curves/ed25519.js';
import { hkdf } from '@noble/hashes/hkdf.js';
import { sha256 } from '@noble/hashes/sha2.js';
import { xchacha20poly1305 } from '@noble/ciphers/chacha.js';
import {
  aad,
  commitment,
  fromB64,
  fromUtf8,
  generateKeyPair,
  open,
  pairingCode,
  pairingCodeFromShared,
  publicKeyOf,
  seal,
  sessionKey,
  sessionKeyFromShared,
  toB64,
  utf8,
} from '../../src/lib/crypto.ts';

const hex = (s: string) => Uint8Array.from(Buffer.from(s.replace(/\s+/g, ''), 'hex'));
const toHex = (b: Uint8Array) => Buffer.from(b).toString('hex');

// Fixed keys and values produced by the Rust side (crates/sandiq-bridge,
// crypto::tests::known_answers): app secret = bytes 1..=32, client secret =
// 0x80..=0x9f, client pairing nonce = 0x11 × 32, app pairing nonce = 0x22 × 32.
// RUST_REPLY is a reply sealed by the app to a request with nonce REQUEST_NONCE.
const APP_SECRET = Uint8Array.from({ length: 32 }, (_, i) => i + 1);
const CLIENT_SECRET = Uint8Array.from({ length: 32 }, (_, i) => 0x80 + i);
const APP_PUB = 'B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9/AsrhtHHw=';
const CLIENT_PUB = 'ST6C/HRGSlkmiBdiPSBTxeuOLMSpiLT+4XnsawENUx0=';
const CLIENT_NONCE = new Uint8Array(32).fill(0x11);
const APP_NONCE = new Uint8Array(32).fill(0x22);
const RUST_COMMIT = 'gWfmJmneErMlHzZToIVW+1Xb5IgTpOSQD9goRxKkr7s=';
const RUST_CODE = '741980';
const RUST_KEY = 'U1sbTvk/zEA/7Z4Od/TfrC/e74TM6l4zXjgsxjoqSb4=';
const REQUEST_NONCE = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYX';
const RUST_REPLY = {
  client_id: 'b3dc9776c50221e86e5737e1',
  nonce: 'I8gfR/+aAsmsE5eZEawPshJT+ZdCMENA',
  data: 'w2WWVL1iMHZNf3J0TWKGXwl91vK+PO3KvlQoPqIYeIF2B/g8UDjEx1yhWIvyGL8XRQ==',
  plaintext: { id: 7, locked: false, ok: true },
};

test('X25519 matches RFC 7748 section 6.1', () => {
  const aliceSk = hex('77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a');
  const bobSk = hex('5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb');
  assert.equal(toHex(publicKeyOf(aliceSk)), '8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a');
  assert.equal(toHex(publicKeyOf(bobSk)), 'de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f');
  const shared = x25519.getSharedSecret(aliceSk, publicKeyOf(bobSk));
  assert.equal(toHex(shared), '4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742');
});

test('HKDF-SHA256 matches RFC 5869 test case 1', () => {
  const okm = hkdf(sha256, hex('0b'.repeat(22)), hex('000102030405060708090a0b0c'), hex('f0f1f2f3f4f5f6f7f8f9'), 42);
  assert.equal(
    toHex(okm),
    '3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865',
  );
});

test('XChaCha20-Poly1305 matches draft-irtf-cfrg-xchacha A.3.1', () => {
  const key = hex('808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f');
  const nonce = hex('404142434445464748494a4b4c4d4e4f5051525354555657');
  const ad = hex('50515253c0c1c2c3c4c5c6c7');
  const pt = utf8(
    "Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.",
  );
  const ct = xchacha20poly1305(key, nonce, ad).encrypt(pt);
  assert.equal(
    toHex(ct),
    'bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb731c7f1b0b4aa6440bf3a82f4eda7e39' +
      'ae64c6708c54c216cb96b72e1213b4522f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff9' +
      '21f9664c97637da9768812f615c68b13b52e' +
      'c0875924c1c7987947deafd8780acf49',
  );
});

test('fixed keys give the public keys, commitment, code and key the app computed', () => {
  assert.equal(toB64(publicKeyOf(APP_SECRET)), APP_PUB);
  assert.equal(toB64(publicKeyOf(CLIENT_SECRET)), CLIENT_PUB);
  assert.equal(toB64(commitment(fromB64(CLIENT_PUB), CLIENT_NONCE)), RUST_COMMIT);
  assert.equal(pairingCode(CLIENT_SECRET, fromB64(APP_PUB), CLIENT_NONCE, APP_NONCE), RUST_CODE);
  assert.equal(toB64(sessionKey(CLIENT_SECRET, fromB64(APP_PUB))), RUST_KEY);
  // both sides of the exchange derive the same key and code (salt is client_pub ‖ app_pub on both)
  const appShared = x25519.getSharedSecret(APP_SECRET, fromB64(CLIENT_PUB));
  assert.equal(pairingCodeFromShared(appShared, fromB64(CLIENT_PUB), fromB64(APP_PUB), CLIENT_NONCE, APP_NONCE), RUST_CODE);
  assert.equal(toB64(sessionKeyFromShared(appShared, fromB64(CLIENT_PUB), fromB64(APP_PUB))), RUST_KEY);
});

test('a reply sealed by the Rust app opens only for its request', () => {
  const key = sessionKey(CLIENT_SECRET, fromB64(APP_PUB));
  const plain = open(key, RUST_REPLY.client_id, 'a2e', RUST_REPLY.nonce, RUST_REPLY.data, REQUEST_NONCE);
  assert.deepEqual(JSON.parse(fromUtf8(plain)), RUST_REPLY.plaintext);
  // bound to the request it answers
  assert.throws(() => open(key, RUST_REPLY.client_id, 'a2e', RUST_REPLY.nonce, RUST_REPLY.data));
  // the direction is bound: the same bytes are not a valid request
  assert.throws(() => open(key, RUST_REPLY.client_id, 'e2a', RUST_REPLY.nonce, RUST_REPLY.data, REQUEST_NONCE));
  // and so is the client id
  assert.throws(() => open(key, 'someone-else', 'a2e', RUST_REPLY.nonce, RUST_REPLY.data, REQUEST_NONCE));
});

test('code and key derivation follow the spec formula', () => {
  for (let i = 0; i < 50; i++) {
    const a = generateKeyPair();
    const b = generateKeyPair();
    const cn = crypto.getRandomValues(new Uint8Array(32));
    const an = crypto.getRandomValues(new Uint8Array(32));
    const shared = x25519.getSharedSecret(a.secret, b.pub);
    const salt = new Uint8Array([...a.pub, ...b.pub]);
    const sas = hkdf(sha256, shared, salt, new Uint8Array([...utf8('sandiq-browser-v2 sas'), ...cn, ...an]), 4);
    const n = ((sas[0]! << 24) >>> 0) + (sas[1]! << 16) + (sas[2]! << 8) + sas[3]!;
    const code = pairingCode(a.secret, b.pub, cn, an);
    assert.match(code, /^\d{6}$/);
    assert.equal(Number(code), n % 1_000_000);
    assert.equal(toHex(sessionKey(a.secret, b.pub)), toHex(hkdf(sha256, shared, salt, utf8('sandiq-browser-v2 key'), 32)));
    assert.equal(toHex(commitment(a.pub, cn)), toHex(sha256(new Uint8Array([...utf8('sandiq-browser-v2 commit'), ...a.pub, ...cn]))));
  }
});

test('seal/open round trip; tampering, wrong key, wrong AAD fail', () => {
  const key = hex('11'.repeat(32));
  const msg = utf8(JSON.stringify({ id: 1, ts: 1, cmd: 'status', note: 'пароль' }));
  const { nonce, data } = seal(key, 'abc', 'e2a', msg);
  assert.equal(fromB64(nonce).length, 24);
  assert.equal(fromUtf8(open(key, 'abc', 'e2a', nonce, data)), fromUtf8(msg));
  const bad = fromB64(data);
  bad[0]! ^= 1;
  assert.throws(() => open(key, 'abc', 'e2a', nonce, toB64(bad)));
  assert.throws(() => open(hex('12'.repeat(32)), 'abc', 'e2a', nonce, data));
  assert.throws(() => open(key, 'abc', 'a2e', nonce, data));
  assert.equal(fromUtf8(aad('abc', 'e2a')), 'sandiq-browser-v2|abc|e2a|');
  assert.equal(fromUtf8(aad('abc', 'a2e', 'Tm9uY2U=')), 'sandiq-browser-v2|abc|a2e|Tm9uY2U=');
  // fresh nonce every time
  assert.notEqual(seal(key, 'abc', 'e2a', msg).nonce, nonce);
});

test('low-order app keys are refused', () => {
  const { secret } = generateKeyPair();
  assert.throws(() => sessionKey(secret, new Uint8Array(32)));
  const one = new Uint8Array(32);
  one[0] = 1;
  assert.throws(() => sessionKey(secret, one));
  assert.throws(() => pairingCode(secret, one, new Uint8Array(32), new Uint8Array(32)));
});

test('base64 helpers agree with Buffer', () => {
  for (const len of [0, 1, 2, 3, 31, 32, 33, 100, 70000]) {
    const b = Uint8Array.from({ length: len }, (_, i) => (i * 7919) & 0xff);
    const s = toB64(b);
    assert.equal(s, Buffer.from(b).toString('base64'));
    assert.deepEqual(fromB64(s), b);
  }
});

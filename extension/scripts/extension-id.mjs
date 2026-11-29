// Chrome extension ID from the manifest "key" (base64 DER SPKI):
// the first 16 bytes of SHA-256 of the DER bytes, hex digits 0-f mapped to a-p.
import { createHash } from 'node:crypto';

export function extensionIdFromKey(keyB64) {
  const der = Buffer.from(keyB64, 'base64');
  const hex = createHash('sha256').update(der).digest('hex').slice(0, 32);
  return [...hex].map((c) => String.fromCharCode('a'.charCodeAt(0) + parseInt(c, 16))).join('');
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const { readFileSync } = await import('node:fs');
  const manifest = JSON.parse(readFileSync(new URL('../static/manifest.json', import.meta.url), 'utf8'));
  console.log(extensionIdFromKey(manifest.key));
}

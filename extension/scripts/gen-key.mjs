// Generates the RSA-2048 key that fixes the extension ID.
//
//   node scripts/gen-key.mjs <private-key-out.pem>
//
// Prints the public key for manifest "key" (base64 DER SPKI) and the resulting
// extension ID. The private key is only needed to pack a .crx yourself; it must
// never be committed (see .gitignore). Running this again changes the ID, so the
// committed manifest keeps the key once generated.
import { generateKeyPairSync } from 'node:crypto';
import { writeFileSync, existsSync } from 'node:fs';
import { extensionIdFromKey } from './extension-id.mjs';

const out = process.argv[2];
if (!out) {
  console.error('usage: node scripts/gen-key.mjs <private-key-out.pem>');
  process.exit(2);
}
if (existsSync(out)) {
  console.error(`${out} already exists, refusing to overwrite`);
  process.exit(1);
}
const { publicKey, privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
writeFileSync(out, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
const spki = publicKey.export({ type: 'spki', format: 'der' }).toString('base64');
console.log(`key: ${spki}`);
console.log(`id:  ${extensionIdFromKey(spki)}`);

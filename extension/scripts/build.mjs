// Builds the extension into dist/: bundles the TypeScript with esbuild,
// copies the static files and draws the PNG icons.
//
//   node scripts/build.mjs            production build
//   node scripts/build.mjs --watch    rebuild on change
import * as esbuild from 'esbuild';
import { cpSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { iconPng } from './icon.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dist = path.join(root, 'dist');
const watch = process.argv.includes('--watch');

rmSync(dist, { recursive: true, force: true });
mkdirSync(path.join(dist, 'icons'), { recursive: true });

for (const f of ['manifest.json', 'popup.html', 'popup.css']) {
  cpSync(path.join(root, 'static', f), path.join(dist, f));
}
for (const size of [16, 32, 48, 128]) {
  writeFileSync(path.join(dist, 'icons', `icon${size}.png`), iconPng(size));
}

const options = {
  absWorkingDir: root,
  entryPoints: {
    background: 'src/background.ts',
    content: 'src/content.ts',
    popup: 'src/popup.ts',
  },
  outdir: dist,
  bundle: true,
  format: 'iife',
  target: 'chrome116',
  platform: 'browser',
  charset: 'utf8',
  legalComments: 'inline',
  sourcemap: false,
  minify: false,
  logLevel: 'info',
};

if (watch) {
  const ctx = await esbuild.context(options);
  await ctx.watch();
} else {
  await esbuild.build(options);
}

// Draws the toolbar icon (the app's: a white keyhole on a blue rounded square) as PNG,
// so the repository needs no binary files.
import { deflateSync } from 'node:zlib';

const CRC_TABLE = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td));
  return Buffer.concat([len, td, crc]);
}

function encodePng(size, rgba) {
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0; // filter: none
    rgba.copy(raw, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

function inRoundRect(x, y, x0, y0, x1, y1, r) {
  if (x < x0 || x > x1 || y < y0 || y > y1) return false;
  const cx = Math.min(Math.max(x, x0 + r), x1 - r);
  const cy = Math.min(Math.max(y, y0 + r), y1 - r);
  return (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
}

// The app's icon (app/src-tauri/icons/app-icon.png), measured: a rounded
// square with a vertical gradient and a white keyhole. Here on the 24x24
// design grid, the square from 2 to 22.
const TOP = [32, 92, 166];
const BOTTOM = [50, 66, 130];

function inKeyhole(x, y) {
  // the round head, and the trapezoid foot widening downwards
  if ((x - 12) ** 2 + (y - 10.16) ** 2 <= 2.93 ** 2) return true;
  if (y < 12.4 || y > 16.96) return false;
  const half = 1.66 + ((y - 12.8) / (16.96 - 12.8)) * (2.33 - 1.66);
  return Math.abs(x - 12) <= half;
}

/** Colour at a point of the 24x24 design grid (same drawing as the in-page icon). */
function shade(x, y) {
  if (!inRoundRect(x, y, 2, 2, 22, 22, 4.5)) return null;
  if (inKeyhole(x, y)) return [255, 255, 255];
  const t = Math.min(Math.max((y - 2) / 20, 0), 1);
  return TOP.map((c, i) => Math.round(c + (BOTTOM[i] - c) * t));
}

/**
 * The icon as a PNG of size×size. `art` is the width of the drawing itself
 * (the rounded square); by default it fills 20 of every 24 pixels, like the
 * toolbar icon. The Chrome Web Store wants 96 of 128, the rest transparent.
 */
export function iconPng(size, art = (size * 20) / 24) {
  const ss = 4; // supersampling
  const scale = 20 / art;
  const offset = (size - art) / 2;
  const rgba = Buffer.alloc(size * size * 4);
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let sy = 0; sy < ss; sy++) {
        for (let sx = 0; sx < ss; sx++) {
          const x = 2 + (px + (sx + 0.5) / ss - offset) * scale;
          const y = 2 + (py + (sy + 0.5) / ss - offset) * scale;
          const c = shade(x, y);
          if (c) {
            r += c[0];
            g += c[1];
            b += c[2];
            a += 1;
          }
        }
      }
      const o = (py * size + px) * 4;
      if (a) {
        rgba[o] = Math.round(r / a);
        rgba[o + 1] = Math.round(g / a);
        rgba[o + 2] = Math.round(b / a);
      }
      rgba[o + 3] = Math.round((a / (ss * ss)) * 255);
    }
  }
  return encodePng(size, rgba);
}

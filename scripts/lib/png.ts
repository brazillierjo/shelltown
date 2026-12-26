// Minimal PNG encoder to view and export what the art code generates (Node 24: node script.ts).
import { writeFileSync, mkdirSync } from 'node:fs';
import { dirname } from 'node:path';
import { deflateSync } from 'node:zlib';
import { Pixels } from '../../web/src/art/pixel.ts';

const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

const crc32 = (buf: Uint8Array): number => {
  let c = 0xffffffff;
  for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};

const chunk = (type: string, data: Uint8Array): Buffer => {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, 'ascii');
  Buffer.from(data).copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
};

export const encodePng = (p: Pixels): Buffer => {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(p.width, 0);
  ihdr.writeUInt32BE(p.height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  const raw = Buffer.alloc((p.width * 4 + 1) * p.height);
  for (let y = 0; y < p.height; y++) {
    const row = y * (p.width * 4 + 1);
    raw[row] = 0;
    Buffer.from(p.data.buffer, y * p.width * 4, p.width * 4).copy(raw, row + 1);
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', new Uint8Array(0)),
  ]);
};

/** Writes a PNG, enlarged by an integer factor so it can be viewed. */
export const writePng = (path: string, p: Pixels, scale = 1): void => {
  let out = p;
  if (scale > 1) {
    out = new Pixels(p.width * scale, p.height * scale);
    for (let y = 0; y < out.height; y++)
      for (let x = 0; x < out.width; x++) out.put(x, y, p.get(Math.floor(x / scale), Math.floor(y / scale)));
  }
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, encodePng(out));
};

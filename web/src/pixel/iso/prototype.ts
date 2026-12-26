// Isometric study (issue #157): a corner of the office in 2:1 isometric pixel art, drawn by code in the master palette. A trial,
// not wired into the app: `web/iso-prototype.html` shows it. Original art: nothing is copied from the reference image.
//
// How it draws: a small software rasterizer. Every thing is a set of boxes in world units (one unit = one texel along a floor
// axis); each face is filled pixel by pixel by inverting the 2:1 projection, with a depth buffer (depth = x + y + z, the view
// ray), so no sort is needed. An outline pass inks each silhouette where it stands over something farther. Characters and
// plants are flat pictures placed at their feet's depth. Bubbles go on top.
import { RAMPS } from '../palette';

const { graphite, onyx, stone, brass, brick, oak, jade, steel, mineral, paleOak, masonry, glazing, night } = RAMPS;

type Shade = (x: number, y: number, z: number, sx: number, sy: number) => string;
interface Faces {
  top: string | Shade;
  left: string | Shade;
  right: string | Shade;
  ink?: string;
}

class Raster {
  readonly rgba: Uint8ClampedArray<ArrayBuffer>;
  readonly depth: Float32Array;
  readonly owner: Int32Array;
  readonly inkOf: string[] = [];
  readonly w: number;
  readonly h: number;
  readonly ox: number;
  readonly oy: number;
  constructor(w: number, h: number, ox: number, oy: number) {
    this.w = w;
    this.h = h;
    this.ox = ox;
    this.oy = oy;
    this.rgba = new Uint8ClampedArray(w * h * 4);
    this.depth = new Float32Array(w * h).fill(-Infinity);
    this.owner = new Int32Array(w * h).fill(-1);
  }

  fill(hex: string): void {
    const [r, g, b] = rgb(hex);
    for (let i = 0; i < this.w * this.h; i++) this.rgba.set([r, g, b, 255], i * 4);
  }

  plot(sx: number, sy: number, d: number, hex: string, owner: number): void {
    if (sx < 0 || sy < 0 || sx >= this.w || sy >= this.h) return;
    const i = sy * this.w + sx;
    if (d < this.depth[i]) return;
    this.depth[i] = d;
    this.owner[i] = owner;
    const [r, g, b] = rgb(hex);
    this.rgba.set([r, g, b, 255], i * 4);
  }

  /** Screen position of a world point. */
  at(x: number, y: number, z: number): [number, number] {
    return [Math.round(this.ox + x - y), Math.round(this.oy + (x + y) / 2 - z)];
  }

  /** A box from (x, y, z), `w` along x, `d` along y, `h` up. Only the three faces the camera sees. */
  box(x: number, y: number, z: number, w: number, d: number, h: number, faces: Faces, owner: number): void {
    this.inkOf[owner] = faces.ink ?? onyx[0];
    const pick = (f: string | Shade, px: number, py: number, pz: number, sx: number, sy: number) => (typeof f === 'string' ? f : f(px, py, pz, sx, sy));
    const corners = [this.at(x, y, z + h), this.at(x + w, y, z + h), this.at(x, y + d, z + h), this.at(x + w, y + d, z), this.at(x + w, y + d, z + h), this.at(x, y + d, z), this.at(x + w, y, z)];
    const minX = Math.min(...corners.map((c) => c[0])) - 1, maxX = Math.max(...corners.map((c) => c[0])) + 1;
    const minY = Math.min(...corners.map((c) => c[1])) - 1, maxY = Math.max(...corners.map((c) => c[1])) + 1;
    for (let sy = minY; sy <= maxY; sy++) {
      for (let sx = minX; sx <= maxX; sx++) {
        const a = sx + 0.5 - this.ox;
        const v = sy + 0.5 - this.oy;
        // Top face: z = z + h.
        {
          const b = 2 * (v + z + h);
          const px = (a + b) / 2, py = (b - a) / 2;
          if (px >= x && px < x + w && py >= y && py < y + d) this.plot(sx, sy, px + py + z + h, pick(faces.top, px, py, z + h, sx, sy), owner);
        }
        // Left face: y = y + d, facing the viewer's left.
        {
          const py = y + d, px = a + py, pz = (px + py) / 2 - v;
          if (px >= x && px < x + w && pz >= z && pz < z + h) this.plot(sx, sy, px + py + pz, pick(faces.left, px, py, pz, sx, sy), owner);
        }
        // Right face: x = x + w.
        {
          const px = x + w, py = px - a, pz = (px + py) / 2 - v;
          if (py >= y && py < y + d && pz >= z && pz < z + h) this.plot(sx, sy, px + py + pz, pick(faces.right, px, py, pz, sx, sy), owner);
        }
      }
    }
  }

  /** A flat picture standing at a world point: its bottom centre on (x, y, z), every pixel at that depth plus its height. */
  sprite(rows: string[], colours: Record<string, string>, x: number, y: number, z: number, owner: number, ink: string = onyx[0]): void {
    this.inkOf[owner] = ink;
    const [bx, by] = this.at(x, y, z);
    const w = Math.max(...rows.map((r) => r.length));
    rows.forEach((row, j) => {
      for (let i = 0; i < row.length; i++) {
        const c = colours[row[i]];
        if (!c) continue;
        const lift = rows.length - 1 - j;
        this.plot(bx - Math.floor(w / 2) + i, by - rows.length + 1 + j, x + y + z + lift * 0.01 + 0.5, c, owner);
      }
    });
  }

  /** Inks every silhouette where it stands over something farther, or over the empty stage. */
  outline(skip: Set<number>): void {
    const ink = new Map<number, string>();
    for (let sy = 0; sy < this.h; sy++) {
      for (let sx = 0; sx < this.w; sx++) {
        const i = sy * this.w + sx, o = this.owner[i];
        if (o < 0 || skip.has(o)) continue;
        for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
          const nx = sx + dx, ny = sy + dy;
          const j = ny * this.w + nx;
          const outside = nx < 0 || ny < 0 || nx >= this.w || ny >= this.h;
          if (outside || (this.owner[j] !== o && this.depth[j] < this.depth[i] - 1.5)) {
            ink.set(i, this.inkOf[o]);
            break;
          }
        }
      }
    }
    for (const [i, hex] of ink) this.rgba.set([...rgb(hex), 255], i * 4);
  }

  /** A speech bubble with a pixel pictogram, on top of everything; its tail points at (x, y, z). */
  bubble(x: number, y: number, z: number, icon: string[], colours: Record<string, string>): void {
    const [tx, ty] = this.at(x, y, z);
    const iw = Math.max(...icon.map((r) => r.length)), ih = icon.length;
    const w = iw + 6, h = ih + 6, left = tx - Math.floor(w / 2), top = ty - h - 3;
    const put = (px: number, py: number, hex: string) => {
      if (px < 0 || py < 0 || px >= this.w || py >= this.h) return;
      this.rgba.set([...rgb(hex), 255], (py * this.w + px) * 4);
    };
    for (let j = 0; j < h; j++) {
      for (let i = 0; i < w; i++) {
        const corner = (i === 0 || i === w - 1) && (j === 0 || j === h - 1);
        if (corner) continue;
        const edge = i === 0 || j === 0 || i === w - 1 || j === h - 1 || ((i === 1 || i === w - 2) && (j === 1 || j === h - 2));
        put(left + i, top + j, edge && !((i === 1 || i === w - 2) && (j === 1 || j === h - 2) && !(i === 0 || j === 0)) ? onyx[0] : stone[5]);
      }
    }
    // A hard shadow under the plate, one pixel down.
    for (let i = 1; i < w - 1; i++) put(left + i, top + h, onyx[2]);
    // The tail.
    put(tx, top + h, stone[5]);
    put(tx - 1, top + h, onyx[0]);
    put(tx + 1, top + h, onyx[0]);
    put(tx, top + h + 1, onyx[0]);
    icon.forEach((row, j) => {
      for (let i = 0; i < row.length; i++) if (colours[row[i]]) put(left + 3 + i, top + 3 + j, colours[row[i]]);
    });
  }
}

const cache = new Map<string, [number, number, number]>();
function rgb(hex: string): [number, number, number] {
  let v = cache.get(hex);
  if (!v) {
    v = [parseInt(hex.slice(1, 3), 16), parseInt(hex.slice(3, 5), 16), parseInt(hex.slice(5, 7), 16)];
    cache.set(hex, v);
  }
  return v;
}

/** A small deterministic noise, for wood grain and the skyline. */
const hash = (a: number, b: number) => {
  let h = (a * 374761393 + b * 668265263) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967295;
};

// The characters: original, chunky, two tones per material, read at one texel per pixel.
const SEATED_BACK = [
  '....hhhhhh....',
  '...hhhhhhhh...',
  '..hhhhhhhhhH..',
  '..hhhhhhhhHH..',
  '..hhhhhhhhHH..',
  '..hhhhhhhhHH..',
  '...hhhhhhHH...',
  '....SssssS....',
  '...cccccccC...',
  '..ccccccccCC..',
  '.cccccccccCCC.',
  '.cccccccccCCC.',
  '.ccccccccCCCC.',
  '.sccccccCCCCs.',
  '..cccccccCCC..',
  '..cccccccCCC..',
];
const SEATED_FRONT = [
  '....hhhhhh....',
  '...hhhhhhhh...',
  '..hhhhhhhhhH..',
  '..hhssssssHH..',
  '..hsssssssSH..',
  '..sskssskssS..',
  '..ssssssssSS..',
  '...ssssssSS...',
  '....SSSSSS....',
  '...cccccccC...',
  '..ccccccccCC..',
  '.cccccccccCCC.',
  '.sccccccccCCs.',
  '.sscccccccCss.',
  '..cccccccccC..',
  '..pppppppppP..',
  '..ppppppppPP..',
];
const STANDING = [
  '....hhhhhh....',
  '...hhhhhhhh...',
  '..hhhhhhhhhH..',
  '..hhssssssHH..',
  '..hsssssssSH..',
  '..sskssskssS..',
  '..ssssssssSS..',
  '...ssssssSS...',
  '....SSSSSS....',
  '...cccccccC...',
  '..ccccccccCC..',
  '.cccccccccCCC.',
  '.cccccccccCCm.',
  '.scccccccCCmm.',
  '.sccccccCCCm..',
  '..cccccccCCC..',
  '..pppppppppP..',
  '..ppppp.ppPP..',
  '..ppppp.ppPP..',
  '..ppppp.ppPP..',
  '..ppppp.ppPP..',
  '..kkkkk.kkkk..',
];
const PLANT = [
  '.......lL.......',
  '....lL.lLL.l....',
  '...lLLllLLlLL...',
  '..lllLLlLlLLLd..',
  '.llLlllLLLlLLdd.',
  '.lLLllLlLLLdLd..',
  'llllLLLlLLddLdd.',
  '.lLlLLlLdLLdLd..',
  '..lLLlLddLddd...',
  '...lldLddddd....',
  '....ldddd.......',
];
const ICONS = {
  work: ['kkkkkkk', 'kgggggk', 'kgGgGgk', 'kgggggk', 'kkkkkkk', '..kkk..'],
  waiting: ['..r..', '..r..', '..r..', '.....', '..r..'],
  coffee: ['.s.s.', '.....', 'oooo.', 'ooook', 'oooo.', '.oo..'],
};

function agent(colourShirt: readonly string[], hair: string, hairShade: string) {
  return {
    h: hair,
    H: hairShade,
    s: oak[4],
    S: oak[3],
    k: onyx[0],
    c: colourShirt[3],
    C: colourShirt[1],
    p: steel[1],
    P: steel[0],
    m: brass[5],
  };
}

/** The scene, one texel per pixel: its size and RGBA bytes. */
function renderIsoOffice(): { w: number; h: number; rgba: Uint8ClampedArray<ArrayBuffer> } {
  const W = 372, H = 282;
  const r = new Raster(W, H, 170, 108);
  r.fill(graphite[0]);
  let id = 0;
  const next = () => id++;
  const ROOM_X = 176, ROOM_Y = 150;

  // Contact shadows on the floor: a footprint widened towards the light's far side.
  const shadows: [number, number, number, number][] = [];
  const shadowed = (x: number, y: number) => shadows.some(([sx, sy, w, d]) => x >= sx && x < sx + w + 3 && y >= sy && y < sy + d + 3);

  // The floor: oak boards along x, 6 texels wide, an end joint now and then.
  const floor = next();
  const boards: Shade = (x, y) => {
    const row = Math.floor(y / 6);
    const seam = Math.floor(y) % 6 === 0;
    const joint = Math.floor(x + row * 37) % 53 === 0;
    const base = row % 3 === 0 ? oak[3] : row % 3 === 1 ? oak[4] : mixTone(oak[3], oak[4]);
    const grain = hash(Math.floor(x / 3), row) > 0.86 ? oak[3] : base;
    const lit = seam || joint ? oak[2] : grain;
    return shadowed(x, y) ? oak[2] : lit;
  };

  // Things on the floor, recorded first for their shadows.
  const things: (() => void)[] = [];
  const onFloor = (x: number, y: number, w: number, d: number, draw: () => void) => {
    shadows.push([x, y, w, d]);
    things.push(draw);
  };

  // Walls: glass from the floor to the ceiling on both sides, Manhattan behind (`manhattan`, painted once in screen space, so the
  // view runs on through the corner like a real panorama). Graphite mullions and transom, a low oak sill.
  const view = manhattan(W, H, r.oy);
  const glassWall = (along: number, z: number, sx: number, sy: number) => {
    if (z < 5) return z === 4 ? oak[3] : oak[2];
    if (z < 7 || z >= 92) return graphite[4];
    const a = Math.floor(along);
    if (a % 30 < 2 || (z >= 66 && z < 68)) return a % 30 === 0 || z === 66 ? graphite[5] : graphite[3];
    return view(sx, sy);
  };
  r.box(0, -6, 0, ROOM_X, 6, 96, { top: graphite[4], left: (x, _y, z, sx, sy) => glassWall(x, z, sx, sy), right: graphite[3], ink: onyx[0] }, next());
  r.box(-6, -6, 0, 6, ROOM_Y + 6, 96, { top: graphite[4], left: graphite[3], right: (_x, y, z, sx, sy) => glassWall(y + 6, z, sx, sy), ink: onyx[0] }, next());

  // A rug under the meeting corner.
  const rug = next();

  // Desks: light oak tops on black legs, graphite monitors. Screens face the viewer on the near desks.
  const desk = (x: number, y: number, screenTowardsViewer: boolean, screen: readonly string[]) => {
    onFloor(x, y, 30, 16, () => {
      const top = next();
      for (const [lx, ly] of [[0, 0], [28, 0], [0, 14], [28, 14]]) r.box(x + lx, y + ly, 0, 2, 2, 20, { top: graphite[3], left: graphite[2], right: graphite[1] }, top);
      r.box(x, y, 20, 30, 16, 2, { top: paleOak[3], left: paleOak[1], right: paleOak[0], ink: paleOak[0] }, top);
      const my = screenTowardsViewer ? y + 3 : y + 11;
      const mon = next();
      r.box(x + 13, my, 22, 4, 2, 2, { top: graphite[3], left: graphite[2], right: graphite[2] }, mon);
      const glow: Shade = (px, _py, pz) => (Math.floor(pz) % 2 === 0 && hash(Math.floor(px), Math.floor(pz)) > 0.4 ? screen[4] : screen[2]);
      r.box(x + 7, my, 24, 16, 2, 9, { top: graphite[4], left: screenTowardsViewer ? glow : graphite[3], right: graphite[2] }, mon);
      // A mug and a lamp on some desks.
      if ((x + y) % 3 === 0) r.box(x + 25, y + 11, 22, 3, 3, 4, { top: brick[2], left: brick[3], right: brick[2] }, next());
    });
  };
  const chair = (x: number, y: number) => {
    onFloor(x, y, 10, 10, () => {
      const c = next();
      r.box(x + 4, y + 4, 0, 2, 2, 10, { top: graphite[3], left: graphite[2], right: graphite[1] }, c);
      r.box(x, y, 10, 10, 10, 3, { top: graphite[4], left: graphite[3], right: graphite[2] }, c);
    });
  };

  const cast = [
    { shirt: jade, hair: oak[0], shade: onyx[1], icon: 'work' as const },
    { shirt: steel, hair: brick[1], shade: brick[0], icon: 'waiting' as const },
    { shirt: brick, hair: graphite[2], shade: graphite[1], icon: 'work' as const },
    { shirt: mineral, hair: brass[3], shade: brass[1], icon: 'work' as const },
    { shirt: brass, hair: oak[2], shade: oak[1], icon: null },
  ];

  // Two rows of facing desks.
  const rows: [number, number][] = [[36, 40], [86, 40]];
  const bubbles: (() => void)[] = [];
  rows.forEach(([x, y], k) => {
    // Far desk: its person faces the viewer, behind the monitor's back.
    desk(x, y, false, jade);
    chair(x + 10, y - 10);
    const far = cast[k * 2];
    onFloor(x + 10, y - 10, 10, 10, () => r.sprite(SEATED_FRONT, agent(far.shirt, far.hair, far.shade), x + 15, y - 5, 13, next()));
    if (far.icon) bubbles.push(() => r.bubble(x + 15, y - 5, 40, ICONS[far.icon], { k: onyx[0], g: jade[3], G: jade[5], r: brick[3], s: stone[2], o: oak[2] }));
    // Near desk: its person has their back to us, the screen glows past them.
    desk(x, y + 18, true, k === 0 ? steel : jade);
    chair(x + 10, y + 36);
    const near = cast[k * 2 + 1];
    onFloor(x + 10, y + 36, 10, 10, () => r.sprite(SEATED_BACK, agent(near.shirt, near.hair, near.shade), x + 15, y + 41, 13, next()));
    if (near.icon) bubbles.push(() => r.bubble(x + 15, y + 41, 36, ICONS[near.icon], { k: onyx[0], g: steel[3], G: steel[6], r: brick[3], s: stone[2], o: oak[2] }));
  });

  // The break corner: a cognac sofa, a coffee counter, someone with a cup.
  onFloor(12, 112, 12, 34, () => {
    const s = next();
    r.box(12, 112, 0, 12, 34, 8, { top: oak[3], left: oak[2], right: oak[1], ink: oak[0] }, s);
    r.box(12, 112, 8, 4, 34, 8, { top: oak[4], left: oak[2], right: oak[1], ink: oak[0] }, s);
    r.box(12, 112, 8, 12, 4, 5, { top: oak[4], left: oak[3], right: oak[2], ink: oak[0] }, s);
    r.box(12, 142, 8, 12, 4, 5, { top: oak[4], left: oak[3], right: oak[2], ink: oak[0] }, s);
  });
  onFloor(140, 4, 30, 12, () => {
    const c = next();
    r.box(140, 4, 0, 30, 12, 22, { top: paleOak[3], left: paleOak[1], right: paleOak[0], ink: paleOak[0] }, c);
    r.box(150, 6, 22, 9, 7, 13, { top: graphite[4], left: graphite[3], right: graphite[2] }, next());
    r.box(152, 13, 30, 5, 1, 2, { top: brass[4], left: brass[3], right: brass[2] }, next());
  });
  const brk = cast[4];
  onFloor(150, 24, 6, 6, () => r.sprite(STANDING, agent(brk.shirt, brk.hair, brk.shade), 153, 27, 0, next()));
  bubbles.push(() => r.bubble(153, 27, 30, ICONS.coffee, { k: onyx[0], s: stone[2], o: oak[2] }));

  // Plants in fired-clay pots, in the corners.
  const plant = (x: number, y: number) =>
    onFloor(x, y, 10, 10, () => {
      r.box(x, y, 0, 10, 10, 9, { top: oak[0], left: masonry[3], right: masonry[2], ink: masonry[0] }, next());
      r.sprite(PLANT, { l: jade[3], L: jade[4], d: jade[1] }, x + 5, y + 5, 9, next(), jade[0]);
    });
  plant(4, 4);
  plant(124, 6);
  plant(160, 130);

  // Draw: the floor and the rug, then everything, then ink, then bubbles.
  r.box(0, 0, -4, ROOM_X, ROOM_Y, 4, { top: boards, left: oak[1], right: oak[0], ink: onyx[0] }, floor);
  r.box(40, 100, 0, 70, 40, 1, { top: (x, y) => ((Math.floor(x / 4) + Math.floor(y / 4)) % 2 === 0 || Math.floor(x) === 41 || Math.floor(y) === 101 ? brick[1] : brick[0]), left: brick[0], right: brick[0], ink: onyx[1] }, rug);
  // The meeting table on the rug, bottle-green chairs around it.
  onFloor(58, 110, 34, 18, () => {
    const t = next();
    for (const [lx, ly] of [[2, 2], [30, 2], [2, 14], [30, 14]]) r.box(58 + lx, 110 + ly, 0, 2, 2, 18, { top: graphite[3], left: graphite[2], right: graphite[1] }, t);
    r.box(58, 110, 18, 34, 18, 2, { top: oak[4], left: oak[2], right: oak[1], ink: oak[0] }, t);
    for (const [cx, cy] of [[64, 102], [80, 102], [64, 130], [80, 130]]) r.box(cx, cy, 0, 8, 6, 10, { top: jade[2], left: jade[1], right: jade[0], ink: jade[0] }, next());
  });
  for (const draw of things) draw();
  r.outline(new Set([floor, rug]));
  for (const draw of bubbles) draw();

  return { w: W, h: H, rgba: r.rgba };
}

/** Draws the scene into `canvas` at `scale` device pixels per texel, crisp. */
export function drawIsoOffice(canvas: HTMLCanvasElement, scale = 3): void {
  const { w: W, h: H, rgba } = renderIsoOffice();
  const tmp = document.createElement('canvas');
  tmp.width = W;
  tmp.height = H;
  tmp.getContext('2d')!.putImageData(new ImageData(rgba, W, H), 0, 0);
  canvas.width = W * scale;
  canvas.height = H * scale;
  const ctx = canvas.getContext('2d')!;
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(tmp, 0, 0, W * scale, H * scale);
}

/** Manhattan through the glass, in screen space: a day sky with a few clouds, a pale far skyline, brick and limestone blocks with
 *  lit windows and water towers, two taller towers (a stepped Art Deco crown with a spire, a glass slab), dark roofs below. Every
 *  building is generic and drawn by code; no real tower is copied. `oy` is the screen row of the room's back corner on the floor. */
function manhattan(W: number, H: number, oy: number): (sx: number, sy: number) => string {
  const px = new Array<string>(W * H);
  // Four bands, each boundary dithered over three rows in a checker, as a pixel artist would grade a sky.
  const bands = [steel[4], steel[5], steel[6], glazing[3]];
  const sky = (x: number, y: number) => {
    const t = ((y - (oy - 110)) / 150) * 4 + ((x + y) % 2 === 0 ? 0.03 : -0.03);
    return bands[Math.max(0, Math.min(3, Math.floor(t + ((x + y) % 2 === 0 ? 0.0 : 0.0))))];
  };
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) px[y * W + x] = sky(x, y);
  const put = (x: number, y: number, c: string) => {
    if (x >= 0 && y >= 0 && x < W && y < H) px[y * W + x] = c;
  };
  const rect = (x: number, y: number, w: number, h: number, c: string) => {
    for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) put(i, j, c);
  };
  // Clouds: flat pills, lit on top.
  for (const [cx, cy, w] of [[40, oy - 86, 34], [150, oy - 98, 46], [262, oy - 80, 30], [330, oy - 94, 26]]) {
    rect(cx, cy, w, 3, stone[5]);
    rect(cx + 4, cy - 2, w - 10, 2, stone[5]);
    rect(cx + 2, cy + 3, w - 4, 1, mineral[4]);
  }
  // A building: its face, a lit side, rows of windows, some of them lit.
  const building = (x: number, top: number, w: number, face: string, side: string, win: string, lit: number, seed: number) => {
    rect(x, top, w, H - top, face);
    rect(x + w - 2, top, 2, H - top, side);
    for (let y = top + 3; y < H; y += 4) {
      for (let i = x + 2; i < x + w - 3; i += 3) {
        const on = hash(i * 7 + seed, y) < lit;
        put(i, y, on ? brass[4] : win);
        put(i, y + 1, on ? brass[3] : win);
      }
    }
  };
  const waterTower = (x: number, roof: number) => {
    rect(x, roof - 7, 6, 5, oak[1]);
    rect(x + 1, roof - 9, 4, 2, oak[0]);
    put(x + 2, roof - 10, oak[0]);
    rect(x + 1, roof - 2, 1, 2, graphite[2]);
    rect(x + 4, roof - 2, 1, 2, graphite[2]);
    rect(x, roof - 6, 1, 4, oak[2]);
  };
  // Far: a pale line of towers in the haze.
  for (let x = 0; x < W; ) {
    const w = 8 + Math.floor(hash(x, 1) * 14), top = oy - 52 + Math.floor(hash(x, 2) * 30);
    building(x, top, w, glazing[3], glazing[2], glazing[2], 0, 1);
    x += w + 1;
  }
  // The two tall ones.
  const deco = (x: number) => {
    const base = oy - 40;
    rect(x, base, 26, H - base, stone[3]);
    rect(x + 3, base - 12, 20, 12, stone[3]);
    rect(x + 6, base - 22, 14, 10, stone[4]);
    rect(x + 9, base - 30, 8, 8, stone[4]);
    rect(x + 11, base - 44, 4, 14, stone[5]);
    rect(x + 12, base - 54, 2, 10, mineral[4]);
    for (let y = base - 28; y < H; y += 3) for (let i = x + 2; i < x + 24; i += 3) if (y > base - 10 || (i > x + 7 && i < x + 19)) put(i, y, hash(i, y) < 0.18 ? brass[4] : stone[1]);
    rect(x + 24, base, 2, H - base, stone[2]);
  };
  const slab = (x: number) => {
    const top = oy - 66;
    rect(x, top, 22, H - top, glazing[1]);
    for (let y = top; y < H; y++) for (let i = x; i < x + 22; i++) if ((i - x + (y - top)) % 17 < 3) put(i, y, glazing[2]);
    for (let y = top + 2; y < H; y += 5) rect(x, y, 22, 1, glazing[0]);
    rect(x + 20, top, 2, H - top, glazing[0]);
  };
  deco(84);
  slab(250);
  // Middle: brick and limestone blocks, water towers on some roofs.
  for (let x = -4; x < W; ) {
    const w = 18 + Math.floor(hash(x, 3) * 22), top = oy - 18 + Math.floor(hash(x, 4) * 34);
    const brick = hash(x, 5) > 0.45;
    if (!(x > 74 && x < 112) && !(x > 242 && x < 274)) {
      building(x, top, w, brick ? masonry[2] : stone[2], brick ? masonry[1] : stone[1], brick ? masonry[0] : stone[0], 0.22, 3);
      if (hash(x, 6) > 0.55) waterTower(x + 4 + Math.floor(hash(x, 7) * (w - 12)), top);
    }
    x += w + 2;
  }
  // Near: dark roofs with a few lit windows.
  for (let x = 0; x < W; ) {
    const w = 26 + Math.floor(hash(x, 8) * 30), top = oy + 28 + Math.floor(hash(x, 9) * 26);
    building(x, top, w, masonry[0], night[2], night[1], 0.3, 5);
    x += w + 1;
  }
  // A glint across the glass, as glass does in daylight.
  return (sx, sy) => {
    const c = px[Math.max(0, Math.min(H - 1, sy)) * W + Math.max(0, Math.min(W - 1, sx))];
    return (sx + sy) % 61 < 2 && c === steel[6] ? glazing[3] : c;
  };
}

/** The midpoint of two ramp steps, kept to the palette's spirit for a third board tone. */
function mixTone(a: string, b: string): string {
  return '#' + [1, 3, 5].map((i) => Math.round((parseInt(a.slice(i, i + 2), 16) + parseInt(b.slice(i, i + 2), 16)) / 2).toString(16).padStart(2, '0')).join('');
}

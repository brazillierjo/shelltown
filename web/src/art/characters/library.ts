// Builds the indexed atlas and the pose table.
// An appearance is just a choice of layers: the same atlas serves every character, only the palette changes.
import { AtlasBuilder, Pixels, rgba } from '../pixel.ts';
import { expandPalette, SLOT_COUNT, type CharacterPalette } from './slots.ts';
import { diffLayer, Ix } from './ix.ts';
import { CELL_W, MORPHS, MORPH_IDS, renderKey, type Key, type MorphDef, type MorphId, type Wear } from './rig.ts';
import { POSES, type PoseId, type PoseSpec } from './poses.ts';
import { buildAssistantPoses, buildCatPoses, type CreaturePose } from './creatures.ts';
import {
  HAIR_HEAD_X, HAIR_HEAD_Y, HAIR_STYLES, HEAD_ACC_BY_ID, HEAD_ACCS, renderHair, renderHeadAcc,
  type HairStyleId, type HeadAccId,
} from './hair.ts';

/** Rectangle in the atlas, and offset of this (cropped) rectangle within its original cell. */
export interface Cell { x: number; y: number; w: number; h: number; ox: number; oy: number }

export type WearLayer =
  | 'skirt' | 'pencil' | 'sleeves' | 'shirt' | 'hoodie' | 'jacket' | 'blazer' | 'trench' | 'caban'
  | 'tie' | 'badge' | 'scarf' | 'bag' | 'cup';

const WEAR_LAYERS: readonly WearLayer[] = [
  'skirt', 'pencil', 'sleeves', 'shirt', 'hoodie', 'jacket', 'blazer', 'trench', 'caban', 'tie', 'badge', 'scarf', 'bag', 'cup',
];

/** Top garment: mutually exclusive, the first in the list wins. */
const COATS: readonly WearLayer[] = ['trench', 'caban', 'jacket', 'blazer', 'hoodie', 'shirt', 'sleeves'];

type HeadViewName = 's' | 'n' | 'e' | 'w' | 'q' | 'p';

export interface PoseFrame {
  /** Duration of the frame, in milliseconds. */
  ms: number;
  /** Vertical offset of the whole frame (jump). */
  rootDy: number;
  /** Head offset: origin of the hair cell relative to the body cell. */
  head: { dx: number; dy: number; view: HeadViewName };
  /** Trail of the locks for this frame, in screen pixels: it reacts to the movement of the previous frame. */
  trail: readonly [number, number];
  /** Body cell, -1 if empty. */
  body: number;
  /** Cell above the hair (hand, mug, cardboard box), -1 if empty. */
  fore: number;
  /** Garment cells placed on the body, -1 if empty. */
  wear: Readonly<Record<WearLayer, number>>;
  /** Garment cells placed on `fore` (sleeve of a raised arm), -1 if empty. */
  wearFore: Readonly<Record<WearLayer, number>>;
}

export interface CharacterLook {
  morph: MorphId;
  hair: HairStyleId;
  wear: Wear;
  headAccs: readonly HeadAccId[];
  palette: CharacterPalette;
}

interface HairCellIds { front: number; behind: number }

/** Frame of a creature: cell, duration and vertical offset (the jump, the flight). */
export interface CreatureFrame { cell: number; ms: number; dy: number }
export type CreatureTable = Readonly<Record<string, { label: string; loop: boolean; frames: readonly CreatureFrame[] }>>;

export interface CharacterLibrary {
  /** Indexed atlas: palette slot in the red channel, alpha 255. */
  atlas: Pixels;
  cells: readonly Cell[];
  /** Pose by body type: poses[morph][pose][frame]. */
  poses: Readonly<Record<MorphId, Readonly<Record<PoseId, readonly PoseFrame[]>>>>;
  /** Hair: hair[style]['s:0:0'] for view:trailX:trailY. */
  hair: Readonly<Record<string, Readonly<Record<string, HairCellIds>>>>;
  /** Head accessories: headAccs[id][view], -1 if nothing to draw. */
  headAccs: Readonly<Record<string, Readonly<Record<HeadViewName, number>>>>;
  /** The paper sheet, temporary assistant: borrows its agent's palette. */
  assistant: CreatureTable;
  /** The cat: CAT_PALETTE palette. */
  cat: CreatureTable;
}

export interface LayerDraw {
  /** Cell of the atlas. */
  cell: Cell;
  /** Position of the top-left corner of the rectangle relative to the top-left corner of the body cell. */
  x: number;
  y: number;
  /** Cell identifier, useful for grouping instances. */
  id: number;
}

class CellStore {
  readonly list: Pixels[] = [];
  readonly cells: Cell[] = [];
  private seen = new Map<string, number>();

  /** Crops, deduplicates, returns the cell identifier (-1 if empty). */
  add(ix: Ix | null): number {
    if (!ix) return -1;
    const box = ix.bbox();
    if (!box) return -1;
    let key = `${box.w}x${box.h}@${box.x},${box.y}:`;
    const parts: string[] = [];
    for (let y = 0; y < box.h; y++) {
      const row: number[] = [];
      for (let x = 0; x < box.w; x++) row.push(ix.at(box.x + x, box.y + y) + 48);
      parts.push(String.fromCharCode(...row));
    }
    key += parts.join('');
    const hit = this.seen.get(key);
    if (hit !== undefined) return hit;
    const trimmed = new Pixels(box.w, box.h);
    for (let y = 0; y < box.h; y++) {
      for (let x = 0; x < box.w; x++) {
        const v = ix.at(box.x + x, box.y + y);
        if (v) trimmed.put(x, y, rgba(v, 0, 0, 255));
      }
    }
    const id = this.list.length;
    this.list.push(trimmed);
    this.cells.push({ x: 0, y: 0, w: box.w, h: box.h, ox: box.x, oy: box.y });
    this.seen.set(key, id);
    return id;
  }
}

const trailKey = (view: HeadViewName, lx: number, ly: number): string => `${view}:${lx}:${ly}`;

const clamp = (v: number, a: number, b: number): number => Math.max(a, Math.min(b, v));

/** Delay of a frame: the lock reacts to the movement that happened between the two previous frames. */
const computeTrails = (spec: PoseSpec, xs: number[], ys: number[]): [number, number][] => {
  const n = xs.length;
  const base = spec.baseTrail ?? [0, 0];
  return xs.map((_, f) => {
    const a = spec.loop ? (f - 1 + n) % n : Math.max(0, f - 1);
    const b = spec.loop ? (f - 2 + 2 * n) % n : Math.max(0, f - 2);
    const vx = xs[a] - xs[b];
    const vy = ys[a] - ys[b];
    return [clamp(base[0] - Math.sign(vx), -2, 2), clamp(base[1] - Math.sign(vy), -1, 1)];
  });
};

/** These garments do not touch this pose: no need to repaint it for them. */
const skipLayer = (layer: WearLayer, k: Key): boolean => (layer === 'bag' || layer === 'cup') && !!(k.seated || k.seatFrac);

export const buildCharacterLibrary = (): CharacterLibrary => {
  const store = new CellStore();
  const poses = {} as Record<MorphId, Record<PoseId, PoseFrame[]>>;
  const usedHair = new Set<string>();
  for (const v of ['s', 'n', 'e', 'w', 'q', 'p'] as const) usedHair.add(trailKey(v, 0, 0));

  for (const morph of MORPH_IDS) {
    const m: MorphDef = MORPHS[morph];
    const table = {} as Record<PoseId, PoseFrame[]>;
    for (const spec of POSES) {
      const lit = spec.mirror ? 1 : -1;
      // First pass: head positions, to derive the trail.
      const first = spec.frames.map((k) => renderKey(m, k, {}, lit));
      const xs = first.map((r) => r.headX);
      const ys = spec.frames.map((k, i) => first[i].headY + (k.rootDy ?? 0));
      const trails = computeTrails(spec, xs, ys);
      const frames: PoseFrame[] = spec.frames.map((k0, i) => {
        const k: Key = { ...k0, trail: trails[i] };
        const flip = (ix: Ix): Ix => (spec.mirror ? ix.flipped() : ix);
        const base = renderKey(m, k, {}, lit);
        const body = flip(base.body);
        const fore = flip(base.fore);
        const wearIds = {} as Record<WearLayer, number>;
        const wearForeIds = {} as Record<WearLayer, number>;
        for (const layer of WEAR_LAYERS) {
          if (skipLayer(layer, k)) {
            wearIds[layer] = -1; wearForeIds[layer] = -1;
            continue;
          }
          const dressed = renderKey(m, k, { [layer]: true }, lit);
          wearIds[layer] = store.add(diffLayer(body, flip(dressed.body)));
          wearForeIds[layer] = base.fore.isEmpty() && dressed.fore.isEmpty() ? -1 : store.add(diffLayer(fore, flip(dressed.fore)));
        }
        const dx0 = base.headX - HAIR_HEAD_X;
        const dy0 = base.headY - HAIR_HEAD_Y;
        const baseView = base.headView;
        const view: HeadViewName = spec.mirror
          ? (baseView === 'e' ? 'w' : baseView === 'q' ? 'p' : baseView === 'p' ? 'q' : baseView)
          : baseView;
        const trail: [number, number] = [spec.mirror ? -trails[i][0] : trails[i][0], trails[i][1]];
        usedHair.add(trailKey(view, trail[0], trail[1]));
        return {
          ms: spec.ms[i],
          rootDy: k.rootDy ?? 0,
          head: { dx: spec.mirror ? -dx0 : dx0, dy: dy0, view },
          trail,
          body: store.add(body),
          fore: store.add(fore),
          wear: wearIds,
          wearFore: wearForeIds,
        };
      });
      table[spec.id] = frames;
    }
    poses[morph] = table;
  }

  const hair: Record<string, Record<string, HairCellIds>> = {};
  for (const style of HAIR_STYLES) {
    const entries: Record<string, HairCellIds> = {};
    for (const key of usedHair) {
      const [view, lx, ly] = key.split(':');
      const cells = renderHair(style, view as HeadViewName, Number(lx), Number(ly));
      entries[key] = { front: store.add(cells.front), behind: store.add(cells.behind) };
    }
    hair[style.id] = entries;
  }

  const headAccs: Record<string, Record<HeadViewName, number>> = {};
  for (const acc of HEAD_ACCS) {
    headAccs[acc.id] = {
      s: store.add(renderHeadAcc(acc, 's')),
      n: store.add(renderHeadAcc(acc, 'n')),
      e: store.add(renderHeadAcc(acc, 'e')),
      w: store.add(renderHeadAcc(acc, 'w')),
      q: store.add(renderHeadAcc(acc, 'q')),
      p: store.add(renderHeadAcc(acc, 'p')),
    };
  }

  const creatures = (list: CreaturePose[]): CreatureTable =>
    Object.fromEntries(list.map((p) => [p.id, {
      label: p.label,
      loop: p.loop,
      frames: p.frames.map((f) => ({ cell: store.add(f.ix), ms: f.ms, dy: f.dy ?? 0 })),
    }]));
  const assistant = creatures(buildAssistantPoses());
  const cat = creatures(buildCatPoses());

  const { atlas, cells } = packCells(store);
  return { atlas, cells, poses, hair, headAccs, assistant, cat };
};

const packCells = (store: CellStore): { atlas: Pixels; cells: Cell[] } => {
  const builder = new AtlasBuilder();
  store.list.forEach((p, id) => builder.add(String(id), p));
  for (const size of [1024, 2048, 4096]) {
    try {
      const { pixels, rects } = builder.build(size, 1);
      const cells = store.cells.map((c, id) => {
        const r = rects.get(String(id))!;
        return { ...c, x: r.x, y: r.y };
      });
      return { atlas: pixels, cells };
    } catch {
      // Atlas too small: move up to the next size.
    }
  }
  throw new Error('Character atlas too large');
};

/** Ordered list of layers to draw for a frame of a pose, from back to front. */
export const layersFor = (lib: CharacterLibrary, look: CharacterLook, pose: PoseId, frameIndex: number): LayerDraw[] => {
  const frames = lib.poses[look.morph][pose];
  const f = frames[((frameIndex % frames.length) + frames.length) % frames.length];
  const out: LayerDraw[] = [];
  const push = (id: number, ox: number, oy: number): void => {
    if (id < 0) return;
    const cell = lib.cells[id];
    out.push({ cell, x: ox + cell.ox, y: oy + cell.oy + f.rootDy, id });
  };
  const hv = f.head.view;
  const hairCells = lib.hair[look.hair][trailKey(hv, f.trail[0], f.trail[1])] ?? lib.hair[look.hair][trailKey(hv, 0, 0)];
  push(hairCells.behind, f.head.dx, f.head.dy);
  push(f.body, 0, 0);
  const coat = COATS.find((c) => look.wear[c]) ?? null;
  if (look.wear.skirt) push(f.wear.skirt, 0, 0);
  if (look.wear.pencil) push(f.wear.pencil, 0, 0);
  if (coat) push(f.wear[coat], 0, 0);
  if (look.wear.tie) push(f.wear.tie, 0, 0);
  if (look.wear.badge) push(f.wear.badge, 0, 0);
  if (look.wear.scarf) push(f.wear.scarf, 0, 0);
  if (look.wear.bag) push(f.wear.bag, 0, 0);
  if (look.wear.cup) push(f.wear.cup, 0, 0);
  for (const id of look.headAccs) if (!HEAD_ACC_BY_ID[id].overHair) push(lib.headAccs[id][f.head.view], f.head.dx, f.head.dy);
  push(hairCells.front, f.head.dx, f.head.dy);
  for (const id of look.headAccs) if (HEAD_ACC_BY_ID[id].overHair) push(lib.headAccs[id][f.head.view], f.head.dx, f.head.dy);
  push(f.fore, 0, 0);
  if (coat) push(f.wearFore[coat], 0, 0);
  return out;
};

/** Total duration of a pose, in milliseconds. */
export const poseDuration = (frames: readonly { ms: number }[]): number => frames.reduce((a, f) => a + f.ms, 0);

/** Frame to display after `t` milliseconds. A non-looping pose stops on its last frame. */
export const frameIndexAt = (frames: readonly { ms: number }[], t: number, loop: boolean): number => {
  const total = poseDuration(frames);
  let left = loop ? ((t % total) + total) % total : Math.max(0, t);
  for (let i = 0; i < frames.length; i++) {
    if (left < frames[i].ms) return i;
    left -= frames[i].ms;
  }
  return frames.length - 1;
};

/**
 * Flipped layer: the body axis stays at column 12. The light flips with it:
 * for a screen on the left, prefer the `_g` poses, whose light stays on the window side.
 */
export const mirroredX = (l: LayerDraw): number => CELL_W + 1 - l.x - l.cell.w;

/** Single-channel atlas: one byte per texel, the palette slot (0 = empty). For a nearest-filtered R8 texture. */
export const atlasIndexBytes = (atlas: Pixels): Uint8Array => {
  const out = new Uint8Array(atlas.width * atlas.height);
  for (let i = 0; i < out.length; i++) out[i] = atlas.data[i * 4 + 3] ? atlas.data[i * 4] : 0;
  return out;
};

/** Draws the colourised layers onto a buffer. Used for sheets and previews. */
export const drawLook = (
  out: Pixels, lib: CharacterLibrary, look: CharacterLook, pose: PoseId, frameIndex: number,
  x: number, y: number, palette?: Uint32Array,
): void => {
  const pal = palette ?? expandPalette(look.palette);
  for (const l of layersFor(lib, look, pose, frameIndex)) {
    for (let j = 0; j < l.cell.h; j++) {
      for (let i = 0; i < l.cell.w; i++) {
        const v = (lib.atlas.get(l.cell.x + i, l.cell.y + j) >>> 24) & 255;
        if (v) out.put(x + l.x + i, y + l.y + j, pal[v]);
      }
    }
  }
};

/** Draws a colourised creature frame onto a buffer. */
export const drawCreature = (
  out: Pixels, lib: CharacterLibrary, table: CreatureTable, pose: string, frameIndex: number,
  x: number, y: number, palette: Uint32Array,
): void => {
  const frames = table[pose].frames;
  const f = frames[((frameIndex % frames.length) + frames.length) % frames.length];
  if (f.cell < 0) return;
  const c = lib.cells[f.cell];
  for (let j = 0; j < c.h; j++) {
    for (let i = 0; i < c.w; i++) {
      const v = (lib.atlas.get(c.x + i, c.y + j) >>> 24) & 255;
      if (v) out.put(x + c.ox + i, y + c.oy + f.dy + j, palette[v]);
    }
  }
};

/** Palette texture: one row of SLOT_COUNT colours per appearance. */
export const paletteTexture = (palettes: readonly CharacterPalette[]): Pixels => {
  const out = new Pixels(SLOT_COUNT, palettes.length);
  palettes.forEach((p, row) => {
    const pal = expandPalette(p);
    for (let i = 1; i < SLOT_COUNT; i++) out.put(i, row, pal[i]);
  });
  return out;
};

/** Colourised atlas for preview, with a given palette. */
export const colorizeAtlas = (atlas: Pixels, palette: CharacterPalette): Pixels => {
  const pal = expandPalette(palette);
  const out = new Pixels(atlas.width, atlas.height);
  for (let y = 0; y < atlas.height; y++) {
    for (let x = 0; x < atlas.width; x++) {
      const c = atlas.get(x, y);
      if ((c & 255) === 0) continue;
      out.put(x, y, pal[(c >>> 24) & 255]);
    }
  }
  return out;
};

/** Where to place a creature's shadow: centred on its silhouette, slightly wider than it. */
export const creatureFootprint = (lib: CharacterLibrary, table: CreatureTable, pose: string, frameIndex: number): { cx: number; w: number; bottom: number } => {
  const frames = table[pose].frames;
  const f = frames[((frameIndex % frames.length) + frames.length) % frames.length];
  const c = lib.cells[f.cell];
  return { cx: c.ox + c.w / 2, w: Math.max(7, c.w + 1 + (c.w % 2 === 0 ? 1 : 0)), bottom: c.oy + c.h };
};

/** Width of the contact shadow of a template: it extends past the feet on each side. */
export const groundShadowOf = (morph: MorphId): number => {
  const m = MORPHS[morph];
  return 2 * (m.legO + m.legW) + 6;
};

/**
 * Contact shadow to place on the floor, under the feet: three screen rows, a solid core.
 * On a medium parquet, the core reaches at least 1.8:1. Direct colour with alpha, to be applied as a decal.
 */
export const contactShadow = (w: number, rows = 3): Pixels => {
  const out = new Pixels(w, rows);
  const core = rgba(36, 26, 52, 158);
  const edge = rgba(36, 26, 52, 92);
  const mid = (rows - 1) / 2;
  for (let j = 0; j < rows; j++) {
    const far = Math.abs(j - mid) / Math.max(1, mid);
    // The oval: the edge rows are shorter, the core extends along its full length.
    const inset = far >= 1 ? 2 : far > 0 ? 1 : 0;
    for (let i = inset; i < w - inset; i++) {
      const rim = i === inset || i === w - inset - 1;
      out.put(i, j, far >= 1 || rim ? edge : core);
    }
  }
  return out;
};

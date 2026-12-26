// Character check sheets: node scripts/art-characters.ts [filter]
// Each sheet shows eight different characters, one frame per row, at x6 scale.
import { Pixels, hex, type Color } from '../web/src/art/pixel.ts';
import { writeFileSync } from 'node:fs';
import { writePng } from './lib/png.ts';
import { drawText } from '../web/src/art/font.ts';
import {
  CAST, CAT_H, CAT_PALETTE, CAT_W, CHAT_SPACING, HAIRS, HAIR_HEAD_Y, HAIR_STYLES, ICON_IDS, ICON_LABELS, MORPHS, MORPH_IDS, OUTFITS, PLI_H, PLI_W, POSE_BY_ID, SKINS, SLOT, SLOT_COUNT,
  buildCharacterLibrary, buildIconAtlas, colorizeAtlas, contactShadow, contrast, creatureFootprint, drawCreature, drawLook, expandPalette, groundShadowOf, lookFromSeed, luminance, paletteOf, renderIcon, seatedPose,
  type CharacterLibrary, type CharacterLook, type PoseId, type SeatedPoseId, type SeatView,
} from '../web/src/art/characters/index.ts';

const OUT = 'build/evidence/art';
const filter = process.argv[2] ?? '';

const BG = hex('#7f8a86');
const BG2 = hex('#77827e');
const INK = hex('#2a2438');
const TITLE = hex('#f6efe2');

// ---------------------------------------------------------------------------------------------
// Layout: the drawing at texel scale, the captions at sheet scale, in the real font.
// ---------------------------------------------------------------------------------------------

const upscale = (p: Pixels, s: number): Pixels => {
  const out = new Pixels(p.width * s, p.height * s);
  for (let y = 0; y < out.height; y++) for (let x = 0; x < out.width; x++) out.put(x, y, p.get(Math.floor(x / s), Math.floor(y / s)));
  return out;
};

interface Label { x: number; y: number; text: string; size?: 1 | 2 | 3; color?: Color }

/** Enlarges the drawing then places the captions, in texel coordinates: they stay sharp and do not overlap. */
const finish = (art: Pixels, s: number, labels: readonly Label[]): Pixels => {
  const out = upscale(art, s);
  for (const l of labels) drawText(out, l.text, l.x * s, l.y * s, l.color ?? TITLE, { size: l.size ?? 2 });
  return out;
};

const shadowAt = (out: Pixels, sh: Pixels, x: number, y: number): void => {
  out.blit(sh, x, y);
};

// ---------------------------------------------------------------------------------------------
// Standing pose sheets
// ---------------------------------------------------------------------------------------------

interface Sheet { file: string; title: string; poses: readonly PoseId[] }

const SHEETS: readonly Sheet[] = [
  { file: 'marche-face', title: 'Walk, front', poses: ['walk_s'] },
  { file: 'marche-dos', title: 'Walk, back', poses: ['walk_n'] },
  { file: 'marche-droite', title: 'Walk, right', poses: ['walk_e'] },
  { file: 'marche-gauche', title: 'Walk, left', poses: ['walk_w'] },
  { file: 'attente-a-face-droite', title: 'Idle A: breathing', poses: ['idleA_s', 'idleA_e'] },
  { file: 'attente-a-dos-gauche', title: 'Idle A: breathing', poses: ['idleA_n', 'idleA_w'] },
  { file: 'attente-b-face-droite', title: 'Idle B: weight shift, hand on hip', poses: ['idleB_s', 'idleB_e'] },
  { file: 'attente-b-dos-gauche', title: 'Idle B: weight shift, hand on hip', poses: ['idleB_n', 'idleB_w'] },
  { file: 'attente-c-face-droite', title: 'Idle C: whistling, hands behind back', poses: ['idleC_s', 'idleC_e'] },
  { file: 'attente-c-dos-gauche', title: 'Idle C: whistling, hands behind back', poses: ['idleC_n', 'idleC_w'] },
  { file: 'main-levee', title: 'Raise a hand', poses: ['raise'] },
  { file: 'etirer', title: 'Stretch', poses: ['stretch'] },
  { file: 'bailler', title: 'Yawn', poses: ['yawn'] },
  { file: 'boire', title: 'Drink', poses: ['drink'] },
  { file: 'discuter', title: 'Chat: front, right, left', poses: ['chat_s', 'chat_e', 'chat_w'] },
  { file: 'celebrer', title: 'Celebrate', poses: ['celebrate'] },
  { file: 'gratter', title: 'Scratch head', poses: ['scratch'] },
  { file: 'carton-face-dos', title: 'Carry a box: front, back', poses: ['carry_s', 'carry_n'] },
  { file: 'carton-profil', title: 'Carry a box: profiles', poses: ['carry_e', 'carry_w'] },
];

/** One column per character, one row per frame. Scale x6. */
const renderSheet = (lib: CharacterLibrary, sheet: Sheet, cast: readonly CharacterLook[]): Pixels => {
  const rows = sheet.poses.flatMap((id) => POSE_BY_ID[id].frames.map((_, f) => ({ id, f })));
  const W = 27, H = 42, top = 8;
  const art = new Pixels(cast.length * W + 12, rows.length * H + top).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: sheet.title, size: 3 }];
  const sh = new Map<number, Pixels>();
  rows.forEach(({ id, f }, r) => {
    if (r % 2 === 1) art.rect(0, top + r * H, art.width, H, BG2);
    if (rows[r - 1] && rows[r - 1].id !== id) art.rect(0, top + r * H, art.width, 1, INK);
    labels.push({ x: 2, y: top + r * H + 3, text: String(f + 1), size: 2 });
    cast.forEach((look, c) => {
      const x = 12 + c * W, y = top + r * H + 7;
      const w = groundShadowOf(look.morph);
      if (!sh.has(w)) sh.set(w, contactShadow(w));
      shadowAt(art, sh.get(w)!, x + 12 - Math.floor(w / 2), y + 29);
      drawLook(art, lib, look, id, f, x, y);
    });
  });
  return finish(art, 6, labels);
};

// ---------------------------------------------------------------------------------------------
// Special sheets
// ---------------------------------------------------------------------------------------------

/** Chat: two characters facing each other, at the right distance, to judge the pair. */
const renderDuos = (lib: CharacterLibrary): Pixels => {
  const pairs: readonly [number, number][] = [[4, 6], [0, 3], [1, 2], [7, 5]];
  const W = 24 + CHAT_SPACING + 6, H = 42, top = 8;
  const art = new Pixels(pairs.length * W + 12, 4 * H + top).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: `Pair: ${CHAT_SPACING} texels between the axes`, size: 3 }];
  for (let f = 0; f < 4; f++) {
    if (f % 2 === 1) art.rect(0, top + f * H, art.width, H, BG2);
    labels.push({ x: 2, y: top + f * H + 3, text: String(f + 1), size: 2 });
    pairs.forEach(([a, b], c) => {
      const x = 10 + c * W, y = top + f * H + 7;
      const sa = contactShadow(groundShadowOf(CAST[a].morph)), sb = contactShadow(groundShadowOf(CAST[b].morph));
      shadowAt(art, sa, x + 12 - Math.floor(sa.width / 2), y + 29);
      shadowAt(art, sb, x + CHAT_SPACING + 12 - Math.floor(sb.width / 2), y + 29);
      drawLook(art, lib, CAST[a], 'chat_e', f, x, y);
      drawLook(art, lib, CAST[b], 'chat_w', (f + 2) % 4, x + CHAT_SPACING, y);
    });
  }
  return finish(art, 6, labels);
};

/** The cast: the variety, at cell scale, on a parquet background. All portraits have their eyes open. */
const renderCasting = (lib: CharacterLibrary): Pixels => {
  const looks: CharacterLook[] = [];
  for (let i = 0; i < 48; i++) looks.push(lookFromSeed(`session-${i * 7 + 3}`));
  const cols = 12, W = 27, H = 42;
  const art = new Pixels(cols * W + 6, 4 * H + 12).fill(hex('#8c7a68'));
  for (let y = 0; y < art.height; y += 6) art.rect(0, y, art.width, 1, hex('#83715f'));
  const poses: readonly [PoseId, number][] = [['idleA_s', 0], ['idleB_s', 1], ['idleC_s', 0], ['walk_s', 0], ['chat_s', 0]];
  looks.forEach((l, i) => {
    const [pose, f] = poses[i % poses.length];
    const x = 4 + (i % cols) * W, y = 12 + Math.floor(i / cols) * H;
    const sh = contactShadow(groundShadowOf(l.morph));
    shadowAt(art, sh, x + 12 - Math.floor(sh.width / 2), y + 29);
    drawLook(art, lib, l, pose, f, x, y);
  });
  return finish(art, 4, [{ x: 3, y: 1, text: 'Cast: 48 looks drawn from seeds', size: 3 }]);
};

const renderMorphs = (lib: CharacterLibrary): Pixels => {
  const art = new Pixels(MORPH_IDS.length * 3 * 25 + 8, 54).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: 'Morphologies : face, profil, dos', size: 3 }];
  const looks: readonly CharacterLook[] = [
    { morph: 'moyen', hair: 'court', wear: { shirt: true }, headAccs: [], palette: paletteOf(1, 2, 0) },
    { morph: 'elance', hair: 'carre', wear: { sleeves: true }, headAccs: [], palette: paletteOf(4, 1, 14) },
    { morph: 'rond', hair: 'rase', wear: {}, headAccs: [], palette: paletteOf(2, 1, 5) },
    { morph: 'menu', hair: 'queue', wear: { blazer: true }, headAccs: [], palette: paletteOf(0, 3, 15) },
    { morph: 'carre', hair: 'banane', wear: { jacket: true }, headAccs: [], palette: paletteOf(6, 0, 11) },
  ];
  looks.forEach((look, i) => {
    const sh = contactShadow(groundShadowOf(look.morph));
    (['idleA_s', 'idleA_e', 'idleA_n'] as const).forEach((pose, v) => {
      const x = 4 + (i * 3 + v) * 25, y = 9;
      shadowAt(art, sh, x + 12 - Math.floor(sh.width / 2), y + 29);
      drawLook(art, lib, look, pose, 0, x, y);
    });
    labels.push({ x: 4 + i * 3 * 25, y: 45, text: MORPHS[look.morph].label, size: 2 });
  });
  return finish(art, 6, labels);
};

const renderHairBoard = (lib: CharacterLibrary, from: number, count: number, title: string): Pixels => {
  const styles = HAIR_STYLES.slice(from, from + count);
  const rows = Math.ceil(count / 4);
  const art = new Pixels(3 * 4 * 25 + 4, rows * 46 + 9).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: title, size: 3 }];
  styles.forEach((st, i) => {
    const hairIndex = st.id === 'chauve' ? 10 : [1, 2, 3, 4, 5, 0, 6, 7, 8, 9][(i + from) % 10];
    const skin = (i * 3 + from) % 8;
    const look: CharacterLook = {
      morph: 'moyen', hair: st.id, wear: { shirt: true }, headAccs: [],
      palette: paletteOf(skin, hairIndex, (i + from) % 12),
    };
    const x = 2 + (i % 4) * 3 * 25, y = 10 + Math.floor(i / 4) * 46;
    (['idleA_s', 'idleA_e', 'idleA_n'] as const).forEach((pose, v) => drawLook(art, lib, look, pose, 0, x + v * 25, y));
    labels.push({ x: x + 1, y: y + 33, text: st.label, size: 2 });
  });
  return finish(art, 5, labels);
};

/** The balding look, revalidated on all skins: the tufts stay tucked in, never lighter than the skin. */
const renderBaldCheck = (lib: CharacterLibrary): Pixels => {
  const art = new Pixels(8 * 26 + 6, 3 * 34 + 10).fill(BG);
  SKINS.forEach((_, sk) => {
    const hair = [10, 10, 2, 1, 1, 9, 9, 9][sk];
    const look: CharacterLook = { morph: 'moyen', hair: 'chauve', wear: { jacket: true }, headAccs: [], palette: paletteOf(sk, hair, 7) };
    (['idleA_s', 'idleA_e', 'idleA_n'] as const).forEach((pose, v) => drawLook(art, lib, look, pose, 0, 3 + sk * 26, 8 + v * 34 - 2));
  });
  return finish(art, 5, [{ x: 2, y: 1, text: 'Balding: eight skins', size: 3 }]);
};

/** All skin and glasses pairs: the frame reads everywhere. */
const renderSkinCheck = (lib: CharacterLibrary): Pixels => {
  const art = new Pixels(8 * 26 + 6, 3 * 40 + 12).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: 'Faces: eight skins, eyes open, closed, laughing', size: 3 }];
  SKINS.forEach((_, sk) => {
    const hair = sk < 5 ? 2 : 9;
    const look: CharacterLook = {
      morph: 'moyen', hair: sk % 2 ? 'court' : 'raie', wear: { shirt: true }, headAccs: sk % 3 === 0 ? ['lunettes'] : sk % 3 === 1 ? ['barbe'] : [],
      palette: paletteOf(sk, hair, 9),
    };
    const x = 3 + sk * 26;
    drawLook(art, lib, look, 'idleA_s', 0, x, 8);
    drawLook(art, lib, look, 'idleA_s', 3, x, 48);
    drawLook(art, lib, look, 'celebrate', 1, x, 95);
  });
  return finish(art, 5, labels);
};

const renderAccessories = (lib: CharacterLibrary): Pixels => {
  const entries: { label: string; look: CharacterLook }[] = [
    { label: 'Round glasses', look: { morph: 'moyen', hair: 'court', wear: {}, headAccs: ['lunettes'], palette: paletteOf(1, 2, 5) } },
    { label: 'Square glasses', look: { morph: 'menu', hair: 'carre', wear: { shirt: true }, headAccs: ['lunettesCarrees'], palette: paletteOf(4, 0, 2) } },
    { label: 'Headphones', look: { morph: 'elance', hair: 'court', wear: { sleeves: true }, headAccs: ['casque'], palette: paletteOf(5, 9, 1) } },
    { label: 'Scarf', look: { morph: 'carre', hair: 'raie', wear: { scarf: true, sleeves: true }, headAccs: [], palette: paletteOf(2, 3, 15) } },
    { label: 'Tie', look: { morph: 'moyen', hair: 'banane', wear: { shirt: true, tie: true }, headAccs: [], palette: paletteOf(3, 9, 5) } },
    { label: 'Suit', look: { morph: 'elance', hair: 'chignon', wear: { jacket: true }, headAccs: [], palette: paletteOf(0, 4, 7) } },
    { label: 'Hoodie', look: { morph: 'moyen', hair: 'boucles', wear: { hoodie: true }, headAccs: [], palette: paletteOf(4, 1, 13) } },
    { label: 'Badge', look: { morph: 'menu', hair: 'long', wear: { sleeves: true, badge: true }, headAccs: [], palette: paletteOf(2, 2, 0) } },
    { label: 'Jacket and tie', look: { morph: 'rond', hair: 'rase', wear: { jacket: true, tie: true }, headAccs: [], palette: paletteOf(6, 0, 11) } },
    { label: 'Flared skirt', look: { morph: 'menu', hair: 'tresses', wear: { skirt: true, shirt: true }, headAccs: [], palette: paletteOf(5, 9, 8) } },
    { label: 'Pencil skirt', look: { morph: 'moyen', hair: 'ondule', wear: { pencil: true, shirt: true }, headAccs: [], palette: paletteOf(1, 1, 9) } },
    { label: 'Blazer over T-shirt', look: { morph: 'moyen', hair: 'raie', wear: { blazer: true }, headAccs: [], palette: paletteOf(3, 2, 14) } },
    { label: 'Rolled-up shirt', look: { morph: 'carre', hair: 'court', wear: { shirt: true }, headAccs: [], palette: paletteOf(5, 9, 9) } },
    { label: 'Trench coat', look: { morph: 'elance', hair: 'carre', wear: { trench: true }, headAccs: [], palette: paletteOf(1, 4, 12) } },
    { label: 'Pea coat', look: { morph: 'moyen', hair: 'rase', wear: { caban: true }, headAccs: [], palette: paletteOf(7, 9, 11) } },
    { label: 'Satchel', look: { morph: 'moyen', hair: 'court', wear: { blazer: true, bag: true }, headAccs: [], palette: paletteOf(2, 2, 15) } },
    { label: 'Cup', look: { morph: 'menu', hair: 'queue', wear: { caban: true, cup: true }, headAccs: [], palette: paletteOf(4, 1, 13) } },
    { label: 'Beard', look: { morph: 'carre', hair: 'gavroche', wear: { sleeves: true }, headAccs: ['barbe'], palette: paletteOf(1, 3, 10, { hat: HATS_DEMO[0] }) } },
    { label: 'Mustache', look: { morph: 'rond', hair: 'chauve', wear: { sleeves: true }, headAccs: ['moustache'], palette: paletteOf(2, 10, 15) } },
    { label: 'Goatee', look: { morph: 'moyen', hair: 'casquette', wear: { shirt: true }, headAccs: ['bouc'], palette: paletteOf(4, 1, 6, { hat: HATS_DEMO[1] }) } },
    { label: 'Fedora', look: { morph: 'moyen', hair: 'feutre', wear: { trench: true }, headAccs: [], palette: paletteOf(6, 0, 12, { hat: HATS_DEMO[2] }) } },
    { label: 'Headscarf', look: { morph: 'menu', hair: 'foulard', wear: { sleeves: true }, headAccs: [], palette: paletteOf(3, 0, 13, { hat: HATS_DEMO[3] }) } },
  ];
  const rowsN = Math.ceil(entries.length / 4);
  const art = new Pixels(3 * 4 * 25 + 4, rowsN * 46 + 9).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: 'Wardrobe and accessories: front, side, back', size: 3 }];
  entries.forEach((e, i) => {
    const x = 2 + (i % 4) * 3 * 25, y = 10 + Math.floor(i / 4) * 46;
    (['idleA_s', 'idleA_e', 'idleA_n'] as const).forEach((pose, v) => drawLook(art, lib, e.look, pose, 0, x + v * 25, y));
    labels.push({ x: x + 1, y: y + 33, text: e.label, size: 2 });
  });
  return finish(art, 5, labels);
};

const HATS_DEMO: readonly Color[] = [hex('#43465a'), hex('#2f3c5e'), hex('#a98458'), hex('#6d3a3e')];

const renderCreatureSheet = (lib: CharacterLibrary, kind: 'assistant' | 'cat'): Pixels => {
  const table = lib[kind];
  const ids = Object.keys(table);
  const W = kind === 'cat' ? 26 : 18, H = kind === 'cat' ? 24 : 26;
  const maxF = Math.max(...ids.map((id) => table[id].frames.length));
  const left = 46;
  const art = new Pixels(left + maxF * W + 4, ids.length * H + 12).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: kind === 'cat' ? 'The cat' : 'The sheet, temporary assistant', size: 3 }];
  // The sheet borrows the agent's palette: here, that of three characters in turn.
  const pals = kind === 'cat' ? [expandPalette(CAT_PALETTE)] : CAST.map((c) => expandPalette(c.palette));
  ids.forEach((id, r) => {
    if (r % 2 === 1) art.rect(0, 12 + r * H, art.width, H, BG2);
    labels.push({ x: 2, y: 12 + r * H + 5, text: table[id].label, size: 2 });
    table[id].frames.forEach((_, f) => {
      const x = left + f * W, y = 12 + r * H + (kind === 'cat' ? 3 : 8);
      // The shadow stays on the ground, centered on the silhouette, and overflows on each side.
      const fp = creatureFootprint(lib, table, id, f);
      const ground = kind === 'cat' ? 16 : PLI_H - 1;
      const sh = contactShadow(fp.w);
      shadowAt(art, sh, Math.round(x + fp.cx - fp.w / 2), y + ground - 1);
      drawCreature(art, lib, table, id, f, x, y, pals[r % pals.length]);
    });
  });
  return finish(art, 6, labels);
};

const renderIcons = (): Pixels => {
  const art = new Pixels(8 * 30 + 4, 2 * 30 + 10).fill(BG);
  const labels: Label[] = [{ x: 2, y: 1, text: "Tool icons, 16 x 16", size: 3 }];
  ICON_IDS.forEach((id, i) => {
    const x = 8 + (i % 8) * 30, y = 11 + Math.floor(i / 8) * 30;
    art.blit(renderIcon(id), x, y);
    labels.push({ x: x - 5, y: y + 18, text: ICON_LABELS[id], size: 1 });
  });
  return finish(art, 6, labels);
};

// ---------------------------------------------------------------------------------------------
// Contract checks: frame count, colors, sizes, determinism, and the art director's rules.
// ---------------------------------------------------------------------------------------------

const verify = (lib: CharacterLibrary): void => {
  const fail = (m: string): never => { throw new Error(m); };
  const counts: Record<string, number> = {
    walk_s: 6, walk_n: 6, walk_e: 6, walk_w: 6,
    idleA_s: 4, idleA_n: 4, idleA_e: 4, idleA_w: 4, idleB_s: 4, idleB_n: 4, idleB_e: 4, idleB_w: 4, idleC_s: 4, idleC_n: 4, idleC_e: 4, idleC_w: 4,
    sit_type: 4, sit_read: 2, raise: 3, stand_up: 3, sit_down: 3, stretch: 4, yawn: 4, drink: 4,
    chat_s: 4, chat_e: 4, chat_w: 4, celebrate: 4, scratch: 4, sleep_sit: 3, sleep_slump: 3,
    carry_s: 4, carry_n: 4, carry_e: 4, carry_w: 4, sofa: 2,
  };
  for (const [id, n] of Object.entries(counts)) {
    if (POSE_BY_ID[id].frames.length !== n) fail(`${id}: ${POSE_BY_ID[id].frames.length} frames instead of ${n}`);
  }
  if (MORPH_IDS.length < 3) fail('Fewer than three builds');
  if (HAIR_STYLES.length < 10) fail('Moins de dix coupes');
  if (ICON_IDS.length !== 16) fail('Sixteen icons are required');
  // No pure black in any possible palette, and readable features on all skins.
  for (let sk = 0; sk < SKINS.length; sk++) {
    for (let hr = 0; hr < HAIRS.length; hr++) {
      for (let o = 0; o < OUTFITS.length; o++) {
        const pal = expandPalette(paletteOf(sk, hr, o));
        for (let i = 1; i < SLOT_COUNT; i++) {
          const c = pal[i];
          if (((c >>> 24) & 255) + ((c >>> 16) & 255) + ((c >>> 8) & 255) < 24) fail(`Noir presque pur : emplacement ${i}`);
        }
        const lit = pal[SLOT.SKIN_HI];
        if (contrast(pal[SLOT.EYE], lit) < 2.95) fail(`Unreadable eyes on skin ${sk}: ${contrast(pal[SLOT.EYE], lit).toFixed(2)}`);
        if (contrast(pal[SLOT.MOUTH], lit) < 2.3) fail(`Unreadable mouth on skin ${sk}: ${contrast(pal[SLOT.MOUTH], lit).toFixed(2)}`);
        if (contrast(pal[SLOT.GLASS], lit) < 2.3) fail(`Unreadable glasses on skin ${sk}: ${contrast(pal[SLOT.GLASS], lit).toFixed(2)}`);
      }
    }
  }
  // Every referenced cell exists, every pose has a body for every build.
  for (const morph of MORPH_IDS) {
    for (const id of Object.keys(lib.poses[morph]) as PoseId[]) {
      lib.poses[morph][id].forEach((f, i) => {
        if (f.body < 0 || f.body >= lib.cells.length) fail(`${morph}/${id}/${i} : corps absent`);
        for (const st of HAIR_STYLES) {
          const key = `${f.head.view}:${f.trail[0]}:${f.trail[1]}`;
          if (!lib.hair[st.id][key]) fail(`${st.id}: hair cell missing for ${key}`);
        }
      });
    }
  }
  // Every seated pose exists in every desk view, with the same frame count: the engine switches from one view to another without special cases.
  const SEATED_IDS: readonly SeatedPoseId[] = ['sit_type', 'sit_read', 'sit_idle', 'sit_raise', 'sit_stretch', 'sit_yawn', 'sit_drink', 'sit_celebrate', 'sit_scratch', 'sleep_sit', 'sleep_slump', 'stand_up', 'sit_down', 'sit_turn', 'sit_type_turn', 'sleep_fall', 'pack'];
  const SEAT_VIEWS: readonly SeatView[] = ['dos', 'dos-gauche', 'dos-droite', 'gauche', 'droite', 'face'];
  for (const id of SEATED_IDS) {
    for (const v of SEAT_VIEWS) {
      const spec = POSE_BY_ID[seatedPose(id, v)];
      if (!spec) fail(`${id}: no pose for view ${v}`);
      if (spec.frames.length !== POSE_BY_ID[id].frames.length) fail(`${spec.id}: ${spec.frames.length} frames instead of ${POSE_BY_ID[id].frames.length}`);
    }
  }
  // At the desk, the head never touches the screen of an agent seen from behind, and it sticks out above the chair back: its top row stays between 0 and 4.
  for (const morph of MORPH_IDS) {
    for (const id of ['sit_type_dos', 'sit_type_dos_d', 'sit_type_pro_d', 'sit_type'] as const) {
      for (const f of lib.poses[morph][id]) {
        const top = f.head.dy + HAIR_HEAD_Y;
        if (top < 0 || top > 4) fail(`${morph}/${id}: top of the head at row ${top}`);
      }
    }
  }
  // Front shoulders stick out above the screen, side hands pass over the desktop (row 17).
  // Seen from the side, the light stays on the left: the left-facing pose is not a plain mirror of the right-facing one.
  for (const morph of MORPH_IDS) {
    const a = lib.poses[morph].sit_type_pro_d[1].body, b = lib.poses[morph].sit_type_pro_g[1].body;
    if (a === b) fail(`${morph}: left and right profiles identical`);
  }
  // Draw: a thousand looks, none that breaks the readability rules.
  for (let i = 0; i < 1000; i++) {
    const l = lookFromSeed(`controle-${i}`);
    const pal = expandPalette(l.palette);
    const lit = pal[SLOT.SKIN_HI];
    if (l.hair === 'chauve' && luminance(l.palette.hair) >= luminance(l.palette.skin)) fail(`Balding look with light tufts: seed ${i}`);
    if (!['bonnet', 'casquette', 'gavroche', 'feutre', 'foulard'].includes(l.hair) && contrast(l.palette.hair, lit) < 1.5) fail(`Hair blended into the skin: seed ${i}`);
  }
  // Creature sizes.
  for (const [name, table, w, h] of [['feuillet', lib.assistant, PLI_W, PLI_H], ['chatte', lib.cat, CAT_W, CAT_H]] as const) {
    for (const id of Object.keys(table)) {
      table[id].frames.forEach((f, i) => {
        const c = lib.cells[f.cell];
        if (c.ox < 0 || c.oy < 0 || c.ox + c.w > w || c.oy + c.h > h) fail(`${name}/${id}/${i} overflows ${w} x ${h}: ${JSON.stringify(c)}`);
      });
    }
  }
  // Determinism: two builds give the same atlas, byte for byte.
  const again = buildCharacterLibrary();
  if (Buffer.compare(Buffer.from(lib.atlas.data.buffer), Buffer.from(again.atlas.data.buffer)) !== 0) fail('Non-deterministic atlas');
  console.log('Checks: poses, palettes, contrasts, cells, sizes and determinism are correct.');
};

const main = async (): Promise<void> => {
  const t0 = Date.now();
  const lib = buildCharacterLibrary();
  console.log(`Library: ${Date.now() - t0} ms, ${lib.cells.length} cells, atlas ${lib.atlas.width}x${lib.atlas.height}`);
  if (!filter || filter === 'verif') verify(lib);
  const wants = (name: string) => !filter || name.includes(filter);
  for (const sheet of SHEETS) {
    if (!wants(sheet.file)) continue;
    writePng(`${OUT}/personnages-${sheet.file}.png`, renderSheet(lib, sheet, CAST));
  }
  if (wants('duos')) writePng(`${OUT}/personnages-discuter-duos.png`, renderDuos(lib));
  if (wants('casting')) writePng(`${OUT}/personnages-casting.png`, renderCasting(lib));
  if (wants('morphologies')) writePng(`${OUT}/personnages-morphologies.png`, renderMorphs(lib));
  if (wants('cheveux')) {
    writePng(`${OUT}/personnages-cheveux-1.png`, renderHairBoard(lib, 0, 8, 'Haircuts 1 of 3'));
    writePng(`${OUT}/personnages-cheveux-2.png`, renderHairBoard(lib, 8, 8, 'Haircuts 2 of 3'));
    writePng(`${OUT}/personnages-cheveux-3.png`, renderHairBoard(lib, 16, 8, 'Couvre-chefs'));
  }
  if (wants('peaux')) {
    writePng(`${OUT}/personnages-degarni-peaux.png`, renderBaldCheck(lib));
    writePng(`${OUT}/personnages-visages-peaux.png`, renderSkinCheck(lib));
  }
  if (wants('accessoires')) writePng(`${OUT}/personnages-accessoires.png`, renderAccessories(lib));
  if (wants('assistant')) writePng(`${OUT}/personnages-assistant.png`, renderCreatureSheet(lib, 'assistant'));
  if (wants('chatte')) writePng(`${OUT}/personnages-chatte.png`, renderCreatureSheet(lib, 'cat'));
  if (wants('icones')) writePng(`${OUT}/personnages-icones.png`, renderIcons());
  if (wants('atlas')) {
    writePng(`${OUT}/personnages-atlas-apercu.png`, colorizeAtlas(lib.atlas, CAST[0].palette));
    const indexed = new Pixels(lib.atlas.width, lib.atlas.height);
    for (let y = 0; y < indexed.height; y++) {
      for (let x = 0; x < indexed.width; x++) {
        const c = lib.atlas.get(x, y);
        // Indexed atlas made visible: the index is spread over the dynamic range, without changing its value in the code.
        if (c & 255) { const v = Math.round(((c >>> 24) & 255) * (255 / SLOT_COUNT)); indexed.put(x, y, ((v << 24) | (v << 16) | (v << 8) | 255) >>> 0); }
      }
    }
    writePng(`${OUT}/personnages-atlas-indexe.png`, indexed);
    writePng(`${OUT}/personnages-icones-atlas.png`, buildIconAtlas().pixels, 4);
    // Readable excerpt of the pose table, for the medium build.
    const table = Object.fromEntries(Object.entries(lib.poses.moyen).map(([pose, frames]) => [pose, frames.map((f) => ({
      cellule: f.body >= 0 ? lib.cells[f.body] : null,
      duree: f.ms,
      tete: f.head,
      traine: f.trail,
      saut: f.rootDy,
    }))]));
    writeFileSync(`${OUT}/personnages-table-poses.json`, JSON.stringify(table));
  }
  console.log(`Sheets written to ${OUT} in ${Date.now() - t0} ms`);
};

await main();

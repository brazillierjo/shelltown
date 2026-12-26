// Appearances: the casting of the sheets, and the stable draw of an appearance from a seed.
// The draw guarantees three things, by measurement and not by chance:
// - a readable face: hair, beard and glasses stand out from the skin;
// - no awkward style: the balding cut keeps tufts never lighter than the skin;
// - a New York office: blazers, shirts, suits and coats dominate, hats stay city hats.
import { hashString, hex, rng, type Color } from '../pixel.ts';
import {
  FELT_HATS, HAIRS, HATS, OUTFITS, SCREEN_CALM, SHIRTS, SKINS, contrast, luminance, type CharacterPalette,
} from './slots.ts';
import { MORPH_IDS, type MorphId, type Wear } from './rig.ts';
import { HAIR_STYLES, type HairStyleId, type HeadAccId } from './hair.ts';
import type { CharacterLook } from './library.ts';

export interface PaletteOptions {
  hat?: Color;
  shirt?: Color;
  bag?: Color;
}

export const paletteOf = (skin: number, hair: number, outfit: number, opts: PaletteOptions = {}): CharacterPalette => {
  const sk = SKINS[skin], hr = HAIRS[hair], o = OUTFITS[outfit];
  return {
    skin: sk.base, skinDark: sk.dark, skinLight: sk.lit,
    hair: hr.base, hairDark: hr.dark,
    top: o.top.base, topDark: o.top.dark, bottom: o.bottom.base, bottomDark: o.bottom.dark,
    shoes: o.shoes, accessory: o.accessory, screen: SCREEN_CALM,
    hat: opts.hat, shirt: opts.shirt, bag: opts.bag,
  };
};

/** The eight characters of the sheets: each shows a different body type, haircut and clothing. */
export const CAST: readonly CharacterLook[] = [
  { morph: 'moyen', hair: 'court', wear: { shirt: true, badge: true }, headAccs: [], palette: paletteOf(1, 1, 0) },
  { morph: 'elance', hair: 'long', wear: { sleeves: true }, headAccs: ['lunettes'], palette: paletteOf(5, 9, 3) },
  { morph: 'rond', hair: 'chauve', wear: { jacket: true, tie: true }, headAccs: ['moustache'], palette: paletteOf(2, 10, 7) },
  { morph: 'menu', hair: 'queue', wear: { pencil: true, blazer: true }, headAccs: [], palette: paletteOf(0, 3, 2) },
  { morph: 'carre', hair: 'boucles', wear: { caban: true, scarf: true }, headAccs: ['barbe'], palette: paletteOf(6, 0, 11) },
  { morph: 'moyen', hair: 'chignon', wear: { blazer: true }, headAccs: ['lunettes'], palette: paletteOf(3, 0, 8) },
  { morph: 'elance', hair: 'raie', wear: { trench: true }, headAccs: ['casque'], palette: paletteOf(4, 2, 12, { hat: hex('#3a3d52') }) },
  { morph: 'rond', hair: 'tresses', wear: { hoodie: true }, headAccs: [], palette: paletteOf(7, 9, 4) },
];

const HATS_IDS: readonly HairStyleId[] = ['bonnet', 'casquette', 'gavroche', 'feutre', 'foulard', 'bandeau'];
const NATURAL_HAIRS: readonly number[] = [0, 1, 2, 3, 4, 5, 9, 10];
const DYED_HAIRS: readonly number[] = [6, 7, 8];

/** Long styles: a beard merges into the mass, the face disappears. Never both at once. */
const LONG_HAIRS: readonly HairStyleId[] = ['long', 'ondule', 'locks', 'carre', 'tresses'];
/** Voluminous styles: the beard is allowed only if its tint clearly stands out from the skin. */
const VOLUME_HAIRS: readonly HairStyleId[] = ['afro', 'boucles'];

/** Minimum measured gap between the hair tint and the skin plane that carries the features. */
const MIN_HAIR_SKIN = 1.55;
/** With a beard on a long style, more is needed. */
const MIN_BEARD_LONG = 2.3;

const skinPlane = (skin: number): Color => SKINS[skin].lit ?? SKINS[skin].base;

/** Does this hair tint read on this skin, with this style? */
const hairFits = (hairIndex: number, skin: number, style: HairStyleId): boolean => {
  const hr = HAIRS[hairIndex];
  if (contrast(hr.base, skinPlane(skin)) < MIN_HAIR_SKIN) return false;
  // Balding: the tufts are never lighter than the skin.
  if (style === 'chauve' && luminance(hr.base) >= luminance(SKINS[skin].base)) return false;
  return true;
};

const weightedTop = (r: () => number): Wear => {
  // Crowd scene: a Manhattan office, not a village.
  const w = r();
  const out: Wear = {};
  if (w < 0.17) { out.jacket = true; out.tie = r() < 0.6; }
  else if (w < 0.34) out.blazer = true;
  else if (w < 0.52) out.shirt = true;
  else if (w < 0.62) out.trench = true;
  else if (w < 0.72) out.caban = true;
  else if (w < 0.86) out.sleeves = true;
  else if (w < 0.92) out.hoodie = true;
  return out;
};

/** Outfit tints that go with each garment: no raspberry trench coat or mustard suit. */
const OUTFIT_FOR: Readonly<Record<string, readonly number[]>> = {
  jacket: [7, 11, 13, 15],
  blazer: [7, 11, 12, 13, 14, 15, 6, 8],
  trench: [12, 12, 10, 15],
  caban: [11, 13, 11, 7],
  shirt: [0, 5, 9, 2, 1, 14],
  sleeves: [14, 6, 4, 1, 3, 10, 15, 2],
  hoodie: [13, 15, 4, 6],
  tee: [5, 9, 3, 2, 1, 8, 10],
};

/** Stable appearance: the same session keeps the same character, for life. */
export const lookFromSeed = (seed: number | string): CharacterLook => {
  const r = rng(typeof seed === 'string' ? hashString(seed) : seed);
  const pick = <T,>(list: readonly T[]): T => list[Math.floor(r() * list.length)];
  const morph: MorphId = pick(MORPH_IDS);
  // About one hat in six: New York wears hats, but not everyone at once.
  const firstHair: HairStyleId = pick(HAIR_STYLES).id;
  const hair: HairStyleId = HATS_IDS.includes(firstHair) && r() < 0.45 ? pick(HAIR_STYLES.filter((h) => !h.hat)).id : firstHair;
  const isHat = HATS_IDS.includes(hair);
  const skin = Math.floor(r() * SKINS.length);
  const wear: Wear = weightedTop(r);
  const top = wear.jacket ? 'jacket' : wear.blazer ? 'blazer' : wear.trench ? 'trench' : wear.caban ? 'caban'
    : wear.shirt ? 'shirt' : wear.sleeves ? 'sleeves' : wear.hoodie ? 'hoodie' : 'tee';
  const outfit = pick(OUTFIT_FOR[top]);
  if (r() < 0.12) wear.scarf = true;
  if (!wear.trench && !wear.caban) {
    const b = r();
    if (b < 0.1) wear.skirt = true;
    else if (b < 0.2) wear.pencil = true;
  }
  if (!wear.scarf && !wear.trench && !wear.caban && r() < 0.16) wear.badge = true;
  if (r() < 0.1) wear.bag = true;
  if (r() < 0.14) wear.cup = true;

  // Natural tints in four cases out of five: the office stays credible.
  const wanted = r() < 0.82 ? NATURAL_HAIRS[Math.floor(r() * NATURAL_HAIRS.length)] : DYED_HAIRS[Math.floor(r() * DYED_HAIRS.length)];
  const candidates = [wanted, ...NATURAL_HAIRS, ...DYED_HAIRS];
  const hairIndex = candidates.find((h) => hairFits(h, skin, hair)) ?? 9;

  const headAccs: HeadAccId[] = [];
  if (r() < 0.26 && hair !== 'foulard') headAccs.push(r() < 0.5 ? 'lunettes' : 'lunettesCarrees');
  if (!isHat && hair !== 'afro' && r() < 0.12) headAccs.push('casque');
  const facial = r();
  if (hair !== 'foulard' && !DYED_HAIRS.includes(hairIndex)) {
    const c = contrast(HAIRS[hairIndex].base, skinPlane(skin));
    const beardOk = !LONG_HAIRS.includes(hair) && (!VOLUME_HAIRS.includes(hair) || c >= MIN_BEARD_LONG);
    if (facial < 0.1 && beardOk) headAccs.push('barbe');
    else if (facial < 0.15) headAccs.push('moustache');
    else if (facial < 0.2) headAccs.push('bouc');
  }
  const hat = hair === 'feutre' ? pick(FELT_HATS) : pick(HATS);
  const shirt = pick(SHIRTS);
  return { morph, hair, wear, headAccs, palette: paletteOf(skin, hairIndex, outfit, { hat, shirt }) };
};

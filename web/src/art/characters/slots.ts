// Palette slots of the character generator.
// A pixel of the indexed atlas carries its slot number in the red channel (alpha 255, 0 = empty).
// The shader reads the instance's palette row: colour = palette[instance][index].
// Eleven colours are supplied per instance (CharacterPalette), a few optional, the other tones are derived from them.
//
// Outline rule: the outline of a material is always the darkest tint of ITS ramp.
// Face rule: on every skin tone, the features must read. The lit plane (SKIN_HI) carries the features,
// and the features are tuned by measured contrast, never by eye.
import { blue, green, hex, light, mix, red, rgba, shade, type Color } from '../pixel.ts';

export const SLOT = {
  NONE: 0,
  SKIN_HI: 1, SKIN: 2, SKIN_LO: 3, SKIN_LN: 4,
  HAIR_HI: 5, HAIR: 6, HAIR_LO: 7, HAIR_LN: 8,
  TOP_HI: 9, TOP: 10, TOP_LO: 11, TOP_LN: 12,
  BOT_HI: 13, BOT: 14, BOT_LO: 15, BOT_LN: 16,
  SHOE_HI: 17, SHOE: 18, SHOE_LO: 19, SHOE_LN: 20,
  ACC_HI: 21, ACC: 22, ACC_LO: 23, ACC_LN: 24,
  SCREEN: 25, SKIN_GLOW: 26, TOP_GLOW: 27,
  EYE: 28, EYE_WHITE: 29, MOUTH: 30, BLUSH: 31,
  SHIRT: 32, SHIRT_LO: 33, SHIRT_LN: 34,
  CARD_HI: 35, CARD: 36, CARD_LO: 37, CARD_LN: 38, TAPE: 39,
  MUG: 40, MUG_LO: 41, MUG_LN: 42, COFFEE: 43,
  PAPER: 44, PAPER_LO: 45, PAPER_LN: 46,
  LEAF: 47, LEAF_LO: 48,
  METAL: 49,
  // Face features, tuned by contrast.
  BROW: 50, TEETH: 51, MOUTH_IN: 52,
  // Glasses frame.
  GLASS: 53, GLASS_HI: 54,
  // Headwear: their own ramp, never the bright accessory colour.
  HAT_HI: 55, HAT: 56, HAT_LO: 57, HAT_LN: 58,
  // Trim of an arm passed in front of the head: light on dark hair, dark on light hair.
  EDGE_TOP: 59, EDGE_SKIN: 60,
  // Steam and sleep bubble.
  STEAM: 61, STEAM_LO: 62,
  // Satchel.
  BAG_HI: 63, BAG: 64, BAG_LO: 65, BAG_LN: 66,
  // Cheeks of the paper sheet: always the same pink, whatever the skin of its agent.
  PAPER_PINK: 67,
} as const;

export const SLOT_COUNT = 68;

/** Family of a slot: used for selective outlines (soft line on the same material). */
export interface Mat { hi: number; base: number; lo: number; line: number }

export const SKIN: Mat = { hi: SLOT.SKIN_HI, base: SLOT.SKIN, lo: SLOT.SKIN_LO, line: SLOT.SKIN_LN };
export const TOP: Mat = { hi: SLOT.TOP_HI, base: SLOT.TOP, lo: SLOT.TOP_LO, line: SLOT.TOP_LN };
export const BOT: Mat = { hi: SLOT.BOT_HI, base: SLOT.BOT, lo: SLOT.BOT_LO, line: SLOT.BOT_LN };
export const SHOE: Mat = { hi: SLOT.SHOE_HI, base: SLOT.SHOE, lo: SLOT.SHOE_LO, line: SLOT.SHOE_LN };
export const ACC: Mat = { hi: SLOT.ACC_HI, base: SLOT.ACC, lo: SLOT.ACC_LO, line: SLOT.ACC_LN };
export const SHIRT: Mat = { hi: SLOT.SHIRT, base: SLOT.SHIRT, lo: SLOT.SHIRT_LO, line: SLOT.SHIRT_LN };
export const BAG: Mat = { hi: SLOT.BAG_HI, base: SLOT.BAG, lo: SLOT.BAG_LO, line: SLOT.BAG_LN };

const FAMILY: number[] = (() => {
  const f = new Array<number>(SLOT_COUNT).fill(0);
  const set = (id: number, ...slots: number[]) => { for (const s of slots) f[s] = id; };
  set(1, SLOT.SKIN_HI, SLOT.SKIN, SLOT.SKIN_LO, SLOT.SKIN_LN, SLOT.SKIN_GLOW, SLOT.EDGE_SKIN);
  set(2, SLOT.HAIR_HI, SLOT.HAIR, SLOT.HAIR_LO, SLOT.HAIR_LN);
  set(3, SLOT.TOP_HI, SLOT.TOP, SLOT.TOP_LO, SLOT.TOP_LN, SLOT.TOP_GLOW, SLOT.EDGE_TOP);
  set(4, SLOT.BOT_HI, SLOT.BOT, SLOT.BOT_LO, SLOT.BOT_LN);
  set(5, SLOT.SHOE_HI, SLOT.SHOE, SLOT.SHOE_LO, SLOT.SHOE_LN);
  set(6, SLOT.ACC_HI, SLOT.ACC, SLOT.ACC_LO, SLOT.ACC_LN);
  set(7, SLOT.SHIRT, SLOT.SHIRT_LO, SLOT.SHIRT_LN);
  set(8, SLOT.CARD_HI, SLOT.CARD, SLOT.CARD_LO, SLOT.CARD_LN, SLOT.TAPE);
  set(9, SLOT.HAT_HI, SLOT.HAT, SLOT.HAT_LO, SLOT.HAT_LN);
  set(11, SLOT.BAG_HI, SLOT.BAG, SLOT.BAG_LO, SLOT.BAG_LN);
  return f;
})();

export const family = (slot: number): number => FAMILY[slot] ?? 0;

/** The colours of an instance. The first eleven are required, the rest is derived if not given. */
export interface CharacterPalette {
  skin: Color; skinDark: Color;
  hair: Color; hairDark: Color;
  top: Color; topDark: Color;
  bottom: Color; bottomDark: Color;
  shoes: Color;
  accessory: Color;
  screen: Color;
  /** Lit plane of the face: forehead, cheekbones, bridge of the nose. */
  skinLight?: Color;
  /** Headwear. */
  hat?: Color;
  /** Shirt or t-shirt under a jacket. */
  shirt?: Color;
  /** Satchel. */
  bag?: Color;
}

const INK = hex('#1c1630');
const WARM_INK = hex('#3b1a2b');

/** The shared dark line of the face. Never pure black. */
export const FEATURE = hex('#211c35');

// ---------------------------------------------------------------------------------------------
// Measures: luminance and contrast, as the art director measures them.
// ---------------------------------------------------------------------------------------------

const lin = (v: number): number => {
  const s = v / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
};

export const luminance = (c: Color): number => 0.2126 * lin(red(c)) + 0.7152 * lin(green(c)) + 0.0722 * lin(blue(c));

export const contrast = (a: Color, b: Color): number => {
  const la = luminance(a), lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
};

/** Darkens toward the ink until the wanted contrast on `bg` is reached. */
const darkenTo = (c: Color, bg: Color, ratio: number): Color => {
  let out = c;
  for (let t = 0.1; t <= 1.001 && contrast(out, bg) < ratio; t += 0.1) out = mix(c, FEATURE, t);
  return out;
};

/** The outline of a material: its darkest tint, dark enough never to make a light halo. */
const lineOf = (lo: Color, maxLum = 0.05): Color => {
  let out = mix(lo, INK, 0.45);
  for (let t = 0.5; t <= 0.95 && luminance(out) > maxLum; t += 0.05) out = mix(lo, INK, t);
  return out;
};

/** Additive light: the screen glow lights the material instead of greying it. */
const addLight = (c: Color, l: Color, k: number): Color => rgba(
  Math.min(255, Math.round(red(c) + red(l) * k)),
  Math.min(255, Math.round(green(c) + green(l) * k)),
  Math.min(255, Math.round(blue(c) + blue(l) * k)),
);

/** Lit plane derived from a skin tone, when not given: warm, never grey. */
const warmPlane = (skin: Color): Color => mix(skin, hex('#ffd9b0'), luminance(skin) < 0.12 ? 0.3 : 0.42);

/** Full palette row (SLOT_COUNT colours) for an instance. Never produces pure black. */
export const expandPalette = (p: CharacterPalette): Uint32Array => {
  const out = new Uint32Array(SLOT_COUNT);
  const skinLit = p.skinLight ?? warmPlane(p.skin);
  const darkSkin = luminance(p.skin) < 0.16;
  const darkHair = luminance(p.hair) < 0.12;
  const hairHi = (() => {
    const lum = luminance(p.hair);
    return light(p.hair, lum < 0.05 ? 0.2 : 0.3);
  })();

  out[SLOT.SKIN_HI] = skinLit;
  out[SLOT.SKIN] = p.skin;
  out[SLOT.SKIN_LO] = p.skinDark;
  out[SLOT.SKIN_LN] = lineOf(mix(p.skinDark, WARM_INK, 0.2), 0.075);
  out[SLOT.HAIR_HI] = hairHi;
  out[SLOT.HAIR] = p.hair;
  out[SLOT.HAIR_LO] = p.hairDark;
  out[SLOT.HAIR_LN] = lineOf(p.hairDark);
  out[SLOT.TOP_HI] = light(p.top, 0.2);
  out[SLOT.TOP] = p.top;
  out[SLOT.TOP_LO] = p.topDark;
  out[SLOT.TOP_LN] = lineOf(p.topDark);
  out[SLOT.BOT_HI] = light(p.bottom, 0.16);
  out[SLOT.BOT] = p.bottom;
  out[SLOT.BOT_LO] = p.bottomDark;
  out[SLOT.BOT_LN] = lineOf(p.bottomDark);
  out[SLOT.SHOE_HI] = light(p.shoes, 0.26);
  out[SLOT.SHOE] = p.shoes;
  out[SLOT.SHOE_LO] = shade(p.shoes, 0.28);
  out[SLOT.SHOE_LN] = lineOf(shade(p.shoes, 0.4));
  out[SLOT.ACC_HI] = light(p.accessory, 0.28);
  out[SLOT.ACC] = p.accessory;
  out[SLOT.ACC_LO] = shade(p.accessory, 0.28);
  out[SLOT.ACC_LN] = lineOf(shade(p.accessory, 0.4));
  out[SLOT.SCREEN] = p.screen;
  out[SLOT.SKIN_GLOW] = addLight(skinLit, p.screen, 0.16);
  out[SLOT.TOP_GLOW] = addLight(p.top, p.screen, 0.14);
  // Eyes without whites: the signature of Shelltown's residents. Same dark line on every skin tone.
  out[SLOT.EYE] = FEATURE;
  out[SLOT.EYE_WHITE] = hex('#e2d4c4');
  const mouthBase = mix(p.skinDark, hex('#6d2433'), 0.62);
  out[SLOT.MOUTH] = darkenTo(mouthBase, skinLit, darkSkin ? 2.8 : 2.4);
  out[SLOT.MOUTH_IN] = darkenTo(hex('#6e2a3c'), skinLit, 3);
  // Smile: the teeth are tinted, never a chalk white.
  out[SLOT.TEETH] = mix(hex('#e2d4c4'), skinLit, darkSkin ? 0.12 : 0.05);
  out[SLOT.BLUSH] = mix(skinLit, hex('#e4506a'), darkSkin ? 0.22 : 0.24);
  // Eyebrows: a notch darker than the lit skin, or clearly lighter for white hair.
  out[SLOT.BROW] = luminance(p.hairDark) > luminance(skinLit) ? mix(p.hairDark, skinLit, 0.2) : darkenTo(p.hairDark, skinLit, 2.2);
  // Frame: neutral, never the bright accessory colour. Light on dark skin, dark on light skin.
  // Tortoiseshell on light skin, slate on medium skin, matte gold on dark skin: never a band that eats the gaze.
  // The frame always stands out from the skin, and its tint differs from that of the hair and headwear.
  const hatTone = p.hat ?? mix(p.topDark, hex('#3a3a4e'), 0.5);
  const frames = [
    mix(hex('#cdb07a'), p.accessory, 0.05),
    mix(hex('#7a5650'), p.accessory, 0.06),
    mix(hex('#453a54'), p.accessory, 0.08),
    hex('#9aa3b2'),
    hex('#e8d8b4'),
  ];
  const score = (c: Color): number => {
    const onSkin = contrast(c, skinLit);
    const distinct = Math.min(contrast(c, p.hair), contrast(c, hatTone));
    return (onSkin >= 2.3 ? 10 : 0) + (distinct >= 1.3 ? 5 : 0) + Math.min(onSkin, 2.6);
  };
  const frame = frames.reduce((best, c) => (score(c) > score(best) ? c : best), frames[0]);
  out[SLOT.GLASS] = frame;
  out[SLOT.GLASS_HI] = light(frame, 0.3);
  const hat = p.hat ?? mix(p.topDark, hex('#3a3a4e'), 0.5);
  out[SLOT.HAT_HI] = light(hat, 0.2);
  out[SLOT.HAT] = hat;
  out[SLOT.HAT_LO] = shade(hat, 0.28);
  out[SLOT.HAT_LN] = lineOf(shade(hat, 0.4));
  out[SLOT.EDGE_TOP] = darkHair ? light(p.top, 0.34) : lineOf(p.topDark);
  out[SLOT.EDGE_SKIN] = darkHair ? light(skinLit, 0.2) : lineOf(mix(p.skinDark, WARM_INK, 0.2), 0.075);
  out[SLOT.STEAM] = hex('#f4efe6');
  out[SLOT.STEAM_LO] = hex('#c9c4cf');
  const shirt = p.shirt ?? hex('#f0e8d8');
  out[SLOT.SHIRT] = shirt;
  out[SLOT.SHIRT_LO] = mix(shirt, hex('#6e6580'), 0.3);
  out[SLOT.SHIRT_LN] = lineOf(mix(shirt, hex('#6e6580'), 0.6));
  out[SLOT.CARD_HI] = hex('#e7c58f');
  out[SLOT.CARD] = hex('#d2a56b');
  out[SLOT.CARD_LO] = hex('#ab7d4c');
  out[SLOT.CARD_LN] = hex('#5a3a2c');
  out[SLOT.TAPE] = hex('#f1e1b8');
  out[SLOT.MUG] = hex('#f6efe2');
  out[SLOT.MUG_LO] = hex('#c9bdb6');
  out[SLOT.MUG_LN] = hex('#3e3346');
  out[SLOT.COFFEE] = hex('#5b3a2b');
  out[SLOT.PAPER] = hex('#f8f3e6');
  out[SLOT.PAPER_LO] = hex('#d8cfc0');
  out[SLOT.PAPER_LN] = hex('#4b4258');
  out[SLOT.PAPER_PINK] = hex('#f2bcbc');
  out[SLOT.LEAF] = hex('#67a860');
  out[SLOT.LEAF_LO] = hex('#3f7a50');
  out[SLOT.METAL] = hex('#d9b45c');
  const bag = p.bag ?? hex('#7c5238');
  out[SLOT.BAG_HI] = light(bag, 0.24);
  out[SLOT.BAG] = bag;
  out[SLOT.BAG_LO] = shade(bag, 0.28);
  out[SLOT.BAG_LN] = lineOf(shade(bag, 0.4));
  return out;
};

// ---------------------------------------------------------------------------------------------
// Curated swatches. Each dark tone is shifted in hue toward the cold, never simply darkened.
// ---------------------------------------------------------------------------------------------

export interface Duo { base: Color; dark: Color; lit?: Color }
const duo = (b: string, d: string, l?: string): Duo => ({ base: hex(b), dark: hex(d), lit: l ? hex(l) : undefined });

// The lit plane of dark skin tones is tuned so the features (33, 28, 53) reach at least 3:1 there.
export const SKINS: readonly Duo[] = [
  duo('#f8d9bd', '#e3a88e', '#ffeddb'),
  duo('#f2cca6', '#d69a77', '#fde2c6'),
  duo('#e6b88b', '#c18866', '#f6d2aa'),
  duo('#d7a174', '#ad7259', '#ecbd92'),
  duo('#bd8455', '#905a46', '#d8a273'),
  duo('#9c6946', '#73473b', '#bc865c'),
  duo('#7d5138', '#573431', '#a56e4c'),
  duo('#633f2f', '#452a2b', '#8e5e44'),
];

export const HAIRS: readonly Duo[] = [
  duo('#3f3857', '#2b2540'),   // 0 bluish black
  duo('#5a3d33', '#3f2830'),   // 1 dark brown
  duo('#7e5034', '#573330'),   // 2 chestnut
  duo('#b4633a', '#853d34'),   // 3 copper red
  duo('#d8b26a', '#ab7f48'),   // 4 blond
  duo('#c7c2cf', '#8f8aa3'),   // 5 silver grey
  duo('#c9778f', '#984c72'),   // 6 dyed pink
  duo('#4f9a98', '#2f6c7a'),   // 7 dyed teal
  duo('#6b5aa0', '#463c78'),   // 8 dyed violet
  duo('#352f4a', '#231f35'),   // 9 very dark: the base stays above the outline
  duo('#77738a', '#55516a'),   // 10 salt and pepper
];

export interface Outfit { top: Duo; bottom: Duo; shoes: Color; accessory: Color }
const outfit = (t: string, td: string, b: string, bd: string, s: string, a: string): Outfit =>
  ({ top: duo(t, td), bottom: duo(b, bd), shoes: hex(s), accessory: hex(a) });

// Manhattan: charcoal, navy, camel, flannel, oxblood. A touch of colour, not a village.
export const OUTFITS: readonly Outfit[] = [
  outfit('#3f6a9e', '#2c4b7a', '#3c3f5c', '#282a45', '#7a4a36', '#d9a441'),   // 0 blue shirt, mustard cord
  outfit('#b04a42', '#823239', '#3f4b6b', '#2a3250', '#3b3145', '#e4cfa0'),   // 1 brick, navy
  outfit('#3c7a70', '#28595f', '#cdb998', '#a08d74', '#6e4a36', '#d9775c'),   // 2 teal, sand
  outfit('#d4a641', '#a57a33', '#47506e', '#2f3552', '#e4dbc8', '#3e6e9e'),   // 3 mustard, slate
  outfit('#6e4a7c', '#4e3460', '#39384f', '#262539', '#a55a45', '#e0b95a'),   // 4 plum
  outfit('#e6dcc6', '#bdae9c', '#4a6a8c', '#324c6c', '#54403c', '#c4553f'),   // 5 ecru, denim
  outfit('#3f6a58', '#2c4c45', '#6b5a4a', '#4c3f38', '#2f2f40', '#d9b45c'),   // 6 fir green, velvet
  outfit('#4b5270', '#343a56', '#8f94a6', '#696e84', '#2e2d3f', '#c04c48'),   // 7 grey suit
  outfit('#a93f5c', '#7e2f4d', '#2f3550', '#1f2339', '#e0d5c0', '#6aa3b8'),   // 8 raspberry
  outfit('#6e94b4', '#4f7296', '#e4dac6', '#b9ac9a', '#4a5470', '#d97752'),   // 9 sky
  outfit('#a95f3c', '#7f4136', '#55665f', '#3a4a4b', '#39333f', '#d6bf7a'),   // 10 brick, khaki
  outfit('#34405f', '#242c47', '#34405f', '#242c47', '#6b4436', '#d8a63c'),   // 11 navy suit
  outfit('#c29a68', '#94704c', '#3b3f55', '#282b3d', '#4a3530', '#8c2f39'),   // 12 camel
  outfit('#3a3648', '#28253a', '#3a3648', '#28253a', '#7a3e36', '#c9b28a'),   // 13 all black, as New York demands
  outfit('#8c3a42', '#652a38', '#454a5c', '#2f3344', '#2f2c3a', '#d8c7a0'),   // 14 oxblood
  outfit('#8b8fa0', '#65697d', '#3e4154', '#2a2c3d', '#2e2b38', '#c8574f'),   // 15 grey flannel
];

/** Headwear tints: charcoal, navy, camel, and a few muted ones. Never straw yellow. */
export const HATS: readonly Color[] = [
  hex('#43465a'), hex('#2f3c5e'), hex('#a98458'), hex('#6d3a3e'), hex('#3d5a50'), hex('#7a7588'),
];

/** Fedora: charcoal, navy or camel only. */
export const FELT_HATS: readonly Color[] = [hex('#43465a'), hex('#2f3c5e'), hex('#a98458')];

/** Shirts and t-shirts under a jacket. */
export const SHIRTS: readonly Color[] = [
  hex('#f0e8d8'), hex('#dbe6ef'), hex('#efdcd6'), hex('#e3e0d4'), hex('#cfd6c4'),
];

/** Default screen glow: calm blue, low value. The "error" state makes it turn red. */
export const SCREEN_CALM = hex('#8fc7e0');
export const SCREEN_ERROR = hex('#e88a78');

// The world's ambiences: morning (1b), afternoon (1a), golden hour (1c) and night, all drawn from the master palette
// (palette.ts). The materials (brick, stone, oak, brass, jade, steel, the characters) are the same ramp steps in every light:
// only the light changes (sky, clouds, the city behind the bay window, the sun's tint, the shade, the window light). Night
// sinks towards the onyx and the night ramp. The `light` texts describe the rules the engine applies (nyc.ts).
// No colour is written here: every value is a ramp step, or a mix of two steps where a material needs a finer shade
// (floor boards, felt, a skin tone).
import { RAMPS, mixHex as mix } from './palette.ts';

const { onyx: O, stone: S, brass: B, brick: K, oak: W, jade: J, steel: L, night: N, mineral: M, paleOak: P, masonry: A, glazing: G } = RAMPS;

/** A flat rug: its colour, a few threads barely darker, a darker edge; lighter in the sun patches. */
const felt = (c: string, edge: string): { type: 'felt'; c: string[]; l: string[] } => {
  const shade = [c, mix(c, edge, 0.15), edge];
  return { type: 'felt', c: shade, l: shade.map((x) => mix(x, S[5], 0.2)) };
};
/** Oak boards: the board, a second board barely darker, the seam. */
const boards = (board: string, seam: string): string[] => [board, mix(board, seam, 0.12), mix(board, seam, 0.4)];
const olive = mix(mix(S[2], J[2], 0.18), B[2], 0.22);
const rust = mix(A[2], P[2], 0.4), slate = mix(L[1], S[3], 0.5);
const warmGrey = mix(M[3], P[2], 0.45);

/** The characters' shirts, the same in every light (the agent colours of the interface, tokens.css --agent-1…7, are these steps). */
const SHIRTS = [K[3], L[3], B[3], J[3], W[3], S[5], L[5]];

/** What stays the same all day: the building's materials, its furniture, its people. */
const MATERIALS = {
  // The city keeps its own material roles: calming the office never bleaches Manhattan's brick or wooden water towers.
  city: {
    roof: S[1], street: M[0], copper: J[3],
    stone: [A[4], S[3], S[5]], brick: [A[2], A[1], A[3]], steel: [G[1], G[0], G[2]],
    wood: [W[3], W[4], W[2], W[1]], glass: [G[2], G[3]],
    // Facades: body, cool shade, warm light. Selection is seeded per building, independent of the ambience.
    facades: [[A[2], A[0], A[3]], [A[1], A[0], A[2]], [A[4], S[2], S[5]], [S[3], S[0], A[4]], [G[1], G[0], G[3]], [G[0], L[0], G[2]]],
  },
  taxi: B[4],
  brick: [A[2], A[1], A[3], S[3]], stone: [M[4], M[3], M[5]], steel: [M[1], M[0], M[2]], brass: [B[3], B[2], B[4]],
  // Office partitions have black steel frames; the bay window's steel and the skyline keep their existing colours.
  frame: [O[1], O[0], M[0]],
  wains: [S[4], P[1]], wood: [P[2], P[3], P[1], M[1]],
  floor: {
    // Honey oak long planks: warm wood in shade as well as in the sun, softened with unfinished oak.
    circ: { type: 'boards', c: boards(mix(W[4], P[2], 0.35), W[3]), l: boards(mix(W[5], P[3], 0.3), W[4]) },
    main: felt(olive, O[5]), lib: felt(rust, A[1]), work: felt(slate, L[1]),
    meet: felt(warmGrey, P[1]),
    pause: felt(mix(P[2], S[4], 0.3), P[1]), mingle: felt(olive, O[5]),
    hotdesks: felt(mix(P[1], M[3], 0.5), P[0]),
    rug: { type: 'rug', c: [olive, O[5], P[2]], l: [mix(olive, S[5], 0.2), O[5], P[3]] },
  },
  fabric: [W[3], W[1]], fabric2: [O[5], J[0]], chair: [M[1], M[0]], plant: [J[2], J[3], J[4]], pot: [A[1], P[0]],
  cream: S[5], paper: S[5], screen: [L[0], N[1]], code: [J[4], B[4], K[4], L[5]], glass: [G[3], M[5]],
  ink: RAMPS.graphite[0], shadow: N[2], lamp: B[2],
  skins: [K[5], W[4], W[2], W[1], mix(K[5], S[5], 0.45)], hairs: [W[0], K[1], B[3], K[2], S[3], L[0]],
  shirts: SHIRTS, pants: [L[1], W[1], N[2]],
};

/** An ambience: the materials, and the light of one moment of the day. */
export type Theme = typeof MATERIALS & {
  name: string; tag: string; light: string[]; seed: number;
  /** Where the sun comes in: the left wall, the right wall, or the bay window (the sun in frame). */
  sun: 'L' | 'R' | 'B';
  sky: string[]; sunDisk: string | null; sunGlow: string | null; cloud: string[]; haze: string; far: string[]; mid: string[]; near: string[];
  win: string; sunTint: string; beamA: number; shadowVec: number[]; lampsOn?: number[][]; night?: boolean;
};

// prettier-ignore
export const DIRECTIONS: Record<string, Theme> = {
  '1a': {
    ...structuredClone(MATERIALS),
    name: 'Afternoon brass', tag: 'West sun, 3:30 pm · honey oak, exposed brick and black steel under a pale gold light', sun: 'L', seed: 7,
    sky: [L[3], L[5], L[6], S[4]], sunDisk: null, sunGlow: null,
    cloud: [S[5], S[4], B[5]], haze: L[6], far: [S[2], S[3]], mid: [S[1], S[0], S[3]], near: [K[1], K[0], K[2]],
    win: B[5], sunTint: B[5], beamA: .13, shadowVec: [14, 3],
    light: ['Source: west sun at 35°, entering through four windows cut into the left wall (visible as glazing on the brick coping).', 'Floor patches: parallelograms 16 u long, slope of 0.18 u towards the camera per u. Bayer dither over the last 7 u. A mullion splits each patch in two.', 'Cast shadows: vector (+14, +3) px per u of height, visible only inside the patches. Out of the sun, no cast shadow, only the contact shadow.', 'Beams: a veil of the sun tint from 13% to 0%, from the window to the floor, with 1 px of sparkling dust.', 'North bay window: diffuse light, clear blue sky, cities lit from the left (30% of each building\'s width).', 'Fabric and skin: shadow = 30% blend towards the shade (night 2); light = 30% blend towards the sun tint.']
  },
  '1b': {
    ...structuredClone(MATERIALS),
    name: 'Morning stone', tag: 'East sun, 9 am · the same materials under a cool ivory light', sun: 'R', seed: 13,
    sky: [L[3], L[5], L[6], K[5]], sunDisk: null, sunGlow: null,
    cloud: [S[5], S[4], B[5]], haze: L[6], far: [S[3], S[4]], mid: [S[1], S[0], S[4]], near: [K[1], K[0], K[2]],
    win: S[5], sunTint: S[5], beamA: .12, shadowVec: [-14, 3],
    light: ['Source: east sun, low, at 25°, entering through the right wall. Fresh morning: the light is ivory, not golden.', 'Floor patches: same geometry as 1a, mirrored (slope 0.18, 16 u).', 'Cast shadows: (−14, +3) px per u of height.', 'City: pale haze, facades lit from the right, few lit windows (5%). Sky from steel blue to peach at the horizon.', 'Objects: light edge on the right, dark edge on the left.']
  },
  '1c': {
    ...structuredClone(MATERIALS),
    name: 'Golden hour', tag: 'Setting sun over the bay, 7 pm · backlit city, honey light, lamps on', sun: 'B', seed: 5,
    sky: [L[3], K[5], W[5], B[5]], sunDisk: B[5], sunGlow: B[4],
    cloud: [K[5], L[3], B[5]], haze: K[5], far: [W[4], K[5]], mid: [L[2], L[1], W[5]], near: [L[1], L[0], W[4]],
    win: W[5], sunTint: W[5], beamA: .07, shadowVec: [8, 22],
    lampsOn: [[171, 103, 22], [71, 118, 24], [131, 78, 26], [399, 104, 22], [451, 110, 20]],
    light: ['Source: the sun itself, visible in the bay window, low on the horizon to the left. It is the only direction where the source is in frame.', 'Floor patches: one per pane (16 in total), they start at the foot of the bay window towards the camera: 11 u long, drift of +0.5 u to the right per u. The mullions draw shadow stripes.', 'Long cast shadows: (+8, +22) px per u of height. A 1.8 u shelf casts a 40 px shadow.', 'Backlit city: facades in steel shade, a honey rim on the left edge and the roof, 30% of windows lit. Clouds lit from below.', 'Lit lamps: additive halo of the sun tint at 16%, radius 20–26 px. Bay window beams very light (7%) so as not to veil the room.']
  }
};

/** Night: the golden hour's room with no sun, its sky and city sunk into the night ramp. A fresh copy on each call. */
export const nightDirection = (): Theme => ({
  ...(JSON.parse(JSON.stringify(DIRECTIONS['1c'])) as Theme), name: 'Night',
  sky: [N[0], N[1], N[2], N[3]], sunDisk: null, sunGlow: null, cloud: [N[2], N[1], N[3]], haze: N[1],
  far: [N[2], N[3]], mid: [N[1], N[0], N[4]], near: [N[1], N[0], N[3]], beamA: 0, night: true, shadowVec: [0, 4],
});

/** Theme of the moment, a fresh copy (the world writes into it): morning (1b), afternoon (1a), golden hour (1c), night (derived
 *  from 1c, no sun). `forced`: the ambience chosen in the settings, which wins over the hour ('nuit': the night). */
export function directionFor(hour: number, forced: string): { key: string; T: Theme } {
  const pick = (k: string): Theme => JSON.parse(JSON.stringify(DIRECTIONS[k])) as Theme;
  if (forced === '1b' || forced === '1a' || forced === '1c') return { key: forced, T: pick(forced) };
  if (forced === 'nuit') hour = 23;
  if (hour >= 6 && hour < 12) return { key: '1b', T: pick('1b') };
  if (hour >= 12 && hour < 17.5) return { key: '1a', T: pick('1a') };
  if (hour >= 17.5 && hour < 21) return { key: '1c', T: pick('1c') };
  return { key: 'nuit', T: nightDirection() };
}

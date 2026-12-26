// The poses: each frame is a key of the puppet. The durations are grouped here so they stay tunable.
// Principles held everywhere: anticipation, ease-out, offset between the parts, one-frame lag for whatever trails.
// Each key pose is drawn for itself: arms follow a path in regular steps, never a rotation,
// and keep their length to within two pixels.
import type { Arm, BodyView, Foot, Key, MorphDef } from './rig.ts';

type BasePoseId =
  | 'walk_s' | 'walk_n' | 'walk_e' | 'walk_w'
  | 'idleA_s' | 'idleA_n' | 'idleA_e' | 'idleA_w'
  | 'idleB_s' | 'idleB_n' | 'idleB_e' | 'idleB_w'
  | 'idleC_s' | 'idleC_n' | 'idleC_e' | 'idleC_w'
  | 'sit_type' | 'sit_read' | 'sit_idle'
  | 'raise' | 'sit_raise'
  | 'stand_up' | 'sit_down'
  | 'stretch' | 'sit_stretch'
  | 'yawn' | 'sit_yawn'
  | 'drink' | 'sit_drink'
  | 'chat_s' | 'chat_e' | 'chat_w'
  | 'celebrate' | 'sit_celebrate'
  | 'scratch' | 'sit_scratch'
  | 'sleep_sit' | 'sleep_slump'
  | 'carry_s' | 'carry_n' | 'carry_e' | 'carry_w'
  | 'sofa'
  | 'sit_turn' | 'sit_type_turn' | 'sleep_fall' | 'pack';

/**
 * How the set shows a seated agent: `DeskSlot.view`, same values.
 * - `dos`: camera side, facing their screen, the backrest in front of them; the screen above their head stays readable;
 * - `dos-gauche`, `dos-droite`: same, the head turned towards an offset screen: their profile is visible;
 * - `gauche`, `droite`: in profile, at a shared table, screen turned towards them;
 * - `face`: at the north of the desk, behind the back of their screen: their face and shoulders are visible.
 */
export type SeatView = 'dos' | 'dos-gauche' | 'dos-droite' | 'gauche' | 'droite' | 'face';

export type SeatedPoseId =
  | 'sit_type' | 'sit_read' | 'sit_idle' | 'sit_raise' | 'sit_stretch' | 'sit_yawn' | 'sit_drink'
  | 'sit_celebrate' | 'sit_scratch' | 'sleep_sit' | 'sleep_slump' | 'stand_up' | 'sit_down'
  | 'sit_turn' | 'sit_type_turn' | 'sleep_fall' | 'pack';

export type SeatSuffix = '_g' | '_dos' | '_dos_d' | '_dos_g' | '_pro_d' | '_pro_g';

export type PoseId = BasePoseId | `${SeatedPoseId}${SeatSuffix}`;

export interface PoseSpec {
  id: PoseId;
  label: string;
  /** Loop: the last frame leads back into the first. */
  loop: boolean;
  /** Mirror frame of `e`: the same drawing flipped, painted with the light from the other side. */
  mirror?: boolean;
  frames: readonly Key[];
  /** Duration of each frame, in milliseconds. */
  ms: readonly number[];
  /** Base trail of the hair locks (profile walk: they float behind). */
  baseTrail?: readonly [number, number];
}

const REST: Arm = {};
const STAND: readonly [Foot, Foot] = [{}, {}];
const STAND_E: readonly [Foot, Foot] = [{ x: 1 }, { x: 0 }];

// ---------------------------------------------------------------------------------------------
// Walk: contact (the body goes down), passing (the body rises), then the other leg.
// From the front and the back, the legs stay parallel: a raised foot shortens the leg, without ever crossing.
// ---------------------------------------------------------------------------------------------

const walkFront = (view: 's' | 'n'): Key[] => {
  const fwd: Arm = { dy: 1 };
  const bak: Arm = { dy: -1 };
  const mid: Arm = {};
  return [
    { view, bob: 0, sway: -1, feet: [{}, { lift: 1 }], arms: [fwd, bak] },
    { view, bob: -1, sway: -1, feet: [{}, { lift: 2 }], arms: [mid, mid], face: { look: -1 } },
    { view, bob: 1, feet: [{}, {}], arms: [mid, mid] },
    { view, bob: 0, sway: 1, feet: [{ lift: 1 }, {}], arms: [bak, fwd] },
    { view, bob: -1, sway: 1, feet: [{ lift: 2 }, {}], arms: [mid, mid], face: { look: 1 } },
    { view, bob: 1, feet: [{}, {}], arms: [mid, mid] },
  ];
};

const walkSide = (): Key[] => {
  const view = 'e' as const;
  const a = (dx: number, dy = 0): Arm => ({ dx, dy });
  return [
    // Contact: heel forward, toe behind, the body at its lowest.
    { view, bob: 1, feet: [{ x: -4, kind: 'toe' }, { x: 3, kind: 'heel' }], arms: [a(2), a(-2)] },
    // The front foot lands, the back foot leaves the ground.
    { view, bob: 0, feet: [{ x: -3, lift: 2, kind: 'tip' }, { x: 1 }], arms: [a(1), a(-1)] },
    // Passing: the body at its highest.
    { view, bob: -1, feet: [{ x: 1, lift: 3, kind: 'tip' }, { x: -1 }], arms: [a(0), a(0)] },
    { view, bob: 1, feet: [{ x: 3, kind: 'heel' }, { x: -4, kind: 'toe' }], arms: [a(-2), a(2)] },
    { view, bob: 0, feet: [{ x: 1 }, { x: -3, lift: 2, kind: 'tip' }], arms: [a(-1), a(1)] },
    { view, bob: -1, feet: [{ x: -1 }, { x: 1, lift: 3, kind: 'tip' }], arms: [a(0), a(0)] },
  ];
};

// ---------------------------------------------------------------------------------------------
// Standing idles: three different characters, so that not everyone moves at the same time.
// ---------------------------------------------------------------------------------------------

/** Variant A: breathing. The shoulders rise first, the head follows one frame later. */
const idleA = (view: 's' | 'n' | 'e'): Key[] => {
  const feet = view === 'e' ? STAND_E : STAND;
  const arms: readonly [Arm, Arm] = [REST, REST];
  return [
    { view, feet, arms },
    { view, feet, arms, chest: -1, hdy: 1 },
    { view, feet, arms, chest: -1 },
    { view, feet, arms, hdy: -1, face: { eyes: 'blink' } },
  ];
};

/** Hand resting on the hip: a single pose, everywhere. The elbow sticks out, a one-pixel hole under the arm. */
const onHip: Arm = {
  hand: 'fist',
  path: (m: MorphDef) => {
    const hipRow = m.hip - m.shoulder;
    return [[m.armO + 3, hipRow - 2], [m.armO, hipRow]];
  },
  holes: (m: MorphDef) => [[m.armO + 1, m.hip - m.shoulder - 2]],
};

/** Variant B: the weight shifts from one leg to the other, the gaze follows. */
const idleB = (view: 's' | 'n' | 'e'): Key[] => {
  if (view === 'e') {
    const a: Arm = { dx: 1 };
    return [
      { view, feet: STAND_E, arms: [a, a] },
      { view, feet: [{ x: 1 }, { x: -1 }], arms: [a, a], sway: -1 },
      { view, feet: [{ x: 1 }, { x: -1 }], arms: [a, REST], sway: -1, face: { lookY: -1 } },
      { view, feet: STAND_E, arms: [a, a], hdx: -1 },
    ];
  }
  return [
    { view, feet: STAND, arms: [REST, REST], face: { look: 0 } },
    { view, feet: STAND, arms: [REST, REST], sway: 1, face: { look: 1 } },
    { view, feet: STAND, arms: [REST, onHip], sway: 1, face: { look: 1, brow: 'up' } },
    { view, feet: STAND, arms: [REST, REST], face: { look: -1 } },
  ];
};

/** Variant C: hands behind the back, rocking on the heels while whistling. */
const idleC = (view: 's' | 'n' | 'e'): Key[] => {
  if (view === 'e') {
    const a: Arm = { dx: -2, dy: -1, hand: 'fist' };
    return [
      { view, feet: STAND_E, arms: [a, a], face: { mouth: 'o' } },
      { view, feet: [{ x: 1, kind: 'toe' }, { x: 0, kind: 'toe' }], arms: [a, a], bob: -1, face: { mouth: 'o', lookY: -1 } },
      { view, feet: STAND_E, arms: [a, a], face: { mouth: 'o' } },
      { view, feet: [{ x: 1, kind: 'heel' }, { x: 0, kind: 'heel' }], arms: [a, a], hdx: -1, face: { mouth: 'flat' } },
    ];
  }
  const back = view === 'n';
  // From the front, the forearms pass behind the back. From behind, the hands meet in the small of the back.
  const armF: Arm = { behind: true, hand: 'none', dy: -2 };
  const armN = (s: number): Arm => ({
    hand: 'fist',
    path: (m: MorphDef) => [[m.armO, 4], [1 + s, m.hip - m.shoulder]],
  });
  const armL = back ? armN(0) : armF;
  const armR = back ? armN(1) : armF;
  return [
    { view, feet: STAND, arms: [armL, armR], face: { mouth: 'o' } },
    { view, feet: STAND, arms: [armL, armR], bob: -1, face: { mouth: 'o', lookY: -1 } },
    { view, feet: STAND, arms: [armL, armR], face: { mouth: 'o', look: 1 } },
    { view, feet: STAND, arms: [armL, armR], hdy: 1, face: { mouth: 'flat', look: -1 } },
  ];
};

// ---------------------------------------------------------------------------------------------
// Standing and seated gestures: a raised arm stays outside the silhouette of the head.
// ---------------------------------------------------------------------------------------------

/** Column of a raised arm: three columns further than the shoulder, outside the silhouette of the head. */
const upO = (m: MorphDef): number => Math.max(m.armStart + 3, 6);

/** Arm raised straight up: six rows of regular steps, then a straight rise up to row `y`. */
const upArm = (y: number, hand: Arm['hand'] = 'open'): Arm => ({
  hand, over: true,
  // A short arm rises less high: the arm length stays the same in all poses, to within two pixels.
  path: (m: MorphDef) => [[upO(m), -5], [upO(m), Math.min(-5, y + 8 - m.armLen)]],
});

/** Bent arm: the elbow sticks out at shoulder height, the forearm goes straight up. A single angle, crisp. */
const bentArm = (y: number, hand: Arm['hand'] = 'palm'): Arm => ({
  hand, over: true,
  path: (m: MorphDef) => [[upO(m), 2], [upO(m), y]],
});

/** Forearm folded against the arm: the elbow stays low, the hand rises to the shoulder. */
const foldedArm = (y: number, hand: Arm['hand'] = 'fist', over = true): Arm => ({
  hand, over,
  path: () => [[5, 4], [5, y]],
});

const FRONT_ARMS = { up: upArm, bent: bentArm };

type KeyPart = Partial<Key> & Pick<Key, 'arms'>;
type Wrap = (o: KeyPart) => Key;

const standing = (feet: readonly [Foot, Foot] = STAND): Wrap => (o) => ({ view: 's', feet, ...o });

const raiseKeys = (wrap: Wrap, other: Arm, up: (y: number) => Arm, bent: (y: number) => Arm, glow: number, lean = 0): Key[] => [
  wrap({ bob: 1, hdx: lean, arms: [other, bent(-1)], face: { brow: 'up', mouth: 'o', look: 1, glow } }),
  wrap({ chest: -1, hdx: lean, arms: [other, up(-8)], face: { brow: 'up', mouth: 'open', glow } }),
  wrap({ hdy: 1, hdx: lean, arms: [other, up(-7)], face: { brow: 'up', mouth: 'talk', glow } }),
];

const stretchKeys = (wrap: Wrap, a: { up: typeof upArm; bent: typeof bentArm }, lean = 0): Key[] => {
  const low: Arm = a.bent(-3, 'fist');
  const mid: Arm = a.up(-5, 'fist');
  const top: Arm = a.up(-8);
  const rel: Arm = a.bent(-2);
  return [
    // The elbows open, the fists rise to ear height: the arms stay clear of the face.
    wrap({ hdx: lean, arms: [low, low], face: { eyes: 'closed', mouth: 'flat' } }),
    // The arms shoot upwards, on each side of the head.
    wrap({ hdx: lean, chest: -1, arms: [mid, mid], face: { eyes: 'closed', mouth: 'o' } }),
    // At the very top: hold, stretching the whole chest.
    wrap({ hdx: lean, chest: -1, hdy: -1, arms: [top, top], face: { eyes: 'closed', mouth: 'yawn', tilt: -1 } }),
    // Release: the arms come back down, opening out, a smile.
    wrap({ hdx: lean, arms: [rel, rel], face: { eyes: 'happy', mouth: 'smile' } }),
  ];
};

const yawnKeys = (wrap: Wrap, other: Arm, fist: (y: number) => Arm = (y) => foldedArm(y)): Key[] => [
  // The fist rises near the chin, never hiding the mouth: the yawn reads by itself.
  wrap({ arms: [other, fist(1)], face: { eyes: 'half', mouth: 'yawnS' } }),
  wrap({ hdy: -1, arms: [other, fist(0)], face: { eyes: 'closed', mouth: 'yawn', tilt: -1, noNose: true } }),
  wrap({ hdy: -1, chest: -1, arms: [other, fist(-1)], face: { eyes: 'closed', mouth: 'yawnBig', brow: 'worry', tilt: -1, noNose: true } }),
  wrap({ hdy: 1, arms: [other, fist(2)], face: { eyes: 'half', mouth: 'sip' } }),
];

const drinkKeys = (
  wrap: Wrap, other: Arm,
  hold: (y: number) => Arm = (y) => foldedArm(y),
  mug: (lift: number, steam?: number) => Key['props'] = (lift, steam) => [{ kind: 'mug', hand: 1, dx: -6, dy: -2 - lift, steam }],
  sip: Arm = hold(-3),
): Key[] => [
  // The mug at chest height: the steam rises, looking into it.
  wrap({ arms: [other, hold(2)], props: mug(0, 0), face: { lookY: 1, mouth: 'flat' } }),
  // It rises, the head starts to tilt back.
  wrap({ hdy: -1, arms: [other, hold(0)], props: mug(0), face: { eyes: 'closed', mouth: 'flat', tilt: -1, noNose: true } }),
  // Drinking: the mug hides the lower face, the head is tilted back.
  wrap({ hdy: -1, chest: -1, arms: [other, sip], props: mug(1), face: { eyes: 'closed', mouth: 'hidden', tilt: -1, noNose: true } }),
  // Sigh of contentment: the mug comes back down.
  wrap({ hdy: 1, arms: [other, hold(2)], props: mug(0, 1), face: { eyes: 'happy', mouth: 'smile' } }),
];

const scratchKeys = (wrap: Wrap, other: Arm, hand: (y: number) => Arm = (y) => bentArm(y, 'fist'), lean = 1): Key[] => [
  // The hand reaches the temple from the outside, the elbow stays raised.
  wrap({ hdx: lean, arms: [other, hand(-3)], face: { brow: 'worry', mouth: 'flat', look: 1 } }),
  wrap({ hdx: lean, arms: [other, hand(-4)], face: { brow: 'worry', mouth: 'o', look: 1 } }),
  wrap({ hdx: lean, hdy: 1, arms: [other, hand(-3)], face: { brow: 'worry', mouth: 'flat', look: 1, lookY: -1 } }),
  wrap({ hdx: lean, arms: [other, hand(-4)], face: { brow: 'worry', mouth: 'o', eyes: 'blink' } }),
];

// ---------------------------------------------------------------------------------------------
// Standing
// ---------------------------------------------------------------------------------------------

const raise = (): Key[] => [
  { view: 's', feet: STAND, bob: 1, arms: [REST, bentArm(-1)], face: { brow: 'up', mouth: 'o', look: 1 } },
  { view: 's', feet: STAND, chest: -1, lean: -1, arms: [REST, upArm(-8)], face: { brow: 'up', mouth: 'open' } },
  { view: 's', feet: STAND, hdy: 1, lean: -1, arms: [REST, upArm(-7)], face: { brow: 'up', mouth: 'talk' } },
];

// ---------------------------------------------------------------------------------------------
// Seated: four ways of seeing the same person at the same workstation, one set of arms for each.
// The whole body stays a single card placed at the seat: the set cuts it at the right height.
// ---------------------------------------------------------------------------------------------

const SIT_FEET: readonly [Foot, Foot] = [{}, {}];

interface SeatRig {
  /** Body view, standing as well as seated. */
  view: BodyView;
  /** Feet when they get up. */
  feet: readonly [Foot, Foot];
  /** Screen glow on the face. */
  glow: number;
  /** Head when looking at their screen, when looking elsewhere, and when a visitor arrives. */
  work: Wrap;
  free: Wrap;
  turnHead: 'q' | 'p';
  /** Hands on the keyboard, at rest, pushed or raised. Index 0 is the left arm, or the far arm in profile. */
  K: Arm;
  KD: Arm;
  KU: Arm;
  LAP: Arm;
  /** Raised arms: the head leans back by `lean` if needed to clear the face. */
  up: typeof upArm;
  bent: typeof bentArm;
  lean: number;
  /** The arm that rises is the one on the side opposite the face. */
  awayArm?: boolean;
  /** Fist at the chin, mug rising, sip. */
  fist: (y: number) => Arm;
  hold: (y: number) => Arm;
  sip: Arm;
  mug: (lift: number, steam?: number) => Key['props'];
  scratch: (y: number) => Arm;
  scratchLean: number;
  read: (f: 0 | 1) => KeyPart;
  /** The box, at the last frame of `pack`. */
  carry: Partial<Key> & Pick<Key, 'arms' | 'props'>;
  /** Dozing off: the head drops, the bubble comes out of the nose. */
  doze: Partial<Key>;
  dozeBubble: { x: number; y: number };
  fall: readonly [Partial<Key>, Partial<Key>];
  slump: (o: Partial<Key>) => Key;
  slumpBubble: { x: number; y: number };
}

const seat = (view: BodyView, head: Key['head'], extra: Partial<Key> = {}): Wrap => (o) => ({ view, head, seated: true, feet: SIT_FEET, ...extra, ...o });

const READ_FACE = { lookY: 1, brow: 'calm', mouth: 'flat', noNose: true } as const;
const READ_FACE2 = { eyes: 'half', lookY: 1, brow: 'calm', mouth: 'smile', noNose: true } as const;

const carryArm: Arm = { hand: 'fist', handFore: true, path: (m: MorphDef) => [[m.armO, m.hip - m.shoulder + 2]] };
const carryBackArm: Arm = { hand: 'none', path: (m: MorphDef) => [[m.armO, 6]] };
const BOX_DY = -4;

const DOZE_FACE = { eyes: 'closed', mouth: 'flat', brow: 'calm', tilt: 1, noNose: true } as const;

// ------ From the front: the screen hides everything below the shoulders, the arms only appear when raised.

const FACE_ARM: Arm = { hand: 'none', path: (m: MorphDef) => [[m.armO, 7]] };
const faceRig = (): SeatRig => {
  const w = seat('s', 's');
  return {
    view: 's', feet: STAND, glow: 2, work: w, free: w, turnHead: 'p',
    K: FACE_ARM, KD: FACE_ARM, KU: FACE_ARM, LAP: FACE_ARM,
    up: upArm, bent: bentArm, lean: 0,
    fist: (y) => foldedArm(y),
    hold: (y) => foldedArm(y),
    sip: foldedArm(-3),
    mug: (lift, steam) => [{ kind: 'mug', hand: 1, dx: -6, dy: -2 - lift, steam }],
    scratch: (y) => bentArm(y, 'fist'),
    scratchLean: 1,
    read: (f) => ({ arms: [FACE_ARM, FACE_ARM], hdy: 1, chest: f ? -1 : 0, face: f ? { ...READ_FACE2 } : { ...READ_FACE } }),
    carry: { view: 's', arms: [carryArm, carryArm], props: [{ kind: 'carton', dx: 0, dy: BOX_DY }], feet: STAND },
    doze: { hdy: 2 },
    dozeBubble: { x: 11, y: 7 },
    fall: [{ hdy: 5 }, { hdy: 7, bob: 1 }],
    slump: (o) => ({ view: 's', seated: true, slump: true, feet: SIT_FEET, arms: [FACE_ARM, FACE_ARM], hdy: 10, ...o }),
    slumpBubble: { x: 11, y: -2 },
  };
};

// ------ From behind: the elbows spread, the forearm runs to the keyboard, hidden by the body and the head.

const elbow = (d: number): Arm => ({ hand: 'none', path: (m: MorphDef) => [[m.armStart + 2, 5 + d]] });
const BACK_LAP: Arm = { hand: 'none', path: (m: MorphDef) => [[m.armO, 7]] };
/** The arm rises to the face: the hand disappears behind the head. */
const behindHead = (y: number): Arm => ({ hand: 'none', underHead: true, path: () => [[5, 4], [5, y]] });
/** The mug, held beside the head. */
const backMug = (lift: number, steam?: number): Key['props'] => [{ kind: 'mug', hand: 1, dx: 1, dy: -3 - lift, steam, flip: true }];

const backRig = (head: 'n' | 'e'): SeatRig => {
  const w = seat('n', head);
  const profile = head === 'e';
  return {
    view: 'n', feet: STAND, glow: profile ? 1 : 0, work: w, free: w, turnHead: profile ? 'q' : 'p',
    K: elbow(0), KD: elbow(1), KU: elbow(-1), LAP: BACK_LAP,
    up: upArm, bent: bentArm, lean: 0, awayArm: profile,
    fist: (y) => (profile ? foldedArm(y) : behindHead(y)),
    hold: (y) => foldedArm(y),
    // From behind, the sip happens in front of the face: only the elbow shows. In profile, the mug touches the lips.
    sip: profile ? foldedArm(-2) : behindHead(-3),
    mug: profile ? backMug : (lift, steam) => (lift > 0 ? [] : backMug(lift, steam)),
    scratch: (y) => bentArm(y, 'fist'),
    scratchLean: 1,
    read: (f) => ({ arms: [elbow(0), elbow(0)], hdy: 1, chest: f ? -1 : 0, face: f ? { ...READ_FACE2 } : { ...READ_FACE } }),
    carry: { view: 'n', arms: [carryBackArm, carryBackArm], props: [{ kind: 'carton', dx: 0, dy: BOX_DY, behind: true }], feet: STAND },
    doze: { hdy: 2 },
    dozeBubble: { x: 12, y: 6 },
    fall: [{ hdy: 2 }, { hdy: 3, bob: 1 }],
    slump: (o) => ({ view: 'n', seated: true, slump: true, feet: SIT_FEET, arms: [BACK_LAP, BACK_LAP], hdy: 2, ...o }),
    slumpBubble: { x: 12, y: 3 },
  };
};

// ------ In profile: hands on the keyboard, just above the desk top. The raised arm passes in front of the face, the head leans back.

const SIDE_K: Arm = { abs: true, hand: 'key', path: [[0, 18], [6, 16]] };
const SIDE_KD: Arm = { abs: true, hand: 'key', path: [[0, 18], [6, 17]] };
const SIDE_KU: Arm = { abs: true, hand: 'key', path: [[0, 18], [6, 15]] };
const SIDE_LAP: Arm = { hand: 'fist', path: [[0, 4], [3, 5]] };
const sideUp = (y: number, hand: Arm['hand'] = 'open'): Arm => ({
  hand, over: true,
  // The arm passes in front of the leaning-back face, and the hand sticks out above the skull: a gesture that reads from afar.
  path: (m: MorphDef) => [[2, 0], [5, -3], [5, Math.min(-3, y + 6 - m.armLen)]],
});
const sideBent = (y: number, hand: Arm['hand'] = 'palm'): Arm => ({ hand, over: true, path: [[4, 2], [5, 1], [5, y]] });
const sideFist = (y: number): Arm => ({ hand: 'fist', over: true, path: [[1, 4], [5, y]] });
const sideMug = (lift: number, steam?: number): Key['props'] => [{ kind: 'mug', hand: 1, dx: 1, dy: -3 - lift, steam, flip: true }];
const sideBook: Arm = { abs: true, hand: 'fist', path: [[0, 18], [5, 16]] };

const sideRig = (): SeatRig => {
  const w = seat('e', 'e', { glow: 1 });
  const sl = seat('e', 'e');
  const onTable: Arm = { hand: 'fist', path: [[0, 3], [6, 3]] };
  return {
    view: 'e', feet: STAND_E, glow: 1, work: w, free: w, turnHead: 'q',
    K: SIDE_K, KD: SIDE_KD, KU: SIDE_KU, LAP: SIDE_LAP,
    up: sideUp, bent: sideBent, lean: -2,
    fist: sideFist,
    hold: sideFist,
    sip: { hand: 'fist', over: true, path: [[1, 4], [4, -3]] },
    mug: sideMug,
    scratch: (y) => ({ hand: 'fist', over: true, path: [[1, 1], [-1, y - 2]] }),
    scratchLean: 0,
    read: (f) => ({ arms: [sideBook, sideBook], hdy: 1, chest: f ? -1 : 0, props: [{ kind: 'book', y: 11 }], face: f ? { ...READ_FACE2 } : { ...READ_FACE } }),
    carry: {
      view: 'e',
      arms: [{ hand: 'none', path: (m: MorphDef) => [[0, 3], [4, m.hip - m.shoulder]] }, { hand: 'fist', handFore: true, path: (m: MorphDef) => [[-1, 3], [3, m.hip - m.shoulder + 1]] }],
      props: [{ kind: 'carton', dx: 6, dy: BOX_DY - 1 }],
      feet: STAND_E,
    },
    doze: { hdy: 2, hdx: 1 },
    dozeBubble: { x: 12, y: 6 },
    fall: [{ hdy: 3, hdx: 2, lean: 1 }, { hdy: 4, hdx: 2, lean: 3 }],
    slump: (o) => sl({ arms: [onTable, onTable], lean: 4, hdy: 5, hdx: 1, ...o }),
    slumpBubble: { x: 12, y: 5 },
  };
};

// ------ The poses, written once.

const sitType = (r: SeatRig): Key[] => {
  const w = { brow: 'focus', mouth: 'flat', glow: r.glow } as const;
  return [
    r.work({ arms: [r.KD, r.KU], face: { ...w } }),
    r.work({ arms: [r.K, r.K], face: { ...w } }),
    r.work({ arms: [r.KU, r.KD], hdy: 1, face: { ...w, mouth: 'smile' } }),
    r.work({ arms: [r.K, r.KU], face: { ...w, eyes: 'blink' } }),
  ];
};

const sitRead = (r: SeatRig): Key[] => [r.free(r.read(0)), r.free(r.read(1))];

const sitIdle = (r: SeatRig): Key[] => [
  r.work({ arms: [r.K, r.K], face: { glow: r.glow } }),
  r.work({ arms: [r.K, r.LAP], chest: -1, hdy: 1, face: { glow: r.glow } }),
  r.free({ arms: [r.K, r.LAP], chest: -1, face: { glow: r.glow, brow: 'up' } }),
  r.work({ arms: [r.K, r.K], hdy: -1, face: { eyes: 'blink', glow: r.glow } }),
];

/** The head turned to one side, the raised arm starts from the other: the face stays clear. */
const awayFromFace = (r: SeatRig, keys: Key[]): Key[] => (r.awayArm
  ? keys.map((k) => ({ ...k, arms: [k.arms[1], k.arms[0]] as const, hdx: k.hdx ? -k.hdx : k.hdx }))
  : keys);

const sitRaise = (r: SeatRig): Key[] => awayFromFace(r, raiseKeys(r.free, r.K, (y) => r.up(y), (y) => r.bent(y), r.glow, r.lean));

const standUp = (r: SeatRig): Key[] => [
  // Leaning forward and resting on the desk top.
  r.free({ bob: 1, hdy: 1, arms: [r.KD, r.KD], face: { lookY: 1, mouth: 'flat' } }),
  // Halfway: the head stays behind, the arms still push.
  { view: r.view, seatFrac: 0.5, hdy: 1, feet: r.feet, arms: [{ dy: -2, hand: 'fist' }, { dy: -2, hand: 'fist' }], face: { lookY: 1, mouth: 'flat' } },
  // Almost standing: overshoot by one pixel, the arms drop afterwards.
  { view: r.view, bob: -1, hdy: 1, feet: r.feet, arms: [{ dy: -1 }, { dy: -1 }], face: { mouth: 'smile' } },
];

const sitDown = (r: SeatRig): Key[] => [
  // Anticipation: the knees bend, looking behind.
  { view: r.view, bob: 1, feet: r.feet, arms: [{ dy: -1 }, { dy: -1 }], face: { lookY: 1, mouth: 'flat' } },
  // Descent: the head trails above, the arms come in front.
  { view: r.view, seatFrac: 0.6, hdy: -1, feet: r.feet, arms: [{ dy: -2, hand: 'fist' }, { dy: -2, hand: 'fist' }], face: { mouth: 'flat' } },
  // Landing: squash one pixel below the seated position, the seated pose cushions it.
  r.work({ bob: 1, hdy: 1, arms: [r.K, r.K], face: { eyes: 'blink', mouth: 'smile' } }),
];

const sitStretch = (r: SeatRig): Key[] => stretchKeys(r.free, r, r.lean);
const sitYawn = (r: SeatRig): Key[] => yawnKeys(r.free, r.K, r.fist);
const sitDrink = (r: SeatRig): Key[] => drinkKeys(r.free, r.K, r.hold, r.mug, r.sip);
const sitScratch = (r: SeatRig): Key[] => awayFromFace(r, scratchKeys(r.free, r.K, r.scratch, r.scratchLean));

const sitCelebrate = (r: SeatRig): Key[] => {
  const low: Arm = r.fist(2);
  const face = { eyes: 'happy', mouth: 'grin', glow: r.glow } as const;
  return [
    r.free({ bob: 1, arms: [low, low], face: { ...face } }),
    r.free({ chest: -1, hdx: r.lean, arms: [r.up(-8), r.up(-8)], face: { ...face, mouth: 'wide' } }),
    r.free({ hdy: 1, hdx: r.lean, arms: [r.up(-7), r.up(-7)], face: { ...face, mouth: 'wide' } }),
    r.free({ hdx: r.lean, arms: [r.bent(-2), r.bent(-2)], face: { ...face } }),
  ];
};

const sleepSit = (r: SeatRig): Key[] => {
  const arms: readonly [Arm, Arm] = [r.LAP, r.LAP];
  const b = (rad: number): Key['props'] => [{ kind: 'bubble', x: r.dozeBubble.x, y: r.dozeBubble.y, r: rad }];
  const dy = r.doze.hdy ?? 0;
  return [
    r.free({ arms, ...r.doze, hdy: dy - 1, face: { ...DOZE_FACE } }),
    r.free({ arms, ...r.doze, chest: -1, face: { ...DOZE_FACE, mouth: 'o' }, props: b(1) }),
    r.free({ arms, ...r.doze, face: { ...DOZE_FACE }, props: b(0) }),
  ];
};

/** Slumped on the desk: head on the arms, the back breathing, a bubble at the nose. */
const sleepSlump = (r: SeatRig): Key[] => {
  const face = { eyes: 'closed', mouth: 'sip', brow: 'calm', noNose: true, blush: true } as const;
  const b = (rad: number): Key['props'] => [{ kind: 'bubble', x: r.slumpBubble.x, y: r.slumpBubble.y, r: rad }];
  return [
    r.slump({ face, props: b(0) }),
    r.slump({ chest: -1, face, props: b(1) }),
    r.slump({ chest: -1, face, props: b(2) }),
  ];
};

/** Transition to `sleep_slump`: the head goes down towards the arms, three texels per frame. */
const sleepFall = (r: SeatRig): Key[] => [
  r.free({ arms: [r.LAP, r.LAP], ...r.fall[0], face: { ...DOZE_FACE } }),
  r.free({ arms: [r.K, r.K], ...r.fall[1], face: { ...DOZE_FACE } }),
];

// Turning towards a visitor, while staying at the workstation.
const VISITOR = { brow: 'up', mouth: 'smile' } as const;

const sitTurn = (r: SeatRig): Key[] => [
  r.free({ arms: [r.K, r.K], face: { brow: 'calm', mouth: 'flat' } }),
  r.free({ head: r.turnHead, arms: [r.K, r.K], face: { ...VISITOR } }),
];

const sitTypeTurn = (r: SeatRig): Key[] => sitType(r).map((k) => ({ ...k, head: r.turnHead, face: { ...VISITOR } }));

/** Tidying the desk: leaning over, gathering belongings, and the box rises at the last frame. */
const packKeys = (r: SeatRig): Key[] => {
  const face = { lookY: 1, brow: 'calm', mouth: 'flat' } as const;
  return [
    r.free({ hdy: 1, arms: [r.KU, r.KD], face }),
    r.free({ hdy: 2, arms: [r.KD, r.KU], face }),
    r.free({ hdy: 1, arms: [r.KU, r.K], face }),
    { feet: STAND, ...r.carry, seatFrac: 0.5, face: { lookY: 1, mouth: 'smile' } } as Key,
  ];
};

// ---------------------------------------------------------------------------------------------
// Chatting: the forearm leaves the silhouette, the mouth changes clearly.
// ---------------------------------------------------------------------------------------------

/** Gap between the axes of two characters who are chatting, in texels: nine pixels between the two heads. */
export const CHAT_SPACING = 24;

const chatSide = (): Key[] => {
  const view = 'e' as const;
  const gesture = (o: number, y: number, hand: Arm['hand'] = 'flat'): Arm => ({ hand, path: [[0, 4], [o, y]] });
  return [
    { view, feet: STAND_E, arms: [REST, gesture(4, 5)], face: { mouth: 'talk' } },
    { view, feet: STAND_E, chest: -1, arms: [REST, gesture(5, 2, 'open')], face: { mouth: 'open', brow: 'up' } },
    { view, feet: STAND_E, hdy: 1, arms: [REST, gesture(4, 4)], face: { mouth: 'flat', eyes: 'blink' } },
    { view, feet: STAND_E, hdx: 1, arms: [REST, gesture(5, 4)], face: { mouth: 'open', lookY: 1 } },
  ];
};

const chatFront = (): Key[] => {
  const view = 's' as const;
  // The elbow stays at the body, the forearm comes out horizontally: the gesture leaves the silhouette.
  const out = (y: number, hand: Arm['hand'] = 'flat'): Arm => ({ hand, path: (m: MorphDef) => [[m.armO, 4], [m.armO + 4, y]] });
  return [
    { view, feet: STAND, arms: [REST, out(4)], face: { mouth: 'talk', look: 1 } },
    { view, feet: STAND, chest: -1, arms: [REST, out(3)], face: { mouth: 'open', brow: 'up', look: 1 } },
    { view, feet: STAND, hdy: 1, arms: [out(4), out(4)], face: { mouth: 'flat', eyes: 'blink' } },
    { view, feet: STAND, arms: [REST, out(4)], face: { mouth: 'open', look: -1 } },
  ];
};

// ---------------------------------------------------------------------------------------------
// Celebrating: crouch, leap, land with a cushioned landing.
// ---------------------------------------------------------------------------------------------

const cheer = (y: number, hand: Arm['hand'] = 'open'): Arm => upArm(y, hand);

const celebrate = (): Key[] => {
  const low: Arm = foldedArm(2, 'fist', false);
  return [
    { view: 's', bob: 2, feet: STAND, arms: [low, low], face: { eyes: 'happy', mouth: 'grin' } },
    { view: 's', rootDy: -3, bob: -1, feet: [{ lift: 1 }, { lift: 1 }], arms: [cheer(-8), cheer(-8)], face: { eyes: 'happy', mouth: 'wide' } },
    { view: 's', rootDy: -2, hdy: 1, feet: [{ lift: 2 }, { lift: 2 }], arms: [cheer(-7), cheer(-7)], face: { eyes: 'happy', mouth: 'wide' } },
    { view: 's', bob: 1, feet: STAND, arms: [bentArm(-2), bentArm(-2)], face: { eyes: 'happy', mouth: 'grin' } },
  ];
};

// ---------------------------------------------------------------------------------------------
// Carrying a box
// ---------------------------------------------------------------------------------------------

const carrySouth = (): Key[] => {
  // The box is in front of the body: only the hands holding it from underneath are visible.
  const arm: Arm = { hand: 'fist', handFore: true, path: (m: MorphDef) => [[m.armO, m.hip - m.shoulder + 2]] };
  const box: Key['props'] = [{ kind: 'carton', dx: 0, dy: BOX_DY }];
  return [
    { view: 's', bob: 0, sway: -1, feet: [{}, { lift: 2 }], arms: [arm, arm], props: box },
    { view: 's', bob: 1, feet: [{}, {}], arms: [arm, arm], props: box },
    { view: 's', bob: 0, sway: 1, feet: [{ lift: 2 }, {}], arms: [arm, arm], props: box },
    { view: 's', bob: 1, feet: [{}, {}], arms: [arm, arm], props: box },
  ];
};

const carryNorth = (): Key[] => {
  // From behind, the box is hidden by the body: same height as from the front, only its corners stick out past the elbows.
  const arm: Arm = { hand: 'none', path: (m: MorphDef) => [[m.armO, 6]] };
  const box: Key['props'] = [{ kind: 'carton', dx: 0, dy: BOX_DY, behind: true }];
  return [
    { view: 'n', bob: 0, sway: -1, feet: [{}, { lift: 2 }], arms: [arm, arm], props: box },
    { view: 'n', bob: 1, feet: [{}, {}], arms: [arm, arm], props: box },
    { view: 'n', bob: 0, sway: 1, feet: [{ lift: 2 }, {}], arms: [arm, arm], props: box },
    { view: 'n', bob: 1, feet: [{}, {}], arms: [arm, arm], props: box },
  ];
};

const carryEast = (): Key[] => {
  const view = 'e' as const;
  const near: Arm = { hand: 'fist', handFore: true, path: (m: MorphDef) => [[-1, 3], [3, m.hip - m.shoulder + 1]] };
  const far: Arm = { hand: 'none', path: (m: MorphDef) => [[0, 3], [4, m.hip - m.shoulder]] };
  const box: Key['props'] = [{ kind: 'carton', dx: 6, dy: BOX_DY - 1 }];
  return [
    { view, bob: 1, feet: [{ x: -3, kind: 'toe' }, { x: 3, kind: 'heel' }], arms: [far, near], props: box },
    { view, bob: 0, feet: [{ x: 1, lift: 2, kind: 'tip' }, { x: -1 }], arms: [far, near], props: box },
    { view, bob: 1, feet: [{ x: 3, kind: 'heel' }, { x: -3, kind: 'toe' }], arms: [far, near], props: box },
    { view, bob: 0, feet: [{ x: -1 }, { x: 1, lift: 2, kind: 'tip' }], arms: [far, near], props: box },
  ];
};

// ---------------------------------------------------------------------------------------------
// Sofa: well settled, hands behind the head, elbows high, one leg over the other.
// ---------------------------------------------------------------------------------------------

const sofa = (): Key[] => {
  const nape: Arm = { hand: 'none', behind: true, path: (m: MorphDef) => [[upO(m), -5], [upO(m) - 2, -6]] };
  const key = (o: Partial<Key>): Key => ({
    view: 's', seated: true, crossed: true, hipRow: 21, feet: [{ x: 0 }, {}], arms: [nape, nape], hdx: 1, ...o,
  });
  return [
    key({ face: { eyes: 'half', mouth: 'smile', lookY: -1 } }),
    key({ chest: -1, feet: [{ x: 1 }, {}], face: { eyes: 'closed', mouth: 'smile' } }),
  ];
};

// ---------------------------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------------------------

const WALK_MS = [110, 90, 100, 110, 90, 100];

const BASE_POSES: readonly PoseSpec[] = [
  { id: 'walk_s', label: 'Walk, front', loop: true, frames: walkFront('s'), ms: WALK_MS },
  { id: 'walk_n', label: 'Walk, back', loop: true, frames: walkFront('n'), ms: WALK_MS },
  { id: 'walk_e', label: 'Walk, right', loop: true, frames: walkSide(), ms: WALK_MS, baseTrail: [-1, 0] },
  { id: 'walk_w', label: 'Walk, left', loop: true, mirror: true, frames: walkSide(), ms: WALK_MS, baseTrail: [-1, 0] },

  { id: 'idleA_s', label: 'Idle A, front', loop: true, frames: idleA('s'), ms: [900, 420, 900, 130] },
  { id: 'idleA_n', label: 'Idle A, back', loop: true, frames: idleA('n'), ms: [900, 420, 900, 130] },
  { id: 'idleA_e', label: 'Idle A, right', loop: true, frames: idleA('e'), ms: [900, 420, 900, 130] },
  { id: 'idleA_w', label: 'Idle A, left', loop: true, mirror: true, frames: idleA('e'), ms: [900, 420, 900, 130] },

  { id: 'idleB_s', label: 'Idle B, front', loop: true, frames: idleB('s'), ms: [1000, 240, 1100, 240] },
  { id: 'idleB_n', label: 'Idle B, back', loop: true, frames: idleB('n'), ms: [1000, 240, 1100, 240] },
  { id: 'idleB_e', label: 'Idle B, right', loop: true, frames: idleB('e'), ms: [1000, 240, 1100, 240] },
  { id: 'idleB_w', label: 'Idle B, left', loop: true, mirror: true, frames: idleB('e'), ms: [1000, 240, 1100, 240] },

  { id: 'idleC_s', label: 'Idle C, front', loop: true, frames: idleC('s'), ms: [520, 380, 520, 420] },
  { id: 'idleC_n', label: 'Idle C, back', loop: true, frames: idleC('n'), ms: [520, 380, 520, 420] },
  { id: 'idleC_e', label: 'Idle C, right', loop: true, frames: idleC('e'), ms: [520, 380, 520, 420] },
  { id: 'idleC_w', label: 'Idle C, left', loop: true, mirror: true, frames: idleC('e'), ms: [520, 380, 520, 420] },

  { id: 'raise', label: 'Raise a hand', loop: false, frames: raise(), ms: [90, 130, 200] },


  { id: 'stretch', label: "Stretch", loop: false, frames: stretchKeys(standing(), FRONT_ARMS), ms: [180, 240, 620, 260] },

  { id: 'yawn', label: 'Yawn', loop: false, frames: yawnKeys(standing(), REST), ms: [240, 260, 640, 280] },

  { id: 'drink', label: 'Drink', loop: false, frames: drinkKeys(standing(), REST), ms: [220, 300, 560, 320] },

  { id: 'chat_s', label: 'Chat, front', loop: true, frames: chatFront(), ms: [240, 180, 300, 220] },
  { id: 'chat_e', label: 'Chat, right', loop: true, frames: chatSide(), ms: [240, 180, 300, 220] },
  { id: 'chat_w', label: 'Chat, left', loop: true, mirror: true, frames: chatSide(), ms: [240, 180, 300, 220] },

  { id: 'celebrate', label: 'Celebrate', loop: true, frames: celebrate(), ms: [130, 110, 130, 150] },

  { id: 'scratch', label: 'Scratches head', loop: true, frames: scratchKeys(standing(), REST), ms: [180, 130, 130, 200] },


  { id: 'carry_s', label: 'Box, front', loop: true, frames: carrySouth(), ms: [150, 130, 150, 130] },
  { id: 'carry_n', label: 'Box, back', loop: true, frames: carryNorth(), ms: [150, 130, 150, 130] },
  { id: 'carry_e', label: 'Box, right', loop: true, frames: carryEast(), ms: [150, 130, 150, 130] },
  { id: 'carry_w', label: 'Box, left', loop: true, mirror: true, frames: carryEast(), ms: [150, 130, 150, 130] },

  { id: 'sofa', label: 'On the sofa', loop: true, frames: sofa(), ms: [1200, 900] },

];

/** The seated poses: written once, declined for each way of seeing the workstation. */
const SEATED: readonly { id: SeatedPoseId; label: string; loop: boolean; ms: readonly number[]; build: (r: SeatRig) => Key[] }[] = [
  { id: 'sit_type', label: 'Seated, typing', loop: true, ms: [110, 90, 120, 90], build: sitType },
  { id: 'sit_read', label: 'Seated, reading', loop: true, ms: [1400, 900], build: sitRead },
  { id: 'sit_idle', label: 'Seated, waiting', loop: true, ms: [1100, 300, 900, 140], build: sitIdle },
  { id: 'sit_raise', label: 'Seated, raises a hand', loop: false, ms: [90, 130, 200], build: sitRaise },
  { id: 'sit_stretch', label: "Seated, stretches", loop: false, ms: [180, 240, 620, 260], build: sitStretch },
  { id: 'sit_yawn', label: 'Seated, yawns', loop: false, ms: [240, 260, 640, 280], build: sitYawn },
  { id: 'sit_drink', label: 'Seated, drinks', loop: false, ms: [220, 300, 560, 320], build: sitDrink },
  { id: 'sit_celebrate', label: 'Seated, celebrates', loop: true, ms: [130, 110, 130, 150], build: sitCelebrate },
  { id: 'sit_scratch', label: 'Seated, scratches head', loop: true, ms: [180, 130, 130, 200], build: sitScratch },
  { id: 'sleep_sit', label: 'Sleeps seated', loop: true, ms: [900, 1100, 800], build: sleepSit },
  { id: 'sleep_slump', label: 'Sleeps slumped', loop: true, ms: [1000, 1100, 900], build: sleepSlump },
  { id: 'stand_up', label: 'Stand up', loop: false, ms: [120, 110, 120], build: standUp },
  { id: 'sit_down', label: "Sit down", loop: false, ms: [110, 120, 150], build: sitDown },
  { id: 'sit_turn', label: 'Seated, turns to a visitor', loop: false, ms: [80, 80], build: sitTurn },
  { id: 'sit_type_turn', label: 'Typing, turned to a visitor', loop: true, ms: [110, 90, 120, 90], build: sitTypeTurn },
  { id: 'sleep_fall', label: 'Drifts off to sleep', loop: false, ms: [120, 120], build: sleepFall },
  { id: 'pack', label: 'Tidies the desk', loop: false, ms: [160, 160, 160, 160], build: packKeys },
];

const FACE = faceRig();
const DOS = backRig('n');
const DOS_TETE = backRig('e');
const PROFIL = sideRig();

const VARIANTS: readonly { suffix: '' | SeatSuffix; rig: SeatRig; label: string; mirror: boolean }[] = [
  { suffix: '', rig: FACE, label: '', mirror: false },
  { suffix: '_g', rig: FACE, label: ', mirrored', mirror: true },
  { suffix: '_dos', rig: DOS, label: ', from behind', mirror: false },
  { suffix: '_dos_d', rig: DOS_TETE, label: ', from behind, head right', mirror: false },
  { suffix: '_dos_g', rig: DOS_TETE, label: ', from behind, head left', mirror: true },
  { suffix: '_pro_d', rig: PROFIL, label: ', profile, facing right', mirror: false },
  { suffix: '_pro_g', rig: PROFIL, label: ', profile, facing left', mirror: true },
];

/** All the poses: the standing poses, and each seated pose in each view of the workstation. */
export const POSES: readonly PoseSpec[] = [
  ...BASE_POSES,
  ...VARIANTS.flatMap((v) => SEATED.map((p): PoseSpec => ({
    id: `${p.id}${v.suffix}` as PoseId,
    label: `${p.label}${v.label}`,
    loop: p.loop,
    mirror: v.mirror || undefined,
    frames: p.build(v.rig),
    ms: p.ms,
  }))),
];

export const POSE_BY_ID: Readonly<Record<string, PoseSpec>> = Object.fromEntries(POSES.map((p) => [p.id, p]));

const SUFFIX_OF: Readonly<Record<SeatView | 'left' | 'right', '' | SeatSuffix>> = {
  face: '', right: '', left: '_g',
  dos: '_dos', 'dos-droite': '_dos_d', 'dos-gauche': '_dos_g',
  droite: '_pro_d', gauche: '_pro_g',
};

/**
 * Seated pose for a workstation in the set: pass `DeskSlot.view`.
 * `right` and `left` remain accepted: the front view, or its mirror (the raised hand changes arm).
 */
export const seatedPose = (id: SeatedPoseId, where: SeatView | 'left' | 'right'): PoseId =>
  `${id}${SUFFIX_OF[where]}` as PoseId;

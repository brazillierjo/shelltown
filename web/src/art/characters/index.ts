// Shelltown character generator. Everything is drawn by code, deterministically.
//
// Rendering: an indexed atlas (palette slot in the red channel, 0 = empty) and one palette row per instance.
// A character is made of several layers, to be drawn in the order given by `layersFor`. All layers
// share the frame of the body cell (24 x 32): the body axis is column 12, the foot touches the floor at
// the CELL_ANCHOR point. A layer may overflow the cell (raised hand, jump): its coordinates say so.
//
//   const lib = buildCharacterLibrary();                    // about 1.4 s under Node: do it once, off the render thread
//   const look = lookFromSeed(sessionId);                   // stable: same session, same character
//   const palette = expandPalette(look.palette);            // SLOT_COUNT colours, to put in a texture row
//   const pose = seatedPose('sit_type', poste.view);        // at the desk: `DeskSlot.view` of the set (dos, dos-gauche, dos-droite, gauche, droite, face)
//   const frames = lib.poses[look.morph][pose];             // ms, rootDy, head {dx, dy, view}, trail, cells
//   const f = frameIndexAt(frames, tempsMs, POSE_BY_ID[pose].loop);
//   for (const l of layersFor(lib, look, pose, f)) {
//     // A quad per layer: texels (l.cell.x, l.cell.y, l.cell.w, l.cell.h), drawn at (l.x, l.y) in the cell.
//   }
//
// At the desk, the whole character is a single vertical card placed at the `DeskSlot.seat` point, the CELL_ANCHOR point on the floor, no offset.
// The chair stays the set's (`DeskSlot.chair`) and the set does the rest: the backrest passes in front of an agent seen from behind,
// the screen hides the torso of an agent seen from the front, the desktop cuts the legs of an agent seen in profile.
//
// Light: a single one, window side, on the left of the image. Never flip a layer to change sides:
// the `_w`, `_dos_g` and `_pro_g` poses are painted with the light in the right place.
// Screen glow: seated poses carry the screen's light on the face. For an error, set palette.screen to SCREEN_ERROR,
// but the state reads first in the pose: `sit_scratch`, not the colour.
//
// On the floor: `contactShadow(groundShadowOf(morph))` under the feet (three-row decal), `creatureFootprint` for the cat and the sheet.
// The sheet borrows its agent's palette, the cat uses CAT_PALETTE. Icons are in direct colours.
export { SLOT, SLOT_COUNT, expandPalette, contrast, luminance, SKINS, HAIRS, OUTFITS, HATS, FELT_HATS, SHIRTS, FEATURE, SCREEN_CALM, SCREEN_ERROR } from './slots.ts';
export type { CharacterPalette, Duo, Outfit } from './slots.ts';
export { CELL_W, CELL_H, GROUND, MORPHS, MORPH_IDS, SEAT_HIP } from './rig.ts';
export type { MorphDef, MorphId, Wear } from './rig.ts';
export { HAIR_STYLES, HEAD_ACCS, HAIR_CELL_W, HAIR_CELL_H, HAIR_HEAD_X, HAIR_HEAD_Y } from './hair.ts';
export type { HairStyle, HairStyleId, HeadAcc, HeadAccId } from './hair.ts';
export { CHAT_SPACING, POSES, POSE_BY_ID, seatedPose } from './poses.ts';
export type { PoseId, PoseSpec, SeatedPoseId, SeatSuffix, SeatView } from './poses.ts';
export {
  atlasIndexBytes, buildCharacterLibrary, colorizeAtlas, contactShadow, creatureFootprint, drawCreature, drawLook, frameIndexAt, groundShadowOf, layersFor, mirroredX,
  paletteTexture, poseDuration,
} from './library.ts';
export type { Cell, CharacterLibrary, CharacterLook, CreatureFrame, CreatureTable, LayerDraw, PoseFrame, WearLayer } from './library.ts';
export { CAST, lookFromSeed, paletteOf } from './looks.ts';
export type { PaletteOptions } from './looks.ts';
export { CAT_PALETTE, CAT_H, CAT_W, PLI_H, PLI_W } from './creatures.ts';
export { ICON_IDS, ICON_LABELS, ICON_SIZE, buildIconAtlas, renderIcon } from './icons.ts';
export type { IconAtlas, IconId } from './icons.ts';

/** Point of the cell placed on the floor, in texels: middle of column 12, bottom edge of the sole row. */
export const CELL_ANCHOR = { x: 12.5, y: 31 } as const;

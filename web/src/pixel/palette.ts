// The master palette, "Shelltown": the materials of a New York Art Deco tower as a pixel artist's ramps (decision 0012, revised
// on 12 November 2026). Thirteen ramps, dark to light, 77 colours in all. Each ramp is hue-shifted: its shadows lean cool (towards
// blue-green), its lights lean warm (towards yellow), and its saturation peaks in the midtones. Written in sRGB.
// Everything that has a colour comes from here: the world's ambiences (directions.ts) pick ramp steps, the interface tokens
// (web/src/styles/tokens.css) are ramp steps, the terminal theme too. tokens.test.ts checks that every opaque token is one of
// these colours; DESIGN.md › Colors explains the roles.
export const RAMPS = {
  /** Graphite: true black to white, no cast (15 November 2026). The interface, black and white like the logo, for OLED screens;
   * the stage around the office and the city. Not hue-shifted, on purpose. */
  graphite: ['#000000', '#08080a', '#0f0f11', '#18181b', '#222226', '#36363c', '#8b8b93', '#b8b8bf', '#e4e4e7', '#ffffff'],
  /** Onyx: near-black lobby stone with a green-teal cast. Interface plates and wells, the world's ink. */
  onyx: ['#060f10', '#081515', '#0c1d1b', '#132420', '#1a2c26', '#2b3d33'],
  /** Stone to ivory: cool grey-green in the shade, warm ivory in the light. Text, stone, mortar, paper. */
  stone: ['#515b56', '#7b8379', '#a3a699', '#c3c2b0', '#e0dbc5', '#f5eeda'],
  /** Brass: dark bronze to pale gold, through the taxi yellow of the alert state. The frame, the accent, fittings. */
  brass: ['#462c18', '#744b20', '#a2702b', '#d4a64c', '#f6d94f', '#f8f0be'],
  /** Brick and vermilion: oxblood shadows, brick, vermilion (waiting, error), a pale peach light. */
  brick: ['#4b1d1d', '#7b2d29', '#af3e30', '#d94e30', '#f46842', '#f2c7a8'],
  /** Oak: walnut to honey. Warm floors, cognac leather, city water towers, skin tones and hair. */
  oak: ['#412a1e', '#6a4630', '#956541', '#b98656', '#d7ab78', '#eecfa1'],
  /** Jade: teal in the shadow, jade green (work), a yellow-green light. Plants, copper roofs and parks. */
  jade: ['#073235', '#025653', '#067d6e', '#37a88a', '#74e29f', '#c4f0ba'],
  /** Steel to sky: slate shadows, steel blue (rest), a pale sky. Screens, clothing and the day sky. */
  steel: ['#1e293a', '#32465f', '#456689', '#5b84ae', '#7498d9', '#97bfe6', '#bbe2f0'],
  /** Mineral: graphite, concrete and chalk. Cool shadows, warm off-white lights; office surfaces and textiles. */
  mineral: ['#262e32', '#485153', '#737c7a', '#a4aba6', '#d4d6cb', '#f2efe5'],
  /** Pale oak: smoked grey-brown shadows to light, unfinished wood. Office boards and furniture only. */
  paleOak: ['#62594e', '#9c9483', '#cbc3ae', '#e8dfc9'],
  /** Masonry: cool brown shadows, fired red brick, sandstone and warm limestone. City facades, roofs and exposed office brick. */
  masonry: ['#433237', '#704740', '#a45e45', '#c1875e', '#e5c9a0'],
  /** Glazing: dark blue steel through blue-green glass to a pale, warmer sky reflection. City towers and water. */
  glazing: ['#203840', '#315966', '#518385', '#9ab9b5'],
  /** Night: the cool shadow ramp, deep blue-green. Night skies, night water, the shade under things. */
  night: ['#0a181e', '#10252c', '#17353c', '#22494f', '#336064'],
} as const;

/** Every colour of the master palette, once. */
export const PALETTE: readonly string[] = Object.values(RAMPS).flat();

/** Two steps mixed (`t` of the way from `a` to `b`): a finer shade of a material, where a ramp step is too far. */
export const mixHex = (a: string, b: string, t: number): string =>
  '#' + [1, 3, 5].map((i) => Math.round(parseInt(a.slice(i, i + 2), 16) * (1 - t) + parseInt(b.slice(i, i + 2), 16) * t).toString(16).padStart(2, '0')).join('');

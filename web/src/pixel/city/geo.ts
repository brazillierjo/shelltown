// Manhattan, simplified by hand for the view beyond the office (issues #50 and #135). Public geography typed from general
// knowledge: no map data, tiles or traced outline were copied. Coordinates are latitude and longitude rounded to about 50 m, then
// projected to the map frame below. The street grid is the 1811 grid: avenues 28.9° east of true north, about 79 m from one street to the next.

/** Map frame: metres, X to the east, Y to the south (screen order), origin at our building. The whole map is turned by 2.3°
 *  so that the avenues run at exactly 1 pixel across for 2 up (26.6°), the cleanest pixel-art angle next to the real 28.9°. */
export interface Pt { x: number; y: number }

const HOME_LL: readonly [number, number] = [40.7056, -74.0089];
const M_LAT = 111035, M_LON = 111320 * Math.cos((HOME_LL[0] * Math.PI) / 180);
const TRUE_BEARING = 28.9, PIXEL_BEARING = (Math.atan(0.5) * 180) / Math.PI;
const TURN = ((TRUE_BEARING - PIXEL_BEARING) * Math.PI) / 180;
const COS = Math.cos(TURN), SIN = Math.sin(TURN);

/** Latitude, longitude to the map frame. */
function project(lat: number, lon: number): Pt {
  const e = (lon - HOME_LL[1]) * M_LON, n = (lat - HOME_LL[0]) * M_LAT;
  return { x: e * COS - n * SIN, y: -(e * SIN + n * COS) };
}
const poly = (ll: readonly (readonly [number, number])[]): Pt[] => ll.map(([a, b]) => project(a, b));
/** A compass bearing (degrees from true north) as a unit direction of the map frame. */
export function bearing(deg: number): Pt {
  const a = (deg * Math.PI) / 180 - TURN;
  return { x: Math.sin(a), y: -Math.cos(a) };
}

/** Unit vectors of the grid in the map frame: along a street (eastward, 2 across for 1 down) and along an avenue (uptown). */
const STREET_DIR: Pt = { x: 2 / Math.sqrt(5), y: 1 / Math.sqrt(5) };
const AVENUE_DIR: Pt = { x: 1 / Math.sqrt(5), y: -2 / Math.sqrt(5) };
/** Fifth Avenue at 59th Street, the grid's anchor (checked against Columbus Circle, 72nd and Amsterdam, 12th Avenue and 42nd). */
const GRID_ORIGIN = project(40.7644, -73.973);
export const STREET_PITCH = 79.2;
/** A point of the grid: `u` metres east of Fifth Avenue along the streets, on street number `n`. */
export function gridPt(u: number, n: number): Pt {
  const v = (n - 59) * STREET_PITCH;
  return { x: GRID_ORIGIN.x + u * STREET_DIR.x + v * AVENUE_DIR.x, y: GRID_ORIGIN.y + u * STREET_DIR.y + v * AVENUE_DIR.y };
}
/** Grid coordinates (`u` metres east of Fifth Avenue, street number `n`) of a map point. */
export function gridOf(p: Pt): { u: number; n: number } {
  const dx = p.x - GRID_ORIGIN.x, dy = p.y - GRID_ORIGIN.y;
  return { u: dx * STREET_DIR.x + dy * STREET_DIR.y, n: 59 + (dx * AVENUE_DIR.x + dy * AVENUE_DIR.y) / STREET_PITCH };
}

/** Avenues: offset east of Fifth Avenue (metres) and the streets they run between. Central Park is drawn over them. */
export const AVENUES: readonly { u: number; from: number; to: number; wide: boolean }[] = [
  { u: -1820, from: 22, to: 59, wide: true }, { u: -1576, from: 14, to: 107, wide: false }, { u: -1332, from: 14, to: 190, wide: true },
  { u: -1088, from: 14, to: 110, wide: false }, { u: -844, from: 14, to: 155, wide: true }, { u: -600, from: 12, to: 155, wide: true },
  { u: -300, from: 2, to: 147, wide: true }, { u: 0, from: 8, to: 142, wide: true }, { u: 130, from: 23, to: 138, wide: false },
  { u: 260, from: 14, to: 132, wide: true }, { u: 390, from: 21, to: 131, wide: false }, { u: 520, from: 0, to: 129, wide: true },
  { u: 790, from: 0, to: 129, wide: true }, { u: 1060, from: 0, to: 127, wide: true }, { u: 1330, from: 0, to: 92, wide: false },
  { u: 1545, from: 0, to: 14, wide: false }, { u: 1760, from: 0, to: 14, wide: false }, { u: 1975, from: 0, to: 14, wide: false },
];
/** Cross streets wider than the others (30 m instead of 18 m). */
export const WIDE_STREETS: ReadonlySet<number> = new Set([14, 23, 34, 42, 57, 59, 72, 79, 86, 96, 106, 110, 116, 125, 135, 145, 155, 181]);
/** Where the numbered streets stop being a grid: streets below 14th west of Sixth Avenue and below 8th west of Third are old streets. */
export function gridStreetAt(u: number, n: number): boolean {
  if (n < 0.5) return false;
  if (n < 14 && u < -300) return false;
  if (n < 8 && u < 390) return false;
  return true;
}

// Shorelines, south to north on the west, then down the east. Manhattan first.
export const MANHATTAN: Pt[] = poly([
  [40.7008, -74.0128], [40.7005, -74.0145], [40.7018, -74.0172], [40.704, -74.0185], [40.7075, -74.0192], [40.711, -74.0184],
  [40.7145, -74.0176], [40.7178, -74.0168], [40.7188, -74.0152], [40.7205, -74.0134], [40.726, -74.0124], [40.729, -74.012],
  [40.733, -74.011], [40.739, -74.0102], [40.745, -74.0092], [40.75, -74.0076], [40.756, -74.0044], [40.761, -74.0016],
  [40.7655, -73.9986], [40.77, -73.9952], [40.7745, -73.9926], [40.779, -73.9897], [40.785, -73.9862], [40.792, -73.9816],
  [40.799, -73.9771], [40.806, -73.9721], [40.8135, -73.9666], [40.819, -73.962], [40.8255, -73.9576], [40.833, -73.9522],
  [40.841, -73.9486], [40.849, -73.9476], [40.856, -73.9442], [40.862, -73.9386], [40.868, -73.9332], [40.8735, -73.9292],
  [40.879, -73.9238], [40.8785, -73.9205], [40.877, -73.9172], [40.8745, -73.9122], [40.872, -73.9098], [40.869, -73.9108],
  [40.8615, -73.9162], [40.854, -73.9222], [40.846, -73.9268], [40.8395, -73.9302], [40.829, -73.9342], [40.82, -73.934],
  [40.8125, -73.933], [40.807, -73.9318], [40.803, -73.9302], [40.7965, -73.9288], [40.79, -73.934], [40.7845, -73.9398],
  [40.7785, -73.9428], [40.774, -73.9452], [40.769, -73.9482], [40.763, -73.9545], [40.7585, -73.958], [40.7535, -73.962],
  [40.748, -73.9672], [40.743, -73.9712], [40.738, -73.9732], [40.733, -73.9744], [40.7285, -73.9726], [40.724, -73.9718],
  [40.718, -73.9734], [40.714, -73.9764], [40.7115, -73.98], [40.7095, -73.9858], [40.7085, -73.9922], [40.7075, -73.998],
  [40.7058, -74.0022], [40.7036, -74.0064], [40.7021, -74.0098],
]);
export const NEW_JERSEY: Pt[] = poly([
  [40.6, -74.06], [40.66, -74.072], [40.6955, -74.053], [40.7075, -74.0415], [40.7145, -74.0335], [40.7185, -74.0322],
  [40.727, -74.0302], [40.7345, -74.029], [40.7445, -74.024], [40.7535, -74.0225], [40.7605, -74.0174], [40.7665, -74.0128],
  [40.7755, -74.0058], [40.7865, -73.999], [40.7965, -73.993], [40.8075, -73.986], [40.8205, -73.979], [40.8335, -73.972],
  [40.8445, -73.9666], [40.8535, -73.9626], [40.8655, -73.9542], [40.8805, -73.9442], [40.9, -73.933], [41.0, -73.92],
  [41.0, -74.4], [40.6, -74.4],
]);
export const BROOKLYN_QUEENS: Pt[] = poly([
  [40.6, -74.045], [40.64, -74.036], [40.66, -74.021], [40.674, -74.019], [40.68, -74.015], [40.686, -74.0052],
  [40.6935, -74.0008], [40.7022, -73.9965], [40.7036, -73.9944], [40.704, -73.988], [40.703, -73.981], [40.7048, -73.9712],
  [40.708, -73.968], [40.7125, -73.9672], [40.719, -73.9642], [40.726, -73.9612], [40.733, -73.9606], [40.7375, -73.962],
  [40.7445, -73.9598], [40.752, -73.9532], [40.757, -73.9476], [40.764, -73.9406], [40.7705, -73.9372], [40.7735, -73.9338],
  [40.779, -73.9232], [40.78, -73.905], [40.774, -73.89], [40.79, -73.86], [40.795, -73.82], [40.79, -73.78], [40.8, -73.6],
  [40.55, -73.6],
]);
export const BRONX: Pt[] = poly([
  [40.8032, -73.9178], [40.806, -73.9282], [40.812, -73.9308], [40.82, -73.9314], [40.829, -73.9314], [40.835, -73.93],
  [40.844, -73.9252], [40.854, -73.9192], [40.862, -73.9124], [40.87, -73.9078], [40.8745, -73.9082], [40.879, -73.9168],
  [40.8808, -73.9232], [40.8845, -73.9262], [40.9, -73.918], [41.0, -73.91], [41.0, -73.6], [40.81, -73.6], [40.812, -73.79],
  [40.817, -73.83], [40.81, -73.87], [40.805, -73.89], [40.8012, -73.9098],
]);
export const ISLANDS: Pt[][] = [
  // Governors Island, Liberty Island, Ellis Island, Roosevelt Island, Randall's and Wards Island.
  poly([[40.6938, -74.0182], [40.6926, -74.0128], [40.6878, -74.0112], [40.6832, -74.0158], [40.6828, -74.0218], [40.6866, -74.0248], [40.6908, -74.0228]]),
  poly([[40.6905, -74.0458], [40.6902, -74.0432], [40.6884, -74.0428], [40.6878, -74.0452]]),
  poly([[40.7008, -74.0408], [40.7003, -74.0378], [40.6982, -74.0378], [40.6982, -74.041]]),
  poly([[40.7515, -73.9618], [40.7538, -73.9582], [40.7602, -73.9528], [40.7682, -73.9448], [40.773, -73.9392], [40.7718, -73.9384], [40.7662, -73.9436], [40.7582, -73.9522], [40.7526, -73.9592]]),
  poly([[40.801, -73.929], [40.8006, -73.92], [40.7975, -73.914], [40.79, -73.915], [40.784, -73.921], [40.7826, -73.929], [40.787, -73.934], [40.794, -73.932]]),
];

/** Parks of Manhattan, as polygons (the reservoir and the lake are water drawn over Central Park). */
const CENTRAL_PARK: Pt[] = [gridPt(0, 59.3), gridPt(-844, 59.3), gridPt(-844, 109.7), gridPt(0, 109.7)];
export const PARK_WATER: Pt[][] = [
  [gridPt(-140, 85.6), gridPt(-560, 85.6), gridPt(-700, 88.5), gridPt(-660, 95.6), gridPt(-180, 95.6), gridPt(-90, 89)],
  [gridPt(-260, 72.8), gridPt(-520, 73.4), gridPt(-560, 77.3), gridPt(-420, 78), gridPt(-300, 75.6)],
  [gridPt(-120, 106), gridPt(-360, 106.2), gridPt(-330, 108.8), gridPt(-110, 108.9)],
];
export const PARKS: Pt[][] = [
  CENTRAL_PARK,
  poly([[40.702, -74.0124], [40.7, -74.015], [40.702, -74.0195], [40.7046, -74.0185], [40.7047, -74.0162], [40.7041, -74.0141], [40.703, -74.0128]]),
  poly([[40.7135, -74.0078], [40.7126, -74.0043], [40.7108, -74.0052]]),
  poly([[40.8645, -73.931], [40.8735, -73.9288], [40.8782, -73.9236], [40.8745, -73.9178], [40.8665, -73.9245]]),
  poly([[40.8565, -73.9372], [40.8645, -73.9326], [40.8628, -73.9298], [40.8572, -73.9325]]),
  [gridPt(-1880, 72), gridPt(-1790, 72), gridPt(-1720, 125), gridPt(-1800, 125)],
  [gridPt(-1240, 110.5), gridPt(-1170, 110.5), gridPt(-1170, 123), gridPt(-1240, 123)],
  [gridPt(1820, 0.3), gridPt(1990, 0.3), gridPt(2050, 13.5), gridPt(1960, 13.5)],
  [gridPt(1310, 7), gridPt(1520, 7), gridPt(1520, 10), gridPt(1310, 10)],
  [gridPt(-300, 40.2), gridPt(0, 40.2), gridPt(0, 41.8), gridPt(-300, 41.8)],
  [gridPt(130, 23.1), gridPt(260, 23.1), gridPt(260, 25.8), gridPt(130, 25.8)],
];

/** Broadway, from Bowling Green to Inwood: the diagonal across the grid from Union Square to Columbus Circle. */
export const BROADWAY: Pt[] = poly([
  [40.7052, -74.0137], [40.7125, -74.0085], [40.7195, -74.0034], [40.7287, -73.9956], [40.7347, -73.9906], [40.7411, -73.9897],
  [40.7497, -73.9877], [40.758, -73.9855], [40.7681, -73.9819], [40.7786, -73.9817], [40.7939, -73.9724], [40.8075, -73.9637],
  [40.8152, -73.9585], [40.8405, -73.9396], [40.8545, -73.9335], [40.865, -73.9275], [40.8735, -73.9112],
]);
/** Other named streets of the old city, from one end to the other. */
export const OLD_STREETS: readonly { path: Pt[]; w: number }[] = [
  { path: poly([[40.7235, -74.0118], [40.7185, -73.9998], [40.7155, -73.9952]]), w: 26 }, // Canal Street
  { path: poly([[40.7285, -74.0108], [40.7262, -74.0012], [40.7235, -73.9905], [40.7205, -73.9785]]), w: 30 }, // Houston Street
  { path: poly([[40.7147, -73.9977], [40.7202, -73.9935], [40.7262, -73.9913], [40.7283, -73.9906]]), w: 28 }, // Bowery
  { path: poly([[40.7185, -73.9934], [40.7182, -73.9868]]), w: 30 }, // Delancey Street
  { path: poly([[40.7175, -74.0128], [40.7136, -74.0036]]), w: 22 }, // Chambers Street
];

/** The roads along the water downtown: West Street by Battery Park City, South Street under the old piers. */
export const SHORE_ROADS: readonly { path: Pt[]; w: number }[] = [
  { path: poly([[40.7038, -74.0165], [40.7075, -74.0152], [40.711, -74.0139], [40.7175, -74.0128], [40.7215, -74.0119]]), w: 36 },
  { path: poly([[40.7012, -74.012], [40.7032, -74.0076], [40.7052, -74.0036], [40.707, -73.9996], [40.7086, -73.994]]), w: 24 },
];

/** Bridges: two ends on land and the deck width (metres). */
export const BRIDGES: readonly { a: Pt; b: Pt; w: number; towers: number }[] = [
  { a: project(40.7121, -74.0039), b: project(40.6998, -73.9888), w: 26, towers: 2 }, // Brooklyn
  { a: project(40.7158, -73.9956), b: project(40.7002, -73.9852), w: 36, towers: 2 }, // Manhattan
  { a: project(40.7186, -73.9878), b: project(40.7103, -73.9612), w: 36, towers: 2 }, // Williamsburg
  { a: project(40.7612, -73.9648), b: project(40.7518, -73.9406), w: 30, towers: 4 }, // Queensboro
  { a: project(40.8496, -73.942), b: project(40.8546, -73.9682), w: 36, towers: 2 }, // George Washington
  { a: project(40.8024, -73.9335), b: project(40.7992, -73.9238), w: 30, towers: 2 }, // Triborough, Manhattan leg
  { a: project(40.7835, -73.9236), b: project(40.7782, -73.9188), w: 30, towers: 2 }, // Triborough, Queens leg
  { a: project(40.8293, -73.9348), b: project(40.8284, -73.9302), w: 18, towers: 0 }, // Macombs Dam
  { a: project(40.8202, -73.9358), b: project(40.8196, -73.9304), w: 16, towers: 0 }, // 145th Street
  { a: project(40.8463, -73.9285), b: project(40.8451, -73.9238), w: 18, towers: 0 }, // Washington
  { a: project(40.8073, -73.9338), b: project(40.8083, -73.9288), w: 16, towers: 0 }, // Third Avenue
  { a: project(40.8743, -73.9128), b: project(40.8758, -73.9098), w: 16, towers: 0 }, // Broadway Bridge
];

/** Piers: the shore point, the direction out to the water (degrees, compass), length and width (metres). */
export const PIERS: readonly { at: Pt; bearing: number; len: number; w: number }[] = [
  ...[[40.7292, 280, 260, 230], [40.7322, 280, 250, 40], [40.7355, 282, 200, 30], [40.7398, 285, 240, 90], [40.7436, 286, 260, 55],
    [40.7452, 286, 260, 55], [40.7468, 287, 260, 55], [40.7484, 287, 260, 55], [40.7512, 290, 200, 40], [40.7542, 292, 230, 60],
    [40.7582, 293, 300, 70], [40.7614, 294, 280, 50], [40.7632, 294, 330, 60], [40.765, 295, 340, 55], [40.7668, 296, 320, 55],
    [40.7688, 297, 320, 55], [40.7715, 297, 200, 40], [40.7735, 298, 180, 40]]
    .map(([lat, b, l, w]) => ({ at: project(lat, shoreLonWest(lat)), bearing: b, len: l, w })),
  { at: project(40.7036, -74.0066), bearing: 135, len: 150, w: 30 }, { at: project(40.7052, -74.0032), bearing: 135, len: 140, w: 34 },
  { at: project(40.7062, -74.0016), bearing: 135, len: 160, w: 70 }, { at: project(40.7108, -73.9832), bearing: 160, len: 120, w: 30 },
  { at: project(40.6955, -73.9998), bearing: 290, len: 260, w: 60 }, { at: project(40.6985, -73.9985), bearing: 290, len: 240, w: 60 },
  { at: project(40.6928, -74.0012), bearing: 290, len: 230, w: 60 }, { at: project(40.7372, -74.0278), bearing: 95, len: 280, w: 60 },
  { at: project(40.7445, -74.0242), bearing: 95, len: 260, w: 50 }, { at: project(40.7085, -74.0346), bearing: 80, len: 240, w: 40 },
];
/** Longitude of the Hudson shore of Manhattan at a latitude, from the outline (for placing piers). */
function shoreLonWest(lat: number): number {
  const ll: [number, number][] = [[40.726, -74.0124], [40.729, -74.012], [40.733, -74.011], [40.739, -74.0102], [40.745, -74.0092], [40.75, -74.0076], [40.756, -74.0044], [40.761, -74.0016], [40.7655, -73.9986], [40.77, -73.9952], [40.7745, -73.9926]];
  for (let i = 1; i < ll.length; i++) if (lat <= ll[i][0]) { const t = (lat - ll[i - 1][0]) / (ll[i][0] - ll[i - 1][0]); return ll[i - 1][1] + t * (ll[i][1] - ll[i - 1][1]); }
  return ll[ll.length - 1][1];
}

/** The old Financial District between Broadway and the East River keeps its own streets, square to the screen: our building is in it. */
export const FIDI_CORE: Pt[] = poly([[40.7046, -74.0141], [40.7108, -74.0094], [40.7092, -74.0028], [40.7068, -74.0008], [40.7036, -74.0058], [40.7012, -74.0118]]);
/** Greenwich Village west of Sixth Avenue keeps its own grid too, square to the screen. */
export const VILLAGE: Pt[] = [gridPt(-300, 13.6), gridPt(-2000, 13.6), gridPt(-2000, -4), gridPt(-300, -4)];
/** Our building's footprint (metres, square to the screen), centred on the map origin: the old streets of the Financial District are
 *  laid around it. */
export const HOME = { w: 56, d: 38 } as const;

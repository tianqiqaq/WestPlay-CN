import type { LaneDir, LaneInfo } from '../../shared/host'

/**
 * The lane arrows of the junction view and the lane bar: which arrow an icon shows, the way it points, and where
 * its lane sits. All plain, so the tests can check them without a browser (laneGlyph.test.ts). The arrow itself
 * is geometry here (projected, round joins and caps): SVG path strings for LaneGuide.tsx's `<svg>`, the same
 * strings stroked and filled on a canvas in junctionView.ts — one shape, two ways of drawing it.
 *
 * A lane's arrow is slim and long, as on a real road: a straight arrow is a narrow stem and a pointed head, a
 * turning arrow bends to the side only near its head, and a lane going two ways has a shared stem, the ways
 * splitting lower down with their heads apart (never overlapping), the straight head highest. The gentle ways
 * (diverge: leaving the main road; merge: joining it) bend about 45° and point to the side, unlike a 90° turn.
 */

/** The arrow pictures there are: each a lane's ways, the common ones. Anything else falls back to the nearest. */
export type LaneIconKey =
  | 'straight'
  | 'left'
  | 'right'
  | 'u-turn'
  | 'straight+left'
  | 'straight+right'
  | 'left+right'
  | 'straight+left+right'
  | 'diverge-left'
  | 'diverge-right'
  | 'merge-left'
  | 'merge-right'
  | 'straight+diverge-left'
  | 'straight+diverge-right'
  | 'straight+merge-left'
  | 'straight+merge-right'
  | 'left+u-turn'
  | 'right+u-turn'
  | 'straight+u-turn'

export const LANE_ICON_KEYS: readonly LaneIconKey[] = [
  'straight',
  'left',
  'right',
  'u-turn',
  'straight+left',
  'straight+right',
  'left+right',
  'straight+left+right',
  'diverge-left',
  'diverge-right',
  'merge-left',
  'merge-right',
  'straight+diverge-left',
  'straight+diverge-right',
  'straight+merge-left',
  'straight+merge-right',
  'left+u-turn',
  'right+u-turn',
  'straight+u-turn',
]

/**
 * The arrow picture for a lane's ways. Full turns (left, right) come first, then the gentle side ways (diverge,
 * merge) with or without a straight through, then a U-turn together with the straight or a turn (no longer
 * "any U-turn is only a U-turn"), then single ways. Anything unrecognised falls back to straight, or to the
 * nearest picture it can name.
 */
export function laneIconKey(dirs: readonly LaneDir[]): LaneIconKey {
  const ways = new Set(dirs)
  const straight = ways.has('straight')
  const left = ways.has('left')
  const right = ways.has('right')
  const uTurn = ways.has('u-turn')
  const divergeLeft = ways.has('diverge-left')
  const divergeRight = ways.has('diverge-right')
  const mergeLeft = ways.has('merge-left')
  const mergeRight = ways.has('merge-right')
  // Full turns.
  if (straight && left && right) return 'straight+left+right'
  if (straight && left) return 'straight+left'
  if (straight && right) return 'straight+right'
  if (left && right) return 'left+right'
  // Gentle bends: an exit or a merge beside a straight-through lane.
  if (straight && divergeLeft) return 'straight+diverge-left'
  if (straight && divergeRight) return 'straight+diverge-right'
  if (straight && mergeLeft) return 'straight+merge-left'
  if (straight && mergeRight) return 'straight+merge-right'
  // A U-turn beside the straight or a turn.
  if (uTurn && straight) return 'straight+u-turn'
  if (uTurn && left) return 'left+u-turn'
  if (uTurn && right) return 'right+u-turn'
  // One way.
  if (straight) return 'straight'
  if (left) return 'left'
  if (right) return 'right'
  if (divergeLeft) return 'diverge-left'
  if (divergeRight) return 'diverge-right'
  if (mergeLeft) return 'merge-left'
  if (mergeRight) return 'merge-right'
  if (uTurn) return 'u-turn'
  return 'straight'
}

/** A point on the glyph's 100 x 100 unit grid (y down, up = the lane's way). */
type P = [number, number]

/** One way of a lane: the tail (sampled, from the stem's fork up to the head) and the head's outline. */
export interface LaneArrowWay {
  shaft: P[]
  head: P[]
}

/** A lane's arrow: the shared stem (from the bottom up to the fork; `null` for a one-way lane) and its ways. */
export interface LaneArrowGeometry {
  stem: P[] | null
  ways: LaneArrowWay[]
}

/** The stroke width of the tails, in the glyph's units (both the bar's SVG and the map's canvas use it). */
export const LANE_STROKE_WIDTH = 8
/** The dark casing round the map's arrows: the tails', and the heads' (units of the 100 box). */
export const LANE_CASING_WIDTH = 12
export const LANE_HEAD_CASING = 6

/** The map's lane arrows: drawn into this square canvas (pixels) at this pixel ratio, at this MapLibre
 * icon-size, with this much empty border round the 100-unit glyph. The widest picture (left+u-turn) stays
 * narrower than the 4.5 m between lanes at the junction map's coarsest world scale (0.34 m per pixel): see
 * laneGlyph.test.ts. */
export const LANE_ICON_PIXELS = 44
export const LANE_ICON_PIXEL_RATIO = 2
export const LANE_ICON_SIZE = 0.95
export const LANE_GLYPH_PAD = 4
/** The glyph's extent including that border: what the canvas's scale is worked out from. */
export const LANE_GLYPH_UNITS = 100 + 2 * LANE_GLYPH_PAD

const round = (value: number) => Math.round(value * 10) / 10
const pt = (x: number, y: number): P => [round(x), round(y)]

/** `steps + 1` points from `from` to `to`. */
function line(from: P, to: P, steps = 1): P[] {
  return Array.from({ length: steps + 1 }, (_, i) => {
    const t = i / steps
    return pt(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t)
  })
}

function quad(from: P, control: P, to: P, steps = 12): P[] {
  return Array.from({ length: steps + 1 }, (_, i) => {
    const t = i / steps
    const u = 1 - t
    return pt(
      u * u * from[0] + 2 * u * t * control[0] + t * t * to[0],
      u * u * from[1] + 2 * u * t * control[1] + t * t * to[1],
    )
  })
}

function cubic(from: P, c1: P, c2: P, to: P, steps = 16): P[] {
  return Array.from({ length: steps + 1 }, (_, i) => {
    const t = i / steps
    const u = 1 - t
    return pt(
      u * u * u * from[0] + 3 * u * u * t * c1[0] + 3 * u * t * t * c2[0] + t * t * t * to[0],
      u * u * u * from[1] + 3 * u * u * t * c1[1] + 3 * u * t * t * c2[1] + t * t * t * to[1],
    )
  })
}

/** The pieces' points in order, without repeating a joint between two. */
function join(...pieces: P[][]): P[] {
  const points: P[] = []
  for (const piece of pieces) {
    for (const point of piece) {
      const last = points.at(-1)
      if (last && last[0] === point[0] && last[1] === point[1]) continue
      points.push(point)
    }
  }
  return points
}

const ORIGIN = pt(50, 92)
const STRAIGHT_TIP = pt(50, 4)
const STRAIGHT_BASE_Y = 24
/** The straight way's head: tip at the top, the base 20 units below, 9 either side. */
const STRAIGHT_HEAD: P[] = [STRAIGHT_TIP, pt(41, STRAIGHT_BASE_Y), pt(59, STRAIGHT_BASE_Y)]

/** A straight tail from the fork `forkY` up to the head's base and the head. */
function straightWay(forkY = 92): LaneArrowWay {
  return { shaft: line(pt(50, forkY), pt(50, STRAIGHT_BASE_Y)), head: STRAIGHT_HEAD }
}

/**
 * A lane turning left or right: the tail runs up to `y + 10`, bends to the side 8 units off the centre line, and
 * its head points sideways at `y` (the base 8 from the centre, the tip 20 further out).
 */
function sideWay(forkY: number, y: number, side: -1 | 1): LaneArrowWay {
  const base = 50 + side * 8
  return {
    shaft: join(line(pt(50, forkY), pt(50, y + 10)), quad(pt(50, y + 10), pt(50, y), pt(base, y))),
    head: [pt(base + side * 20, y), pt(base, y - 9), pt(base, y + 9)],
  }
}

/**
 * A diverge (leaving the road) or merge (joining it) lane: a gentle bend to 45° (diverge) or a 20° lean toward
 * the side (merge), its head at `base`, pointing that way — unlike a 90° turn.
 */
function gentleWay(kind: 'diverge' | 'merge', forkY: number, side: -1 | 1, base: P): LaneArrowWay {
  const angle = kind === 'merge' ? (20 * Math.PI) / 180 : Math.PI / 4
  const d: P = [side * Math.sin(angle), -Math.cos(angle)]
  const p: P = [Math.cos(angle), side * Math.sin(angle)]
  const tip = pt(base[0] + d[0] * 24, base[1] + d[1] * 24)
  const shaft =
    kind === 'diverge'
      ? join(cubic(pt(50, forkY), pt(50, forkY - 6), pt(base[0] - d[0] * 6, base[1] - d[1] * 6), base, 16))
      : join(cubic(pt(50, forkY), pt(50, Math.min(forkY - 8, base[1] + 10)), pt(base[0], base[1] + 16), base, 16))
  return {
    shaft,
    head: [tip, pt(base[0] + p[0] * 9, base[1] + p[1] * 9), pt(base[0] - p[0] * 9, base[1] - p[1] * 9)],
  }
}

/** A U-turn done on the left of the centre (or right, `side = 1`): up, round the top, down, head down. */
function loopWay(forkY: number, x1: number, headY: number, side: 1 | -1 = 1): LaneArrowWay {
  return {
    shaft: join(
      cubic(pt(50, forkY), pt(50, forkY - 20), pt(x1, forkY - 20), pt(x1, forkY)),
      line(pt(x1, forkY), pt(x1, headY)),
    ),
    head: [pt(x1, headY + 22), pt(x1 - side * 9, headY), pt(x1 + side * 9, headY)],
  }
}

const STANDALONE_U_TURN: LaneArrowWay = {
  shaft: join(
    line(pt(58, 92), pt(58, 50)),
    cubic(pt(58, 50), pt(58, 26), pt(42, 26), pt(42, 50)),
    line(pt(42, 50), pt(42, 60)),
  ),
  head: [pt(42, 82), pt(33, 60), pt(51, 60)],
}

/** The geometry of a lane's picture, built once per key and kept. */
const GEOMETRY: Record<LaneIconKey, LaneArrowGeometry> = {
  straight: { stem: null, ways: [straightWay()] },
  left: { stem: null, ways: [sideWay(92, 36, -1)] },
  right: { stem: null, ways: [sideWay(92, 36, 1)] },
  'u-turn': { stem: null, ways: [STANDALONE_U_TURN] },
  'straight+left': { stem: line(ORIGIN, pt(50, 60)), ways: [straightWay(60), sideWay(60, 50, -1)] },
  'straight+right': { stem: line(ORIGIN, pt(50, 60)), ways: [straightWay(60), sideWay(60, 50, 1)] },
  'left+right': { stem: line(ORIGIN, pt(50, 52)), ways: [sideWay(52, 42, -1), sideWay(52, 42, 1)] },
  'straight+left+right': {
    stem: line(ORIGIN, pt(50, 60)),
    ways: [straightWay(60), sideWay(60, 50, -1), sideWay(60, 50, 1)],
  },
  'diverge-left': { stem: null, ways: [gentleWay('diverge', 92, -1, pt(38, 42))] },
  'diverge-right': { stem: null, ways: [gentleWay('diverge', 92, 1, pt(62, 42))] },
  'merge-left': { stem: null, ways: [gentleWay('merge', 92, -1, pt(36, 42))] },
  'merge-right': { stem: null, ways: [gentleWay('merge', 92, 1, pt(64, 42))] },
  'straight+diverge-left': {
    stem: line(ORIGIN, pt(50, 80)),
    ways: [straightWay(80), gentleWay('diverge', 80, -1, pt(32, 54))],
  },
  'straight+diverge-right': {
    stem: line(ORIGIN, pt(50, 80)),
    ways: [straightWay(80), gentleWay('diverge', 80, 1, pt(68, 54))],
  },
  'straight+merge-left': {
    stem: line(ORIGIN, pt(50, 80)),
    ways: [straightWay(80), gentleWay('merge', 80, -1, pt(30, 58))],
  },
  'straight+merge-right': {
    stem: line(ORIGIN, pt(50, 80)),
    ways: [straightWay(80), gentleWay('merge', 80, 1, pt(70, 58))],
  },
  'left+u-turn': { stem: line(ORIGIN, pt(50, 50)), ways: [sideWay(50, 40, -1), loopWay(50, 70, 66)] },
  'right+u-turn': { stem: line(ORIGIN, pt(50, 50)), ways: [sideWay(50, 40, 1), loopWay(50, 30, 66, -1)] },
  'straight+u-turn': { stem: line(ORIGIN, pt(50, 60)), ways: [straightWay(60), loopWay(60, 70, 66)] },
}

/** The shape of a lane's picture: its stem, its ways' tails and heads. */
export function laneArrowGeometry(key: LaneIconKey): LaneArrowGeometry {
  return GEOMETRY[key]
}

/** A lane's arrow: the tail strokes and the filled heads, as SVG path strings in a 100 x 100 box (up = north). */
export interface LaneArrowPaths {
  shafts: string[]
  heads: string[]
}

/** SVG path data for a sampled polyline (or a closed polygon). */
function pathOf(points: readonly P[], close = false): string {
  const body = points.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x} ${y}`).join(' ')
  return close ? `${body} Z` : body
}

const PATHS: Record<LaneIconKey, LaneArrowPaths> = Object.fromEntries(
  LANE_ICON_KEYS.map((key) => {
    const geometry = GEOMETRY[key]
    return [
      key,
      {
        shafts: [...(geometry.stem ? [pathOf(geometry.stem)] : []), ...geometry.ways.map((way) => pathOf(way.shaft))],
        heads: geometry.ways.map((way) => pathOf(way.head, true)),
      },
    ]
  }),
) as Record<LaneIconKey, LaneArrowPaths>

/** The path strings for a lane's picture (its key's ways); the bar's SVG and the map's canvas both draw these. */
export function laneArrowPaths(key: LaneIconKey): LaneArrowPaths {
  return PATHS[key]
}

/** The map's scale from glyph units to CSS pixels (the icon's whole canvas, border included). */
export function laneGlyphUnitPx(): number {
  return ((LANE_ICON_PIXELS / LANE_ICON_PIXEL_RATIO) * LANE_ICON_SIZE) / LANE_GLYPH_UNITS
}

/** How wide a picture is drawn on the map, CSS pixels, casing included — for the lane-spacing test. */
export function laneGlyphWidthPx(key: LaneIconKey): number {
  const geometry = GEOMETRY[key]
  let min = Infinity
  let max = -Infinity
  const add = (x: number, casing: number) => {
    min = Math.min(min, x - casing / 2)
    max = Math.max(max, x + casing / 2)
  }
  for (const point of geometry.stem ?? []) add(point[0], LANE_CASING_WIDTH)
  for (const way of geometry.ways) {
    for (const point of way.shaft) add(point[0], LANE_CASING_WIDTH)
    for (const point of way.head) add(point[0], LANE_HEAD_CASING)
  }
  return (max - min) * laneGlyphUnitPx()
}

/** Whether a lane can be driven on the route: it's usable and trucks may drive it. */
export function lanePassable(lane: Pick<LaneInfo, 'usable' | 'trucks'>): boolean {
  return lane.usable && lane.trucks
}

/** How a lane is drawn: the route's own lane brightest (when it can be taken at all), a usable one lit,
 * anything else dimmed. */
export type LaneTier = 'chosen' | 'usable' | 'blocked'

export function laneTier(lane: Pick<LaneInfo, 'usable' | 'trucks' | 'chosen'>): LaneTier {
  // `chosen` is the first curve of the prefab's lane chain, and a prefab without a truck chain falls back to a
  // car one: chosen can come with usable or trucks false. Only a lane the truck may take can be the route's lane.
  if (!lanePassable(lane)) return 'blocked'
  return lane.chosen ? 'chosen' : 'usable'
}

/**
 * The way a lane runs into the junction, as a MapLibre bearing (degrees clockwise from north): 0 = north. The
 * game's ground has x east, z south, so north is `-z`.
 */
export function laneBearing(dir: readonly [number, number]): number {
  const degrees = (Math.atan2(dir[0], -dir[1]) * 180) / Math.PI
  return ((degrees % 360) + 360) % 360
}

/** How far before the junction's entrance node a lane's arrow stands, metres (on the road, short of the node). */
export const LANE_SETBACK_M = 20

/** The lane's arrow position: back along the lane from its centre at the entrance node. */
export function laneArrowPoint(lane: Pick<LaneInfo, 'at' | 'dir'>, setback = LANE_SETBACK_M): [number, number] {
  return [lane.at[0] - lane.dir[0] * setback, lane.at[1] - lane.dir[1] * setback]
}

/** The lane arrow's key and bearing for the map's features. */
export function laneFeatureProps(lane: LaneInfo): { key: LaneIconKey; bearing: number; tier: LaneTier } {
  return { key: laneIconKey(lane.dirs), bearing: laneBearing(lane.dir), tier: laneTier(lane) }
}

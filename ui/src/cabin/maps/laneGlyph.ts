import type { LaneDir, LaneInfo } from '../../shared/host'

/**
 * The lane arrows of the junction view and the lane bar: which arrow an icon shows, the way it points, and where
 * its lane sits. All plain, so the tests can check them without a browser (laneGlyph.test.ts). The arrow itself
 * is geometry here (projected, round joins and caps): SVG path strings for LaneGuide.tsx's `<svg>`, the same
 * strings stroked and filled on a canvas in junctionView.ts — one shape, two ways of drawing it.
 *
 * One builder, two sizes. `map` is the junction map's: slim, long arrows with their heads near the width of a
 * lane's mark on a road, so arrows in lanes 4.5 m apart don't overlap on the map (its coarsest scale is about
 * 0.34 m per pixel). `bar` is the lane bar's (Maps app and Dashboard): heavier tails and much larger heads, so
 * a left arrow reads as a left arrow at a glance beside the turn-by-turn glyph, as on Gaode's lane bar. Both
 * styles share the same keys, the same ways and the same builder; only the measurements below differ.
 *
 * Every picture is then centred on its 100 x 100 box's (50,50) and scaled to one size by its drawn extent
 * (stroke and casings included): the map's to LANE_MAP_SIZE, the bar's to LANE_BAR_SIZE along its longest
 * side, so a left, a right, a straight and a U-turn sit in the same place and look the same size.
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

/** The two drawings of the same arrows: the junction map's slim ones, and the lane bar's bold ones. */
export type LaneGlyphStyle = 'map' | 'bar'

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

/** The tail's stroke width, in the glyph's units: the map's slim arrow, and the lane bar's bolder one (the
 * lane bar's is the SVG's stroke; the map's is the colour stroke on its canvas). */
export const LANE_STROKE_WIDTH = 8
export const LANE_BAR_STROKE_WIDTH = 11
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

/**
 * The measurements of one drawing, in glyph units: the head sizes, how far from the centre line a side head
 * stands and turns, the fork heights, and the U-turn loops. The builder below is shared; these are what differ
 * between the map's slim arrows and the bar's bold ones.
 */
interface GlyphSizes {
  straightHalf: number
  straightBaseY: number
  sideBase: number
  sideHalf: number
  sideLength: number
  sideBend: number
  sideStandaloneY: number
  sideComboY: number
  sidePairY: number
  uTurnSideY: number
  gentleHalf: number
  gentleLength: number
  gentleTaper: number
  divergeFork: number
  divergeStandalone: P
  divergeCombo: P
  mergeFork: number
  mergeStandalone: P
  mergeCombo: P
  loopTop: number
  loopHalf: number
  loopLength: number
  loopSideX: number
  loopSideHeadY: number
  loopStraightFork: number
  loopStraightX: number
  loopStraightHeadY: number
  uTurnStemX: number
  uTurnLoopX: number
  uTurnBaseY: number
  uTurnControlY: number
  uTurnHeadY: number
}

/** The junction map's slim arrows: heads 9 units either side of their tip's axis, tails 8 wide. */
const MAP_SIZES: GlyphSizes = {
  straightHalf: 9,
  straightBaseY: 24,
  sideBase: 8,
  sideHalf: 9,
  sideLength: 20,
  sideBend: 10,
  sideStandaloneY: 36,
  sideComboY: 50,
  sidePairY: 42,
  uTurnSideY: 40,
  gentleHalf: 9,
  gentleLength: 24,
  gentleTaper: 6,
  divergeFork: 80,
  divergeStandalone: [62, 42],
  divergeCombo: [68, 54],
  mergeFork: 80,
  mergeStandalone: [64, 42],
  mergeCombo: [70, 58],
  loopTop: 20,
  loopHalf: 9,
  loopLength: 22,
  loopSideX: 70,
  loopSideHeadY: 66,
  loopStraightFork: 60,
  loopStraightX: 70,
  loopStraightHeadY: 66,
  uTurnStemX: 58,
  uTurnLoopX: 42,
  uTurnBaseY: 50,
  uTurnControlY: 26,
  uTurnHeadY: 60,
}

/** The lane bar's bold arrows: heads 13 units either side (26 wide) and 22 long, tails 11 wide (SVG stroke),
 * 14-unit bends and wider side gaps, so a turn reads as a turn at 42 px. */
const BAR_SIZES: GlyphSizes = {
  straightHalf: 13,
  straightBaseY: 30,
  sideBase: 10,
  sideHalf: 14,
  sideLength: 22,
  sideBend: 14,
  sideStandaloneY: 44,
  sideComboY: 58,
  sidePairY: 46,
  uTurnSideY: 46,
  gentleHalf: 13,
  gentleLength: 22,
  gentleTaper: 8,
  divergeFork: 84,
  divergeStandalone: [62, 46],
  divergeCombo: [70, 64],
  mergeFork: 84,
  mergeStandalone: [66, 44],
  mergeCombo: [72, 66],
  loopTop: 26,
  loopHalf: 14,
  loopLength: 22,
  loopSideX: 72,
  loopSideHeadY: 70,
  loopStraightFork: 60,
  loopStraightX: 74,
  loopStraightHeadY: 70,
  uTurnStemX: 62,
  uTurnLoopX: 38,
  uTurnBaseY: 52,
  uTurnControlY: 26,
  uTurnHeadY: 62,
}

/** A straight tail from the fork `forkY` up to the head's base, and a head `half` either side of the axis. */
function straightWay(s: GlyphSizes, forkY = 92): LaneArrowWay {
  return {
    shaft: line(pt(50, forkY), pt(50, s.straightBaseY)),
    head: [pt(50, 4), pt(50 - s.straightHalf, s.straightBaseY), pt(50 + s.straightHalf, s.straightBaseY)],
  }
}

/** A lane turning left or right: the tail runs up to `y + bend`, bends to the side, and its head points
 * sideways at `y`, the base `sideBase` from the centre and the tip `sideLength` further out. */
function sideWay(s: GlyphSizes, forkY: number, y: number, side: -1 | 1): LaneArrowWay {
  const base = 50 + side * s.sideBase
  return {
    shaft: join(line(pt(50, forkY), pt(50, y + s.sideBend)), quad(pt(50, y + s.sideBend), pt(50, y), pt(base, y))),
    head: [pt(base + side * s.sideLength, y), pt(base, y - s.sideHalf), pt(base, y + s.sideHalf)],
  }
}

/** A diverge (leaving the road) or merge (joining it) lane: a gentle bend to 45° (diverge) or a 20° lean
 * toward the side (merge), its head at `base` pointing that way — unlike a 90° turn. */
function gentleWay(s: GlyphSizes, kind: 'diverge' | 'merge', forkY: number, side: -1 | 1, base: P): LaneArrowWay {
  const angle = kind === 'merge' ? (20 * Math.PI) / 180 : Math.PI / 4
  const d: P = [side * Math.sin(angle), -Math.cos(angle)]
  const p: P = [Math.cos(angle), side * Math.sin(angle)]
  const tip = pt(base[0] + d[0] * s.gentleLength, base[1] + d[1] * s.gentleLength)
  const t = s.gentleTaper
  const shaft =
    kind === 'diverge'
      ? cubic(pt(50, forkY), pt(50, forkY - t), pt(base[0] - d[0] * t, base[1] - d[1] * t), base, 16)
      : cubic(pt(50, forkY), pt(50, Math.min(forkY - 8, base[1] + 10)), pt(base[0], base[1] + 16), base, 16)
  return {
    shaft,
    head: [
      tip,
      pt(base[0] + p[0] * s.gentleHalf, base[1] + p[1] * s.gentleHalf),
      pt(base[0] - p[0] * s.gentleHalf, base[1] - p[1] * s.gentleHalf),
    ],
  }
}

/** A U-turn done beside the centre: up from the fork (x = 50), round the top to `x1`, down, head down. */
function loopWay(s: GlyphSizes, forkY: number, x1: number, headY: number): LaneArrowWay {
  return {
    shaft: join(
      cubic(pt(50, forkY), pt(50, forkY - s.loopTop), pt(x1, forkY - s.loopTop), pt(x1, forkY)),
      line(pt(x1, forkY), pt(x1, headY)),
    ),
    head: [pt(x1, headY + s.loopLength), pt(x1 - s.loopHalf, headY), pt(x1 + s.loopHalf, headY)],
  }
}

/** A U-turn alone: up the right side, round the top, down the left, head down. */
function uTurnWay(s: GlyphSizes): LaneArrowWay {
  return {
    shaft: join(
      line(pt(s.uTurnStemX, 92), pt(s.uTurnStemX, s.uTurnBaseY)),
      cubic(
        pt(s.uTurnStemX, s.uTurnBaseY),
        pt(s.uTurnStemX, s.uTurnControlY),
        pt(s.uTurnLoopX, s.uTurnControlY),
        pt(s.uTurnLoopX, s.uTurnBaseY),
      ),
      line(pt(s.uTurnLoopX, s.uTurnBaseY), pt(s.uTurnLoopX, s.uTurnHeadY)),
    ),
    head: [
      pt(s.uTurnLoopX, s.uTurnHeadY + s.loopLength),
      pt(s.uTurnLoopX - s.loopHalf, s.uTurnHeadY),
      pt(s.uTurnLoopX + s.loopHalf, s.uTurnHeadY),
    ],
  }
}

/** The same point on the other side of the centre line. */
function mirrored([x, y]: P): P {
  return [100 - x, y]
}

/** One lane picture, built from a style's measurements. */
function buildGeometry(key: LaneIconKey, s: GlyphSizes): LaneArrowGeometry {
  const origin = pt(50, 92)
  switch (key) {
    case 'straight':
      return { stem: null, ways: [straightWay(s)] }
    case 'left':
      return { stem: null, ways: [sideWay(s, 92, s.sideStandaloneY, -1)] }
    case 'right':
      return { stem: null, ways: [sideWay(s, 92, s.sideStandaloneY, 1)] }
    case 'u-turn':
      return { stem: null, ways: [uTurnWay(s)] }
    case 'straight+left': {
      const fork = s.sideComboY + s.sideBend
      return { stem: line(origin, pt(50, fork)), ways: [straightWay(s, fork), sideWay(s, fork, s.sideComboY, -1)] }
    }
    case 'straight+right': {
      const fork = s.sideComboY + s.sideBend
      return { stem: line(origin, pt(50, fork)), ways: [straightWay(s, fork), sideWay(s, fork, s.sideComboY, 1)] }
    }
    case 'left+right': {
      const fork = s.sidePairY + s.sideBend
      return {
        stem: line(origin, pt(50, fork)),
        ways: [sideWay(s, fork, s.sidePairY, -1), sideWay(s, fork, s.sidePairY, 1)],
      }
    }
    case 'straight+left+right': {
      const fork = s.sideComboY + s.sideBend
      return {
        stem: line(origin, pt(50, fork)),
        ways: [straightWay(s, fork), sideWay(s, fork, s.sideComboY, -1), sideWay(s, fork, s.sideComboY, 1)],
      }
    }
    case 'diverge-left':
      return { stem: null, ways: [gentleWay(s, 'diverge', 92, -1, mirrored(s.divergeStandalone))] }
    case 'diverge-right':
      return { stem: null, ways: [gentleWay(s, 'diverge', 92, 1, s.divergeStandalone)] }
    case 'merge-left':
      return { stem: null, ways: [gentleWay(s, 'merge', 92, -1, mirrored(s.mergeStandalone))] }
    case 'merge-right':
      return { stem: null, ways: [gentleWay(s, 'merge', 92, 1, s.mergeStandalone)] }
    case 'straight+diverge-left':
      return {
        stem: line(origin, pt(50, s.divergeFork)),
        ways: [straightWay(s, s.divergeFork), gentleWay(s, 'diverge', s.divergeFork, -1, mirrored(s.divergeCombo))],
      }
    case 'straight+diverge-right':
      return {
        stem: line(origin, pt(50, s.divergeFork)),
        ways: [straightWay(s, s.divergeFork), gentleWay(s, 'diverge', s.divergeFork, 1, s.divergeCombo)],
      }
    case 'straight+merge-left':
      return {
        stem: line(origin, pt(50, s.mergeFork)),
        ways: [straightWay(s, s.mergeFork), gentleWay(s, 'merge', s.mergeFork, -1, mirrored(s.mergeCombo))],
      }
    case 'straight+merge-right':
      return {
        stem: line(origin, pt(50, s.mergeFork)),
        ways: [straightWay(s, s.mergeFork), gentleWay(s, 'merge', s.mergeFork, 1, s.mergeCombo)],
      }
    case 'left+u-turn': {
      const fork = s.uTurnSideY + s.sideBend
      return {
        stem: line(origin, pt(50, fork)),
        ways: [sideWay(s, fork, s.uTurnSideY, -1), loopWay(s, fork, s.loopSideX, s.loopSideHeadY)],
      }
    }
    case 'right+u-turn': {
      const fork = s.uTurnSideY + s.sideBend
      return {
        stem: line(origin, pt(50, fork)),
        ways: [sideWay(s, fork, s.uTurnSideY, 1), loopWay(s, fork, 100 - s.loopSideX, s.loopSideHeadY)],
      }
    }
    case 'straight+u-turn':
      return {
        stem: line(origin, pt(50, s.loopStraightFork)),
        ways: [
          straightWay(s, s.loopStraightFork),
          loopWay(s, s.loopStraightFork, s.loopStraightX, s.loopStraightHeadY),
        ],
      }
  }
}

/** The longest side of a picture's drawn extent (stroke and heads included), in the 100-unit box: every picture
 * is centred on (50,50) and scaled to its style's size, so all directions look the same size. The map's is
 * the largest that keeps even the widest picture (left+right) inside the 4.5 m between lanes at the map's
 * coarsest world scale (0.34 m per pixel): see laneGlyph.test.ts. */
export const LANE_MAP_SIZE = 74
export const LANE_BAR_SIZE = 88

/** A picture's drawn extent in the 100-unit box: the heads' fills and the tails' strokes (with casings on the
 * map). */
export interface LaneGlyphBox {
  minX: number
  minY: number
  maxX: number
  maxY: number
}

function shaftHalf(style: LaneGlyphStyle): number {
  return (style === 'bar' ? LANE_BAR_STROKE_WIDTH : LANE_CASING_WIDTH) / 2
}

function headHalf(style: LaneGlyphStyle): number {
  return style === 'map' ? LANE_HEAD_CASING / 2 : 0
}

/** Every drawn point of a picture, with how far its stroke reaches past it. */
interface DrawnPoint {
  x: number
  y: number
  half: number
}

function drawnPoints(geometry: LaneArrowGeometry, style: LaneGlyphStyle): DrawnPoint[] {
  const points: DrawnPoint[] = []
  const shafts = [...(geometry.stem ? [geometry.stem] : []), ...geometry.ways.map((way) => way.shaft)]
  for (const shaft of shafts) for (const [x, y] of shaft) points.push({ x, y, half: shaftHalf(style) })
  for (const way of geometry.ways) for (const [x, y] of way.head) points.push({ x, y, half: headHalf(style) })
  return points
}

/** The drawn extent of these points once scaled by `scale` (the stroke's half-width is not scaled: the bar's
 * SVG and the map's canvas stroke the final, already-scaled paths). */
function boundsAt(points: readonly DrawnPoint[], scale: number): LaneGlyphBox {
  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  for (const { x, y, half } of points) {
    minX = Math.min(minX, x * scale - half)
    minY = Math.min(minY, y * scale - half)
    maxX = Math.max(maxX, x * scale + half)
    maxY = Math.max(maxY, y * scale + half)
  }
  return { minX, minY, maxX, maxY }
}

/**
 * Puts a picture's drawn extent's centre on (50,50), and scales it so its longest side is the style's size
 * (LANE_MAP_SIZE / LANE_BAR_SIZE): every direction is thus the same size and in the same place. The scale is
 * solved for with the strokes at their fixed width (so it is the drawn size that is unified, not just the
 * centre lines), then one affine move is applied to the whole picture — the ways stay apart.
 */
function normGeometry(geometry: LaneArrowGeometry, style: LaneGlyphStyle): LaneArrowGeometry {
  const points = drawnPoints(geometry, style)
  const target = style === 'bar' ? LANE_BAR_SIZE : LANE_MAP_SIZE
  let scale = 1
  let box = boundsAt(points, scale)
  for (let i = 0; i < 10; i++) {
    const side = Math.max(box.maxX - box.minX, box.maxY - box.minY) || 1
    const next = scale * (target / side)
    if (Math.abs(next - scale) < 1e-7) break
    scale = next
    box = boundsAt(points, scale)
  }
  const shiftX = 50 - (box.minX + box.maxX) / 2
  const shiftY = 50 - (box.minY + box.maxY) / 2
  const move = ([x, y]: P): P => pt(x * scale + shiftX, y * scale + shiftY)
  return {
    stem: geometry.stem ? geometry.stem.map(move) : null,
    ways: geometry.ways.map((way) => ({ shaft: way.shaft.map(move), head: way.head.map(move) })),
  }
}

const GEOMETRY: Record<LaneGlyphStyle, Record<LaneIconKey, LaneArrowGeometry>> = {
  map: Object.fromEntries(
    LANE_ICON_KEYS.map((key) => [key, normGeometry(buildGeometry(key, MAP_SIZES), 'map')]),
  ) as Record<LaneIconKey, LaneArrowGeometry>,
  bar: Object.fromEntries(
    LANE_ICON_KEYS.map((key) => [key, normGeometry(buildGeometry(key, BAR_SIZES), 'bar')]),
  ) as Record<LaneIconKey, LaneArrowGeometry>,
}

/** A picture's drawn extent (in the 100-unit box, its stroke and casings included). Its centre is (50,50). */
export function laneGlyphBox(key: LaneIconKey, style: LaneGlyphStyle = 'map'): LaneGlyphBox {
  return boundsAt(drawnPoints(GEOMETRY[style][key], style), 1)
}

/** The shape of a lane's picture: its stem, its ways' tails and heads. */
export function laneArrowGeometry(key: LaneIconKey, style: LaneGlyphStyle = 'map'): LaneArrowGeometry {
  return GEOMETRY[style][key]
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

const PATHS: Record<LaneGlyphStyle, Record<LaneIconKey, LaneArrowPaths>> = {
  map: Object.fromEntries(LANE_ICON_KEYS.map((key) => [key, pathsOf(GEOMETRY.map[key])])) as Record<
    LaneIconKey,
    LaneArrowPaths
  >,
  bar: Object.fromEntries(LANE_ICON_KEYS.map((key) => [key, pathsOf(GEOMETRY.bar[key])])) as Record<
    LaneIconKey,
    LaneArrowPaths
  >,
}

function pathsOf(geometry: LaneArrowGeometry): LaneArrowPaths {
  return {
    shafts: [...(geometry.stem ? [pathOf(geometry.stem)] : []), ...geometry.ways.map((way) => pathOf(way.shaft))],
    heads: geometry.ways.map((way) => pathOf(way.head, true)),
  }
}

/** The path strings for a lane's picture (its key's ways); the bar's SVG and the map's canvas both draw these. */
export function laneArrowPaths(key: LaneIconKey, style: LaneGlyphStyle = 'map'): LaneArrowPaths {
  return PATHS[style][key]
}

/** The map's scale from glyph units to CSS pixels (the icon's whole canvas, border included). */
export function laneGlyphUnitPx(): number {
  return ((LANE_ICON_PIXELS / LANE_ICON_PIXEL_RATIO) * LANE_ICON_SIZE) / LANE_GLYPH_UNITS
}

/** How wide a picture is drawn on the map, CSS pixels, casing included — for the lane-spacing test. */
export function laneGlyphWidthPx(key: LaneIconKey): number {
  const geometry = GEOMETRY.map[key]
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

/**
 * Whether the lane guide shows. The host sends the lanes of the route's next junction — a straight-through one
 * too — so a multi-lane road's lanes stay up all the time, whatever turn comes next. A single lane is only for
 * this junction's own turn approach: the junction card's turn (`maneuver`) must be the lane data's junction
 * (`lanesNode`) and `following` (close ahead, not yet past). A far turn's single lane is not shown while a
 * straight-through junction's lane is the data in force.
 */
export function laneGuideShown(
  lanes: readonly LaneInfo[],
  following: boolean,
  maneuver: { node: number } | null,
  lanesNode: number | null,
): boolean {
  return lanes.length > 0 && (lanes.length > 1 || (following && maneuver?.node === lanesNode))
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

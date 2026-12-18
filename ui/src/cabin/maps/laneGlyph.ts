import type { LaneDir, LaneInfo } from '../../shared/host'

/**
 * The lane arrows of the junction view and the lane bar: which arrow an icon shows, the way it points, and where
 * its lane sits. All plain, so the tests can check them without a browser (laneGlyph.test.ts). The picture is
 * drawn from SVG path strings (LaneGuide.tsx puts them in an `<svg>`, junctionView.ts strokes them on a canvas):
 * one set of paths, two ways of drawing them.
 */

/** The arrow pictures there are: each a lane's ways, the common ones. Anything else falls back to the nearest. */
export type LaneIconKey =
  'straight' | 'left' | 'right' | 'u-turn' | 'straight+left' | 'straight+right' | 'left+right' | 'straight+left+right'

export const LANE_ICON_KEYS: readonly LaneIconKey[] = [
  'straight',
  'left',
  'right',
  'u-turn',
  'straight+left',
  'straight+right',
  'left+right',
  'straight+left+right',
]

/**
 * The arrow picture for a lane's ways. The common combinations are their own pictures; anything else falls back
 * to one of them, naming what it can: a U-turn with others as a U-turn, an unknown way as straight.
 */
export function laneIconKey(dirs: readonly LaneDir[]): LaneIconKey {
  const ways = new Set(dirs)
  const straight = ways.has('straight')
  const left = ways.has('left')
  const right = ways.has('right')
  if (ways.has('u-turn')) return 'u-turn'
  if (straight && left && right) return 'straight+left+right'
  if (straight && left) return 'straight+left'
  if (straight && right) return 'straight+right'
  if (left && right) return 'left+right'
  if (left) return 'left'
  if (right) return 'right'
  return 'straight'
}

/** A lane's arrow: the tail strokes and the filled heads, as SVG path strings in a 100 x 100 box (up = north). */
export interface LaneArrowPaths {
  shafts: string[]
  heads: string[]
}

/** The straight arrow's tail and head (pointing up, to y = 4). */
const STRAIGHT_SHAFT = 'M50 94 L50 34'
const STRAIGHT_HEAD = 'M50 4 L33 36 L67 36 Z'
/** A lane bending left: down to y = 56, then round to the left, its head pointing left. */
const LEFT_SHAFT = 'M50 94 L50 56 Q50 38 34 38 L30 38'
const LEFT_HEAD = 'M4 38 L33 21 L33 55 Z'
/** And right, the same the other way. */
const RIGHT_SHAFT = 'M50 94 L50 56 Q50 38 66 38 L70 38'
const RIGHT_HEAD = 'M96 38 L67 21 L67 55 Z'
/** A branch leaving the straight head's tail, to the left or the right. */
const BRANCH_LEFT = 'M50 62 Q50 38 34 38 L30 38'
const BRANCH_RIGHT = 'M50 62 Q50 38 66 38 L70 38'
/** A U-turn: up the right side, round the top, down the left, its head pointing down. */
const U_TURN_SHAFT = 'M68 94 L68 44 C68 16 32 16 32 44 L32 56'
const U_TURN_HEAD = 'M32 88 L16 56 L48 56 Z'

/** The path strings for a lane's picture (its key's ways). */
export function laneArrowPaths(key: LaneIconKey): LaneArrowPaths {
  switch (key) {
    case 'straight':
      return { shafts: [STRAIGHT_SHAFT], heads: [STRAIGHT_HEAD] }
    case 'left':
      return { shafts: [LEFT_SHAFT], heads: [LEFT_HEAD] }
    case 'right':
      return { shafts: [RIGHT_SHAFT], heads: [RIGHT_HEAD] }
    case 'u-turn':
      return { shafts: [U_TURN_SHAFT], heads: [U_TURN_HEAD] }
    case 'straight+left':
      return { shafts: [STRAIGHT_SHAFT, BRANCH_LEFT], heads: [STRAIGHT_HEAD, LEFT_HEAD] }
    case 'straight+right':
      return { shafts: [STRAIGHT_SHAFT, BRANCH_RIGHT], heads: [STRAIGHT_HEAD, RIGHT_HEAD] }
    case 'left+right':
      return {
        shafts: ['M50 94 L50 62', BRANCH_LEFT, BRANCH_RIGHT],
        heads: [LEFT_HEAD, RIGHT_HEAD],
      }
    case 'straight+left+right':
      return { shafts: [STRAIGHT_SHAFT, BRANCH_LEFT, BRANCH_RIGHT], heads: [STRAIGHT_HEAD, LEFT_HEAD, RIGHT_HEAD] }
  }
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

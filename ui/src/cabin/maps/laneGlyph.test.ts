import { describe, expect, it } from 'vitest'
import {
  LANE_BAR_SIZE,
  LANE_BAR_STROKE_WIDTH,
  LANE_HEAD_CASING,
  LANE_ICON_KEYS,
  LANE_MAP_SIZE,
  LANE_STROKE_WIDTH,
  laneArrowGeometry,
  laneArrowPaths,
  laneArrowPoint,
  laneBearing,
  laneFeatureProps,
  laneGlyphBox,
  laneGuideShown,
  laneGlyphUnitPx,
  laneGlyphWidthPx,
  laneIconKey,
  lanePassable,
  laneTier,
  type LaneIconKey,
} from './laneGlyph'
import type { LaneInfo } from '../../shared/host'

/** A point of the 100 x 100 glyph grid. */
type P = [number, number]

describe('laneIconKey', () => {
  it('gives the common ways their own pictures', () => {
    expect(laneIconKey(['straight'])).toBe('straight')
    expect(laneIconKey(['left'])).toBe('left')
    expect(laneIconKey(['right'])).toBe('right')
    expect(laneIconKey(['u-turn'])).toBe('u-turn')
    expect(laneIconKey(['straight', 'left'])).toBe('straight+left')
    expect(laneIconKey(['right', 'straight'])).toBe('straight+right')
    expect(laneIconKey(['left', 'right'])).toBe('left+right')
    expect(laneIconKey(['straight', 'left', 'right'])).toBe('straight+left+right')
  })

  it('has pictures for the gentle ways (diverge, merge) with and without straight', () => {
    expect(laneIconKey(['diverge-left'])).toBe('diverge-left')
    expect(laneIconKey(['diverge-right'])).toBe('diverge-right')
    expect(laneIconKey(['merge-left'])).toBe('merge-left')
    expect(laneIconKey(['merge-right'])).toBe('merge-right')
    expect(laneIconKey(['straight', 'diverge-right'])).toBe('straight+diverge-right')
    expect(laneIconKey(['diverge-left', 'straight'])).toBe('straight+diverge-left')
    expect(laneIconKey(['straight', 'merge-right'])).toBe('straight+merge-right')
    expect(laneIconKey(['merge-left', 'straight'])).toBe('straight+merge-left')
  })

  it('keeps the ways beside a U-turn (no longer only the U-turn)', () => {
    expect(laneIconKey(['left', 'u-turn'])).toBe('left+u-turn')
    expect(laneIconKey(['u-turn', 'left'])).toBe('left+u-turn')
    expect(laneIconKey(['right', 'u-turn'])).toBe('right+u-turn')
    expect(laneIconKey(['straight', 'u-turn'])).toBe('straight+u-turn')
  })

  it('falls back to a picture it has, for anything else', () => {
    expect(laneIconKey([])).toBe('straight')
    expect(laneIconKey(['u-turn', 'left', 'straight'])).toBe('straight+left')
    expect(laneIconKey(['left', 'straight', 'straight'])).toBe('straight+left')
    expect(laneIconKey(['diverge-right', 'merge-left'])).toBe('diverge-right')
  })
})

describe('laneArrowGeometry', () => {
  const STYLES = ['map', 'bar'] as const
  const strokeOf = (style: (typeof STYLES)[number]) => (style === 'bar' ? LANE_BAR_STROKE_WIDTH : LANE_STROKE_WIDTH)

  it("has a picture for every key and style, with the key's ways as its ways", () => {
    const heads: Record<LaneIconKey, number> = {
      straight: 1,
      left: 1,
      right: 1,
      'u-turn': 1,
      'straight+left': 2,
      'straight+right': 2,
      'left+right': 2,
      'straight+left+right': 3,
      'diverge-left': 1,
      'diverge-right': 1,
      'merge-left': 1,
      'merge-right': 1,
      'straight+diverge-left': 2,
      'straight+diverge-right': 2,
      'straight+merge-left': 2,
      'straight+merge-right': 2,
      'left+u-turn': 2,
      'right+u-turn': 2,
      'straight+u-turn': 2,
    }
    for (const style of STYLES) {
      for (const key of LANE_ICON_KEYS) {
        const geometry = laneArrowGeometry(key, style)
        const paths = laneArrowPaths(key, style)
        expect(geometry.ways.length, `${style} ${key}`).toBe(heads[key])
        expect(geometry.ways.length, `${style} ${key}`).toBe(key.split('+').length)
        expect(paths.heads.length, `${style} ${key}`).toBe(geometry.ways.length)
        expect(paths.shafts.length, `${style} ${key}`).toBe(geometry.ways.length + (geometry.stem ? 1 : 0))
        for (const d of [...paths.shafts, ...paths.heads]) expect(d, `${style} ${key}`).toMatch(/^M[\d. ]+L[\d. L]+/)
      }
    }
  })

  it('shares one stem, each way leaving it at its fork', () => {
    for (const style of STYLES) {
      for (const key of LANE_ICON_KEYS) {
        const geometry = laneArrowGeometry(key, style)
        if (geometry.stem) {
          for (const way of geometry.ways) expect(way.shaft[0], `${style} ${key}`).toEqual(geometry.stem.at(-1))
        } else {
          expect(geometry.ways, `${style} ${key}`).toHaveLength(1)
        }
      }
    }
  })

  it('centres every picture on (50,50), and gives each style one size', () => {
    for (const style of STYLES) {
      for (const key of LANE_ICON_KEYS) {
        const box = laneGlyphBox(key, style)
        expect((box.minX + box.maxX) / 2, `${style} ${key}: x centre`).toBeCloseTo(50, 0)
        expect((box.minY + box.maxY) / 2, `${style} ${key}: y centre`).toBeCloseTo(50, 0)
      }
    }
    // Every picture fills its style's size along its longest side: a left, a right, a straight and a U-turn
    // look the same size (bar beside the turn-by-turn glyph, map beside its lane neighbours).
    for (const [style, target] of [
      ['map', LANE_MAP_SIZE],
      ['bar', LANE_BAR_SIZE],
    ] as const) {
      const spans = LANE_ICON_KEYS.map((key) => {
        const box = laneGlyphBox(key, style)
        return Math.max(box.maxX - box.minX, box.maxY - box.minY)
      })
      for (const span of spans) expect(span, style).toBeCloseTo(target, 0)
      expect(Math.max(...spans) - Math.min(...spans), style).toBeLessThan(1)
    }
  })

  it('keeps every pair of heads apart, and side heads clearly below a straight head', () => {
    for (const style of STYLES) {
      for (const key of LANE_ICON_KEYS) {
        const geometry = laneArrowGeometry(key, style)
        for (let a = 0; a < geometry.ways.length; a++) {
          for (let b = a + 1; b < geometry.ways.length; b++) {
            const distance = polygonDistance(geometry.ways[a].head, geometry.ways[b].head)
            expect(distance, `${style} ${key}: heads ${a} and ${b}`).toBeGreaterThan(10)
          }
        }
        if (key.startsWith('straight') && geometry.ways.length > 1) {
          const straight = geometry.ways[0]
          const straightBottom = Math.max(...straight.head.map(([, y]) => y))
          for (const way of geometry.ways.slice(1)) {
            const top = Math.min(...way.head.map(([, y]) => y))
            expect(top, `${style} ${key}: side head below the straight head`).toBeGreaterThan(straightBottom + 5)
          }
        }
      }
    }
  })

  it("keeps every head clear of every other way's tail and the stem", () => {
    for (const style of STYLES) {
      for (const key of LANE_ICON_KEYS) {
        const geometry = laneArrowGeometry(key, style)
        const shafts: { label: string; points: P[] }[] = []
        if (geometry.stem) shafts.push({ label: 'stem', points: geometry.stem })
        geometry.ways.forEach((way, i) => {
          shafts.push({ label: `way ${i}`, points: way.shaft })
          for (const other of shafts) {
            if (other.label === `way ${i}`) continue
            const distance = polygonPolylineDistance(way.head, other.points)
            expect(distance, `${style} ${key}: head ${i} against ${other.label}`).toBeGreaterThan(strokeOf(style) / 2)
          }
        })
      }
    }
  })

  it("doesn't let two tails cross after they've left the shared fork", () => {
    for (const style of STYLES) {
      for (const key of LANE_ICON_KEYS) {
        const geometry = laneArrowGeometry(key, style)
        const shafts: { label: string; points: P[] }[] = []
        if (geometry.stem) shafts.push({ label: 'stem', points: geometry.stem })
        geometry.ways.forEach((way, i) => shafts.push({ label: `way ${i}`, points: way.shaft }))
        for (let a = 0; a < shafts.length; a++) {
          for (let b = a + 1; b < shafts.length; b++) {
            // Where the strokes touch (centres closer than the stroke's width) must be one run, at the fork.
            for (const [from, to] of [
              [shafts[a], shafts[b]],
              [shafts[b], shafts[a]],
            ] as const) {
              const touching = from.points.map((p) => distanceToPolyline(p, to.points) < strokeOf(style))
              expect(contiguous(touching), `${style} ${key}: ${from.label} against ${to.label}`).toBe(true)
            }
          }
        }
      }
    }
  })

  it('keeps the junction map arrows slim (between neighbouring lanes), and the bar arrows bold', () => {
    // 4.5 m between lanes at the map's coarsest world scale (0.34 m per pixel): 13.2 px. The widest picture
    // (casing included) must stay inside that, so two lanes' arrows never overlap.
    const lane = 4.5 / 0.34
    for (const key of LANE_ICON_KEYS) {
      expect(laneGlyphWidthPx(key), key).toBeLessThan(lane)
    }
    // The map's straight arrow is narrow and long: at least twice as tall as it is wide.
    const mapStraight = laneArrowGeometry('straight', 'map')
    const mapTop = Math.min(...mapStraight.ways[0].head.map(([, y]) => y))
    const mapBottom = Math.max(...mapStraight.ways[0].shaft.map(([, y]) => y))
    const heightPx = (mapBottom - mapTop) * laneGlyphUnitPx()
    expect(heightPx / laneGlyphWidthPx('straight')).toBeGreaterThan(2)
    expect(LANE_HEAD_CASING).toBeGreaterThan(0)

    // The bar's arrow is the bold one: after fitting to LANE_BAR_SIZE, a straight head is ~24 units wide, a
    // turn's ~29 x 37, the tails 11 wide — a clear 90° bend with a broad triangle, like the turn-by-turn glyph.
    const straight = laneArrowGeometry('straight', 'bar')
    const straightHead = straight.ways[0].head
    expect(
      Math.max(...straightHead.map(([x]) => x)) - Math.min(...straightHead.map(([x]) => x)),
    ).toBeGreaterThanOrEqual(24)
    const left = laneArrowGeometry('left', 'bar').ways[0]
    const leftHead = left.head
    expect(Math.max(...leftHead.map(([, y]) => y)) - Math.min(...leftHead.map(([, y]) => y))).toBeGreaterThanOrEqual(26)
    // The head points left: its tip is the leftmost point, the base the two rightmost.
    const tip = leftHead.reduce((a, b) => (a[0] < b[0] ? a : b))
    expect(tip[0]).toBeLessThan(Math.min(...leftHead.filter((p) => p !== tip).map(([x]) => x)))
    expect(LANE_BAR_STROKE_WIDTH).toBeGreaterThan(LANE_STROKE_WIDTH)
    // The U-turn's head points down: its tip is below its base.
    const uTurn = laneArrowGeometry('u-turn', 'bar').ways[0]
    const uTip = uTurn.head.reduce((a, b) => (a[1] > b[1] ? a : b))
    expect(uTip[1]).toBeGreaterThan(Math.min(...uTurn.head.map(([, y]) => y)))
  })
})

/** Points of a polygon's edges, in order. */
function edges(points: P[]): [P, P][] {
  return points.map((p, i) => [p, points[(i + 1) % points.length]])
}

function sub(a: P, b: P): P {
  return [a[0] - b[0], a[1] - b[1]]
}

function cross(u: P, v: P): number {
  return u[0] * v[1] - u[1] * v[0]
}

/** Whether segments `a`–`b` and `c`–`d` cross. */
function segmentsCross(a: P, b: P, c: P, d: P): boolean {
  const d1 = cross(sub(b, a), sub(c, a))
  const d2 = cross(sub(b, a), sub(d, a))
  const d3 = cross(sub(d, c), sub(a, c))
  const d4 = cross(sub(d, c), sub(b, c))
  return d1 > 0 !== d2 > 0 && d3 > 0 !== d4 > 0
}

/** Distance from point `p` to segment `a`–`b`. */
function pointSegment(p: P, a: P, b: P): number {
  const ab = sub(b, a)
  const length2 = ab[0] * ab[0] + ab[1] * ab[1]
  const t = length2 === 0 ? 0 : Math.max(0, Math.min(1, ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / length2))
  return Math.hypot(p[0] - (a[0] + ab[0] * t), p[1] - (a[1] + ab[1] * t))
}

/** Distance between two segments (0 when they cross). */
function segmentSegment(a: P, b: P, c: P, d: P): number {
  if (segmentsCross(a, b, c, d)) return 0
  return Math.min(pointSegment(a, c, d), pointSegment(b, c, d), pointSegment(c, a, b), pointSegment(d, a, b))
}

/** Distance from a point to a polyline. */
function distanceToPolyline(p: P, points: P[]): number {
  let best = Infinity
  for (let i = 1; i < points.length; i++) best = Math.min(best, pointSegment(p, points[i - 1], points[i]))
  return best
}

/** Distance from a polygon to a polyline (0 when they cross). */
function polygonPolylineDistance(polygon: P[], line: P[]): number {
  let best = Infinity
  for (const [a, b] of edges(polygon)) {
    for (let i = 1; i < line.length; i++) best = Math.min(best, segmentSegment(a, b, line[i - 1], line[i]))
  }
  return best
}

/** Whether point `p` is inside `polygon` (ray casting). */
function inside(p: P, polygon: P[]): boolean {
  let hit = false
  for (const [a, b] of edges(polygon)) {
    if (a[1] > p[1] !== b[1] > p[1] && p[0] < ((b[0] - a[0]) * (p[1] - a[1])) / (b[1] - a[1]) + a[0]) hit = !hit
  }
  return hit
}

/** Distance between two polygons (0 when they overlap). */
function polygonDistance(a: P[], b: P[]): number {
  if (a.some((p) => inside(p, b)) || b.some((p) => inside(p, a))) return 0
  let best = Infinity
  for (const [a1, a2] of edges(a)) {
    for (const [b1, b2] of edges(b)) best = Math.min(best, segmentSegment(a1, a2, b1, b2))
  }
  return best
}

/** Whether the true entries of `flags` are one run (no true, then false, then true again). */
function contiguous(flags: boolean[]): boolean {
  let state: 'before' | 'in' | 'after' = 'before'
  for (const flag of flags) {
    if (flag) {
      if (state === 'after') return false
      state = 'in'
    } else if (state === 'in') {
      state = 'after'
    }
  }
  return true
}

describe('laneBearing', () => {
  it('counts clockwise from north (x east, z south), as MapLibre does', () => {
    expect(laneBearing([0, -1])).toBeCloseTo(0, 6)
    expect(laneBearing([1, 0])).toBeCloseTo(90, 6)
    expect(laneBearing([0, 1])).toBeCloseTo(180, 6)
    expect(laneBearing([-1, 0])).toBeCloseTo(270, 6)
    expect(laneBearing([1, 1])).toBeCloseTo(135, 6)
    expect(laneBearing([-1, -1])).toBeCloseTo(315, 6)
  })
})

describe('laneArrowPoint', () => {
  it('stands the arrow back along the lane from its centre at the entrance node', () => {
    const lane = { at: [10, 20] as [number, number], dir: [1, 0] as [number, number] }
    // 20 m back from the point, against the way the lane runs.
    expect(laneArrowPoint(lane)).toEqual([-10, 20])
    expect(laneArrowPoint(lane, 5)).toEqual([5, 20])
    // Northbound (z falling): back is south (+z).
    expect(laneArrowPoint({ at: [10, 20], dir: [0, -1] })).toEqual([10, 40])
  })
})

describe('laneTier and passable', () => {
  it("lights a passable lane, the route's own lane brightest, anything else dimmed", () => {
    expect(laneTier({ usable: true, trucks: true, chosen: false })).toBe('usable')
    expect(laneTier({ usable: true, trucks: true, chosen: true })).toBe('chosen')
    // Some lanes are for cars only.
    expect(laneTier({ usable: true, trucks: false, chosen: false })).toBe('blocked')
    expect(laneTier({ usable: false, trucks: true, chosen: false })).toBe('blocked')
    // `chosen` is the prefab's first lane curve, and a prefab without a truck chain falls back to a car one:
    // a chosen lane the truck may not take is dimmed too, never the brightest.
    expect(laneTier({ usable: true, trucks: false, chosen: true })).toBe('blocked')
    expect(laneTier({ usable: false, trucks: true, chosen: true })).toBe('blocked')
    expect(laneTier({ usable: false, trucks: false, chosen: true })).toBe('blocked')
    expect(lanePassable({ usable: true, trucks: true })).toBe(true)
    expect(lanePassable({ usable: true, trucks: false })).toBe(false)
    expect(lanePassable({ usable: false, trucks: true })).toBe(false)
  })
})

describe('laneFeatureProps', () => {
  it('gives the arrow picture, the way it points and its tier for a lane', () => {
    const lane: LaneInfo = {
      dirs: ['straight', 'right'],
      usable: true,
      chosen: false,
      trucks: true,
      at: [0, 0],
      dir: [0, -1],
    }
    expect(laneFeatureProps(lane)).toEqual({ key: 'straight+right', bearing: 0, tier: 'usable' })
  })
})

describe('laneGuideShown', () => {
  const lane: LaneInfo = {
    dirs: ['straight'],
    usable: true,
    chosen: false,
    trucks: true,
    at: [0, 0],
    dir: [0, -1],
  }
  it("shows the route's next junction's lanes: always several, a single lane only on its own turn approach", () => {
    expect(laneGuideShown([], false, null, null)).toBe(false)
    expect(laneGuideShown([], true, { node: 4 }, 4)).toBe(false)
    // Several lanes: the next junction's lanes, up while it's far ahead and through straight-through junctions.
    expect(laneGuideShown([lane, lane], false, null, 4)).toBe(true)
    expect(laneGuideShown([lane, lane], false, { node: 9 }, 4)).toBe(true)
    expect(laneGuideShown([lane, lane], true, { node: 4 }, 4)).toBe(true)
    // One lane: only on the approach to its own junction, not a far turn's nor another junction's lane data.
    expect(laneGuideShown([lane], true, { node: 4 }, 4)).toBe(true)
    expect(laneGuideShown([lane], true, { node: 9 }, 4)).toBe(false)
    expect(laneGuideShown([lane], true, { node: 4 }, null)).toBe(false)
    expect(laneGuideShown([lane], true, null, 4)).toBe(false)
    expect(laneGuideShown([lane], false, { node: 4 }, 4)).toBe(false)
    expect(laneGuideShown([lane], false, null, null)).toBe(false)
  })
})

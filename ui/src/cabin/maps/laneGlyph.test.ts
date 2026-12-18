import { describe, expect, it } from 'vitest'
import {
  LANE_ICON_KEYS,
  laneArrowPaths,
  laneArrowPoint,
  laneBearing,
  laneFeatureProps,
  laneIconKey,
  lanePassable,
  laneTier,
  type LaneIconKey,
} from './laneGlyph'
import type { LaneInfo } from '../../shared/host'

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

  it('falls back to a picture it has, for anything else', () => {
    expect(laneIconKey([])).toBe('straight')
    expect(laneIconKey(['straight', 'u-turn'])).toBe('u-turn')
    expect(laneIconKey(['u-turn', 'left'])).toBe('u-turn')
    expect(laneIconKey(['left', 'straight', 'straight'])).toBe('straight+left')
  })
})

describe('laneArrowPaths', () => {
  it('has a picture for every key, with as many heads as ways it draws', () => {
    const heads: Record<LaneIconKey, number> = {
      straight: 1,
      left: 1,
      right: 1,
      'u-turn': 1,
      'straight+left': 2,
      'straight+right': 2,
      'left+right': 2,
      'straight+left+right': 3,
    }
    for (const key of LANE_ICON_KEYS) {
      const paths = laneArrowPaths(key)
      expect(paths.shafts.length, key).toBeGreaterThan(0)
      expect(paths.heads.length, key).toBe(heads[key])
      for (const d of [...paths.shafts, ...paths.heads]) expect(d, key).toMatch(/^M[\d. ]+[LQCZ]/)
    }
  })

  it('draws the combination pictures as their parts', () => {
    expect(laneArrowPaths('straight+left').heads).toEqual([
      ...laneArrowPaths('straight').heads,
      ...laneArrowPaths('left').heads,
    ])
    expect(laneArrowPaths('straight+right').heads).toEqual([
      ...laneArrowPaths('straight').heads,
      ...laneArrowPaths('right').heads,
    ])
    expect(laneArrowPaths('left+right').heads).toEqual([
      ...laneArrowPaths('left').heads,
      ...laneArrowPaths('right').heads,
    ])
    expect(laneArrowPaths('straight+left+right').heads).toEqual([
      ...laneArrowPaths('straight').heads,
      ...laneArrowPaths('left').heads,
      ...laneArrowPaths('right').heads,
    ])
  })
})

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

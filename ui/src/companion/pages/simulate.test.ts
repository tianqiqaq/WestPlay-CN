import { describe, expect, it, vi } from 'vitest'
import type { SimMap, SimState } from './simulate'

// bridge.ts reads the page's address as it loads: give the test page one (empty).
vi.stubGlobal('location', { search: '' })
const { defaultSimMap, SIM_RESOLUTIONS, simErrors, simResolutionLabel, simStatusText } = await import('./simulate')

const MAPS: SimMap[] = [
  { folder: 'europe-old', name: 'Europe', built: 1, isCurrent: false },
  { folder: 'europe-now', name: 'Europe now', built: 2, isCurrent: true },
]
const WORDS = { running: 'Running', stopped: 'Not running', garage: 'Garage ({place})', service: 'Service ({place})' }
const state = (over: Partial<SimState>): SimState => ({
  active: false,
  map: null,
  source: null,
  place: null,
  error: null,
  scale: 1,
  ...over,
})

describe('the simulated cab’s words', () => {
  it('picks the current map, else the first, else none', () => {
    expect(defaultSimMap(MAPS)).toBe('europe-now')
    expect(defaultSimMap(MAPS.map((map) => ({ ...map, isCurrent: false })))).toBe('europe-old')
    expect(defaultSimMap([])).toBeNull()
  })

  it('says where a running cab started, by its source', () => {
    expect(simStatusText(WORDS, null)).toEqual({ active: false, state: 'Not running', start: null })
    expect(simStatusText(WORDS, state({ active: true, source: 'garage', place: 'Berlin' }))).toEqual({
      active: true,
      state: 'Running',
      start: 'Garage (Berlin)',
    })
    expect(simStatusText(WORDS, state({ active: true, source: 'service', place: 'Calais' })).start).toBe(
      'Service (Calais)',
    )
    expect(simStatusText(WORDS, state({ active: true, source: null })).start).toBeNull()
    expect(simStatusText(WORDS, state({ active: true, source: 'garage' })).start).toBe('Garage (—)')
  })

  it('shows the host’s error and the last action’s, once each, and none for empty ones', () => {
    expect(simErrors(state({ error: 'map not found' }), 'start failed')).toEqual(['map not found', 'start failed'])
    expect(simErrors(state({ error: 'start failed' }), 'start failed')).toEqual(['start failed'])
    expect(simErrors(state({ error: '  ' }), '')).toEqual([])
    expect(simErrors(null, null)).toEqual([])
  })

  it('offers the real cab’s size and the two simulation-only ones, labelled', () => {
    expect(SIM_RESOLUTIONS.map((resolution) => [resolution.scale, resolution.width, resolution.height])).toEqual([
      [1, 1280, 720],
      [1.5, 1920, 1080],
      [2, 2560, 1440],
    ])
    const words = { resolutionReal: '1280×720 (real truck screen)' }
    expect(simResolutionLabel(SIM_RESOLUTIONS[0], words)).toBe(words.resolutionReal)
    expect(simResolutionLabel(SIM_RESOLUTIONS[1], words)).toBe('1920×1080')
    expect(simResolutionLabel(SIM_RESOLUTIONS[2], words)).toBe('2560×1440')
  })
})

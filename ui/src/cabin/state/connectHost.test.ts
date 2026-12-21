import { afterEach, describe, expect, it, vi } from 'vitest'
import type { HostMessage, LaneInfo, PageMessage, Telemetry } from '../../shared/host'

/** A stand-in for WebView2's `chrome.webview`: what the page posts, and a way to send it host messages. */
function fakeWebView() {
  const posted: PageMessage[] = []
  const listeners = new Set<(event: { data: HostMessage }) => void>()
  return {
    posted,
    send: (data: HostMessage) => listeners.forEach((listener) => listener({ data })),
    bridge: {
      addEventListener: (_: 'message', listener: (event: { data: HostMessage }) => void) => listeners.add(listener),
      removeEventListener: (_: 'message', listener: (event: { data: HostMessage }) => void) =>
        listeners.delete(listener),
      postMessage: (message: PageMessage) => posted.push(message),
    },
  }
}

afterEach(() => {
  vi.unstubAllGlobals()
  vi.resetModules()
})

describe('connectHost', () => {
  it('tells the host whether WestPlay is open, and opens or closes it when the host asks', async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useCabin } = await import('./store')
    const westplay = () => webview.posted.filter((message) => message.type === 'westplay')

    const disconnect = connectHost(() => 0)
    // As it connects: ready (so the host sends its state again), then open.
    expect(webview.posted[0]).toEqual({ type: 'ready' })
    expect(westplay()).toEqual([{ type: 'westplay', open: true }])

    // The companion's switch: closed, and the page says so.
    webview.send({ type: 'westplay', open: false })
    expect(useCabin.getState().truckScreen).toBe(true)
    expect(westplay().at(-1)).toEqual({ type: 'westplay', open: false })

    // Asked for what it already is: nothing to report.
    webview.send({ type: 'westplay', open: false })
    expect(westplay()).toHaveLength(2)

    // Opened in the cab (its WestPlay button): reported too.
    useCabin.getState().setTruckScreen(false)
    expect(useCabin.getState().truckScreen).toBe(false)
    expect(westplay().at(-1)).toEqual({ type: 'westplay', open: true })

    // Disconnected: no more reports.
    disconnect()
    useCabin.getState().setTruckScreen(true)
    expect(westplay()).toHaveLength(3)
  })

  it("hands the screen's brightness to the host as it connects and as it's changed, held within 0 to 1", async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useCabin } = await import('./store')
    const brightness = () => webview.posted.filter((message) => message.type === 'brightness')
    const disconnect = connectHost(() => 0)
    expect(brightness()).toEqual([{ type: 'brightness', level: 1 }])
    useCabin.getState().setBrightness(0.4)
    useCabin.getState().setBrightness(7)
    useCabin.getState().setBrightness(Number.NaN)
    expect(brightness().map((message) => message.type === 'brightness' && message.level)).toEqual([1, 0.4, 1])
    // The same again: nothing to say.
    useCabin.getState().setBrightness(1)
    expect(brightness()).toHaveLength(3)
    disconnect()
  })

  it("never hands WestPlay's tablet to the truck: it's no truck's screen", async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useCabin } = await import('./store')
    const disconnect = connectHost(() => 0)
    webview.send({ type: 'screen', layout: 'tablet' })
    // The companion's key, or anything else asking: still open.
    webview.send({ type: 'westplay', open: false })
    useCabin.getState().setTruckScreen(true)
    expect(useCabin.getState().truckScreen).toBe(false)
    // On a truck's own screen it goes as before.
    webview.send({ type: 'screen', layout: 'daf-2021' })
    webview.send({ type: 'westplay', open: false })
    expect(useCabin.getState().truckScreen).toBe(true)
    disconnect()
  })

  it("follows the companion's truck strip setting", async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useCabin } = await import('./store')
    const disconnect = connectHost(() => 0)
    expect(useCabin.getState().oemMode).toBe('auto')

    webview.send({ type: 'settings', truckStrip: 'off' })
    expect(useCabin.getState().oemMode).toBe('off')
    // A value this page doesn't know (a newer app) keeps the truck's strip.
    webview.send({ type: 'settings', truckStrip: 'sideways' })
    expect(useCabin.getState().oemMode).toBe('auto')
    disconnect()
  })

  it('keeps the tone the host has, and hands each band set in Settings to it', async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useCabin } = await import('./store')
    const disconnect = connectHost(() => 0)
    // The three tone bands flat, the fifteen-band curve not playing, and flat too.
    const flat = () => ({
      bass: 0,
      mid: 0,
      treble: 0,
      advanced: true,
      bands: [5, 2, 0, 0, -1, 0, 0, 0, 0, 0, 0, 1, 3, 5, 7],
    })
    expect(useCabin.getState().equalizer).toEqual(flat())

    // As the host keeps it; whatever it sends, each band whole dB within ±6 (none said: flat).
    webview.send({
      type: 'settings',
      truckStrip: 'auto',
      equalizer: { ...flat(), bass: -3, mid: 2.4, treble: 40 },
    })
    expect(useCabin.getState().equalizer).toEqual({ ...flat(), bass: -3, mid: 2, treble: 6 })
    webview.send({ type: 'settings', truckStrip: 'auto' })
    expect(useCabin.getState().equalizer).toEqual(flat())

    expect(useCabin.getState().equalizerCustom).toBe(false)

    // A band set: Custom, and the whole curve to the host, to keep and play.
    useCabin.getState().setEqualizerBand('bass', -4)
    expect(useCabin.getState().equalizer).toEqual({ ...flat(), bass: -4 })
    expect(useCabin.getState().equalizerCustom).toBe(true)
    expect(webview.posted.at(-1)).toEqual({
      type: 'equalizer',
      custom: true,
      ...flat(),
      bass: -4,
    })
    useCabin.getState().setEqualizerBand('treble', 9)
    expect(webview.posted.at(-1)).toEqual({
      type: 'equalizer',
      custom: true,
      ...flat(),
      bass: -4,
      treble: 6,
    })
    // Advanced: the fifteen bands play, each handed over as it's set, within ±12 dB.
    useCabin.getState().setEqualizerAdvanced(true)
    expect(webview.posted.at(-1)).toEqual({
      type: 'equalizer',
      custom: true,
      ...flat(),
      advanced: true,
      bass: -4,
      treble: 6,
    })
    useCabin.getState().setGraphicBand(2, 40)
    const graphic = [5, 2, 12, 0, -1, 0, 0, 0, 0, 0, 0, 1, 3, 5, 7]
    expect(webview.posted.at(-1)).toEqual({
      type: 'equalizer',
      custom: true,
      ...flat(),
      advanced: true,
      bass: -4,
      treble: 6,
      bands: graphic,
    })
    useCabin.getState().setEqualizerAdvanced(false)
    // Recommended: the curve kept, flat played.
    useCabin.getState().chooseEqualizer(false)
    expect(webview.posted.at(-1)).toEqual({
      type: 'equalizer',
      custom: false,
      ...flat(),
      advanced: false,
      bass: -4,
      treble: 6,
      bands: graphic,
    })
    webview.send({
      type: 'settings',
      truckStrip: 'auto',
      equalizer: { ...flat(), bass: -4, mid: 0, treble: 6 },
      equalizerCustom: true,
    })
    expect(useCabin.getState().equalizerCustom).toBe(true)
    useCabin.getState().resetEqualizer()
    expect(webview.posted.at(-1)).toEqual({
      type: 'equalizer',
      custom: true,
      ...flat(),
    })
    disconnect()
  })

  it('powers off and forgets the telemetry as the game closes, and powers on again with the next game', async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useCabin, useLive } = await import('./store')
    const disconnect = connectHost(() => 0)
    const electrics = (on: boolean) => ({ electricEnabled: on, paused: false }) as Telemetry
    webview.send({ type: 'telemetry', data: electrics(true) })
    expect(useCabin.getState().power.phase).not.toBe('off')

    // Closed, its last telemetry still saying the electrics are on: off, and nothing kept of it.
    webview.send({ type: 'game', running: false })
    expect(useCabin.getState().power.phase).toBe('off')
    expect(useLive.getState().telemetry).toBeNull()

    // The next game, electrics on as the last one left them: on again.
    webview.send({ type: 'game', running: true })
    webview.send({ type: 'telemetry', data: electrics(true) })
    expect(useCabin.getState().power.phase).not.toBe('off')
    disconnect()
  })

  it('draws the routes offered as the game route, each as the host reads it, for the latest request', async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useLive } = await import('./store')
    const disconnect = connectHost(() => 0)
    // A road 80 m east, the route 2 m right of its line.
    const nodes: [number, number, number, number][] = [
      [0, 0, 1, 0],
      [80, 0, 1, 0],
    ]
    const shifts: [number, number][] = [
      [0, 2],
      [1, 2],
    ]
    const route = { nodes, paths: [], shifts }
    webview.send({ type: 'offeredWays', id: 3, index: 1, ...route })
    const offered = useLive.getState().offeredLines
    expect(offered?.id).toBe(3)
    expect(offered?.lines[0]).toBeUndefined()
    expect(offered?.lines[1]).toHaveLength(11)
    expect(offered?.lines[1]?.[0]).toEqual([0, 2])
    expect(offered?.lines[1]?.[10]).toEqual([80, 2])
    // The next as it comes, the first kept; another request's alone.
    webview.send({ type: 'offeredWays', id: 3, index: 0, ...route })
    expect(useLive.getState().offeredLines?.lines[1]).toHaveLength(11)
    webview.send({ type: 'offeredWays', id: 4, index: 0, ...route })
    expect(useLive.getState().offeredLines?.id).toBe(4)
    expect(useLive.getState().offeredLines?.lines[1]).toBeUndefined()
    disconnect()
  })

  it("keeps TruckersMP's players around the player, and forgets them when the game isn't under it", async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useLive } = await import('./store')
    const disconnect = connectHost(() => 5)
    webview.send({ type: 'nearby', server: 4, local: 113, players: [[7, -6175.5, 2139, 0.25]] })
    expect(useLive.getState().nearby).toEqual({ server: 4, local: 113, players: [[7, -6175.5, 2139, 0.25]], at: 5 })
    // None to tell: none kept.
    webview.send({ type: 'nearby', server: null, local: null, players: [] })
    expect(useLive.getState().nearby).toBeNull()
    webview.send({ type: 'nearby', server: 4, local: 113, players: [] })
    webview.send({ type: 'truckersmp', on: false })
    expect(useLive.getState().nearby).toBeNull()
    disconnect()
  })

  it('keeps the weather the host reads, and forgets it when the host can no longer read it', async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useLive } = await import('./store')
    const disconnect = connectHost(() => 0)
    expect(useLive.getState().weather).toBeNull()
    webview.send({ type: 'weather', weather: { now: 'clear', coming: 'rain' } })
    expect(useLive.getState().weather).toEqual({ now: 'clear', coming: 'rain' })
    webview.send({ type: 'weather', weather: null })
    expect(useLive.getState().weather).toBeNull()
    disconnect()
  })

  it("tells the host the field selected, and types what the player's keyboard typed", async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost } = await import('./store')
    const { useKeyboard } = await import('../keyboard/store')
    const selections = () => webview.posted.filter((message) => message.type === 'typing')
    const disconnect = connectHost(() => 0)
    expect(selections()).toEqual([{ type: 'typing', selection: 0 }])
    let text = ''
    const field = {
      id: 'search',
      returnKind: 'search' as const,
      read: () => text,
      write: (t: string) => (text = t),
      submit: () => {},
    }
    useKeyboard.getState().attach(field, 'en')
    expect(selections().at(-1)).toEqual({ type: 'typing', selection: useKeyboard.getState().selection })
    webview.send({ type: 'typed', events: [{ text: 'Bari' }, { key: 'backspace' }] })
    expect(text).toBe('Bar')
    webview.send({ type: 'typingState', state: 'paused' })
    expect(useKeyboard.getState().physical).toBe('paused')
    disconnect()
  })

  it('keeps the lanes of the road into the next junction and their node, and forgets them with the route or the game', async () => {
    const webview = fakeWebView()
    vi.stubGlobal('window', { chrome: { webview: webview.bridge } })
    const { connectHost, useLive } = await import('./store')
    const disconnect = connectHost(() => 0)
    const lane: LaneInfo = {
      dirs: ['straight', 'right'],
      usable: true,
      chosen: true,
      trucks: true,
      at: [12.5, -4],
      dir: [0, -1],
    }
    expect(useLive.getState().lanes).toEqual([])
    expect(useLive.getState().lanesNode).toBeNull()
    webview.send({ type: 'lanes', node: 4, lanes: [lane] })
    expect(useLive.getState().lanes).toEqual([lane])
    expect(useLive.getState().lanesNode).toBe(4)
    // An empty message (the road has no lane marks): none, but the junction they belong to is still told.
    webview.send({ type: 'lanes', node: 4, lanes: [] })
    expect(useLive.getState().lanes).toEqual([])
    expect(useLive.getState().lanesNode).toBe(4)
    // Cleared (none, no junction).
    webview.send({ type: 'lanes', node: null, lanes: [] })
    expect(useLive.getState().lanes).toEqual([])
    expect(useLive.getState().lanesNode).toBeNull()
    // A new route (or the route gone) forgets the lanes of the old one; the host sends the new ones after.
    webview.send({ type: 'lanes', node: 4, lanes: [lane] })
    webview.send({ type: 'route', id: 7, nodes: [[0, 0, 0, -1, 500, 0]] })
    expect(useLive.getState().lanes).toEqual([])
    expect(useLive.getState().lanesNode).toBeNull()
    webview.send({ type: 'lanes', node: 4, lanes: [lane] })
    webview.send({ type: 'route', id: null, nodes: null })
    expect(useLive.getState().lanes).toEqual([])
    expect(useLive.getState().lanesNode).toBeNull()
    // The game closed: none either.
    webview.send({ type: 'lanes', node: 4, lanes: [lane] })
    webview.send({ type: 'game', running: false })
    expect(useLive.getState().lanes).toEqual([])
    expect(useLive.getState().lanesNode).toBeNull()
    disconnect()
  })
})

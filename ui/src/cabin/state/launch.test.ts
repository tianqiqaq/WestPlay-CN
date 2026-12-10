import { afterEach, describe, expect, it, vi } from 'vitest'

/** A `document` with View Transitions, counting their starts: the demo must not start any. */
function stubDocument() {
  const start = vi.fn((callback: () => void) => {
    callback()
    return {
      finished: Promise.resolve(),
      ready: Promise.resolve(),
      updateCallbackDone: Promise.resolve(),
      skipTransition: () => {},
    }
  })
  const root = { dataset: {} as DOMStringMap, style: { setProperty: vi.fn(), removeProperty: vi.fn() } }
  vi.stubGlobal('document', { startViewTransition: start, documentElement: root })
  return start
}

/** `./launch` as the page it is in (its `IS_DEMO` is read as the module loads) has it. */
async function launchIn(search: string) {
  vi.resetModules()
  vi.stubGlobal('location', { search })
  return import('./launch')
}

describe('screen changes in the companion’s demo', () => {
  afterEach(() => vi.unstubAllGlobals())

  it('run without a View Transition (an iframe under a CSS transform crashes WebView2’s renderer)', async () => {
    const start = stubDocument()
    const { animateNavigation } = await launchIn('?demo&power')
    let changed = false
    animateNavigation(null, () => {
      changed = true
    })
    expect(changed).toBe(true)
    expect(start).not.toHaveBeenCalled()
  })

  it('animate with one in the cab itself', async () => {
    const start = stubDocument()
    const { animateNavigation } = await launchIn('')
    let changed = false
    animateNavigation(null, () => {
      changed = true
    })
    expect(changed).toBe(true)
    expect(start).toHaveBeenCalledTimes(1)
  })
})

import { afterEach, describe, expect, it, vi } from 'vitest'

// The companion's modules read the page's address as they load (bridge.ts): a test page has one, empty.
vi.stubGlobal('location', { search: '' })
const { headline, sentences } = await import('./room')

describe('the room’s words', () => {
  afterEach(() => vi.unstubAllGlobals())

  it('splits sentences as the language writes them', () => {
    expect(sentences('One. Two! Three?', 'en-US')).toEqual(['One.', 'Two!', 'Three?'])
  })

  it('falls back without Intl.Segmenter (an old WebView2)', () => {
    vi.stubGlobal('Intl', { ...Intl, Segmenter: undefined })
    expect(sentences('One. Two!\nThree?', 'en-US')).toEqual(['One.', 'Two!', 'Three?'])
    expect(
      headline('One Two', 'en-US')
        .map((word) => word.letters.join(''))
        .join(''),
    ).toBe('One Two')
  })
})

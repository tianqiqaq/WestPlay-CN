import { describe, expect, it } from 'vitest'
import { fitGlyph, MANEUVER_FIT } from './maneuverFit'

describe('fitGlyph', () => {
  it("puts the box's centre on the viewBox's centre and its longest side at the target", () => {
    const box = { x: 2, y: 5, width: 20, height: 30 }
    const fit = fitGlyph(box)
    expect(fit.scale).toBeCloseTo(MANEUVER_FIT / 30, 6)
    expect(fit.x + fit.scale * (box.x + box.width / 2)).toBeCloseTo(24, 6)
    expect(fit.y + fit.scale * (box.y + box.height / 2)).toBeCloseTo(24, 6)
    expect(Math.max(box.width, box.height) * fit.scale).toBeCloseTo(MANEUVER_FIT, 6)
  })

  it('fits wide, tall and square boxes alike', () => {
    for (const box of [
      { x: 0, y: 0, width: 40, height: 10 },
      { x: -3, y: 8, width: 6, height: 39 },
      { x: 10, y: 10, width: 12, height: 12 },
    ]) {
      const fit = fitGlyph(box)
      expect(fit.scale).toBeCloseTo(MANEUVER_FIT / Math.max(box.width, box.height), 6)
      expect(fit.x + fit.scale * (box.x + box.width / 2)).toBeCloseTo(24, 6)
      expect(fit.y + fit.scale * (box.y + box.height / 2)).toBeCloseTo(24, 6)
    }
  })

  it('takes another target', () => {
    expect(fitGlyph({ x: 0, y: 0, width: 10, height: 20 }, 30).scale).toBeCloseTo(1.5, 6)
  })

  it("doesn't divide by zero for an empty box", () => {
    const fit = fitGlyph({ x: 7, y: 9, width: 0, height: 0 })
    expect(fit.scale).toBe(1)
    expect(fit.x).toBe(17)
    expect(fit.y).toBe(15)
  })
})

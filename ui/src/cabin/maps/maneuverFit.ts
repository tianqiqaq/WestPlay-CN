/** The longest side, in the 48-unit viewBox, every maneuver icon is scaled to: the straight, a left, a
 * roundabout and the rest all fill the same box, centred on (24,24), so they read as the same size. */
export const MANEUVER_FIT = 38

/** The uniform scale and translation that puts a glyph box's centre on the viewBox's centre and its longest
 * side at `target`. */
export interface GlyphFit {
  scale: number
  x: number
  y: number
}

export function fitGlyph(
  box: { x: number; y: number; width: number; height: number },
  target = MANEUVER_FIT,
): GlyphFit {
  const width = Math.max(0, box.width)
  const height = Math.max(0, box.height)
  const side = Math.max(width, height)
  const scale = side > 0 ? target / side : 1
  return { scale, x: 24 - scale * (box.x + width / 2), y: 24 - scale * (box.y + height / 2) }
}

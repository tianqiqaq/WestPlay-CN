import type { LaneDir } from '../../shared/host'
import { useShallow } from 'zustand/react/shallow'
import { junctionCardOf } from '../dashboard/junctionCard'
import { useLive } from '../state/store'
import { LANE_BAR_STROKE_WIDTH, laneArrowPaths, laneGuideShown, laneIconKey, lanePassable } from './laneGlyph'
import './laneGuide.css'

/**
 * The lane guide: the lanes of the road into the next junction on the route, left to right as the driver sees
 * them, each a lane's arrows (one for every way it goes). What Gaode shows over the road: the lanes the route
 * can take highlighted, the ones it can't dimmed — all of them alike, not just the lane the route's own line
 * happens to take ("two straight lanes that both go are both the route's", the owner 2026-12-21).
 *
 * It shows the lanes of the route's next junction — a straight-through one included — so a multi-lane road's
 * lanes stay up the whole time ("the lanes are always there on a multi-lane road", the owner 2026-12-21); a
 * single lane is only shown on the turn approach, and only when the junction card's turn is the one the lane
 * data belongs to (`maneuver.node === lanesNode`). Nothing with no lanes or while the truck is coming out of
 * a turn just passed. The GPS's scaled distances are no measure of "close" (junctionView.ts explains), so the
 * same junction state decides.
 *
 * Two dialects: a glass card of its own at the top centre of the Maps app's map (MapView.tsx), and inside the
 * Dashboard's turn-by-turn widget (GuidanceCard.tsx), where the guidance card's blue glass is the background.
 */
export function LaneGuide({ variant }: { variant: 'banner' | 'widget' }) {
  const { following, maneuver } = useLive(useShallow(junctionCardOf))
  const lanes = useLive((state) => state.lanes)
  const lanesNode = useLive((state) => state.lanesNode)
  if (!laneGuideShown(lanes, following, maneuver, lanesNode)) return null
  return (
    <div
      className={`lane-guide lane-guide-${variant}${variant === 'banner' ? ' glass' : ''}`}
      role="group"
      aria-label="Lanes"
    >
      {lanes.map((lane, index) => (
        <LaneGlyph
          key={`${index}:${lane.dirs.join(',')}`}
          dirs={lane.dirs}
          passable={lanePassable(lane)}
        />
      ))}
    </div>
  )
}

/** One lane: its arrows, highlighted (passable) or dimmed. The lane bar's bold drawing (`bar`), the same keys as
 * the junction map's slim arrows. */
function LaneGlyph({ dirs, passable }: { dirs: readonly LaneDir[]; passable: boolean }) {
  const { shafts, heads } = laneArrowPaths(laneIconKey(dirs), 'bar')
  return (
    <div className={`lane-guide-lane${passable ? ' passable' : ''}`} aria-hidden>
      <svg viewBox="0 0 100 100" className="lane-glyph">
        {shafts.map((d, index) => (
          <path
            key={`s${index}`}
            d={d}
            fill="none"
            stroke="currentColor"
            strokeWidth={LANE_BAR_STROKE_WIDTH}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        ))}
        {heads.map((d, index) => (
          <path key={`h${index}`} d={d} fill="currentColor" />
        ))}
      </svg>
    </div>
  )
}

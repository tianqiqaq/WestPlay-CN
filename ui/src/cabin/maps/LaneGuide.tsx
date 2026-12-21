import type { LaneDir } from '../../shared/host'
import { junctionCardOf } from '../dashboard/junctionCard'
import { useLive } from '../state/store'
import { LANE_BAR_STROKE_WIDTH, laneArrowPaths, laneGuideShown, laneIconKey, lanePassable } from './laneGlyph'
import './laneGuide.css'

/**
 * The lane guide: the lanes of the road into the next turn, left to right as the driver sees them, each a lane's
 * arrows (one for every way it goes). What Gaode shows over the road: the lanes the route can take lit, the ones
 * it can't dimmed, the lane the route actually takes brightest.
 *
 * It shows with the junction view's approach (`junctionCardOf().following`: a turn close ahead, not yet past), lanes
 * or no; on the road it stays up with the next turn's lanes while there's more than one ("the lanes are always
 * there on a multi-lane road", the owner 2026-12-21) — a single lane's bar is only for the approach. Nothing with no
 * lanes or while the truck is coming out of the turn just passed. The GPS's scaled distances are no measure of
 * "close" (junctionView.ts explains), so the same junction state decides.
 *
 * Two dialects: a glass card of its own at the top centre of the Maps app's map (MapView.tsx), and inside the
 * Dashboard's turn-by-turn widget (GuidanceCard.tsx), where the guidance card's blue glass is the background.
 */
export function LaneGuide({ variant }: { variant: 'banner' | 'widget' }) {
  const following = useLive((state) => junctionCardOf(state).following)
  const lanes = useLive((state) => state.lanes)
  if (!laneGuideShown(following, lanes)) return null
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
          chosen={lane.chosen && lanePassable(lane)}
        />
      ))}
    </div>
  )
}

/** One lane: its arrows, lit (passable), brightest (chosen), or dimmed. The lane bar's bold drawing (`bar`),
 * the same keys as the junction map's slim arrows. */
function LaneGlyph({ dirs, passable, chosen }: { dirs: readonly LaneDir[]; passable: boolean; chosen: boolean }) {
  const { shafts, heads } = laneArrowPaths(laneIconKey(dirs), 'bar')
  return (
    <div className={`lane-guide-lane${passable ? ' passable' : ''}${chosen ? ' chosen' : ''}`} aria-hidden>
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

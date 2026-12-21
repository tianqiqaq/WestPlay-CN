import { call } from '../bridge'

/** A map the host has built, as `sim_maps` lists it (from the host's simulation). */
export interface SimMap {
  /** The map's folder. */
  folder: string
  /** Its name, as the player gave it. */
  name: string
  /** When it was built (seconds since 1970), if known. */
  built: number | null
  /** Whether it's the map the game plays now. */
  isCurrent: boolean
}

/** Where a simulated cab starts. */
export type SimSource = 'garage' | 'service'

/** The simulated cab, as the host says (the `sim_state` answer). */
export interface SimState {
  active: boolean
  /** The folder of the map simulated, if any. */
  map: string | null
  source: SimSource | null
  /** Where it started, as the host names it. */
  place: string | null
  error: string | null
  /** The cabin layout it draws on (`generic`, `scania-2025`, `scania-2025-advanced`), while it runs. */
  layout?: string | null
}

/** A cabin layout a simulated run can draw on: the screen the truck has. */
export interface SimLayout {
  /** Its id, as the host names it. */
  id: string
  /** The `setup.sim` word that labels it. */
  word: 'cabinGeneric' | 'cabinSmartDash' | 'cabinSmartDashAdvanced'
}

export const SIM_LAYOUTS: readonly SimLayout[] = [
  { id: 'generic', word: 'cabinGeneric' },
  { id: 'scania-2025', word: 'cabinSmartDash' },
  { id: 'scania-2025-advanced', word: 'cabinSmartDashAdvanced' },
]

/** A cabin layout's label, in the player's words. */
export function simLayoutLabel(
  layout: SimLayout,
  words: { cabinGeneric: string; cabinSmartDash: string; cabinSmartDashAdvanced: string },
): string {
  return words[layout.word]
}

/** The maps the host has built that a simulated cab can use. */
export function simMaps(): Promise<SimMap[]> {
  return call<SimMap[]>('sim_maps')
}

/** Whether a cab is simulated now, and where it started. */
export function simState(): Promise<SimState> {
  return call<SimState>('sim_state')
}

/** Starts the simulation on `map` (its folder) on the cabin `layout` (a `SIM_LAYOUTS` id); rejects with the
 * host's reason when it can't start. */
export function simStart(map: string, layout: string): Promise<SimState> {
  return call<SimState>('sim_start', { map, layout })
}

/** Stops the simulation. */
export function simStop(): Promise<SimState> {
  return call<SimState>('sim_stop')
}

/** The map to start on: the one the game plays now, else the first; `null` when there are none. */
export function defaultSimMap(maps: readonly SimMap[]): string | null {
  return (maps.find((map) => map.isCurrent) ?? maps[0])?.folder ?? null
}

/** The words the status uses (the `setup.sim` block of CompanionWords). */
export interface SimWords {
  running: string
  stopped: string
  /** `{place}`: where the simulation started. */
  garage: string
  service: string
}

/** What the status shows: whether it's active, and the words of its lines. */
export interface SimStatus {
  active: boolean
  /** Running or not (the status row's value). */
  state: string
  /** Where it started (`null`: not running, or the host hasn't said where yet). */
  start: string | null
}

/** The built-in text for a missing place, when the host names none. */
const NO_PLACE = '—'

/** The simulated cab's status, in the player's words: running or not, and where it started. */
export function simStatusText(words: SimWords, state: SimState | null): SimStatus {
  if (!state?.active) return { active: false, state: words.stopped, start: null }
  const place = state.place ?? NO_PLACE
  const start =
    state.source === 'garage'
      ? words.garage.replace('{place}', place)
      : state.source === 'service'
        ? words.service.replace('{place}', place)
        : null
  return { active: true, state: words.running, start }
}

/** The errors to show: the host's state's and the last action's rejection, each non-empty and once. */
export function simErrors(state: SimState | null, actionError: string | null): string[] {
  const errors: string[] = []
  for (const error of [state?.error ?? null, actionError]) {
    if (error?.trim() && !errors.includes(error)) errors.push(error)
  }
  return errors
}

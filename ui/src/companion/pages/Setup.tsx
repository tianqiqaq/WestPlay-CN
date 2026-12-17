import { useEffect, useState } from 'react'
import { Button, Checking, Group, Note, Panel, Row, Status, Tick } from '../room/parts'
import { banner, explain, gameSummary, useGameRunning, useWords } from '../room/room'
import { ownName } from '../languages'
import { GLOW, useScreen, useScreenAt } from '../room/screen'
import { checkGame, GAME_KINDS, GAME_NAMES, type GameInfo, type InstallReport, installIntoGame } from '../setup'
import { allChecked, type PageProps, useGameCheck } from './page'
import {
  defaultSimMap,
  SIM_RESOLUTIONS,
  simErrors,
  simMaps,
  simResolutionLabel,
  simStart,
  simState,
  simStatusText,
  simStop,
  type SimMap,
  type SimState,
} from './simulate'
import './simulate.css'

/**
 * Where WestPlay is installed and how to put it right: each game it's in (ETS2's, ATS's), the plugin as it is
 * there, and a reinstall into each (the onboarding's install, again, while the games are closed); and a game found
 * but not set up (ATS beside an ETS2 set up before it), to install into. On the room's
 * screen, the checks' scan while the games are looked at, and WestPlay booting again after a reinstall.
 */
export function Setup(props: PageProps) {
  const { setup, refreshSetup, cw, checked, uninstall, tutorial, chooseLanguage, settings } = props
  const screen = useScreen()
  const words = useWords()
  const w = cw.setup
  const error = useGameCheck(props)
  const running = useGameRunning()
  const [installing, setInstalling] = useState(false)
  // What reinstalling did in each game, by its folder.
  const [reports, setReports] = useState<Record<string, InstallReport>>({})
  const [installError, setInstallError] = useState<string | null>(null)
  // Debug: the simulated cab. Its maps are listed once; its state is asked every second while this page is up.
  const [simMapsList, setSimMapsList] = useState<SimMap[] | null>(null)
  const [sim, setSim] = useState<SimState | null>(null)
  const [simMap, setSimMap] = useState<string | null>(null)
  const [simScale, setSimScale] = useState(1)
  const [simBusy, setSimBusy] = useState(false)
  const [simActionError, setSimActionError] = useState<string | null>(null)
  const games = setup.games
  const checkedAll = allChecked(props)
  const done = games.length > 0 && games.every((game) => reports[game.dir]?.done)

  useEffect(() => {
    let active = true
    simMaps().then(
      (list) => {
        if (!active) return
        setSimMapsList(list)
        setSimMap((chosen) => (chosen && list.some((map) => map.folder === chosen) ? chosen : defaultSimMap(list)))
      },
      (e: unknown) => {
        if (!active) return
        setSimMapsList([])
        setSimActionError(String(e))
      },
    )
    const refresh = () => {
      simState().then(
        (next) => {
          if (!active) return
          setSim(next)
          // The host's scale, when it's the running sim or the host was left at a larger one; otherwise the
          // player's own choice stays while they pick one (the host is still at the real cab's 1).
          if (next.active || next.scale !== 1) setSimScale(next.scale)
        },
        () => {},
      )
    }
    refresh()
    const timer = window.setInterval(refresh, 1000)
    return () => {
      active = false
      window.clearInterval(timer)
    }
  }, [])

  useEffect(() => {
    screen.scan(!checkedAll && !error)
    return () => screen.scan(false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [checkedAll, error])
  useScreenAt(
    'home',
    checkedAll ? GLOW.home : GLOW.scan,
    installing
      ? banner({ ...words.install.banners.installing, text: words.install.plugin }, true)
      : done
        ? banner({ title: w.reinstalled, text: words.install.pluginDetail })
        : checkedAll
          ? banner(w.checked)
          : error
            ? null
            : banner(w.checking, true),
  )

  // The games found but not set up: the first install found of each.
  const notSetUp = GAME_KINDS.filter((kind) => !games.some((game) => game.kind === kind))
    .map((kind) => setup.found.find((game) => game.kind === kind))
    .filter((game): game is GameInfo => !!game)

  // Into each game (`into`: those set up), one after the other; one that can't go on (Windows' permission, the game
  // in use) stops there.
  const reinstall = async (administrator: boolean, into: GameInfo[] = games) => {
    setInstalling(true)
    setInstallError(null)
    try {
      let all = true
      for (const game of into) {
        const result = await installIntoGame(game.dir, administrator)
        setReports((known) => ({ ...known, [game.dir]: result }))
        if (!result.done) {
          all = false
          break
        }
        // Checked again: the plugin and the mod as they are now.
        checkGame(game.dir).then(
          (check) => checked(game.dir, check),
          () => {},
        )
      }
      // A game not set up before is now.
      if (into.some((game) => !games.includes(game))) refreshSetup()
      if (all) screen.reboot()
    } catch (e) {
      setInstallError(explain(words, e))
    } finally {
      setInstalling(false)
    }
  }

  // Debug: start or stop the simulated cab. The host's state answers, or its rejection's words.
  const startSimulation = () => {
    if (!simMap || simBusy || sim?.active) return
    setSimBusy(true)
    setSimActionError(null)
    void simStart(simMap, simScale)
      .then(
        (next) => {
          setSim(next)
          setSimScale(next.scale)
          setSimActionError(null)
        },
        (e: unknown) => setSimActionError(String(e)),
      )
      .finally(() => setSimBusy(false))
  }

  const stopSimulation = () => {
    if (simBusy || !sim?.active) return
    setSimBusy(true)
    setSimActionError(null)
    void simStop()
      .then(
        (next) => {
          setSim(next)
          setSimScale(next.scale)
          setSimActionError(null)
        },
        (e: unknown) => setSimActionError(String(e)),
      )
      .finally(() => setSimBusy(false))
  }

  const simStatus = simStatusText(w.sim, sim)
  const shownSimErrors = simErrors(sim, simActionError)

  // The report that says what to do now: the first game's not done.
  const waiting =
    [...games, ...notSetUp].map((game) => reports[game.dir]).find((report) => report && !report.done) ?? null
  const plugin = waiting?.plugin
  const asAdministrator = plugin?.state === 'needsAdministrator' || plugin?.state === 'declined'
  return (
    <Panel
      place="page"
      title={w.title}
      sub={w.sub}
      action={
        games.length > 0 && (
          <Button glass onClick={() => reinstall(asAdministrator)} busy={installing} disabled={running !== false}>
            {asAdministrator ? words.install.asAdministrator : w.reinstall}
          </Button>
        )
      }
    >
      {games.map((game, at) => (
        <GameSetUp
          key={game.dir}
          game={game}
          titled={games.length + notSetUp.length > 1}
          place={4 + at}
          {...props}
          error={error}
        />
      ))}
      {notSetUp.map((game, at) => (
        <Group key={game.dir} title={GAME_NAMES[game.kind]} place={4 + games.length + at}>
          <Row title={w.folder} detail={game.dir} />
          <Row
            title={words.install.install}
            link
            onClick={installing || running !== false ? undefined : () => reinstall(asAdministrator, [game])}
          />
        </Group>
      ))}
      {running && (
        <Note>
          <b>{w.closeGame.title}</b> {w.closeGame.text}
        </Note>
      )}
      {plugin?.state === 'needsAdministrator' && (
        <Note tone="calm">
          <b>{words.install.needsAdministrator.title}</b> {words.install.needsAdministrator.text}
        </Note>
      )}
      {plugin?.state === 'declined' && (
        <Note>
          <b>{words.install.declined.title}</b> {words.install.declined.text}
        </Note>
      )}
      {plugin?.state === 'inUse' && (
        <Note>
          <b>{words.install.inUse.title}</b> {words.install.inUse.text}
        </Note>
      )}
      {plugin?.state === 'failed' && (
        <Note tone="bad">
          <b>{words.install.pluginFailed}</b> {explain(words, plugin.error)}
        </Note>
      )}
      {waiting?.modError && (
        <Note tone="bad">
          <b>{words.install.modFailed}</b> {explain(words, waiting.modError)}
        </Note>
      )}
      {(installError ?? error) && <Note tone="bad">{installError ?? error}</Note>}
      <Group place={4 + games.length + notSetUp.length}>
        <Row
          title={w.language}
          value={settings.settings?.language ? ownName(settings.settings.language) : w.languageAutomatic}
          link
          onClick={chooseLanguage}
        />
        <Row title={w.tutorial} link onClick={tutorial} />
        <Row title={cw.uninstall.row} danger onClick={uninstall} />
      </Group>
      <Note tone="calm">{w.sim.sub}</Note>
      <Group title={w.sim.title} place={5 + games.length + notSetUp.length}>
        <Row
          title={w.sim.status}
          value={simStatus.state}
          accessory={<Status tone={sim === null ? 'busy' : simStatus.active ? 'good' : 'idle'} />}
        />
        {simStatus.start && <Row title={w.sim.startAt} detail={simStatus.start} />}
        <Row
          title={w.sim.map}
          detail={simMapsList !== null && simMapsList.length === 0 ? w.sim.noMaps : undefined}
          accessory={
            simMapsList && simMapsList.length > 0 ? (
              <select
                className="cp-sim-map"
                value={simMap ?? ''}
                disabled={simBusy || simStatus.active}
                aria-label={w.sim.map}
                onChange={(event) => setSimMap(event.target.value)}
              >
                {simMapsList.map((map) => (
                  <option key={map.folder} value={map.folder}>
                    {map.name || map.folder}
                  </option>
                ))}
              </select>
            ) : undefined
          }
        />
        <Row
          title={w.sim.resolution}
          detail={w.sim.resolutionHint}
          accessory={
            <select
              className="cp-sim-map"
              value={String(simScale)}
              disabled={simBusy || simStatus.active}
              aria-label={w.sim.resolution}
              onChange={(event) => setSimScale(Number(event.target.value))}
            >
              {SIM_RESOLUTIONS.map((resolution) => (
                <option key={resolution.scale} value={String(resolution.scale)}>
                  {simResolutionLabel(resolution, w.sim)}
                </option>
              ))}
            </select>
          }
        />
        <div className="cp-sim-actions">
          <Button
            glass
            onClick={simStatus.active ? stopSimulation : startSimulation}
            busy={simBusy}
            disabled={!simStatus.active && (simBusy || simMap === null || sim === null)}
          >
            {simStatus.active ? w.sim.stop : w.sim.start}
          </Button>
        </div>
      </Group>
      <Note tone="calm">{w.sim.hint}</Note>
      {shownSimErrors.map((message) => (
        <Note key={message} tone="bad">
          <b>{w.sim.error}</b> {message}
        </Note>
      ))}
    </Panel>
  )
}

/** One game set up: its folder and version, WestPlay's plugin in it, and what its check found wrong. Titled with
 * its name when there are two. */
function GameSetUp({
  game,
  titled,
  place,
  checks,
  cw,
  error,
}: PageProps & { game: GameInfo; titled: boolean; place: number; error: string | null }) {
  const words = useWords()
  const w = cw.setup
  const check = checks[game.dir]
  const pluginState = check?.plugin
  return (
    <>
      <Group title={titled ? GAME_NAMES[game.kind] : w.game} place={place}>
        <Row title={w.folder} detail={game.dir} />
        <Row
          title={words.check.version}
          detail={gameSummary(words, game)}
          accessory={game.tested ? <Tick done /> : undefined}
        />
        <Row
          title={w.plugin}
          detail={words.install.pluginDetail}
          value={pluginState ? w.pluginStates[pluginState] : undefined}
          accessory={
            !check && !error ? (
              <Checking />
            ) : pluginState === 'current' ? (
              <Tick done />
            ) : (
              <Status tone={pluginState === 'missing' ? 'bad' : 'idle'} />
            )
          }
        />
      </Group>
      {check?.modProblem && (
        <Note tone="bad">
          <b>{words.check.cantInstall}</b> {check.modProblem}
        </Note>
      )}
      {check?.otherApps.includes('ymnOne') && (
        <Note tone="bad">
          <b>{words.check.otherCarPlay.title}</b> {words.check.otherCarPlay.text}
        </Note>
      )}
    </>
  )
}

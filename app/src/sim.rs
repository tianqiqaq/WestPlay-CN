//! The companion's "simulated cab" commands (Setup): start or stop a simulated game run in the host, ask
//! where it stands, and list the maps it can run on (`westplay_host::sim`). The host's own loop does the
//! work: these ask it and wait for its state. A simulated run may raise the host's frame scale (1 = the real
//! cab's 1280×720; 1.5 = 1920×1080; 2 = 2560×1440): the host is started again at that scale, and back at 1
//! when the run stops, when the game starts, or when a start fails.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use westplay_host::sim::{SimMap, SimState};

/// What the host's last status said that the simulation commands need: the map it shows (`sim_maps` marks it
/// current) and the scale it actually runs at (`Status.scale`; the host may ignore a larger requested scale and
/// run at 1 when the game is running).
#[derive(Clone, Default)]
pub struct ShownMap {
    map: Arc<Mutex<Option<String>>>,
    scale: Arc<Mutex<Option<f32>>>,
}

impl ShownMap {
    /// Keeps the map and the actual frame scale the cab has now (the host's status callback calls this, any thread).
    pub fn set(&self, map: Option<String>, scale: f32) {
        if let Ok(mut shown) = self.map.lock() {
            *shown = map;
        }
        if let Ok(mut now) = self.scale.lock() {
            *now = Some(scale);
        }
    }

    fn get(&self) -> Option<String> {
        self.map.lock().ok().and_then(|shown| shown.clone())
    }

    /// The actual frame scale, as the host's last status said (`None`: no status yet).
    pub fn scale(&self) -> Option<f32> {
        self.scale.lock().ok().and_then(|now| *now)
    }

    /// Forgets the scale when the host is stopped before a new run (its scale may be another one).
    pub fn clear_scale(&self) {
        if let Ok(mut now) = self.scale.lock() {
            *now = None;
        }
    }
}

/// Serialises the simulated run's changes of the host's frame scale (a start or stop, and the game-start guard):
/// the host is stopped and started again, and the simulated run asked for, as one step.
#[derive(Clone, Default)]
pub struct SimControl(Arc<Mutex<()>>);

impl SimControl {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The simulated run as the companion sees it: the host's state (`active`, `map`, `source`, `place`, `error`)
/// and the host's actual frame scale (1 = the real cab's 1280×720; 1.5 and 2 are simulation only).
#[derive(Serialize)]
pub struct SimReport {
    #[serde(flatten)]
    state: SimState,
    scale: f32,
}

/// The scales a simulated run can ask for; the host sanitizes its own Config too.
const SCALES: [f32; 3] = [1.0, 1.5, 2.0];

/// How long `sim_start` waits for the host to carry the start out (the host starts its loop, waits a little for
/// the save to be read, then resolves the map's places).
const START_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);

fn valid_scale(scale: f32) -> bool {
    scale.is_finite() && SCALES.iter().any(|allowed| (scale - allowed).abs() < 1e-4)
}

fn maps_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map(|dir| dir.join("maps")).map_err(|e| e.to_string())
}

/// The scale the host actually runs at now: its status's, else (before the first one) the scale it was started at.
fn current_scale(app: &AppHandle) -> f32 {
    app.try_state::<ShownMap>().and_then(|shown| shown.scale()).unwrap_or_else(|| crate::host_scale(app))
}

fn report(app: &AppHandle, state: SimState) -> SimReport {
    SimReport { state, scale: current_scale(app) }
}

/// The maps built in WestPlay's maps folder that a simulated run can use (`map.json` present).
#[tauri::command]
pub fn sim_maps(app: AppHandle, shown: State<ShownMap>) -> Vec<SimMap> {
    let current = shown.get();
    maps_dir(&app).map(|dir| westplay_host::sim::maps(&dir, current.as_deref())).unwrap_or_default()
}

/// Where the simulated run stands (none: not running), and the host's frame scale.
#[tauri::command]
pub fn sim_state(app: AppHandle) -> SimReport {
    report(&app, westplay_host::sim::state())
}

/// Starts a simulated run on the map in `map` (its folder) at `scale` (1 = 1280×720, 1.5 = 1920×1080,
/// 2 = 2560×1440; missing: 1). The host is started again at that scale first when it runs at another. The game
/// must be closed for a larger scale: while it runs only the real cab's 1280×720 is allowed.
#[tauri::command]
pub async fn sim_start(map: String, scale: Option<f32>, app: AppHandle) -> Result<SimReport, String> {
    let scale = scale.unwrap_or(1.0);
    if !valid_scale(scale) {
        return Err(format!("unsupported simulation resolution scale: {scale}"));
    }
    tauri::async_runtime::spawn_blocking(move || start(&app, &map, scale)).await.map_err(|e| e.to_string())?
}

fn start(app: &AppHandle, map: &str, scale: f32) -> Result<SimReport, String> {
    let control = app.state::<SimControl>();
    let _guard = control.lock();
    let game_running = westplay_setup::game::running();
    if game_running && scale != 1.0 {
        return Err("the game is running: the simulated cab can only use 1280×720 while the game runs".into());
    }
    // The host's scale: 1 while the game runs (a larger one is put back), else the one asked for.
    let target = if game_running { 1.0 } else { scale };
    if crate::host_scale(app) != target || !crate::host_alive(app) {
        westplay_host::sim::stop();
        crate::restart_host(app, target)?;
    }
    // The game may have started while the host was starting at the larger scale: the real cab's size only.
    if target != 1.0 && westplay_setup::game::running() {
        westplay_host::sim::stop();
        crate::restart_host(app, 1.0)?;
        return Err("the game started: the simulated cab can only use 1280×720 while the game runs".into());
    }
    westplay_host::sim::request_start(map);
    let started = Instant::now();
    loop {
        let state = westplay_host::sim::state();
        let actual = app.try_state::<ShownMap>().and_then(|shown| shown.scale());
        if let Some(now) = actual
            && (now - target).abs() > 1e-3
        {
            // The host ignored the larger scale (the game appeared meanwhile): don't leave a run at the wrong
            // size; put the host back at 1 and fail.
            if crate::host_scale(app) != 1.0 {
                westplay_host::sim::stop();
                if let Err(error) = crate::restart_host(app, 1.0) {
                    westplay_host::log!("[sim] couldn't put the host back at 1280×720: {error}");
                }
            }
            return Err(format!(
                "the host runs at scale {now}, not {target}: the simulated cab can only use 1280×720 while the game runs"
            ));
        }
        if state.active && state.map.as_deref() == Some(map) && actual == Some(target) {
            return Ok(SimReport { state, scale: target });
        }
        if let Some(error) = state.error.clone() {
            return failed(app, error);
        }
        if started.elapsed() >= START_WAIT {
            return failed(app, "the host didn't start the simulated cab in time".to_owned());
        }
        std::thread::sleep(POLL);
    }
}

/// A start that couldn't be carried out: the simulated run is stopped and a larger host scale put back to 1.
fn failed(app: &AppHandle, message: String) -> Result<SimReport, String> {
    if crate::host_scale(app) != 1.0 {
        westplay_host::sim::stop();
        if let Err(error) = crate::restart_host(app, 1.0) {
            westplay_host::log!("[sim] couldn't put the host back at 1280×720 after a failed start: {error}");
        }
    }
    Err(message)
}

/// Stops the simulated run. If the host runs at a larger scale, it is started again at 1 (the real cab's
/// 1280×720), as the real game would have it.
#[tauri::command]
pub async fn sim_stop(app: AppHandle) -> Result<SimReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let control = app.state::<SimControl>();
        let _guard = control.lock();
        westplay_host::sim::stop();
        if crate::host_scale(&app) != 1.0 {
            crate::restart_host(&app, 1.0)?;
        }
        Ok(report(&app, westplay_host::sim::state()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Watches for the game starting while the host is at a larger scale (a simulated run): the real cab's screen
/// only works at the game's own 1280×720, so the simulation is stopped and the host started again at 1. A
/// simulated run at 1280×720 may go on while the game runs. Polls once a second.
pub fn watch_game(app: &AppHandle) {
    let app = app.clone();
    if let Err(error) = std::thread::Builder::new().name("westplay-sim-guard".into()).spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if crate::STOPPING.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if !westplay_setup::game::running() || crate::host_scale(&app) == 1.0 {
                continue;
            }
            let control = app.state::<SimControl>();
            let _guard = control.lock();
            // Checked again: another start/stop may have put it back while this waited for the lock.
            if crate::host_scale(&app) == 1.0 {
                continue;
            }
            westplay_host::sim::stop();
            if let Err(error) = crate::restart_host(&app, 1.0) {
                westplay_host::log!("[sim] the game started; couldn't put the host back at 1280×720: {error}");
            }
        }
    }) {
        westplay_host::log!("[sim] couldn't watch for the game: {error}");
    }
}

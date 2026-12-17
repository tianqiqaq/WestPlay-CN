//! The companion's "simulated cab" commands (Setup): start or stop a simulated game run in the host, ask
//! where it stands, and list the maps it can run on (`westplay_host::sim`). The host's own loop does the
//! work: these ask it and wait for its state.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, State};
use westplay_host::sim::{SimMap, SimState};

/// The maps folder of the host (`Status::map_folder`), as its last status said: marked current in the map
/// list. The companion's status events carry it too; this is for `sim_maps`.
#[derive(Clone, Default)]
pub struct ShownMap(Arc<Mutex<Option<String>>>);

impl ShownMap {
    /// Keeps the map the cab shows now (the host's status callback calls this, any thread).
    pub fn set(&self, map: Option<String>) {
        if let Ok(mut shown) = self.0.lock() {
            *shown = map;
        }
    }

    fn get(&self) -> Option<String> {
        self.0.lock().ok().and_then(|shown| shown.clone())
    }
}

/// How long `sim_start` waits for the host to carry the start out (the host waits a little for the save to be
/// read first, then resolves the map's places).
const START_WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(20);

fn maps_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map(|dir| dir.join("maps")).map_err(|e| e.to_string())
}

/// The maps built in WestPlay's maps folder that a simulated run can use (`map.json` present).
#[tauri::command]
pub fn sim_maps(app: AppHandle, shown: State<ShownMap>) -> Vec<SimMap> {
    let current = shown.get();
    maps_dir(&app).map(|dir| westplay_host::sim::maps(&dir, current.as_deref())).unwrap_or_default()
}

/// Where the simulated run stands (none: not running).
#[tauri::command]
pub fn sim_state() -> SimState {
    westplay_host::sim::state()
}

/// Starts a simulated run on the map in `map` (its folder), and returns where it started (its source and
/// place); an error when the map can't be used or the host doesn't carry the start out.
#[tauri::command]
pub async fn sim_start(map: String) -> Result<SimState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        westplay_host::sim::request_start(&map);
        let started = Instant::now();
        loop {
            let state = westplay_host::sim::state();
            // The host's loop carries the request out: active on this map (not a run it was already on).
            if state.active && state.map.as_deref() == Some(map.as_str()) {
                return Ok(state);
            }
            if let Some(error) = state.error.clone() {
                return Err(error);
            }
            if started.elapsed() >= START_WAIT {
                return Err("the host didn't start the simulated cab in time".to_owned());
            }
            std::thread::sleep(POLL);
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Stops the simulated run (the host's loop tells the page the game closed and puts the game's own map,
/// layout and truck back on its next turns).
#[tauri::command]
pub fn sim_stop() -> SimState {
    westplay_host::sim::stop();
    westplay_host::sim::state()
}

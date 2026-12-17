//! A simulated game run for development: with no game running, the host feeds the cabin page a made-up
//! game on a map the player has built, so the real page runs (and shows in the browser mirror) for
//! developing and trying out the UI. The companion's Setup starts and stops it (`sim_start`/`sim_stop`).
//!
//! The start is chosen by the host too, where the save (`player::PlayerWatch`) and the maps folder are:
//! the garage of the player's headquarters when the save names one and the map has that garage, else a
//! random service station, else a filling station. Its place in the map is converted to the game's ground
//! plane (metres: x east, z south) and the simulated truck stands there. Everything else the page sees —
//! `game`, `gameShown`, `screen` (the `generic` layout), the map, `truck` — is the host's loop in `lib.rs`,
//! which asks this module what to send while `active()`.
//!
//! A request from the companion's thread (`request_start`) is carried out on the host's thread by
//! [`turn`], each turn of its loop: it waits a little for the save to be read (a save takes a moment to
//! decrypt), then resolves the map's places and the start, or records why it couldn't (`SimState::error`).

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::Deserialize;
use westplay_shared::{FixedStr, Telemetry, TruckInfo, screen_layouts};

/// Metres in a degree at the equator (the map export's scale: `westplay_mapdata::area::METRES_PER_DEGREE`).
const METRES_PER_DEGREE: f64 = 111_319.490_793_273_57;

/// How long a requested start waits for the save to be read before it goes ahead without it (the maps
/// have what's needed; only the headquarters' garage comes from the save). Without a save there's nothing
/// to wait for after that.
const PLAYER_WAIT: Duration = Duration::from_millis(1500);

/// Where a simulated run started: the player's own garage (the one at their headquarters), or a service
/// station (the fallback: a random service, or a filling station where the map has none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Garage,
    Service,
}

/// A place of a map's `places.json`, as the map export writes it (`kind`, optional `name`, `localized`,
/// `city`, `cityId`, and `at` as `[lng, lat]`), as much as a simulated start needs.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct Place {
    pub kind: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub localized: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default, rename = "cityId")]
    pub city_id: Option<String>,
    pub at: [f64; 2],
}

/// The simulated run, as the companion shows it (`sim_state` and the answers of `sim_start`/`sim_stop`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimState {
    pub active: bool,
    /// The folder of the map simulated, while it runs.
    pub map: Option<String>,
    pub source: Option<Source>,
    /// Where the run started, as the page and the companion name it: the place's own name, its city, or
    /// what kind of place it is.
    pub place: Option<String>,
    /// Why a requested start couldn't be carried out, if it couldn't.
    pub error: Option<String>,
}

/// A map built in WestPlay's `maps` folder, as the companion lists them for a simulated run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimMap {
    pub folder: String,
    /// Its name for the list: the folder's own name (the map's, with the hash of what it was built from).
    pub name: String,
    /// When it was built (its manifest's time, seconds since 1970), if known.
    pub built: Option<u64>,
    /// Whether it's the map the cab shows now (`Status::map_folder`).
    pub is_current: bool,
}

/// A start the companion asked for, not carried out yet.
struct Pending {
    map: String,
    since: Instant,
}

/// The simulated run's state, behind one lock: the companion may ask for a start or a stop from its own
/// thread, and the host's loop reads it every turn.
struct Inner {
    active: bool,
    map: String,
    built: Option<u64>,
    /// The layout the run draws on: the generic screen layout (`screen_layouts()[0]`, as index + 1), or 0
    /// when not running.
    layout: u32,
    place: Option<Place>,
    source: Option<Source>,
    error: Option<String>,
    pending: Option<Pending>,
}

static INNER: Mutex<Inner> = Mutex::new(Inner {
    active: false,
    map: String::new(),
    built: None,
    layout: 0,
    place: None,
    source: None,
    error: None,
    pending: None,
});

fn lock() -> std::sync::MutexGuard<'static, Inner> {
    INNER.lock().unwrap_or_else(|e| e.into_inner())
}

fn new_pending(map: &str) -> Pending {
    Pending { map: map.to_owned(), since: Instant::now() }
}

/// Asks the host to start a simulated run on the map in `map` (a folder in WestPlay's `maps`, its
/// `map.json` built): the host's loop carries it out (`turn`), replacing any request not carried out yet
/// and any run going.
pub fn request_start(map: &str) {
    let mut inner = lock();
    inner.error = None;
    inner.pending = Some(new_pending(map));
}

/// Stops the simulated run. The host's loop sees `active()` false on its next turn and tells the page the
/// game closed, putting the game's own map, layout and truck back.
pub fn stop() {
    let mut inner = lock();
    inner.pending = None;
    inner.active = false;
    inner.map.clear();
    inner.built = None;
    inner.layout = 0;
    inner.place = None;
    inner.source = None;
    inner.error = None;
}

/// The run's state, as the companion shows it.
pub fn state() -> SimState {
    let inner = lock();
    SimState {
        active: inner.active,
        map: inner.active.then(|| inner.map.clone()),
        source: inner.active.then_some(inner.source).flatten(),
        place: inner.active.then(|| inner.place.as_ref().map(place_name)).flatten(),
        error: inner.error.clone(),
    }
}

/// Whether a simulated run is active now: the host's loop stands in for the game while it is.
pub fn active() -> bool {
    lock().active
}

/// The map's folder, while a run is active.
pub fn map_folder() -> Option<String> {
    let inner = lock();
    inner.active.then(|| inner.map.clone())
}

/// When the simulated map was built (its manifest's time), for the page's map cache.
pub fn built() -> Option<u64> {
    lock().built
}

/// The layout the simulated run draws on: the generic screen's (`screen_layouts()[0]`), as `screen_layout`
/// numbers them (index + 1); 0 when not running.
pub fn layout() -> u32 {
    lock().layout
}

/// The telemetry the simulated truck stands with: at its starting place, stopped, engine and electrics on,
/// the clock at the player's local time, the map's own scale.
pub fn telemetry() -> Telemetry {
    let (place, game_time) = {
        let inner = lock();
        let place = inner.place.as_ref().map(|place| place.at);
        drop(inner);
        // SAFETY: a plain query of the local time.
        let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (place, u32::from(now.wHour) * 60 + u32::from(now.wMinute))
    };
    standing(place, game_time)
}

/// The truck the run stands in: a Scania S, whose interior's speakers are among the known ones. Its plate
/// is `SIM` (it isn't in the save, so its speakers come from the truck's own set, `speakers::in_truck`).
pub fn truck() -> TruckInfo {
    TruckInfo {
        brand_id: FixedStr::new("scania"),
        brand: FixedStr::new("Scania"),
        id: FixedStr::new("vehicle.scania.s_2016"),
        name: FixedStr::new("S"),
        // The SDK's default head position for the S's cab (cab space, metres).
        head: [-0.683, 1.41, 0.384],
        axles: 2,
        plate: FixedStr::new("SIM"),
        plate_country: FixedStr::new("sim"),
    }
}

/// Called each turn of the host's loop: carries out a requested start once the save has been read (or
/// after a short wait without one) and says whether a run is active now. `maps_dir` is WestPlay's `maps`
/// folder; `headquarters` is the player's headquarters' city id from the save, if it names one.
pub fn turn(maps_dir: &Path, headquarters: Option<&str>, player_known: bool) -> bool {
    let mut inner = lock();
    let waiting = inner.pending.as_ref().is_some_and(|pending| !player_known && pending.since.elapsed() < PLAYER_WAIT);
    if !waiting && let Some(pending) = inner.pending.take() {
        match resolve(&pending.map, maps_dir, headquarters) {
            Ok((built, place, source)) => {
                log!(
                    "simulation: a game on {} (built {}), starting at {} ({}), {}",
                    pending.map,
                    built.map_or_else(|| "?".to_owned(), |built| built.to_string()),
                    place_name(&place),
                    kind_name(&place),
                    source_name(source)
                );
                inner.active = true;
                inner.map = pending.map;
                inner.built = built;
                inner.layout = generic_layout();
                inner.place = Some(place);
                inner.source = Some(source);
                inner.error = None;
            }
            Err(error) => {
                log!("simulation: not started: {error}");
                inner.active = false;
                inner.map.clear();
                inner.built = None;
                inner.layout = 0;
                inner.place = None;
                inner.source = None;
                inner.error = Some(error);
            }
        }
    }
    inner.active
}

/// The maps under `maps_dir` that have been built (a `map.json` in the folder), as the companion lists them
/// for a simulated run. `current` is the map the cab shows now (`Status::map_folder`), marked in the list.
pub fn maps(maps_dir: &Path, current: Option<&str>) -> Vec<SimMap> {
    let mut maps: Vec<SimMap> = std::fs::read_dir(maps_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let folder = entry.file_name().to_string_lossy().into_owned();
            let dir = maps_dir.join(&folder);
            if !dir.join("map.json").is_file() {
                return None;
            }
            Some(SimMap {
                folder: folder.clone(),
                name: folder.clone(),
                built: built_at(&dir),
                is_current: current == Some(folder.as_str()),
            })
        })
        .collect();
    maps.sort_by(|a, b| a.folder.cmp(&b.folder));
    maps
}

/// The place a run starts at: the garage in `headquarters` (the player's own), else a random service
/// station, else a random filling station (still a `Service` start). `pick` chooses among equals: the host
/// loop uses the random one, tests a fixed one.
pub fn choose_with(
    places: &[Place],
    headquarters: Option<&str>,
    pick: &mut dyn FnMut(usize) -> usize,
) -> Result<(Place, Source), String> {
    if let Some(city) = headquarters
        && let Some(garage) =
            places.iter().find(|place| place.kind == "garage" && place.city_id.as_deref() == Some(city))
    {
        return Ok((garage.clone(), Source::Garage));
    }
    for kind in ["service", "fuel"] {
        let of_kind: Vec<&Place> = places.iter().filter(|place| place.kind == kind).collect();
        if !of_kind.is_empty() {
            let index = pick(of_kind.len()).min(of_kind.len() - 1);
            return Ok((of_kind[index].clone(), Source::Service));
        }
    }
    Err("the map has no service station or filling station to start at".to_owned())
}

/// As [`choose_with`], picking at random.
pub fn choose(places: &[Place], headquarters: Option<&str>) -> Result<(Place, Source), String> {
    choose_with(places, headquarters, &mut |count| fastrand::usize(..count))
}

/// Resolves a start on the map `map`: its built manifest, its places file and the place to start at.
fn resolve(map: &str, maps_dir: &Path, headquarters: Option<&str>) -> Result<(Option<u64>, Place, Source), String> {
    let folder = map_dir(maps_dir, map).ok_or_else(|| format!("{map:?} is not a map in WestPlay's maps folder"))?;
    let manifest = std::fs::read(folder.join("map.json"))
        .map_err(|_| format!("the map {map} hasn't been built: its map.json is missing"))?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest).map_err(|e| format!("the map {map}'s map.json can't be read: {e}"))?;
    let built = built_at(&folder);
    let relative = manifest
        .get("places")
        .and_then(|places| places.as_str())
        .ok_or_else(|| format!("the map {map} has no places file to start from"))?;
    let file = plain_join(&folder, relative)
        .ok_or_else(|| format!("the map {map}'s places file ({relative}) isn't in its folder"))?;
    let bytes = std::fs::read(&file).map_err(|e| format!("the map {map}'s places can't be read: {e}"))?;
    let places: Vec<Place> =
        serde_json::from_slice(&bytes).map_err(|e| format!("the map {map}'s places can't be read: {e}"))?;
    let (place, source) = choose(&places, headquarters)?;
    Ok((built, place, source))
}

/// `map`'s folder under `maps_dir`, only for a plain name (no directories, drive or `..`).
fn map_dir(maps_dir: &Path, map: &str) -> Option<PathBuf> {
    let name = Path::new(map);
    let mut components = name.components();
    let normal = matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();
    (normal && !map.is_empty() && !map.contains(['/', '\\'])).then(|| maps_dir.join(name))
}

/// `relative` as a path inside `folder`, only for plain parts (no root, drive or `..`).
fn plain_join(folder: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    if relative.is_empty() || !path.components().all(|part| matches!(part, Component::Normal(_))) {
        return None;
    }
    Some(folder.join(path))
}

/// When a map folder was built: when its manifest was written (seconds since 1970).
fn built_at(folder: &Path) -> Option<u64> {
    let written = std::fs::metadata(folder.join("map.json")).and_then(|meta| meta.modified()).ok()?;
    written.duration_since(UNIX_EPOCH).ok().map(|since| since.as_secs())
}

/// The game's ground-plane coordinates (metres: x east, z south) of a place's `at` (`[lng, lat]`).
fn world(at: [f64; 2]) -> (f64, f64) {
    (at[0] * METRES_PER_DEGREE, -at[1] * METRES_PER_DEGREE)
}

/// The `generic` screen layout's number (its index in `screen_layouts` plus one, as `screen_layout` counts
/// them); 1 when `generic` is first, as it is.
fn generic_layout() -> u32 {
    let index = screen_layouts().iter().position(|layout| layout.id == "generic").unwrap_or(0);
    index as u32 + 1
}

/// How a place is named for the companion: its localized name, its own name, its city, or its kind.
fn place_name(place: &Place) -> String {
    place
        .localized
        .clone()
        .or_else(|| place.name.clone())
        .or_else(|| place.city.clone())
        .unwrap_or_else(|| kind_name(place).to_owned())
}

/// What kind of place it is, in words (`garage`, `service`, `fuel`… its `kind`).
fn kind_name(place: &Place) -> &str {
    place.kind.as_str()
}

fn source_name(source: Source) -> &'static str {
    match source {
        Source::Garage => "the player's garage",
        Source::Service => "a service station",
    }
}

/// The telemetry of a truck standing at `at` (world x, z), with the clock at `game_time` (minutes since
/// day 0, 00:00).
fn standing(at: Option<[f64; 2]>, game_time: u32) -> Telemetry {
    let (x, z) = at.map_or((0.0, 0.0), world);
    Telemetry {
        x,
        y: 0.0,
        z,
        heading: 0.0,
        pitch: 0.0,
        roll: 0.0,
        speed: 0.0,
        engine_rpm: 600.0,
        gear: 0,
        displayed_gear: 0,
        cruise_control_speed: 0.0,
        fuel: 700.0,
        fuel_range: 2500.0,
        navigation_distance: 0.0,
        navigation_time: 0.0,
        navigation_speed_limit: 0.0,
        game_time,
        local_scale: 19.0,
        dashboard_backlight: 1.0,
        electric_enabled: true,
        engine_enabled: true,
        parking_brake: true,
        low_beam: false,
        high_beam: false,
        left_blinker: false,
        right_blinker: false,
        paused: false,
        head_x: 0.0,
        head_y: 0.0,
        head_z: 0.0,
        head_heading: 0.0,
        head_pitch: 0.0,
        camera_known: false,
        camera_x: 0.0,
        camera_y: 0.0,
        camera_z: 0.0,
        cabin_x: 0.0,
        cabin_y: 0.0,
        cabin_z: 0.0,
        steering: 0.0,
        multiplayer_time_offset: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A place of the given kind, city (id) and `[lng, lat]`.
    fn place(kind: &str, city: Option<&str>, city_id: Option<&str>, at: [f64; 2]) -> Place {
        Place {
            kind: kind.to_owned(),
            name: None,
            localized: None,
            city: city.map(str::to_owned),
            city_id: city_id.map(str::to_owned),
            at,
        }
    }

    /// A folder of its own under the system's temporary directory, removed after the test.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "westplay-sim-test-{}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
                name
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create test folder");
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// Writes a map in `maps/<folder>`: its manifest, its places (none for `None`).
    fn write_map(maps: &Path, folder: &str, places: Option<&[Place]>) {
        let dir = maps.join(folder);
        std::fs::create_dir_all(dir.join("tiles-1")).expect("create map folder");
        let manifest = match places {
            Some(places) => {
                std::fs::write(dir.join("tiles-1/places.json"), serde_json::to_vec(places).expect("serialize places"))
                    .expect("write places");
                serde_json::json!({ "tiles": "tiles-1", "places": "tiles-1/places.json" })
            }
            None => serde_json::json!({ "tiles": "tiles-1", "places": null }),
        };
        std::fs::write(dir.join("map.json"), manifest.to_string()).expect("write manifest");
    }

    #[test]
    fn starts_at_the_headquarters_garage_when_the_map_has_one() {
        let places = [
            place("garage", Some("Berlin"), Some("berlin"), [0.1, 0.2]),
            place("garage", Some("Calais"), Some("calais"), [0.3, 0.4]),
            place("service", Some("Calais"), Some("calais"), [0.5, 0.6]),
        ];
        let (found, source) = choose_with(&places, Some("calais"), &mut |_| 0).expect("a start");
        assert_eq!(found.city_id.as_deref(), Some("calais"));
        assert_eq!(found.kind, "garage");
        assert_eq!(source, Source::Garage);
        // A headquarters whose city the map has no garage in: a service station instead.
        let (found, source) = choose_with(&places, Some("paris"), &mut |_| 0).expect("a start");
        assert_eq!(found.kind, "service");
        assert_eq!(source, Source::Service);
        // No headquarters at all (no save): a service station too.
        let (found, source) = choose_with(&places, None, &mut |_| 0).expect("a start");
        assert_eq!(found.kind, "service");
        assert_eq!(source, Source::Service);
    }

    #[test]
    fn falls_back_to_fuel_and_reports_no_start_when_the_map_has_neither() {
        let places = [
            place("fuel", Some("Calais"), Some("calais"), [0.3, 0.4]),
            place("fuel", Some("Berlin"), Some("berlin"), [0.1, 0.2]),
        ];
        let (found, source) = choose_with(&places, None, &mut |count| count - 1).expect("a start");
        assert_eq!(found.kind, "fuel");
        assert_eq!(found.city_id.as_deref(), Some("berlin"));
        assert_eq!(source, Source::Service);
        // A garage elsewhere doesn't count, and with nothing to start at it says so.
        let places = [place("garage", Some("Berlin"), Some("berlin"), [0.1, 0.2])];
        let error = choose_with(&places, Some("calais"), &mut |_| 0).expect_err("no start");
        assert!(error.contains("no service station"), "{error}");
    }

    #[test]
    fn lng_lat_is_the_games_ground_plane() {
        let (x, z) = world([1.0, 2.0]);
        assert!((x - 111_319.490_793_273_57).abs() < 1e-9, "{x}");
        assert!((z + 2.0 * 111_319.490_793_273_57).abs() < 1e-9, "{z}");
        let telemetry = standing(Some([0.25, -0.5]), 600);
        assert!((telemetry.x - 27_829.872_698_318_393).abs() < 1e-6, "{}", telemetry.x);
        assert!((telemetry.z - 55_659.745_396_636_785).abs() < 1e-6, "{}", telemetry.z);
        assert_eq!(telemetry.y, 0.0);
        assert_eq!(telemetry.game_time, 600);
        assert!(telemetry.engine_enabled && telemetry.electric_enabled);
        assert_eq!(telemetry.heading, 0.0);
        assert_eq!(telemetry.speed, 0.0);
        assert_eq!(telemetry.local_scale, 19.0);
    }

    #[test]
    fn resolves_a_built_map_and_says_when_one_is_missing_or_has_no_places() {
        let temp = Temp::new("resolve");
        let maps = temp.0.join("maps");
        let places = [
            place("garage", Some("Calais"), Some("calais"), [0.3, 0.4]),
            place("service", Some("Berlin"), Some("berlin"), [0.1, 0.2]),
        ];
        write_map(&maps, "europe-0000000000000001", Some(&places));
        let (built, found, source) = resolve("europe-0000000000000001", &maps, Some("calais")).expect("resolved");
        assert!(built.is_some());
        assert_eq!(found.kind, "garage");
        assert_eq!(source, Source::Garage);
        // A map that has no places file.
        write_map(&maps, "ats-0000000000000002", None);
        let error = resolve("ats-0000000000000002", &maps, None).expect_err("no places");
        assert!(error.contains("no places"), "{error}");
        // Not built, not there, or not a plain folder name.
        for (map, message) in [
            ("europe-0000000000000009", "hasn't been built"),
            ("../europe-0000000000000001", "not a map"),
            ("a/b", "not a map"),
            ("", "not a map"),
        ] {
            let error = resolve(map, &maps, None).expect_err("no map");
            assert!(error.contains(message), "{map}: {error}");
        }
    }

    #[test]
    fn lists_built_maps_only_and_marks_the_current_one() {
        let temp = Temp::new("list");
        let maps = temp.0.join("maps");
        std::fs::create_dir_all(&maps).expect("maps folder");
        write_map(&maps, "europe-0000000000000002", Some(&[]));
        write_map(&maps, "ats-0000000000000001", Some(&[]));
        std::fs::create_dir_all(maps.join("not-a-map")).expect("a folder without a manifest");
        let listed = super::maps(&maps, Some("ats-0000000000000001"));
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].folder, "ats-0000000000000001");
        assert!(listed[0].is_current);
        assert!(listed[0].built.is_some());
        assert_eq!(listed[1].folder, "europe-0000000000000002");
        assert!(!listed[1].is_current);
        assert!(super::maps(&temp.0.join("missing"), None).is_empty());
    }
}

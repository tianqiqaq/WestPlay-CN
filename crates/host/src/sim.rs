//! A simulated game run for development: with no game running, the host feeds the cabin page a made-up
//! game on a map the player has built, so the real page runs (and shows in the browser mirror) for
//! developing and trying out the UI. The companion's Setup starts and stops it (`sim_start`/`sim_stop`).
//!
//! The start is chosen by the host too, where the save (`player::PlayerWatch`) and the maps folder are:
//! the garage of the player's headquarters when the save names one and the map has that garage, else a
//! random service station, else a filling station. Its place in the map is converted to the game's ground
//! plane (metres: x east, z south) and the simulated truck stands there. Everything else the page sees —
//! `game`, `gameShown`, `screen` (the screen layout the run asked for: `generic` unless it named a truck's,
//! like `scania-2025` or `scania-2025-advanced`), the map, `truck` — is the host's loop in `lib.rs`, which asks
//! this module what to send while `active()`.
//!
//! On the cab's `follow` the run also drives the route the page picked (`sim_nav.rs`), along the planner's
//! line at a steady speed, and feeds the page the game's navigation telemetry and route messages; `end`
//! stops it, and `sim_stop` clears it. The page's `go` and `addStop` route changes aren't simulated: they
//! are answered `unsupported`.
//!
//! A request from the companion's thread (`request_start`) is carried out on the host's thread by
//! [`turn`], each turn of its loop: it waits a little for the save to be read (a save takes a moment to
//! decrypt), then resolves the map's places and the start, or records why it couldn't (`SimState::error`).

use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde::Deserialize;
use westplay_mapdata::junctions::Ways;
use westplay_shared::{FixedStr, Telemetry, TruckInfo, screen_layouts};

use crate::route::RouteUpdate;
use crate::route_message_for;
use crate::sim_nav::{self, Drive};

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
    /// The screen layout the run draws on, by its id in [`screen_layouts`] (`generic`, `scania-2025`,
    /// `scania-2025-advanced`…), while it runs; `None` when it isn't.
    pub layout: Option<String>,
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
    /// The screen layout's id the run is asked to draw on (an id in [`screen_layouts`], like `generic`).
    layout: String,
    since: Instant,
}

/// The first route number a simulated run gives its route: high, so it can't be a game route's number.
const ROUTE_ID_BASE: u32 = 0x8000_0000;

/// The simulated truck's place (ground metres: x east, z south) and heading (turns) when it isn't driving a
/// route: standing at a run's start place, or where a route ended.
#[derive(Clone, Copy, Debug, Default)]
struct Pose {
    at: [f64; 2],
    heading: f32,
}

/// A route the simulated truck follows (`sim_nav.rs`): the drive, and its messages as the page has them (for a
/// reloaded page's `ready`; a change is queued for the host's loop to send).
struct Nav {
    /// The host's number for the route (the page's route id).
    id: u32,
    drive: Drive,
    route_message: String,
    paths_message: Option<String>,
    next_message: String,
    /// When the drive last advanced (each telemetry).
    last: Instant,
}

/// The simulated run's state, behind one lock: the companion may ask for a start or a stop from its own
/// thread, and the host's loop reads it every turn.
struct Inner {
    active: bool,
    map: String,
    built: Option<u64>,
    /// The layout the run draws on: its id in [`screen_layouts`] (`generic`, `scania-2025`…), or `None` when
    /// not running.
    layout_id: Option<String>,
    place: Option<Place>,
    source: Option<Source>,
    error: Option<String>,
    pending: Option<Pending>,
    /// The simulated truck, when no route is followed.
    pose: Pose,
    /// The route followed, if any.
    nav: Option<Nav>,
    /// Route messages not yet sent to the page: the loop takes them each turn (`take_route_messages`).
    queued: Vec<String>,
    /// The next number for a followed route.
    next_route_id: u32,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            active: false,
            map: String::new(),
            built: None,
            layout_id: None,
            place: None,
            source: None,
            error: None,
            pending: None,
            pose: Pose::default(),
            nav: None,
            queued: Vec::new(),
            next_route_id: ROUTE_ID_BASE,
        }
    }
}

static INNER: LazyLock<Mutex<Inner>> = LazyLock::new(|| Mutex::new(Inner::default()));

fn lock() -> std::sync::MutexGuard<'static, Inner> {
    INNER.lock().unwrap_or_else(|e| e.into_inner())
}

fn new_pending(map: &str, layout: &str) -> Pending {
    // The generic screen when none is named (`""`): the stock layout, under every truck without its own.
    let layout = if layout.is_empty() { GENERIC } else { layout };
    Pending { map: map.to_owned(), layout: layout.to_owned(), since: Instant::now() }
}

/// Asks the host to start a simulated run on the map in `map` (a folder in WestPlay's `maps`, its
/// `map.json` built), drawing the page on the screen layout `layout` (an id in [`screen_layouts`], like
/// `generic`, `scania-2025` or `scania-2025-advanced`; `generic` when empty): the host's loop carries it out
/// (`turn`), replacing any request not carried out yet and any run going. An unknown layout fails the start
/// (`SimState::error`), as an unbuilt map does.
pub fn request_start(map: &str, layout: &str) {
    let mut inner = lock();
    inner.error = None;
    inner.pending = Some(new_pending(map, layout));
}

/// Stops the simulated run. The host's loop sees `active()` false on its next turn and tells the page the
/// game closed, putting the game's own map, layout and truck back; a followed route is cleared (the page's
/// `route` with none), and the truck is no longer where it drove.
pub fn stop() {
    let mut inner = lock();
    let had_route = inner.active || inner.nav.is_some();
    inner.pending = None;
    inner.active = false;
    inner.map.clear();
    inner.built = None;
    inner.layout_id = None;
    inner.place = None;
    inner.source = None;
    inner.error = None;
    inner.nav = None;
    inner.pose = Pose::default();
    if had_route {
        inner.queued.push(route_message_for(&RouteUpdate::None));
    }
}

/// The run's state, as the companion shows it.
pub fn state() -> SimState {
    let inner = lock();
    SimState {
        active: inner.active,
        map: inner.active.then(|| inner.map.clone()),
        layout: inner.active.then(|| inner.layout_id.clone()).flatten(),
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

/// The screen layout the simulated run draws on, as `screen_layout` numbers the game's layouts (its index in
/// [`screen_layouts`] plus one: `generic` is 1); 0 when not running.
pub fn layout() -> u32 {
    lock().layout_id.as_deref().and_then(layout_number).unwrap_or(0)
}

/// The telemetry the simulated truck has now: while a route is followed, where it has driven to (moved on by
/// the time since the last telemetry), facing the way it goes at the steady speed, with the route's distance
/// and time left; else standing where it is (the start place, or where a route ended). Engine and electrics
/// on, the clock at the player's local time, the map's own scale.
pub fn telemetry() -> Telemetry {
    // SAFETY: a plain query of the local time.
    let clock = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let game_time = u32::from(clock.wHour) * 60 + u32::from(clock.wMinute);
    let mut inner = lock();
    inner.advance(Instant::now());
    let (at, heading, speed, distance, time, limit, scale) = match &inner.nav {
        Some(nav) => {
            let at = nav.drive.position();
            (
                [f64::from(at[0]), f64::from(at[1])],
                nav.drive.heading(),
                nav.drive.speed(),
                nav.drive.navigation_distance(),
                nav.drive.navigation_time(),
                sim_nav::SPEED_LIMIT,
                nav.drive.scale(),
            )
        }
        None => (inner.pose.at, inner.pose.heading, 0.0, 0.0, 0.0, 0.0, 19.0),
    };
    let mut telemetry = standing(at, game_time);
    telemetry.heading = heading;
    telemetry.speed = speed;
    telemetry.parking_brake = speed <= 0.0;
    telemetry.navigation_distance = distance;
    telemetry.navigation_time = time;
    telemetry.navigation_speed_limit = limit;
    telemetry.local_scale = scale;
    telemetry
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
        // The layout is checked first: an unknown one fails the start as an unbuilt map does.
        let found = match layout_number(&pending.layout) {
            Some(_) => resolve(&pending.map, maps_dir, headquarters),
            None => Err(format!("unknown simulated screen layout: {}", pending.layout)),
        };
        match found {
            Ok((built, place, source)) => {
                log!(
                    "simulation: a game on {} (built {}), starting at {} ({}), {} on the {} screen",
                    pending.map,
                    built.map_or_else(|| "?".to_owned(), |built| built.to_string()),
                    place_name(&place),
                    kind_name(&place),
                    source_name(source),
                    pending.layout
                );
                // A new run starts fresh: no route followed, the truck at the new start place.
                inner.clear_route();
                inner.pose = Pose { at: world(place.at), heading: 0.0 };
                inner.active = true;
                inner.map = pending.map;
                inner.built = built;
                inner.layout_id = Some(pending.layout);
                inner.place = Some(place);
                inner.source = Some(source);
                inner.error = None;
            }
            Err(error) => {
                log!("simulation: not started: {error}");
                inner.clear_route();
                inner.active = false;
                inner.map.clear();
                inner.built = None;
                inner.layout_id = None;
                inner.place = None;
                inner.source = None;
                inner.error = Some(error);
            }
        }
    }
    inner.active
}

/// Follows a route the page picked (the planner's `uids` at `positions`, map nodes in order; the map's
/// `scale` for the game's distances): the truck is put at the route's first node and starts driving it at a
/// steady speed (`sim_nav.rs`), replacing any route followed before. `ways` (the game's ways through the
/// route's junctions) when already known. Returns the host's number for the route (to match the ways asked
/// for it later), or `None` when not active or the route isn't two nodes.
///
/// The route's messages are queued for the host's loop to send (`take_route_messages`).
pub fn follow(uids: Vec<u64>, positions: Vec<[f32; 2]>, scale: f32, ways: Option<Ways>) -> Option<u32> {
    let mut inner = lock();
    inner.follow(uids, positions, scale, ways)
}

/// The game's ways through the followed route's junctions (`id`: the route's number), read on a thread of its
/// own (`sim_nav::WaysWatch`): the route's line follows the junctions' lanes from then on, and its `route`,
/// `routePaths` and `routeNext` messages are sent again with them. Ignored when another route is followed
/// now; a failure is logged (the truck drives the route's nodes without turns or junction lanes).
pub fn nav_ways(id: u32, ways: Result<Ways, String>) {
    lock().ways(id, ways);
}

/// Ends the followed route (the page's `end`): the truck stops where it is and the route is cleared from the
/// page (`route` with none, queued for the host's loop). True if a route was followed.
pub fn end_route() -> bool {
    lock().clear_route()
}

/// The destination of the followed route (its last map node), if one is followed.
pub fn nav_end() -> Option<u64> {
    lock().nav.as_ref().and_then(|nav| nav.drive.end())
}

/// The simulated route's next junction, whose lanes the host reads: the route's number and the span of the first
/// junction ahead of the truck (at or after the node ahead, turn or straight through). `None` without a followed
/// route, its ways, or a junction ahead. Cheap: read every turn of the host.
pub fn nav_lane_target() -> Option<(u32, usize)> {
    let inner = lock();
    let nav = inner.nav.as_ref()?;
    Some((nav.id, nav.drive.next_junction()?))
}

/// The lanes needed now for the simulated route: the route's number, the span of the next junction on the route
/// (the first ahead, turn or straight through), and the route's map nodes (uid and place), for the host to read
/// the lanes entering that junction from the game's files. `None` without a followed route, its ways, or a
/// junction ahead.
pub fn nav_lanes() -> Option<(u32, usize, Vec<westplay_mapdata::junctions::RouteNode>)> {
    let inner = lock();
    let nav = inner.nav.as_ref()?;
    let span = nav.drive.next_junction()?;
    Some((nav.id, span, nav.drive.route_nodes()))
}

/// The messages that put the page's route where the simulated run has it (for a reloaded page's `ready`): the
/// followed route, its ways when known and its next node; a `route` with none when no route is followed.
pub fn nav_messages() -> Vec<String> {
    lock().nav_messages()
}

/// Route messages not yet sent to the page: the followed route (or none when it ended or the run stopped),
/// its ways when read, and `routeNext` as the truck passes a node or arrives.
pub fn take_route_messages() -> Vec<String> {
    std::mem::take(&mut lock().queued)
}

impl Inner {
    /// Moves the truck along its followed route by the time since the telemetry before, queueing the new
    /// `routeNext` when it passes a node (or arrives).
    fn advance(&mut self, now: Instant) {
        let mut queued = Vec::new();
        if let Some(nav) = self.nav.as_mut() {
            let dt = now.saturating_duration_since(nav.last).as_secs_f32();
            nav.last = now;
            if nav.drive.advance_by(dt) {
                let message = next_message(nav.drive.next());
                nav.next_message = message.clone();
                queued.push(message);
            }
        }
        self.queued.extend(queued);
    }

    /// Stops the truck where it is and clears the followed route from the page (a `route` with none).
    fn clear_route(&mut self) -> bool {
        let Some(nav) = self.nav.take() else { return false };
        let at = nav.drive.position();
        self.pose = Pose { at: [f64::from(at[0]), f64::from(at[1])], heading: nav.drive.heading() };
        self.queued.push(route_message_for(&RouteUpdate::None));
        true
    }

    /// Follows `uids` at `positions`: the route replaces any followed before, and its messages go out.
    fn follow(&mut self, uids: Vec<u64>, positions: Vec<[f32; 2]>, scale: f32, ways: Option<Ways>) -> Option<u32> {
        if !self.active {
            return None;
        }
        let mut drive = Drive::new(uids, positions, scale)?;
        if let Some(ways) = ways {
            drive.set_ways(ways);
        }
        let id = self.next_route_id;
        self.next_route_id = self.next_route_id.wrapping_add(1);
        let route_message = route_update_message(id, &drive);
        let paths_message = paths_update_message(id, &drive);
        let next_message = next_message(drive.next());
        self.queued.push(route_message.clone());
        if let Some(paths) = &paths_message {
            self.queued.push(paths.clone());
        }
        self.queued.push(next_message.clone());
        self.nav = Some(Nav { id, drive, route_message, paths_message, next_message, last: Instant::now() });
        Some(id)
    }

    /// Applies the game's ways to the followed route `id` and queues its messages again.
    fn ways(&mut self, id: u32, ways: Result<Ways, String>) {
        let mut queued = Vec::new();
        let Some(nav) = self.nav.as_mut().filter(|nav| nav.id == id) else { return };
        match ways {
            Ok(ways) => {
                nav.drive.set_ways(ways);
                nav.route_message = route_update_message(id, &nav.drive);
                nav.paths_message = paths_update_message(id, &nav.drive);
                nav.next_message = next_message(nav.drive.next());
                queued.push(nav.route_message.clone());
                if let Some(paths) = &nav.paths_message {
                    queued.push(paths.clone());
                }
                queued.push(nav.next_message.clone());
            }
            Err(error) => log!(
                "simulation: the route's junctions couldn't be read ({error}): the truck drives its nodes without turns or junction lanes"
            ),
        }
        self.queued.extend(queued);
    }

    fn nav_messages(&self) -> Vec<String> {
        match &self.nav {
            Some(nav) => {
                let mut messages = vec![nav.route_message.clone()];
                if let Some(paths) = &nav.paths_message {
                    messages.push(paths.clone());
                }
                messages.push(nav.next_message.clone());
                messages
            }
            None => vec![route_message_for(&RouteUpdate::None)],
        }
    }
}

/// The page's `route` message for the drive's route: its nodes (places, forward, distance left, height 0).
fn route_update_message(id: u32, drive: &Drive) -> String {
    route_message_for(&RouteUpdate::Route { id, nodes: drive.nodes(), waypoints: Vec::new() })
}

/// The page's `routePaths` message: the ways through the route's junctions, the turns there and the shifts,
/// once the game's ways are known.
fn paths_update_message(id: u32, drive: &Drive) -> Option<String> {
    let ways = drive.ways()?;
    let paths = ways.junctions.iter().map(|junction| (junction.span, junction.path.clone())).collect();
    let maneuvers = ways.junctions.iter().filter_map(|junction| Some((junction.span, junction.maneuver?))).collect();
    Some(route_message_for(&RouteUpdate::Paths { id, paths, maneuvers, shifts: ways.shifts.clone() }))
}

/// The page's `routeNext` message: the index of the node ahead of the truck.
fn next_message(next: usize) -> String {
    route_message_for(&RouteUpdate::Next(next))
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
fn world(at: [f64; 2]) -> [f64; 2] {
    [at[0] * METRES_PER_DEGREE, -at[1] * METRES_PER_DEGREE]
}

/// The generic screen layout's id: the stock one, and the one a run asks for when it names none.
const GENERIC: &str = "generic";

/// The screen layout `id`'s number, as `screen_layout` counts the game's layouts (its index in
/// [`screen_layouts`] plus one); `None` when no layout has that id.
fn layout_number(id: &str) -> Option<u32> {
    screen_layouts().iter().position(|layout| layout.id == id).map(|index| index as u32 + 1)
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

/// The telemetry of a truck with engine and electrics on, stopped on the map's ground at `at` (x east, z
/// south, metres), its clock at `game_time` (minutes since day 0, 00:00).
fn standing(at: [f64; 2], game_time: u32) -> Telemetry {
    let (x, z) = (at[0], at[1]);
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
    fn layouts_are_numbered_as_screen_layout_counts_them() {
        // The stock layout is first (number 1); the trucks' own layouts after it, by their ids.
        assert_eq!(screen_layouts().first().map(|layout| layout.id), Some("generic"));
        assert_eq!(layout_number("generic"), Some(1));
        let scania = screen_layouts().iter().position(|layout| layout.id == "scania-2025").expect("the Smart Dash");
        assert_eq!(layout_number("scania-2025"), Some(scania as u32 + 1));
        let advanced = screen_layouts()
            .iter()
            .position(|layout| layout.id == "scania-2025-advanced")
            .expect("the Smart Dash Advanced");
        assert_eq!(layout_number("scania-2025-advanced"), Some(advanced as u32 + 1));
        assert_ne!(scania, advanced);
        assert_eq!(layout_number("no-such-screen"), None);
        assert_eq!(layout_number(""), None);
        // No run: no layout.
        assert_eq!(layout(), 0);
    }

    #[test]
    fn a_run_draws_on_the_screen_layout_it_asked_for() {
        let temp = Temp::new("layout");
        let maps = temp.0.join("maps");
        let places = [place("service", Some("Berlin"), Some("berlin"), [0.1, 0.2])];
        write_map(&maps, "europe-0000000000000005", Some(&places));

        // The Smart Dash (10.1"): the run draws on it, and says so in its state.
        request_start("europe-0000000000000005", "scania-2025");
        assert!(turn(&maps, None, true));
        let started = state();
        assert!(started.active);
        assert_eq!(started.map.as_deref(), Some("europe-0000000000000005"));
        assert_eq!(started.layout.as_deref(), Some("scania-2025"));
        assert_eq!(layout(), layout_number("scania-2025").expect("a layout number"));
        assert_eq!(started.error, None);

        // Stopped: no layout, no state's layout.
        stop();
        assert_eq!(layout(), 0);
        assert_eq!(state().layout, None);
        assert!(!state().active);

        // The Smart Dash Advanced (12.9") too.
        request_start("europe-0000000000000005", "scania-2025-advanced");
        assert!(turn(&maps, None, true));
        assert_eq!(state().layout.as_deref(), Some("scania-2025-advanced"));
        assert_eq!(layout(), layout_number("scania-2025-advanced").expect("a layout number"));
        stop();

        // No layout named (empty): the generic screen.
        request_start("europe-0000000000000005", "");
        assert!(turn(&maps, None, true));
        assert_eq!(state().layout.as_deref(), Some("generic"));
        assert_eq!(layout(), 1);
        stop();

        // An unknown layout: the start fails as an unbuilt map does, and nothing runs.
        request_start("europe-0000000000000005", "no-such-screen");
        assert!(!turn(&maps, None, true));
        let failed = state();
        assert!(!failed.active);
        assert_eq!(failed.layout, None);
        assert_eq!(layout(), 0);
        assert_eq!(failed.error.as_deref(), Some("unknown simulated screen layout: no-such-screen"));
        assert_eq!(failed.map, None);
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
        let [x, z] = world([1.0, 2.0]);
        assert!((x - 111_319.490_793_273_57).abs() < 1e-9, "{x}");
        assert!((z + 2.0 * 111_319.490_793_273_57).abs() < 1e-9, "{z}");
        let telemetry = standing(world([0.25, -0.5]), 600);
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

    fn a_drive() -> Drive {
        Drive::new(vec![10, 11, 12], vec![[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]], 19.0).expect("a drive")
    }

    fn a_junction() -> Ways {
        use westplay_mapdata::junctions::{Junction, Maneuver, Turn};
        Ways {
            junctions: vec![Junction {
                span: 0,
                path: vec![[0.0, 0.0], [50.0, -6.0], [100.0, 0.0]],
                maneuver: Some(Maneuver { turn: Turn::Left, angle: -90.0 }),
            }],
            shifts: vec![(1, 2.5)],
            forward: vec![[1.0, 0.0], [1.0, 0.0], [1.0, 0.0]],
        }
    }

    #[test]
    fn route_messages_have_the_games_shapes() {
        let mut drive = a_drive();
        let route: serde_json::Value = serde_json::from_str(&route_update_message(7, &drive)).expect("route message");
        assert_eq!(route["type"], "route");
        assert_eq!(route["id"], 7);
        let nodes = route["nodes"].as_array().expect("nodes");
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0], serde_json::json!([0.0, 0.0, 1.0, 0.0, 3800.0, 0.0]));
        assert_eq!(nodes[1][4], 1900.0);
        assert_eq!(nodes[2][4], 0.0);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&next_message(2)).expect("next message"),
            serde_json::json!({ "type": "routeNext", "next": 2 })
        );
        // No ways yet: no routePaths.
        assert!(paths_update_message(7, &drive).is_none());
        drive.set_ways(a_junction());
        let paths: serde_json::Value =
            serde_json::from_str(&paths_update_message(7, &drive).expect("paths message")).expect("paths JSON");
        assert_eq!(paths["type"], "routePaths");
        assert_eq!(paths["id"], 7);
        assert_eq!(paths["maneuvers"], serde_json::json!([[0, "left", -90.0, null]]));
        assert_eq!(paths["shifts"], serde_json::json!([[1, 2.5]]));
        assert_eq!(paths["paths"][0][0], 0);
        assert_eq!(paths["paths"][0][1].as_array().expect("the way's points").len(), 3);
        // A roundabout carries its exit; the angle is rounded as the game's routes are.
        use westplay_mapdata::junctions::{Junction, Maneuver, Turn};
        drive.set_ways(Ways {
            junctions: vec![Junction {
                span: 1,
                path: vec![[100.0, 0.0], [200.0, 0.0]],
                maneuver: Some(Maneuver { turn: Turn::Roundabout(2), angle: 45.4 }),
            }],
            shifts: Vec::new(),
            forward: vec![[1.0, 0.0], [1.0, 0.0], [1.0, 0.0]],
        });
        let paths: serde_json::Value =
            serde_json::from_str(&paths_update_message(7, &drive).expect("paths message")).expect("paths JSON");
        assert_eq!(paths["maneuvers"], serde_json::json!([[1, "roundabout", 45.0, 2]]));
    }

    #[test]
    fn following_drives_the_route_and_ending_stops_and_clears_it() {
        let mut inner = Inner { active: true, ..Default::default() };
        let id = inner.follow(vec![10, 11], vec![[0.0, 0.0], [100.0, 0.0]], 19.0, None).expect("a route number");
        assert!(id >= ROUTE_ID_BASE);
        let queued: Vec<serde_json::Value> =
            inner.queued.iter().map(|message| serde_json::from_str(message).expect("JSON")).collect();
        assert_eq!(queued.len(), 2);
        assert_eq!(queued[0]["type"], "route");
        assert_eq!(queued[1], serde_json::json!({ "type": "routeNext", "next": 1 }));
        inner.queued.clear();
        // A second on: the truck has driven east by 60 km/h's 16.67 m.
        inner.advance(Instant::now() + Duration::from_secs(1));
        let at = inner.nav.as_ref().expect("following").drive.position()[0];
        assert!((at - 16.667).abs() < 0.05, "{at}");
        assert!(inner.queued.is_empty(), "the node ahead hasn't changed");
        // Ending: no route, the truck where it stopped (heading east), the page told there's none.
        assert!(inner.clear_route());
        assert!(inner.nav.is_none());
        let pose = inner.pose;
        assert!((pose.at[0] - f64::from(at)).abs() < 0.01);
        assert!((pose.heading - 0.75).abs() < 1e-4, "{}", pose.heading);
        let last: serde_json::Value = serde_json::from_str(inner.queued.last().expect("a message")).expect("JSON");
        assert_eq!(last, serde_json::json!({ "type": "route", "id": null, "nodes": null }));
        // Nothing to tell a page that loads now: no route.
        assert_eq!(inner.nav_messages(), vec![route_message_for(&RouteUpdate::None)]);
        // Ending again does nothing.
        inner.queued.clear();
        assert!(!inner.clear_route());
        assert!(inner.queued.is_empty());
    }

    #[test]
    fn ways_and_next_changes_are_queued_for_the_route_followed() {
        let mut inner = Inner { active: true, ..Default::default() };
        let id = inner
            .follow(vec![10, 11, 12], vec![[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]], 19.0, None)
            .expect("a route number");
        inner.queued.clear();
        // Another route's ways are ignored.
        inner.ways(id.wrapping_sub(1), Ok(a_junction()));
        assert!(inner.queued.is_empty());
        // Its ways: the route again, with the ways and the next node (the page's route message resets them).
        inner.ways(id, Ok(a_junction()));
        let types: Vec<String> = inner
            .queued
            .iter()
            .map(|message| {
                serde_json::from_str::<serde_json::Value>(message).expect("JSON")["type"].as_str().unwrap().to_owned()
            })
            .collect();
        assert_eq!(types, ["route", "routePaths", "routeNext"]);
        inner.queued.clear();
        // Passing the second node (the junction's way is a little longer than the straight run): the node
        // ahead is 2.
        inner.advance(Instant::now() + Duration::from_millis(6500));
        let last: serde_json::Value = serde_json::from_str(inner.queued.last().expect("a message")).expect("JSON");
        assert_eq!(last, serde_json::json!({ "type": "routeNext", "next": 2 }));
        // The route's ways stay with it: a page that loads now gets route, ways and next.
        let messages = inner.nav_messages();
        let types: Vec<String> = messages
            .iter()
            .map(|message| {
                serde_json::from_str::<serde_json::Value>(message).expect("JSON")["type"].as_str().unwrap().to_owned()
            })
            .collect();
        assert_eq!(types, ["route", "routePaths", "routeNext"]);
    }
}

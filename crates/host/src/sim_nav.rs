//! The simulated drive (`sim.rs`): the truck drives a route WestPlay's planner offered, along the route's
//! line (between its map nodes, and the junctions' own lanes when the game's ways are known) at a steady
//! speed on the map's ground, facing the way it goes. What the page's navigation is fed from it: the
//! telemetry (place, heading, speed, distance and time left) and the route messages (`route`, `routePaths`,
//! `routeNext`) a game would send.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::maps::PlayedMap;
use westplay_mapdata::junctions::{self, Ways};

/// The speed the simulated truck drives at, on the map's ground (metres a second): 60 km/h.
pub const SPEED: f32 = 60.0 / 3.6;
/// The speed limit its navigation reports (metres a second): 80 km/h.
pub const SPEED_LIMIT: f32 = 80.0 / 3.6;

/// The route a simulated truck drives: its nodes (from the planner), the line along it, and how far along the
/// line it has driven.
pub struct Drive {
    /// The route's map node uids, in order.
    uids: Vec<u64>,
    /// The nodes' places (metres: x east, z south), as the planner gave them.
    positions: Vec<[f32; 2]>,
    /// The map's scale between towns (`map.json`'s `scale`): the game's distance = ground metres × scale.
    scale: f32,
    /// The line the truck drives: for each span from node `i` to `i + 1`, its points (at least two).
    spans: Vec<Vec<[f32; 2]>>,
    /// How far along the line each node is (ground metres); one more than `spans`.
    along: Vec<f32>,
    /// The line's whole length (ground metres).
    total: f32,
    /// How far along the line the truck has driven (ground metres).
    driven: f32,
    /// The node ahead: the first node whose distance along the line is past the truck (or the last node at
    /// the destination).
    next: usize,
    /// At the destination: stopped.
    arrived: bool,
    /// The way each node's road runs (either way along it), for the route message's `forward`.
    forward: Vec<[f32; 2]>,
    /// The game's ways through the junctions (lanes, turns, shifts, road directions), once read.
    ways: Option<Ways>,
}

impl Drive {
    /// A route along `uids` at `positions` (each map node, in order; metres on the map's ground), with the
    /// map's `scale` for the game's distances. `None` without at least two nodes (of one each).
    pub fn new(uids: Vec<u64>, positions: Vec<[f32; 2]>, scale: f32) -> Option<Self> {
        if uids.len() != positions.len() || uids.len() < 2 {
            return None;
        }
        let n = positions.len();
        let forward = (0..n)
            .map(|i| {
                let way = if i + 1 < n {
                    unit(sub(positions[i + 1], positions[i]))
                } else {
                    unit(sub(positions[i], positions[i - 1]))
                };
                if way == [0.0, 0.0] { [1.0, 0.0] } else { way }
            })
            .collect();
        let mut drive = Self {
            uids,
            positions,
            scale,
            spans: Vec::new(),
            along: Vec::new(),
            total: 0.0,
            driven: 0.0,
            next: 0,
            arrived: false,
            forward,
            ways: None,
        };
        drive.rebuild();
        drive.update();
        Some(drive)
    }

    /// The game's ways through the route's junctions: the line follows the junction lanes and the road
    /// shifts (`Ways::shifts`) from now on, and the nodes' forward directions are the game's. The truck stays
    /// at the same distance along the route.
    pub fn set_ways(&mut self, ways: Ways) {
        if ways.forward.len() == self.positions.len() {
            self.forward = ways.forward.clone();
        }
        self.ways = Some(ways);
        self.rebuild();
        self.update();
    }

    /// Moves the truck along the route by `dt` seconds at [`SPEED`]: true when the node ahead or the arrival
    /// changed (so the page's `routeNext`, or the arrival, has news).
    pub fn advance_by(&mut self, dt: f32) -> bool {
        let before = (self.next, self.arrived);
        if self.arrived || !(dt > 0.0) || !dt.is_finite() || self.total <= 0.0 {
            return false;
        }
        self.driven = (self.driven + SPEED * dt).min(self.total);
        self.update();
        (self.next, self.arrived) != before
    }

    fn rebuild(&mut self) {
        let spans = spans_of(&self.positions, self.ways.as_ref());
        let (along, total) = measure(&spans);
        self.spans = spans;
        self.along = along;
        self.total = total;
        self.driven = self.driven.clamp(0.0, self.total.max(0.0));
    }

    fn update(&mut self) {
        let n = self.uids.len();
        if self.total <= 0.0 || self.driven >= self.total {
            self.driven = self.total.max(0.0);
            self.arrived = true;
            self.next = n - 1;
            return;
        }
        self.arrived = false;
        self.next = self.along.iter().position(|&at| at > self.driven).unwrap_or(n - 1).clamp(1, n - 1);
    }

    /// The node ahead of the truck (the index of the node in the route; the last at the destination).
    pub fn next(&self) -> usize {
        self.next
    }

    /// Whether the truck has reached the destination.
    #[cfg(test)]
    pub fn arrived(&self) -> bool {
        self.arrived
    }

    /// The truck's speed now (metres a second on the map's ground): [`SPEED`], or 0 at the destination.
    pub fn speed(&self) -> f32 {
        if self.arrived { 0.0 } else { SPEED }
    }

    /// The map's scale (game distance = ground metres × scale).
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The destination's map node: the last of the route's nodes.
    pub fn end(&self) -> Option<u64> {
        self.uids.last().copied()
    }

    /// How far along the route the truck's ground is left, in the game's distance units.
    pub fn navigation_distance(&self) -> f32 {
        self.remaining() * self.scale
    }

    /// The time left to the destination (seconds, the game's: the distance left at [`SPEED`]).
    pub fn navigation_time(&self) -> f32 {
        self.navigation_distance() / SPEED
    }

    /// The ground left to the destination (metres along the route's line).
    pub fn remaining(&self) -> f32 {
        (self.total - self.driven).max(0.0)
    }

    /// The truck's place on the map's ground (x east, z south, metres).
    pub fn position(&self) -> [f32; 2] {
        self.locate().0
    }

    /// The truck's heading as the game has it (turns: 0 north, counter-clockwise, 0.25 west, 0.5 south, 0.75
    /// east): from the way it faces, x = -sin(2πh), z = -cos(2πh).
    pub fn heading(&self) -> f32 {
        heading(self.locate().1)
    }

    /// The route's map nodes as the page's `route` message has them (`route::RouteNode`): each node's place,
    /// the way its road runs (`forward`), and its distance left to the destination in the game's units.
    pub fn nodes(&self) -> Vec<crate::route::RouteNode> {
        (0..self.uids.len())
            .map(|i| crate::route::RouteNode {
                position: self.positions[i],
                height: 0.0,
                forward: self.forward.get(i).copied().unwrap_or([1.0, 0.0]),
                uid: self.uids[i],
                distance_left: (self.total - self.along[i]).max(0.0) * self.scale,
            })
            .collect()
    }

    /// The game's ways through the junctions, once known.
    pub fn ways(&self) -> Option<&Ways> {
        self.ways.as_ref()
    }

    /// The route's map nodes as the game's files have them (uid and place), for the junction lanes.
    pub fn route_nodes(&self) -> Vec<junctions::RouteNode> {
        (0..self.uids.len()).map(|i| junctions::RouteNode { uid: self.uids[i], position: self.positions[i] }).collect()
    }

    /// The span of the next junction on the route: the first of the game's ways through the junctions that
    /// starts at the node ahead or after (the junction at the node ahead less one is the one being crossed),
    /// whether the route turns there or goes straight through. `None` without the ways, no junction ahead, or
    /// at the destination (there are no lanes to show then).
    pub fn next_junction(&self) -> Option<usize> {
        if self.arrived {
            return None;
        }
        let ways = self.ways.as_ref()?;
        ways.junctions.iter().filter(|junction| junction.span >= self.next).map(|junction| junction.span).min()
    }

    /// Where the truck is on the line, and the way it faces there.
    fn locate(&self) -> ([f32; 2], [f32; 2]) {
        if self.spans.is_empty() {
            return (self.positions.first().copied().unwrap_or_default(), [0.0, -1.0]);
        }
        let driven = self.driven.clamp(0.0, self.total.max(0.0));
        let index = self.along.partition_point(|&at| at <= driven).saturating_sub(1).min(self.spans.len() - 1);
        let span = &self.spans[index];
        let mut left = driven - self.along[index];
        let mut direction = [0.0, -1.0];
        for pair in span.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let delta = sub(b, a);
            let length = delta[0].hypot(delta[1]);
            if length <= 1e-6 {
                continue;
            }
            direction = unit(delta);
            if left <= length {
                let t = (left / length).clamp(0.0, 1.0);
                return ([a[0] + delta[0] * t, a[1] + delta[1] * t], direction);
            }
            left -= length;
        }
        (span.last().copied().unwrap_or(self.positions[index]), direction)
    }
}

/// The game's heading (turns: 0 north, counter-clockwise, 0.25 west, 0.5 south, 0.75 east) of a way on the
/// ground (x east, z south): x = -sin(2πh), z = -cos(2πh).
pub fn heading(direction: [f32; 2]) -> f32 {
    let h = (-f64::from(direction[0])).atan2(-f64::from(direction[1])) / std::f64::consts::TAU;
    h.rem_euclid(1.0) as f32
}

/// The route's line: for each span from node `i` to `i + 1`, the junction's own lanes where the game's ways
/// have them, else the straight run between the nodes where the route runs on the roads (their `shifts`,
/// metres to the right of the way).
fn spans_of(positions: &[[f32; 2]], ways: Option<&Ways>) -> Vec<Vec<[f32; 2]>> {
    let n = positions.len();
    let mut spans: Vec<Vec<[f32; 2]>> = (1..n).map(|i| vec![positions[i - 1], positions[i]]).collect();
    let Some(ways) = ways else { return spans };
    // Where the route runs at each node: to the right of the way it goes there, by its shift.
    let shift = |i: usize| ways.shifts.iter().find(|&&(at, _)| at == i).map_or(0.0, |&(_, shift)| shift);
    let line: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            let before = (i > 0).then(|| unit(sub(positions[i], positions[i - 1])));
            let after = (i + 1 < n).then(|| unit(sub(positions[i + 1], positions[i])));
            let way = match (before, after) {
                (Some(before), Some(after)) => unit(add(before, after)),
                (Some(way), None) | (None, Some(way)) => way,
                (None, None) => [0.0, 0.0],
            };
            let s = shift(i);
            [positions[i][0] - way[1] * s, positions[i][1] + way[0] * s]
        })
        .collect();
    for (i, span) in spans.iter_mut().enumerate() {
        *span = vec![line[i], line[i + 1]];
    }
    for junction in &ways.junctions {
        if junction.span < spans.len() && junction.path.len() >= 2 {
            spans[junction.span] = junction.path.clone();
        }
    }
    spans
}

/// The length along each span's points, and to each node (ground metres).
fn measure(spans: &[Vec<[f32; 2]>]) -> (Vec<f32>, f32) {
    let mut along = Vec::with_capacity(spans.len() + 1);
    along.push(0.0);
    let mut total = 0.0;
    for span in spans {
        for pair in span.windows(2) {
            let delta = sub(pair[1], pair[0]);
            total += delta[0].hypot(delta[1]);
        }
        along.push(total);
    }
    (along, total)
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn unit(v: [f32; 2]) -> [f32; 2] {
    let length = v[0].hypot(v[1]);
    if length <= 1e-6 { [0.0, 0.0] } else { [v[0] / length, v[1] / length] }
}

/// The ways through a simulated route's junctions, and the lanes entering a route's next junction (`route.rs`'s
/// `RouteWays` reads the game's files: they take a moment to open, and are kept open between routes of one map).
/// Only the newest request of each kind is carried out (the page may follow another route, or pass the junction,
/// before this one is read).
pub struct WaysWatch {
    asks: Sender<Ask>,
    answers: Receiver<WaysDone>,
    lanes: Receiver<LanesDone>,
}

enum Ask {
    Ways { id: u32, nodes: Vec<junctions::RouteNode>, played: PlayedMap, games: Vec<PathBuf> },
    Lanes { id: u32, span: usize, nodes: Vec<junctions::RouteNode>, played: PlayedMap, games: Vec<PathBuf> },
}

/// The ways of route `id`, or why they couldn't be read.
pub struct WaysDone {
    pub id: u32,
    pub ways: Result<Ways, String>,
}

/// The lanes entering the junction at `span` of route `id` (left to right from the driver's view), or `None`
/// when there are none to show.
pub struct LanesDone {
    pub id: u32,
    pub span: usize,
    pub lanes: Option<Vec<junctions::ApproachLane>>,
}

impl WaysWatch {
    pub fn start() -> Self {
        let (asks, asked) = mpsc::channel::<Ask>();
        let (done, answers) = mpsc::channel::<WaysDone>();
        let (lane_done, lanes) = mpsc::channel::<LanesDone>();
        let _ = std::thread::Builder::new().name("westplay-sim-ways".into()).spawn(move || {
            let mut reader = crate::route::RouteWays::new();
            let (mut next_ways, mut next_lanes): (Option<Ask>, Option<Ask>) = (None, None);
            loop {
                if next_ways.is_none() && next_lanes.is_none() {
                    match asked.recv() {
                        Ok(ask) => {
                            if matches!(&ask, Ask::Ways { .. }) {
                                next_ways = Some(ask);
                            } else {
                                next_lanes = Some(ask);
                            }
                        }
                        Err(_) => return,
                    }
                }
                for ask in asked.try_iter() {
                    if matches!(&ask, Ask::Ways { .. }) {
                        next_ways = Some(ask);
                    } else {
                        next_lanes = Some(ask);
                    }
                }
                if let Some(ask) = next_ways.take()
                    && let Ask::Ways { id, nodes, played, games } = ask
                {
                    let ways = reader.ways(&nodes, &played, &games);
                    if done.send(WaysDone { id, ways }).is_err() {
                        return;
                    }
                }
                if let Some(ask) = next_lanes.take()
                    && let Ask::Lanes { id, span, nodes, played, games } = ask
                {
                    let lanes = reader.approach_lanes(&nodes, span, &played, &games);
                    if lane_done.send(LanesDone { id, span, lanes }).is_err() {
                        return;
                    }
                }
            }
        });
        Self { asks, answers, lanes }
    }

    /// Asks for the ways of route `id` (its map nodes, in order): the answer comes from [`Self::answer`].
    pub fn ask(&self, id: u32, nodes: Vec<junctions::RouteNode>, played: PlayedMap, games: Vec<PathBuf>) {
        let _ = self.asks.send(Ask::Ways { id, nodes, played, games });
    }

    /// Asks for the lanes entering the junction at `span` of route `id` (its map nodes, in order): the answer
    /// comes from [`Self::lanes_answer`].
    pub fn ask_lanes(
        &self,
        id: u32,
        span: usize,
        nodes: Vec<junctions::RouteNode>,
        played: PlayedMap,
        games: Vec<PathBuf>,
    ) {
        let _ = self.asks.send(Ask::Lanes { id, span, nodes, played, games });
    }

    /// The latest ways read since last asked, if any.
    pub fn answer(&self) -> Option<WaysDone> {
        self.answers.try_iter().last()
    }

    /// The latest lanes read since last asked, if any.
    pub fn lanes_answer(&self) -> Option<LanesDone> {
        self.lanes.try_iter().last()
    }
}

/// A `Left` maneuver at node 0, for tests.
#[cfg(test)]
fn left_at_zero() -> westplay_mapdata::junctions::Junction {
    use westplay_mapdata::junctions::{Junction, Maneuver};
    Junction {
        span: 0,
        path: vec![[0.0, 0.0], [50.0, -10.0], [100.0, 0.0]],
        maneuver: Some(Maneuver { turn: junctions::Turn::Left, angle: -90.0 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_at_a_steady_speed_along_the_route() {
        let uids = vec![10, 11, 12];
        let positions = vec![[0.0, 0.0], [100.0, 0.0], [200.0, 0.0]];
        let mut drive = Drive::new(uids, positions, 19.0).expect("a drive");
        assert_eq!(drive.next(), 1);
        assert_eq!(drive.speed(), SPEED);
        assert!((drive.navigation_distance() - 3800.0).abs() < 1e-3, "{}", drive.navigation_distance());
        assert!((drive.position()[0]).abs() < 1e-4);
        // East: heading 0.75 turns (0 north, counter-clockwise).
        assert!((drive.heading() - 0.75).abs() < 1e-5, "{}", drive.heading());
        // A second and a half at 60 km/h: 25 m along.
        assert!(!drive.advance_by(1.5));
        assert!((drive.position()[0] - 25.0).abs() < 1e-3, "{}", drive.position()[0]);
        assert!((drive.remaining() - 175.0).abs() < 1e-3);
        assert!((drive.navigation_distance() - 3325.0).abs() < 1e-3);
        assert!((drive.navigation_time() - 3325.0 / SPEED).abs() < 1e-3);
        assert_eq!(drive.next(), 1);
        // Reaching the second node: the node ahead is 12 now.
        assert!(drive.advance_by(4.5));
        assert_eq!(drive.next(), 2);
        assert_eq!(drive.speed(), SPEED);
        assert!((drive.position()[0] - 100.0).abs() < 1e-2, "{}", drive.position()[0]);
        // To the destination: stopped, distance 0, the last node ahead, the route kept.
        assert!(drive.advance_by(6.0));
        assert!(drive.arrived());
        assert_eq!(drive.next(), 2);
        assert_eq!(drive.speed(), 0.0);
        assert_eq!(drive.navigation_distance(), 0.0);
        assert_eq!(drive.navigation_time(), 0.0);
        assert!((drive.position()[0] - 200.0).abs() < 1e-3);
        assert!(!drive.advance_by(5.0));
        // Each node's distance left, in game units.
        let left: Vec<f32> = drive.nodes().iter().map(|node| node.distance_left).collect();
        assert_eq!(left, vec![3800.0, 1900.0, 0.0]);
    }

    #[test]
    fn headings_follow_the_games_turns() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5 || ((a - b) - 1.0).abs() < 1e-5;
        assert!(near(heading([0.0, -1.0]), 0.0), "north");
        assert!(near(heading([-1.0, 0.0]), 0.25), "west");
        assert!(near(heading([0.0, 1.0]), 0.5), "south");
        assert!(near(heading([1.0, 0.0]), 0.75), "east");
        // Not axis-aligned: north-east is 0.875 turns.
        assert!(near(heading([0.7071, -0.7071]), 0.875));
    }

    #[test]
    fn the_junctions_lanes_are_the_line_once_known() {
        let uids = vec![10, 11];
        let mut drive = Drive::new(uids, vec![[0.0, 0.0], [100.0, 0.0]], 19.0).expect("a drive");
        assert_eq!(drive.remaining(), 100.0);
        // The way through the junction is longer than the straight run (bends 10 m off the line), and its
        // turn is known.
        drive.set_ways(Ways {
            junctions: vec![left_at_zero()],
            shifts: Vec::new(),
            forward: vec![[1.0, 0.0], [1.0, 0.0]],
        });
        let expected = 2.0 * (50.0f32.hypot(10.0));
        assert!((drive.remaining() - expected).abs() < 0.05, "{}", drive.remaining());
        assert!(drive.ways().is_some());
        // Driving 4 s: along the junction's lanes, off the straight line (z negative).
        drive.advance_by(4.0);
        let at = drive.position();
        assert!(at[1] < -1.0, "{}", at[1]);
        assert!(at[0] > 0.0 && at[0] < 100.0, "{}", at[0]);
    }

    #[test]
    fn shifts_move_the_truck_to_the_side_of_the_road_it_drives_on() {
        let uids = vec![10, 11];
        // Eastbound, the right-hand side is south (+z): a 5 m shift.
        let drive = Drive::new(uids, vec![[0.0, 0.0], [100.0, 0.0]], 19.0).expect("a drive");
        let mut shifted = Drive::new(vec![10, 11], vec![[0.0, 0.0], [100.0, 0.0]], 19.0).expect("a drive");
        shifted.set_ways(Ways {
            junctions: Vec::new(),
            shifts: vec![(0, 5.0), (1, 5.0)],
            forward: vec![[1.0, 0.0], [1.0, 0.0]],
        });
        assert_eq!(drive.position(), [0.0, 0.0]);
        let at = shifted.position();
        assert!((at[1] - 5.0).abs() < 1e-3, "{}", at[1]);
    }

    #[test]
    fn follows_the_road_shifts_when_the_ways_are_known() {
        // The route message's nodes stay where the map's nodes are (the page applies the shifts itself).
        let mut drive = Drive::new(vec![10, 11], vec![[0.0, 0.0], [100.0, 0.0]], 19.0).expect("a drive");
        let ways =
            Ways { junctions: Vec::new(), shifts: vec![(0, 5.0), (1, 5.0)], forward: vec![[1.0, 0.0], [1.0, 0.0]] };
        drive.set_ways(ways);
        let nodes = drive.nodes();
        assert_eq!(nodes[0].position, [0.0, 0.0]);
        assert_eq!(nodes[1].position, [100.0, 0.0]);
        assert_eq!(nodes[0].distance_left, 1900.0);
        drive.advance_by(2.0);
        assert!((drive.position()[1] - 5.0).abs() < 1e-3, "{}", drive.position()[1]);
    }

    #[test]
    fn the_next_junction_is_the_first_one_ahead_turn_or_not() {
        // Nodes 10..13: a turn at span 0, a straight-through junction (no maneuver) at 1, a turn at 2.
        let mut drive =
            Drive::new(vec![10, 11, 12, 13], vec![[0.0, 0.0], [100.0, 0.0], [200.0, 0.0], [300.0, 0.0]], 19.0)
                .expect("a drive");
        // Without the game's ways there is nothing to read the lanes from.
        assert_eq!(drive.next_junction(), None);
        let straight =
            junctions::Junction { span: 1, path: vec![[100.0, 0.0], [150.0, 0.0], [200.0, 0.0]], maneuver: None };
        let mut turn = left_at_zero();
        turn.span = 2;
        drive.set_ways(Ways {
            junctions: vec![left_at_zero(), straight, turn],
            shifts: Vec::new(),
            forward: vec![[1.0, 0.0]; 4],
        });
        // At the start (node 1 ahead): the junction at span 0 starts at the route's first node the truck stands
        // at; the next ahead is the straight-through one at 1 (it has no turn, and it counts).
        assert_eq!(drive.next(), 1);
        assert_eq!(drive.next_junction(), Some(1));
        // The nodes for the lanes: uid and place, in route order.
        let nodes = drive.route_nodes();
        assert_eq!(nodes.len(), 4);
        assert_eq!((nodes[1].uid, nodes[1].position), (11, [100.0, 0.0]));
        // 7 s on (node 2 ahead): junction 1 is the one being crossed (span = next - 1), the next is 2.
        drive.advance_by(7.0);
        assert_eq!(drive.next(), 2);
        assert_eq!(drive.next_junction(), Some(2));
        // 7 s more (node 3 ahead): junction 2 is being crossed, none is ahead.
        drive.advance_by(7.0);
        assert_eq!(drive.next(), 3);
        assert_eq!(drive.next_junction(), None);
    }
}

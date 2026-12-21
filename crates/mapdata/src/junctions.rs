//! The ways a GPS route takes through junctions. The game's route is a chain of map nodes; between two
//! that are ends of the same prefab (a junction, a roundabout, a lane-closing stretch), the way is the
//! prefab's own lanes (its navigation curves, [`Prefab::path`]): round a roundabout the way traffic goes,
//! through a junction along its turning lane. Only the sectors the route crosses are read, so a new route
//! is resolved in a moment.
//!
//! Each junction where the route has a choice also gets its turn ([`Maneuver`]), in the terms the game's
//! own voice navigation uses: turn, keep or exit left or right, U-turn, a roundabout's exit.
//!
//! The game's route runs on its roads' lines, which on a road drawn as two carriageways (a motorway) is its
//! central reservation: each node gets how far to move it across, onto the side it drives ([`on_the_road`]),
//! and the ways through junctions end there.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use crate::files::{FileError, GameFiles};
use crate::geometry::{self, Point, PrefabPlacement, distance};
use crate::lanes::{self, Carriageways};
use crate::prefab::Prefab;
use crate::sector::ItemData;
use crate::surface::{
    self,
    roads::{self, Looks, Section},
};
use crate::world::{self, Definitions, MapError, Prefabs};

/// A map node of a route: its uid and where it is.
#[derive(Clone, Copy, Debug)]
pub struct RouteNode {
    pub uid: u64,
    pub position: Point,
}

/// A way the route turns at a junction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    SlightLeft,
    Left,
    SharpLeft,
    SlightRight,
    Right,
    SharpRight,
    UTurn,
    /// Where the road forks: the side of it to keep to.
    KeepLeft,
    KeepRight,
    /// Off a bigger road, onto a lesser one leaving it (a motorway's exit).
    ExitLeft,
    ExitRight,
    /// Round a roundabout, out at its `n`th exit (counted from the way in, the way traffic goes).
    Roundabout(u8),
}

impl Turn {
    /// Its name, as the page knows it (`"keep-left"`, `"roundabout"`…).
    pub fn name(self) -> &'static str {
        match self {
            Self::SlightLeft => "slight-left",
            Self::Left => "left",
            Self::SharpLeft => "sharp-left",
            Self::SlightRight => "slight-right",
            Self::Right => "right",
            Self::SharpRight => "sharp-right",
            Self::UTurn => "u-turn",
            Self::KeepLeft => "keep-left",
            Self::KeepRight => "keep-right",
            Self::ExitLeft => "exit-left",
            Self::ExitRight => "exit-right",
            Self::Roundabout(_) => "roundabout",
        }
    }
}

/// The route's turn at a junction: which, and how far it turns (degrees from the way in to the way out,
/// right positive: for drawing a roundabout's exit where it is).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Maneuver {
    pub turn: Turn,
    pub angle: f32,
}

/// Where an entry lane at a junction can go, as a driver sees it: straight on, or to the left or right of
/// the way in (slight turns and lanes kept to on one side included); a branch leaving the main line
/// (`DivergeLeft`/`DivergeRight`), a ramp joining another road (`MergeLeft`/`MergeRight`), or back the way
/// it came (`UTurn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaneDir {
    Straight,
    Left,
    Right,
    /// A branch splitting off the main line (an exit ramp), to the left of it.
    DivergeLeft,
    DivergeRight,
    /// A ramp merging into another road from the left/right.
    MergeLeft,
    MergeRight,
    UTurn,
}

impl LaneDir {
    /// Its name, as the page knows it (`"straight"`, `"diverge-right"`, `"merge-left"`…).
    pub fn name(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::Left => "left",
            Self::Right => "right",
            Self::DivergeLeft => "diverge-left",
            Self::DivergeRight => "diverge-right",
            Self::MergeLeft => "merge-left",
            Self::MergeRight => "merge-right",
            Self::UTurn => "u-turn",
        }
    }

    /// A fixed order for a lane's directions (the page makes nothing of it).
    fn rank(self) -> u8 {
        match self {
            Self::Straight => 0,
            Self::Left => 1,
            Self::Right => 2,
            Self::DivergeLeft => 3,
            Self::DivergeRight => 4,
            Self::MergeLeft => 5,
            Self::MergeRight => 6,
            Self::UTurn => 7,
        }
    }
}

/// A lane entering a junction at its entry node: where it is, the way it enters, and what it can do.
#[derive(Clone, Debug, PartialEq)]
pub struct ApproachLane {
    /// The directions this lane can go to, as the app's lane bar draws them (all of them, whether a truck may
    /// take them): a roundabout's lanes get the exits assigned to them (an exit to the lane that can reach
    /// it and is the outermost; the outer lane takes the first exits); a ramp merging into another road gets
    /// `MergeLeft`/`MergeRight`; a branch leaving the main line gets `DivergeLeft`/`DivergeRight`; the rest
    /// by the way out's angle from the way in.
    pub dirs: Vec<LaneDir>,
    /// A truck may drive this lane to the route's exit node (`nodes[span + 1]`).
    pub usable: bool,
    /// The lane the route through the prefab uses.
    pub chosen: bool,
    /// Trucks may drive this lane (any of its curves is a truck's; [`Prefab::lanes`]).
    pub trucks: bool,
    /// The lane's middle at the entry node, world metres (x east, z south).
    pub at: Point,
    /// The unit direction entering the prefab, world (x east, z south).
    pub dir: Point,
}

/// The way the route takes through one junction: from the node at index `span` of the route to the next,
/// its points (metres, x z, starting and ending right on the two nodes), and its turn there if it has a
/// choice.
#[derive(Clone, Debug, PartialEq)]
pub struct Junction {
    pub span: usize,
    pub path: Vec<Point>,
    pub maneuver: Option<Maneuver>,
}

/// What the route takes from the game's files: the way through each junction it crosses, and where it runs
/// across its roads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ways {
    pub junctions: Vec<Junction>,
    /// For each node of the route on a road (its index), how far to the right of the way the route goes the
    /// route runs there, metres (only those off the road's line).
    pub shifts: Vec<(usize, f32)>,
    /// The way of each node's roads, either way along them: what a route planned here has no word of, and the game's
    /// route has.
    pub forward: Vec<Point>,
}

/// The game's files (with the map mods the player plays), the map they're read for, and the definitions the
/// junctions need, read once.
pub struct Junctions {
    files: GameFiles,
    map: String,
    definitions: Definitions,
    looks: Looks,
}

impl Junctions {
    /// Opens the game installed in `dir` (the folder with `base.scs`), for its base map `map` (`europe`, `usa`).
    pub fn open(dir: &Path, map: &str) -> Result<Self, FileError> {
        Self::new(GameFiles::open(dir)?, map)
    }

    /// The map `map` (`europe`, or a standalone map mod's) as `files` have it: the game with the map mods the
    /// player plays mounted over it, as the map the cab shows was built from, so their junctions are found.
    pub fn new(files: GameFiles, map: &str) -> Result<Self, FileError> {
        let definitions = world::load_definitions(&files)?;
        let looks = surface::road_looks(&files);
        Ok(Self { files, map: map.to_owned(), definitions, looks })
    }

    /// The way through each prefab the route `nodes` crosses (each pair of consecutive nodes that are ends
    /// of one prefab), and its turn there; and where the route runs across its roads.
    pub fn junctions(&self, nodes: &[RouteNode]) -> Result<Ways, MapError> {
        let map = world::load_sectors(&self.files, &self.map, &sectors_around(nodes))?;
        let prefabs_at = prefabs_by_node(&map);
        let mut prefabs = Prefabs::new(&self.files, &self.definitions);
        let shifted = shifted_nodes(&map, &self.definitions, &self.looks, &mut prefabs, &prefabs_at, nodes);
        let mut junctions = Vec::new();
        // The junctions whose way is its lanes, never the road's line, and where along the way (a share of its length,
        // first and last) the line is exactly on them: where it passes a barrier (a toll booth, a border gate: the one it
        // drives through), there; where trucks are kept to lanes of their own with no barrier on them, the middle.
        let mut on_lanes: HashMap<usize, [f32; 2]> = HashMap::new();
        for span in 0..nodes.len().saturating_sub(1) {
            let Some((a, b, prefab, placement)) = placed_prefab(&map, &mut prefabs, &prefabs_at, nodes, span, true)
            else {
                continue;
            };
            let Some(path) = prefab.path(a, b) else { continue };
            let placed: Vec<Point> = path.iter().map(|&p| placement.place(p)).collect();
            let barriers = prefab
                .lanes(a, b)
                .and_then(|(chain, _)| barriers_along(prefab, &chain, &path, &self.definitions.barriers));
            if let Some(along) = barriers {
                on_lanes.insert(span, along);
            } else if prefab.trucks_kept_apart(a, b) {
                on_lanes.insert(span, [0.5, 0.5]);
            }
            junctions.push(Junction { span, path: placed, maneuver: maneuver(prefab, a, b) });
        }
        // Each way through a junction ends where the route runs on the roads there; between two junctions,
        // on the way in's end (the lanes of the one meet the other's).
        let ends: HashMap<usize, Point> =
            junctions.iter().map(|junction| (junction.span + 1, junction.path[junction.path.len() - 1])).collect();
        let starts: HashMap<usize, Point> =
            junctions.iter().map(|junction| (junction.span, junction.path[0])).collect();
        let at = |node: usize| {
            shifted[node]
                .map(|(point, _, _)| point)
                .or_else(|| ends.get(&node).copied())
                .or_else(|| starts.get(&node).copied())
                .unwrap_or(nodes[node].position)
        };
        for junction in &mut junctions {
            let (start, end) = (shifted[junction.span], shifted[junction.span + 1]);
            // Through a toll plaza or a border, turning or not: on its lanes at the booth or gate it drives through
            // (owner 2026-11-11: the game's route went to a gate on the right, ours straight through between the booths,
            // at Edirne, then south of Innsbruck, where no booth is the trucks' own: the barrier on the way tells it).
            if let Some(&along) = on_lanes.get(&junction.span) {
                junction.path = onto_ends_from_lanes(&junction.path, at(junction.span), at(junction.span + 1), along);
                continue;
            }
            junction.path = match (junction.maneuver, start, end) {
                // Straight on (no turn to make: on along a motorway past its exit, through a lane closing),
                // between roads: on along them, as the road would run, not along whichever lane the
                // junction's way takes (a lane leaning towards the exit and back).
                (None, Some((from, _, leaving)), Some((to, _, arriving))) => hermite(from, leaving, to, arriving),
                _ => onto_ends(&junction.path, at(junction.span), at(junction.span + 1)),
            };
        }
        let shifts = shifted
            .iter()
            .enumerate()
            .filter_map(|(node, shifted)| {
                shifted.filter(|&(_, shift, _)| shift != 0.0).map(|(_, shift, _)| (node, shift))
            })
            .collect();
        let forward =
            nodes.iter().map(|node| map.nodes.get(&node.uid).map_or([1.0, 0.0], geometry::node_forward)).collect();
        Ok(Ways { junctions, shifts, forward })
    }

    /// The lanes entering the prefab the route's `span` crosses (`nodes[span]` into it, [`Ways::junctions`]),
    /// from the driver's left to right; [`ApproachLane`] says where each can go and which ones the route
    /// takes. `None` where the span has no prefab here, or no entry lanes are plausible ([`lanes::lanes_at`]).
    pub fn approach_lanes(&self, nodes: &[RouteNode], span: usize) -> Option<Vec<ApproachLane>> {
        if span.checked_add(1)? >= nodes.len() {
            return None;
        }
        let map = world::load_sectors(&self.files, &self.map, &sectors_around(nodes)).ok()?;
        let prefabs_at = prefabs_by_node(&map);
        let mut prefabs = Prefabs::new(&self.files, &self.definitions);
        let (from, to, prefab, placement) = placed_prefab(&map, &mut prefabs, &prefabs_at, nodes, span, false)?;
        prefab_approach_lanes(prefab, from, to, &placement)
    }
}

/// Every sector a node is in, and those around it (a prefab and its nodes may lie in different ones).
fn sectors_around(nodes: &[RouteNode]) -> BTreeSet<(i32, i32)> {
    nodes
        .iter()
        .flat_map(|node| {
            let (x, z) = world::sector_of(node.position);
            (x - 1..=x + 1).flat_map(move |x| (z - 1..=z + 1).map(move |z| (x, z)))
        })
        .collect()
}

/// Each prefab item's world nodes, by uid, and which item each is.
fn prefabs_by_node(map: &world::Map) -> HashMap<u64, Vec<usize>> {
    let mut prefabs_at: HashMap<u64, Vec<usize>> = HashMap::new();
    for (index, item) in map.items.iter().enumerate() {
        if let ItemData::Prefab { nodes, .. } = &item.data {
            for &uid in nodes {
                prefabs_at.entry(uid).or_default().push(index);
            }
        }
    }
    prefabs_at
}

/// The prefab the route's span enters at `nodes[span]` and leaves at `nodes[span + 1]`, placed on the map:
/// the two of its own nodes, the prefab, and its placement. With `needs_path`, only a prefab with a truck way
/// between them (as [`Junctions::junctions`] takes).
fn placed_prefab<'a>(
    map: &world::Map,
    prefabs: &'a mut Prefabs<'_>,
    prefabs_at: &HashMap<u64, Vec<usize>>,
    nodes: &[RouteNode],
    span: usize,
    needs_path: bool,
) -> Option<(usize, usize, &'a Prefab, PrefabPlacement)> {
    let (from, to) = (nodes.get(span)?.uid, nodes.get(span + 1)?.uid);
    // The candidate is chosen while the prefabs are borrowed only for its checks; the returned one borrow is
    // taken once after the loop.
    let mut candidate = None;
    for &index in prefabs_at.get(&from)? {
        let ItemData::Prefab { model, nodes: ends, origin, .. } = &map.items.get(index)?.data else { continue };
        let (Some(a), Some(b)) = (ends.iter().position(|&uid| uid == from), ends.iter().position(|&uid| uid == to))
        else {
            continue;
        };
        let Some(first) = ends.first().and_then(|uid| map.nodes.get(uid)) else { continue };
        let Some(prefab) = prefabs.get(*model) else { continue };
        let count = prefab.nodes.len();
        let Some(origin_node) = prefab.nodes.get(*origin as usize) else { continue };
        let own = |world: usize| geometry::prefab_own_node(world, *origin as usize, count);
        let (a, b) = (own(a), own(b));
        if needs_path && prefab.path(a, b).is_none() {
            continue;
        }
        candidate = Some((*model, a, b, PrefabPlacement::new(origin_node, first)));
        break;
    }
    let (model, a, b, placement) = candidate?;
    let prefab = prefabs.get(model)?;
    Some((a, b, prefab, placement))
}

/// An exit this far off straight (degrees) is a "forward" one: the main line (`through`) may be it, and a
/// ramp merging into it is forward too.
const FORWARD: f32 = 60.0;
/// How far a branch's exit may lie from the main line's way out to be a divergence from it rather than a turn.
const DIVERGE: f32 = 50.0;
/// A branch whose way out is this close to the main line's is straight (two exits of the same way, like a
/// divided road's carriageways) rather than a divergence.
const SAME_WAY: f32 = 5.0;
/// In a merge prefab, the ramp's way out is this much further off than the main line's.
const MERGE_STEEPER: f32 = 10.0;

/// One entry lane at a prefab node, in the prefab's own space: the curves starting at its place, where that
/// is, the way in, whether trucks may drive it, the prefab nodes a way out is reached at, and how far right
/// of the node's way in it lies.
struct ApproachGroup {
    curves: Vec<usize>,
    start: Point,
    dir: Point,
    trucks: bool,
    exits: Vec<usize>,
    offset: f32,
}

/// The entry lanes at `prefab`'s own node `node`, curves starting at one place being one lane; empty where
/// the node has no entry curves or its lanes aren't plausible (`lanes::lanes_at`).
fn approach_groups(prefab: &Prefab, node: usize) -> Vec<ApproachGroup> {
    let Some(entry) = prefab.nodes.get(node) else { return Vec::new() };
    if lanes::lanes_at(prefab, node).is_empty() {
        return Vec::new();
    }
    let way_in = unit(entry.direction).unwrap_or([0.0, -1.0]);
    // Curves starting at one place are one lane, parting there.
    let mut curves: Vec<Vec<usize>> = Vec::new();
    for &curve in &entry.curves_in {
        let Some(at) = prefab.curves.get(curve) else { continue };
        let same = curves.iter_mut().find(|lane| {
            prefab
                .curves
                .get(lane[0])
                .is_some_and(|first| (first.start[0] - at.start[0]).hypot(first.start[1] - at.start[1]) < SAME_LANE)
        });
        match same {
            Some(lane) => lane.push(curve),
            None => curves.push(vec![curve]),
        }
    }
    curves
        .into_iter()
        .filter_map(|curves| {
            let first = prefab.curves.get(curves[0])?;
            let reachable = lanes::reachable(prefab, &curves);
            let exits = (0..prefab.nodes.len())
                .filter(|&end| prefab.nodes[end].curves_out.iter().any(|curve| reachable.contains(curve)))
                .collect();
            let trucks = curves.iter().any(|&curve| prefab.curves.get(curve).is_some_and(|curve| curve.trucks));
            Some(ApproachGroup {
                start: first.start,
                dir: unit(first.start_direction).unwrap_or(way_in),
                offset: lanes::right_of(
                    way_in,
                    [first.start[0] - entry.position[0], first.start[1] - entry.position[1]],
                ),
                trucks,
                exits,
                curves,
            })
        })
        .collect()
}

/// The way out at prefab node `end`: back against the node's direction, which points into the prefab.
fn exit_dir(prefab: &Prefab, end: usize) -> Option<Point> {
    let node = prefab.nodes.get(end)?;
    unit([-node.direction[0], -node.direction[1]])
}

/// A way by the angle from the way in: straight on, left or right, or a U-turn past `SHARP`.
fn absolute_dir(way_in: Point, way_out: Point) -> LaneDir {
    let angle = signed_angle(way_in, way_out);
    if angle.abs() < STRAIGHT {
        LaneDir::Straight
    } else if angle.abs() >= SHARP {
        LaneDir::UTurn
    } else if angle > 0.0 {
        LaneDir::Right
    } else {
        LaneDir::Left
    }
}

/// A merging ramp's way: nearly straight on stays straight; otherwise it joins to the left or the right.
fn merge_dir(way_in: Point, way_out: Point) -> LaneDir {
    let angle = signed_angle(way_in, way_out);
    if angle.abs() < STRAIGHT {
        LaneDir::Straight
    } else if angle.abs() >= SHARP {
        LaneDir::UTurn
    } else if angle > 0.0 {
        LaneDir::MergeRight
    } else {
        LaneDir::MergeLeft
    }
}

/// The forward exit the most of `prefab`'s entry lanes at `node` reach: the main line. Among exits reached
/// by as many lanes, the one with more lanes at its node, then the straightest; `None` without a forward
/// one (no `through`: exits are then classified by their absolute angle).
fn through_exit(prefab: &Prefab, node: usize, groups: &[ApproachGroup]) -> Option<usize> {
    let way_in = unit(prefab.nodes.get(node)?.direction)?;
    let mut best: Option<(usize, usize, usize, f32)> = None;
    for end in 0..prefab.nodes.len() {
        if end == node {
            continue;
        }
        let reaching = groups.iter().filter(|group| group.exits.contains(&end)).count();
        if reaching == 0 {
            continue;
        }
        let Some(way_out) = exit_dir(prefab, end) else { continue };
        let angle = signed_angle(way_in, way_out).abs();
        if angle >= FORWARD {
            continue;
        }
        let node_lanes = prefab.nodes[end].lanes as usize;
        let better = match best {
            None => true,
            Some((_, reached, lanes, straight)) => {
                (reaching, node_lanes) > (reached, lanes)
                    || ((reaching, node_lanes) == (reached, lanes) && angle < straight)
            }
        };
        if better {
            best = Some((end, reaching, node_lanes, angle));
        }
    }
    best.map(|(end, ..)| end)
}

/// Whether the entry at `node` is a ramp merging into the main line: a forward exit it reaches at a
/// sideways angle (not straight on) is also reached by another entry node with more entry lanes, or as
/// many but heading straighter into that exit. A minor road crossing a bigger one straight on is not a
/// merge, nor is a side road turning across it.
fn merge_ramp(prefab: &Prefab, node: usize, groups: &[ApproachGroup], all: &[Vec<ApproachGroup>]) -> bool {
    let Some(way_in) = prefab.nodes.get(node).and_then(|node| unit(node.direction)) else { return false };
    let mut shared = Vec::new();
    for group in groups {
        for &end in &group.exits {
            if end == node || shared.contains(&end) {
                continue;
            }
            let Some(way_out) = exit_dir(prefab, end) else { continue };
            let angle = signed_angle(way_in, way_out).abs();
            if (STRAIGHT..FORWARD).contains(&angle) {
                shared.push(end);
            }
        }
    }
    for end in shared {
        let Some(way_out) = exit_dir(prefab, end) else { continue };
        let mine = signed_angle(way_in, way_out).abs();
        for (other, other_groups) in all.iter().enumerate() {
            if other == node || other_groups.len() < groups.len() {
                continue;
            }
            if !other_groups.iter().any(|group| group.exits.contains(&end)) {
                continue;
            }
            if other_groups.len() > groups.len() {
                return true;
            }
            let Some(other_in) = prefab.nodes.get(other).and_then(|node| unit(node.direction)) else { continue };
            let theirs = signed_angle(other_in, way_out).abs();
            if mine > theirs + MERGE_STEEPER {
                return true;
            }
        }
    }
    false
}

/// For a roundabout: each exit (other than the entry) assigned to the entry lane that can reach it and is
/// the outermost (farthest from the node's line; among equals the one reaching fewer exits, then the
/// rightmost). A lane assigned none falls back to the exits it reaches.
fn ring_assigned_exits(node: usize, groups: &[ApproachGroup]) -> Vec<Vec<usize>> {
    let mut assigned: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
    let mut exits: Vec<usize> =
        groups.iter().flat_map(|group| group.exits.iter().copied()).filter(|&end| end != node).collect();
    exits.sort_unstable();
    exits.dedup();
    let reaching = |index: usize| groups[index].exits.iter().filter(|&&end| end != node).count();
    for end in exits {
        let mut chosen: Option<usize> = None;
        for (index, group) in groups.iter().enumerate() {
            if !group.exits.contains(&end) {
                continue;
            }
            let better = match chosen {
                None => true,
                Some(known) => {
                    let (a, b) = (&groups[index], &groups[known]);
                    let outer = a.offset.abs().total_cmp(&b.offset.abs());
                    let fewer = reaching(index).cmp(&reaching(known));
                    let rightmost = a.offset.total_cmp(&b.offset);
                    outer.is_gt() || (outer.is_eq() && (fewer.is_lt() || (fewer.is_eq() && rightmost.is_gt())))
                }
            };
            if better {
                chosen = Some(index);
            }
        }
        if let Some(index) = chosen {
            assigned[index].push(end);
        }
    }
    assigned
}

/// The entry lanes of `prefab` at its own node `from` for a route leaving at its node `to`, placed by
/// `placement`: curves starting at one place are one lane; left to right from the driver's view.
fn prefab_approach_lanes(
    prefab: &Prefab,
    from: usize,
    to: usize,
    placement: &PrefabPlacement,
) -> Option<Vec<ApproachLane>> {
    prefab.nodes.get(from)?;
    if lanes::lanes_at(prefab, from).is_empty() {
        return None;
    }
    let all: Vec<Vec<ApproachGroup>> = (0..prefab.nodes.len()).map(|node| approach_groups(prefab, node)).collect();
    let groups = &all[from];
    if groups.is_empty() {
        return None;
    }
    // The lane the route takes through the prefab: its truck way's first curve.
    let chosen = prefab.lanes(from, to).and_then(|(chain, _)| chain.first().copied());
    let target = prefab.nodes.get(to)?.curves_out.as_slice();
    let ring = prefab.has_ring();
    let assigned = ring.then(|| ring_assigned_exits(from, groups));
    let merge = !ring && merge_ramp(prefab, from, groups, &all);
    let through = (!ring && !merge).then(|| through_exit(prefab, from, groups)).flatten();
    let through_dir = through.and_then(|end| exit_dir(prefab, end));
    let mut found: Vec<(f32, ApproachLane)> = Vec::with_capacity(groups.len());
    for (index, group) in groups.iter().enumerate() {
        let mut dirs: Vec<LaneDir> = Vec::new();
        let mut mut_usable = false;
        if ring {
            let assigned = &assigned.as_ref()?[index];
            mut_usable = assigned.contains(&to);
            let mut exits: Vec<usize> = assigned.clone();
            if exits.is_empty() {
                exits = group.exits.iter().copied().filter(|&end| end != from).collect();
            }
            if exits.is_empty() {
                exits = group.exits.clone();
            }
            for end in exits {
                let Some(way_out) = exit_dir(prefab, end) else { continue };
                let dir = absolute_dir(group.dir, way_out);
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        } else if merge {
            for &end in &group.exits {
                let Some(way_out) = exit_dir(prefab, end) else { continue };
                let dir = merge_dir(group.dir, way_out);
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        } else {
            for &end in &group.exits {
                let Some(way_out) = exit_dir(prefab, end) else { continue };
                let dir = if through == Some(end) {
                    LaneDir::Straight
                } else if let Some(base) = through_dir {
                    let turn = signed_angle(base, way_out);
                    if turn.abs() <= DIVERGE {
                        if turn.abs() < SAME_WAY {
                            LaneDir::Straight
                        } else if turn > 0.0 {
                            LaneDir::DivergeRight
                        } else {
                            LaneDir::DivergeLeft
                        }
                    } else {
                        absolute_dir(group.dir, way_out)
                    }
                } else {
                    absolute_dir(group.dir, way_out)
                };
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        dirs.sort_by_key(|dir| dir.rank());
        let usable = if ring {
            mut_usable || chosen.is_some_and(|curve| group.curves.contains(&curve))
        } else {
            group.curves.iter().any(|&curve| truck_reaches(prefab, curve, target))
        };
        let at = placement.place(group.start);
        let ahead = placement.place([group.start[0] + group.dir[0], group.start[1] + group.dir[1]]);
        let world_dir = unit([ahead[0] - at[0], ahead[1] - at[1]]).unwrap_or(group.dir);
        found.push((
            group.offset,
            ApproachLane {
                dirs,
                usable,
                chosen: chosen.is_some_and(|curve| group.curves.contains(&curve)),
                trucks: group.trucks,
                at,
                dir: world_dir,
            },
        ));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(found.into_iter().map(|(_, lane)| lane).collect())
}

/// `d` as a unit vector, unless it's zero or not finite.
fn unit(d: Point) -> Option<Point> {
    let length = d[0].hypot(d[1]);
    (length.is_finite() && length > 1e-6).then(|| [d[0] / length, d[1] / length])
}

/// Whether a truck can drive from `curve` (it must be one trucks may drive) along curves trucks may drive
/// to one of `target`.
fn truck_reaches(prefab: &Prefab, curve: usize, target: &[usize]) -> bool {
    let Some(first) = prefab.curves.get(curve) else { return false };
    if !first.trucks {
        return false;
    }
    let mut seen = vec![false; prefab.curves.len()];
    let mut stack = vec![curve];
    while let Some(curve) = stack.pop() {
        if std::mem::replace(&mut seen[curve], true) {
            continue;
        }
        if target.contains(&curve) {
            return true;
        }
        for &next in &prefab.curves[curve].next {
            if next < seen.len() && !seen[next] && prefab.curves[next].trucks {
                stack.push(next);
            }
        }
    }
    false
}

/// Less than this between a road's two surfaces is them meeting, metres: one asphalt (the gaps the game's looks have are none
/// or from 0.3 m).
const ONE_ASPHALT: f64 = 0.05;

/// A road a route is on: its surface, its two directions' lanes ([`lanes::directions_of`]), and whether the route goes along
/// it.
#[derive(Clone, Copy)]
struct OnRoad<'a> {
    section: &'a Section,
    ways: Option<Carriageways>,
    along: bool,
}

/// How far out of a road's line the middles of its two `ways` lie, its right's and its left's; `None` for a road one way. On
/// two surfaces with a gap between (separate asphalt), each one's middle, not the lanes leading on, which lean left past an
/// exit, where trucks never drive (owner 2026-10-31). On one surface, each way's lanes: a truck drives on its side of the
/// road, not down its middle (owner 2026-11-01), and a route down its middle jogs to them at every junction.
fn ways_apart(section: &Section, ways: Option<Carriageways>) -> Option<[f32; 2]> {
    let ways = ways?;
    let gap = section.inner.filter(|inner| inner[0] + inner[1] >= ONE_ASPHALT);
    Some(gap.map_or([ways.right, -ways.left], |inner| {
        [((inner[0] + section.outer[0]) / 2.0) as f32, ((inner[1] + section.outer[1]) / 2.0) as f32]
    }))
}

/// How far right of the way it goes a route on a road runs: on its own way ([`ways_apart`]), and on a road one way, on the
/// middle of its surface as the map draws it. Going `along` the road or against it; `keeps_right`: the side traffic keeps
/// to, which says which of its two ways it drives.
fn on_the_road(section: &Section, ways: Option<Carriageways>, along: bool, keeps_right: bool) -> f32 {
    match (ways_apart(section, ways), keeps_right, along) {
        (Some([right, _]), true, true) => right,
        (Some([_, left]), true, false) => left,
        (Some([_, left]), false, true) => -left,
        (Some([right, _]), false, false) => -right,
        (None, ..) => {
            let middle = ((section.outer[0] - section.outer[1]) / 2.0) as f32;
            if along { middle } else { -middle }
        }
    }
}

/// Where the route runs at each of its nodes, how far that is to the right of the way it goes, and that
/// way: on a road, as [`on_the_road`] says; at a node with no road (between two junctions), as on a
/// road: on the lanes it drives, taken from the junctions' own lanes: those both leading on where it goes,
/// into the junction ahead, and having come from where it came, out of the junction behind; or those of
/// either, if they have none in common; with none driven, the middle of the road's. `None` where nothing says.
fn shifted_nodes(
    map: &world::Map,
    definitions: &Definitions,
    looks: &Looks,
    prefabs: &mut Prefabs,
    prefabs_at: &HashMap<u64, Vec<usize>>,
    nodes: &[RouteNode],
) -> Vec<Option<(Point, f32, Point)>> {
    // The lanes a way through a junction drives at its end `at` (a node of the route), to or from the
    // route's node `other`, in the world; and the road's lanes there if it's one road both ways (traffic
    // each way, no central reservation between: lanes::carriageways_at).
    let mut driven = |at: usize, other: usize, entering: bool| -> (Vec<Point>, Vec<Point>) {
        let (Some(here), Some(there)) = (nodes.get(at).map(|n| n.uid), nodes.get(other).map(|n| n.uid)) else {
            return Default::default();
        };
        let Some(items) = prefabs_at.get(&here) else { return Default::default() };
        items
            .iter()
            .find_map(|&index| {
                let ItemData::Prefab { model, nodes: ends, origin, .. } = &map.items[index].data else { return None };
                let (a, b) = (ends.iter().position(|&uid| uid == here)?, ends.iter().position(|&uid| uid == there)?);
                let prefab = prefabs.get(*model)?;
                let first = ends.first().and_then(|uid| map.nodes.get(uid))?;
                let placement = PrefabPlacement::new(prefab.nodes.get(*origin as usize)?, first);
                let own = |world: usize| geometry::prefab_own_node(world, *origin as usize, prefab.nodes.len());
                let lanes = lanes::lanes_driven(prefab, own(a), own(b), entering);
                let end = &prefab.nodes[own(a)];
                let both_ways = !end.curves_in.is_empty()
                    && !end.curves_out.is_empty()
                    && lanes::carriageways_at(prefab, own(a)).is_none();
                let road = if both_ways { lanes::lanes_at(prefab, own(a)) } else { Vec::new() };
                let place = |lanes: Vec<Point>| lanes.into_iter().map(|lane| placement.place(lane)).collect();
                Some((place(lanes), place(road)))
            })
            .unwrap_or_default()
    };
    let sections: HashMap<usize, Section> = roads::road_sections(map, definitions, looks).into_iter().collect();
    let roads: HashMap<(u64, u64), usize> = map
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match &item.data {
            ItemData::Road { start_node, end_node, .. } => Some(((*start_node, *end_node), index)),
            _ => None,
        })
        .collect();
    // The road between two consecutive nodes.
    let road = |from: usize, to: usize| -> Option<OnRoad> {
        let (a, b) = (nodes.get(from)?.uid, nodes.get(to)?.uid);
        let (index, along) =
            roads.get(&(a, b)).map(|&road| (road, true)).or_else(|| roads.get(&(b, a)).map(|&road| (road, false)))?;
        let ItemData::Road { look, .. } = &map.items[index].data else { return None };
        Some(OnRoad { section: sections.get(&index)?, ways: looks.get(*look).and_then(|look| look.ways), along })
    };
    // The way the route goes at a node: the node's (its roads') way, or against it.
    let way_at = |index: usize, along: Option<bool>| -> Option<Point> {
        let forward = geometry::node_forward(map.nodes.get(&nodes[index].uid)?);
        let along = along.unwrap_or_else(|| {
            let before = nodes[index.saturating_sub(1)].position;
            let after = nodes[(index + 1).min(nodes.len() - 1)].position;
            forward[0] * (after[0] - before[0]) + forward[1] * (after[1] - before[1]) >= 0.0
        });
        Some(if along { forward } else { [-forward[0], -forward[1]] })
    };
    // How far right of a node's line, facing the way the route goes there, lanes lie.
    let across = |index: usize, way: Point, lanes: &[Point]| -> Vec<f32> {
        let line = nodes[index].position;
        lanes.iter().map(|lane| lanes::right_of(way, [lane[0] - line[0], lane[1] - line[1]])).collect()
    };
    // Each node's way, its road, the middle of the lanes driven there, and of one road both ways there.
    let found: Vec<_> = (0..nodes.len())
        .map(|index| {
            let on_road = road(index, index + 1).map(|road| (road, index, index + 1)).or_else(|| {
                index.checked_sub(1).and_then(|before| road(before, index).map(|road| (road, before, index)))
            });
            // The stretch the node is on: a road from `first` to `last`, or the node alone.
            let (on, first, last) = match on_road {
                Some((on, first, last)) => (Some(on), first, last),
                None => (None, index, index),
            };
            let along = on.map(|on| on.along);
            let way = way_at(index, along)?;
            let (ahead_way, behind_way) = (way_at(last, along)?, way_at(first, along)?);
            let (ahead, ahead_road) = driven(last, last + 1, true);
            let (behind, behind_road) =
                first.checked_sub(1).map_or_else(Default::default, |before| driven(first, before, false));
            let (ahead, behind) = (across(last, ahead_way, &ahead), across(first, behind_way, &behind));
            let road_both_ways = [across(last, ahead_way, &ahead_road), across(first, behind_way, &behind_road)];
            let both: Vec<f32> =
                ahead.iter().copied().filter(|a| behind.iter().any(|b| (a - b).abs() < SAME_LANE)).collect();
            let middle = |lanes: &[f32]| (!lanes.is_empty()).then(|| lanes.iter().sum::<f32>() / lanes.len() as f32);
            let driven = middle(&both).or_else(|| middle(&ahead)).or_else(|| middle(&behind));
            Some((way, on, driven, road_both_ways.iter().find_map(|lanes| middle(lanes))))
        })
        .collect();
    // The side traffic keeps to at each node of a road whose ways run apart, by the side the lanes driven lie on (the UK's
    // and Ireland's roads are the same looks); where no junction near says, as at the nearest node that does.
    let says: Vec<Option<bool>> = found
        .iter()
        .map(|node| {
            let (_, on, lanes, _) = node.as_ref()?;
            on.filter(|on| ways_apart(on.section, on.ways).is_some())?;
            lanes.map(|lanes| lanes >= 0.0)
        })
        .collect();
    let keeps_right = |index: usize| {
        let (back, on) = (says[..=index].iter().rev().flatten().next(), says[index..].iter().flatten().next());
        back.or(on).copied().unwrap_or(true)
    };
    let shifts: Vec<Option<f32>> = found
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let (_, on, lanes, both_ways) = node.as_ref()?;
            match on {
                Some(on) => Some(on_the_road(on.section, on.ways, on.along, keeps_right(index))),
                None => lanes.or(*both_ways),
            }
        })
        .collect();
    // How far off its lanes a route runs on a road, where a junction's lanes meet them.
    let off_lanes: Vec<Option<f32>> = found
        .iter()
        .zip(&shifts)
        .map(|(node, shift)| {
            let (_, on, lanes, _) = node.as_ref()?;
            on.as_ref()?;
            Some((*shift)? - (*lanes)?)
        })
        .collect();
    // A node between two junctions, on a carriageway: as far off the lanes as the roads either side of the junctions run,
    // going over from one to the other along the way, so the line doesn't step across in a short piece (ProMods joins its
    // roads by 6.6 m pieces).
    let between_junctions = |node: usize| matches!(found[node], Some((_, None, _, None)));
    let off_between = |index: usize| -> f32 {
        let before = (0..index).rev().find(|&node| !between_junctions(node));
        let after = (index + 1..nodes.len()).find(|&node| !between_junctions(node));
        let off = |node: Option<usize>| node.and_then(|node| off_lanes[node]).unwrap_or(0.0);
        let along = |from: usize, to: usize| {
            (from..to).map(|node| distance(nodes[node].position, nodes[node + 1].position)).sum::<f32>()
        };
        let (first, last) = (before.unwrap_or(0), after.unwrap_or(nodes.len() - 1));
        off(before) + (off(after) - off(before)) * along(first, index) / along(first, last).max(1e-3)
    };
    found
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let (way, ..) = node.as_ref()?;
            let shift = shifts[index]? + if between_junctions(index) { off_between(index) } else { 0.0 };
            let at = nodes[index].position;
            Some(([at[0] - way[1] * shift, at[1] + way[0] * shift], shift, *way))
        })
        .collect()
}

/// Lanes this close across their road (metres) at its two ends are the same lane (a lane is 4.5 m).
const SAME_LANE: f32 = 1.0;

/// The game's road curve from `from` (leaving along `leaving`) to `to` (arriving along `arriving`): a cubic
/// Hermite curve with tangents as long as the distance between them (geometry::road_curve), a point about
/// every 8 m.
fn hermite(from: Point, leaving: Point, to: Point, arriving: Point) -> Vec<Point> {
    let length = distance(from, to);
    let segments = (length / 8.0).ceil().clamp(1.0, 64.0) as usize;
    (0..=segments).map(|i| geometry::hermite(from, leaving, to, arriving, length, i as f32 / segments as f32)).collect()
}

/// Below this (degrees, either way), a way out of a junction goes on straight.
const STRAIGHT: f32 = 20.0;
/// A fork: the way the route doesn't take goes on within this of straight, and the route's within
/// `FORK_TAKEN` (a slip road leaves its motorway at an angle).
const FORK_OTHER: f32 = 25.0;
const FORK_TAKEN: f32 = 50.0;
const SLIGHT: f32 = 45.0;
const TURN: f32 = 135.0;
const SHARP: f32 = 165.0;

/// The route's turn through `prefab`, in at its node `from` and out at `to`; `None` where there's nothing
/// to do: no choice there (a bend, a lane closing, a one-way piece: only the one way on from where it
/// comes in), or the road simply goes on (straight through a crossing, on along a motorway past an exit).
///
/// - A roundabout (lanes running in a loop): out at the exit it reaches in turn, the exits nearer along
///   the ring (shorter ways from the way in) counted first.
/// - Otherwise by how far the way out turns from the way in. Where another way goes on straight too, it's
///   a fork: an exit where the way taken has fewer lanes than the one going on (a motorway's slip road),
///   nothing where it has more (the motorway, past its exit), else kept to on its side (the side of its
///   end across the way in). Otherwise a slight, plain or sharp turn, or back the way it came; straight on
///   is nothing to do.
pub fn maneuver(prefab: &Prefab, from: usize, to: usize) -> Option<Maneuver> {
    let (_, taken) = prefab.lanes(from, to)?;
    let ways: Vec<(usize, f32)> = (0..prefab.nodes.len())
        .filter(|&end| end != from && end != to)
        .filter_map(|end| prefab.lanes(from, end).map(|(_, length)| (end, length)))
        .collect();
    if ways.is_empty() {
        return None;
    }
    // A prefab node's direction points into the prefab: the way in at the node the route comes in at, and
    // back against the way out at the others.
    let way_in = prefab.nodes[from].direction;
    let turn_to = |end: usize| signed_angle(way_in, prefab.nodes[end].direction.map(|d| -d));
    let angle = turn_to(to);
    if prefab.has_ring() {
        let nearer = ways.iter().filter(|&&(_, length)| length < taken).count();
        return Some(Maneuver { turn: Turn::Roundabout((nearer + 1).min(u8::MAX as usize) as u8), angle });
    }
    let other = ways
        .iter()
        .map(|&(end, _)| (end, turn_to(end)))
        .filter(|&(_, other)| other.abs() < FORK_OTHER)
        .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
    let turn = match (angle.abs(), other) {
        (taken_angle, Some((other, _))) if taken_angle < FORK_TAKEN => {
            // Which side of the other way the route's end lies, across the way in.
            let ends = (prefab.nodes[to].position, prefab.nodes[other].position);
            let across = (ends.0[0] - ends.1[0]) * -way_in[1] + (ends.0[1] - ends.1[1]) * way_in[0];
            let right = if across.abs() > 0.5 { across > 0.0 } else { angle > turn_to(other) };
            let lanes = |end: usize| prefab.nodes[end].curves_out.len();
            match (lanes(to).cmp(&lanes(other)), right) {
                (Ordering::Less, true) => Turn::ExitRight,
                (Ordering::Less, false) => Turn::ExitLeft,
                (Ordering::Greater, _) => return None,
                (Ordering::Equal, true) => Turn::KeepRight,
                (Ordering::Equal, false) => Turn::KeepLeft,
            }
        }
        (a, _) if a < STRAIGHT => return None,
        (a, _) if a < SLIGHT => {
            if angle > 0.0 {
                Turn::SlightRight
            } else {
                Turn::SlightLeft
            }
        }
        (a, _) if a < TURN => {
            if angle > 0.0 {
                Turn::Right
            } else {
                Turn::Left
            }
        }
        (a, _) if a < SHARP => {
            if angle > 0.0 {
                Turn::SharpRight
            } else {
                Turn::SharpLeft
            }
        }
        _ => Turn::UTurn,
    };
    Some(Maneuver { turn, angle })
}

/// The turn from the way `from` to the way `to` (unit directions on the ground, x east and z south),
/// degrees, right positive.
fn signed_angle(from: Point, to: Point) -> f32 {
    let cross = from[0] * to[1] - from[1] * to[0];
    let dot = from[0] * to[0] + from[1] * to[1];
    cross.atan2(dot).to_degrees()
}

/// `path` moved to start at `start` and end at `end`: shifted by the gap at each end, easing from the
/// one to the other along it. A prefab's lanes start beside its nodes (in their lane), and the route
/// runs on along the roads' middles.
fn onto_ends(path: &[Point], start: Point, end: Point) -> Vec<Point> {
    let (Some(&first), Some(&last)) = (path.first(), path.last()) else { return Vec::new() };
    let (from, to) = ([start[0] - first[0], start[1] - first[1]], [end[0] - last[0], end[1] - last[1]]);
    let mut along = vec![0.0];
    for pair in path.windows(2) {
        along.push(along.last().unwrap() + distance(pair[0], pair[1]));
    }
    let total = along.last().copied().unwrap_or(0.0).max(f32::EPSILON);
    path.iter()
        .zip(&along)
        .map(|(p, &at)| {
            let t = at / total;
            [p[0] + from[0] + (to[0] - from[0]) * t, p[1] + from[1] + (to[1] - from[1]) * t]
        })
        .collect()
}

/// `path` moved to start at `start` and end at `end` as [`onto_ends`], each end's gap easing out on the way to
/// `on[0]` of its length and in from `on[1]` (shares of it, 0 to 1): on its own lanes from the one to the other (a toll
/// booth or a border gate it drives through, a toll plaza's truck lanes in its middle).
fn onto_ends_from_lanes(path: &[Point], start: Point, end: Point, on: [f32; 2]) -> Vec<Point> {
    let (Some(&first), Some(&last)) = (path.first(), path.last()) else { return Vec::new() };
    let (from, to) = ([start[0] - first[0], start[1] - first[1]], [end[0] - last[0], end[1] - last[1]]);
    let shares = shares_along(path);
    let [on_from, on_to] = [on[0].clamp(0.0, 1.0), on[1].clamp(0.0, 1.0)];
    path.iter()
        .zip(&shares)
        .map(|(p, &t)| {
            let a = if t < on_from { 1.0 - t / on_from } else { 0.0 };
            let b = if t > on_to { (t - on_to) / (1.0 - on_to) } else { 0.0 };
            [p[0] + from[0] * a + to[0] * b, p[1] + from[1] * a + to[1] * b]
        })
        .collect()
}

/// How far along `path` each of its points is, as a share of its length (0 at the first, 1 at the last).
fn shares_along(path: &[Point]) -> Vec<f32> {
    let mut along = vec![0.0];
    for pair in path.windows(2) {
        along.push(along.last().unwrap() + distance(pair[0], pair[1]));
    }
    let total = along.last().copied().unwrap_or(0.0).max(f32::EPSILON);
    along.iter().map(|at| at / total).collect()
}

/// Where along the way of `chain` (its points `path`, in the prefab's own space) it passes barriers ([`Prefab::
/// passes_barrier`]), first and last, as shares of its length: each barrier's lane at its middle, at the point of the
/// way nearest it. `None` where it passes none.
fn barriers_along(
    prefab: &Prefab,
    chain: &[usize],
    path: &[Point],
    barriers: &std::collections::HashSet<u64>,
) -> Option<[f32; 2]> {
    let shares = shares_along(path);
    let mut found: Option<[f32; 2]> = None;
    for curve in chain.iter().filter_map(|&curve| prefab.curves.get(curve)) {
        if !curve.semaphore.is_some_and(|profile| barriers.contains(&profile)) {
            continue;
        }
        let middle = curve.points(2)[1].0;
        let nearest =
            (0..path.len()).min_by(|&a, &b| distance(path[a], middle).total_cmp(&distance(path[b], middle)))?;
        let share = shares[nearest];
        found = Some(found.map_or([share, share], |[first, last]| [first.min(share), last.max(share)]));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefab::{NavCurve, PrefabNode};

    fn section(outer: [f64; 2], inner: Option<[f64; 2]>) -> Section {
        Section { outer, inner, strips: Vec::new(), ground_from: outer }
    }

    /// Lanes lying apart, each way's middle this far out.
    fn apart(out: f32) -> Option<Carriageways> {
        Some(Carriageways { left: -out, left_lanes: 2, right: out, right_lanes: 2 })
    }

    #[test]
    fn a_route_runs_on_the_middle_of_the_surface_of_its_own_carriageway() {
        // Two lanes and a shoulder each way, 4.25 m out from the road's line to 17.25 m.
        let motorway = section([17.25, 17.25], Some([4.25, 4.25]));
        assert_eq!(on_the_road(&motorway, apart(6.5), true, true), 10.75);
        assert_eq!(on_the_road(&motorway, apart(6.5), false, true), 10.75);
        // Keeping left, as in the UK: left of the way it goes.
        assert_eq!(on_the_road(&motorway, apart(6.5), true, false), -10.75);
        assert_eq!(on_the_road(&motorway, apart(6.5), false, false), -10.75);
        // Wider on one side: each way on its own.
        let uneven = section([14.0, 18.0], Some([4.0, 4.0]));
        assert_eq!(
            (on_the_road(&uneven, apart(6.5), true, true), on_the_road(&uneven, apart(6.5), false, true)),
            (9.0, 11.0)
        );
        // Lanes 4 m apart, surfaces 2 m (ATS's `us_tmpl14`, 3+3: read as one road the route ran down the gap).
        assert_eq!(on_the_road(&section([19.0, 19.0], Some([1.0, 1.0])), apart(8.75), true, true), 10.0);
    }

    #[test]
    fn on_one_surface_a_route_runs_on_its_lanes_if_they_lie_apart() {
        // A 2-1-2 road: 6.75 m out each way, the turning lane between them paved.
        let road = section([12.45, 12.45], None);
        assert_eq!(
            (on_the_road(&road, apart(6.75), true, true), on_the_road(&road, apart(6.75), false, true)),
            (6.75, 6.75)
        );
        assert_eq!(
            (on_the_road(&road, apart(6.75), true, false), on_the_road(&road, apart(6.75), false, false)),
            (-6.75, -6.75)
        );
    }

    #[test]
    fn on_a_road_both_ways_a_route_runs_on_its_own_side() {
        // One lane each way, nothing between them.
        let road = section([3.75, 3.75], None);
        assert_eq!(
            (on_the_road(&road, apart(2.25), true, true), on_the_road(&road, apart(2.25), false, true)),
            (2.25, 2.25)
        );
        assert_eq!(on_the_road(&road, apart(2.25), true, false), -2.25);
        // Two surfaces meeting, a painted middle.
        assert_eq!(on_the_road(&section([9.5, 9.5], Some([0.0, 0.0])), apart(4.75), true, true), 4.75);
        // Finland's `balt23`, two lanes each way, a 2 m reservation: on the surface of its own side, not on the reservation.
        let split = section([11.0, 11.0], Some([1.0, 1.0]));
        assert_eq!(
            (on_the_road(&split, apart(5.5), true, true), on_the_road(&split, apart(5.5), false, true)),
            (6.0, 6.0)
        );
    }

    #[test]
    fn on_a_road_one_way_a_route_runs_on_its_middle() {
        assert_eq!(on_the_road(&section([9.0, 9.0], None), None, true, true), 0.0);
        // A road whose surface lies off its line, seen from either way along it.
        let aside = section([0.0, 4.5], None);
        assert_eq!((on_the_road(&aside, None, true, true), on_the_road(&aside, None, false, true)), (-2.25, 2.25));
    }

    #[test]
    fn straight_on_runs_along_the_road_between_the_carriageway_ends() {
        // Heading east on the carriageway 6.5 m right of a motorway's line: on it the whole way.
        let curve = hermite([0.0, 6.5], [1.0, 0.0], [100.0, 6.5], [1.0, 0.0]);
        assert_eq!((curve[0], curve[curve.len() - 1]), ([0.0, 6.5], [100.0, 6.5]));
        assert!(curve.iter().all(|p| (p[1] - 6.5).abs() < 1e-4));
        assert_eq!(curve.len(), 14);
    }

    /// A prefab from its ends (where, and the way into the prefab there) and its lanes (from, to, and the
    /// lanes they lead on to), each lane straight.
    fn prefab(ends: &[(Point, Point)], lanes: &[(Point, Point, Vec<usize>)]) -> Prefab {
        let near = |a: Point, b: Point| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.1;
        let nodes = ends
            .iter()
            .map(|&(position, direction)| PrefabNode {
                height: 0.0,
                position,
                direction,
                lanes: 0,
                curves_in: (0..lanes.len()).filter(|&i| near(lanes[i].0, position)).collect(),
                curves_out: (0..lanes.len()).filter(|&i| near(lanes[i].1, position)).collect(),
                rise: 0.0,
                terrain_points: Vec::new(),
            })
            .collect();
        let curves = lanes
            .iter()
            .map(|(start, end, next)| {
                let length = (end[0] - start[0]).hypot(end[1] - start[1]);
                let way = [(end[0] - start[0]) / length, (end[1] - start[1]) / length];
                NavCurve {
                    heights: [0.0, 0.0],
                    start: *start,
                    end: *end,
                    start_direction: way,
                    end_direction: way,
                    rotations: [[1.0, 0.0, 0.0, 0.0]; 2],
                    length,
                    next: next.clone(),
                    trucks: true,
                    semaphore: None,
                }
            })
            .collect();
        Prefab { nodes, map_points: Vec::new(), spawn_points: Vec::new(), triggers: Vec::new(), curves }
    }

    fn turn(prefab: &Prefab, from: usize, to: usize) -> Option<Turn> {
        maneuver(prefab, from, to).map(|maneuver| maneuver.turn)
    }

    #[test]
    fn turns_at_a_crossing_by_how_far_the_way_out_turns() {
        // In from the south (heading north, -z); out east, north or west. x east, z south.
        let (south, east, north, west) = ([0.0, 20.0], [20.0, 0.0], [0.0, -20.0], [-20.0, 0.0]);
        let crossing = prefab(
            &[(south, [0.0, -1.0]), (east, [-1.0, 0.0]), (north, [0.0, 1.0]), (west, [1.0, 0.0])],
            &[(south, east, vec![]), (south, north, vec![]), (south, west, vec![])],
        );
        assert_eq!(turn(&crossing, 0, 1), Some(Turn::Right));
        assert_eq!(turn(&crossing, 0, 3), Some(Turn::Left));
        // Straight on is nothing to do.
        assert_eq!(turn(&crossing, 0, 2), None);
        // Where there's no other way, there's no turn to make.
        let bend = prefab(&[(south, [0.0, -1.0]), (east, [-1.0, 0.0])], &[(south, east, vec![])]);
        assert_eq!(turn(&bend, 0, 1), None);
    }

    #[test]
    fn a_slip_road_is_an_exit_and_the_motorway_past_it_nothing() {
        // A three-lane motorway heading north: two lanes go on, one leaves to the right.
        let (start, on, off) = ([0.0, 0.0], [-2.0, -40.0], [15.0, -38.0]);
        let exit = prefab(
            &[(start, [0.0, -1.0]), (on, [0.0, 1.0]), (off, [-0.3, 0.95])],
            &[(start, on, vec![]), ([1.0, 0.0], on, vec![]), (start, off, vec![])],
        );
        assert_eq!(turn(&exit, 0, 2), Some(Turn::ExitRight));
        assert_eq!(turn(&exit, 0, 1), None);
        // As many lanes each way: a fork, kept to on its side.
        let fork = prefab(
            &[(start, [0.0, -1.0]), (on, [0.0, 1.0]), (off, [-0.3, 0.95])],
            &[(start, on, vec![]), (start, off, vec![])],
        );
        assert_eq!(turn(&fork, 0, 2), Some(Turn::KeepRight));
        assert_eq!(turn(&fork, 0, 1), Some(Turn::KeepLeft));
    }

    #[test]
    fn a_roundabouts_exits_count_the_way_traffic_goes() {
        // Driving on the right: round anticlockwise as seen from above (x east, z south: south, east, north,
        // west). In from the south; its exits east (1st), north (2nd), west (3rd).
        let ring = [[0.0, 10.0], [10.0, 0.0], [0.0, -10.0], [-10.0, 0.0]];
        let (south, east, north, west) = ([0.0, 30.0], [30.0, 0.0], [0.0, -30.0], [-30.0, 0.0]);
        let roundabout = prefab(
            &[(south, [0.0, -1.0]), (east, [-1.0, 0.0]), (north, [0.0, 1.0]), (west, [1.0, 0.0])],
            &[
                (south, ring[0], vec![1]),
                (ring[0], ring[1], vec![2, 5]),
                (ring[1], ring[2], vec![3, 6]),
                (ring[2], ring[3], vec![4, 7]),
                (ring[3], ring[0], vec![1]),
                (ring[1], east, vec![]),
                (ring[2], north, vec![]),
                (ring[3], west, vec![]),
            ],
        );
        assert!(roundabout.has_ring());
        assert_eq!(turn(&roundabout, 0, 1), Some(Turn::Roundabout(1)));
        assert_eq!(turn(&roundabout, 0, 2), Some(Turn::Roundabout(2)));
        assert_eq!(turn(&roundabout, 0, 3), Some(Turn::Roundabout(3)));
    }

    #[test]
    fn a_path_through_a_prefab_meets_the_route_on_its_nodes() {
        // A lane 2 m to the side of the road's middle, from one node to the next.
        let lane = [[0.0, 2.0], [10.0, 2.0], [20.0, 2.0]];
        let path = onto_ends(&lane, [0.0, 0.0], [20.0, 0.0]);
        assert_eq!(path.first(), Some(&[0.0, 0.0]));
        assert_eq!(path.last(), Some(&[20.0, 0.0]));
        assert!((path[1][1]).abs() < 1e-6);
        // Each end its own gap: halfway, half of each.
        let path = onto_ends(&lane, [0.0, 0.0], [20.0, 4.0]);
        assert!((path[1][1] - 2.0).abs() < 1e-6 && (path[1][0] - 10.0).abs() < 1e-6);
    }

    #[test]
    fn through_a_toll_plaza_the_route_runs_on_the_trucks_booth() {
        // The truck's booth 12 m right of the road's middle, its lanes there from 10 m to 30 m; the road's middle at
        // either end, the lanes in and out 2 m beside it.
        let lanes = [[0.0, 2.0], [10.0, 12.0], [20.0, 12.0], [30.0, 12.0], [40.0, 2.0]];
        let path = onto_ends_from_lanes(&lanes, [0.0, 0.0], [40.0, 0.0], [0.5, 0.5]);
        assert_eq!((path[0], path[4]), ([0.0, 0.0], [40.0, 0.0]));
        // At the booth (the middle), on the truck's lane; on the way to it, the gap easing out.
        assert_eq!(path[2], [20.0, 12.0]);
        assert!(path[1][1] > 10.0 && path[1][1] < 12.0 && path[3][1] > 10.0 && path[3][1] < 12.0);
        // A booth off the middle (a quarter along: its lane from 10 m on): on the lane there, and on it till the
        // gate three quarters along, the gaps easing in and out before and after.
        let path = onto_ends_from_lanes(&lanes, [0.0, 0.0], [40.0, 0.0], [0.25, 0.75]);
        assert_eq!((path[1], path[2], path[3]), ([10.0, 12.0], [20.0, 12.0], [30.0, 12.0]));
        assert_eq!((path[0], path[4]), ([0.0, 0.0], [40.0, 0.0]));
    }

    /// A navigation curve of an approach-lane fixture: from the prefab node `from` at `start`, entering
    /// along `start_direction`, to the node `to` at `end`; trucks can drive it unless `trucks` is false.
    struct Spec {
        from: usize,
        start: Point,
        to: usize,
        end: Point,
        next: &'static [usize],
        trucks: bool,
    }

    fn spec(from: usize, start: Point, to: usize, end: Point, next: &'static [usize]) -> Spec {
        Spec { from, start, to, end, next, trucks: true }
    }

    /// A prefab of the approach-lane fixtures: nodes `(position, direction into the prefab)` and curves.
    fn approach_prefab(ends: &[(Point, Point)], specs: &[Spec]) -> Prefab {
        let nodes = ends
            .iter()
            .enumerate()
            .map(|(i, &(position, direction))| {
                let curves_in: Vec<usize> = (0..specs.len()).filter(|&c| specs[c].from == i).collect();
                let curves_out: Vec<usize> = (0..specs.len()).filter(|&c| specs[c].to == i).collect();
                PrefabNode {
                    height: 0.0,
                    position,
                    direction,
                    lanes: (curves_in.len() + curves_out.len()) as u32,
                    curves_in,
                    curves_out,
                    rise: 0.0,
                    terrain_points: Vec::new(),
                }
            })
            .collect();
        let curves = specs
            .iter()
            .map(|s| {
                let length = ((s.end[0] - s.start[0]).powi(2) + (s.end[1] - s.start[1]).powi(2)).sqrt().max(0.1);
                let away = [(s.end[0] - s.start[0]) / length, (s.end[1] - s.start[1]) / length];
                // `from` past the nodes is an internal curve (not listed at any node as an entry).
                let start_direction = ends.get(s.from).map_or([0.0, -1.0], |&(_, direction)| direction);
                NavCurve {
                    heights: [0.0, 0.0],
                    start: s.start,
                    end: s.end,
                    start_direction,
                    end_direction: away,
                    rotations: [[1.0, 0.0, 0.0, 0.0]; 2],
                    length,
                    next: s.next.to_vec(),
                    trucks: s.trucks,
                    semaphore: None,
                }
            })
            .collect();
        Prefab { nodes, map_points: Vec::new(), spawn_points: Vec::new(), triggers: Vec::new(), curves }
    }

    /// The prefab placed at its own origin (the first node), in the world as it is in its own space.
    fn placed_in_place(prefab: &Prefab) -> PrefabPlacement {
        let origin = &prefab.nodes[0];
        let world = crate::sector::Node {
            uid: 1,
            position: [origin.position[0], 0.0, origin.position[1]],
            rotation: [1.0, 0.0, 0.0, 0.0],
            backward_item: 0,
            forward_item: 0,
            flags: 0,
        };
        PrefabPlacement::new(origin, &world)
    }

    #[test]
    fn approach_lanes_say_where_each_can_go_in_order_left_to_right() {
        let (south, east, north, west) = ([0.0, 20.0], [20.0, 0.0], [0.0, -20.0], [-20.0, 0.0]);
        let prefab = approach_prefab(
            &[(south, [0.0, -1.0]), (east, [-1.0, 0.0]), (north, [0.0, 1.0]), (west, [1.0, 0.0])],
            &[
                // Left lane: west (left).
                spec(0, [-9.0, 20.0], 3, west, &[]),
                // Second lane: straight on.
                spec(0, [-4.5, 20.0], 2, north, &[]),
                // Middle lane: two curves parting there, straight on and right.
                spec(0, [0.0, 20.0], 2, north, &[]),
                spec(0, [0.0, 20.0], 1, east, &[]),
                // Right lane: east (right).
                spec(0, [4.5, 20.0], 1, east, &[]),
                // A car-only lane.
                Spec { trucks: false, ..spec(0, [9.0, 20.0], 1, east, &[]) },
            ],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 2, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes.len(), 5);
        assert_eq!(
            lanes.iter().map(|lane| lane.at).collect::<Vec<_>>(),
            [[-9.0, 20.0], [-4.5, 20.0], [0.0, 20.0], [4.5, 20.0], [9.0, 20.0]]
        );
        assert!(lanes.iter().all(|lane| lane.dir[0].abs() < 1e-6 && (lane.dir[1] + 1.0).abs() < 1e-6));
        assert_eq!(lanes[0].dirs, vec![LaneDir::Left]);
        assert!(!lanes[0].usable && !lanes[0].chosen && lanes[0].trucks);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Straight]);
        assert!(lanes[1].usable && !lanes[1].chosen);
        assert_eq!(lanes[2].dirs, vec![LaneDir::Straight, LaneDir::Right]);
        assert!(lanes[2].usable && lanes[2].chosen);
        assert_eq!(lanes[3].dirs, vec![LaneDir::Right]);
        assert!(!lanes[3].usable && !lanes[3].chosen);
        assert_eq!(lanes[4].dirs, vec![LaneDir::Right]);
        assert!(!lanes[4].trucks && !lanes[4].usable);
        assert_eq!(
            [
                LaneDir::Straight,
                LaneDir::Left,
                LaneDir::Right,
                LaneDir::DivergeLeft,
                LaneDir::DivergeRight,
                LaneDir::MergeLeft,
                LaneDir::MergeRight,
                LaneDir::UTurn
            ]
            .map(LaneDir::name),
            ["straight", "left", "right", "diverge-left", "diverge-right", "merge-left", "merge-right", "u-turn"]
        );
    }

    #[test]
    fn an_approach_lane_turning_back_is_a_u_turn() {
        let (south, north) = ([0.0, 20.0], [0.0, -20.0]);
        let prefab = approach_prefab(
            &[(south, [0.0, -1.0]), (north, [0.0, 1.0])],
            &[
                // Straight on, along the road.
                spec(0, [0.0, 20.0], 1, north, &[]),
                // A U-turn: in at the south node and back out at it.
                spec(0, [4.5, 20.0], 0, [0.0, 20.0], &[]),
            ],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].at, [0.0, 20.0]);
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight]);
        assert!(lanes[0].usable && lanes[0].chosen);
        assert_eq!(lanes[1].at, [4.5, 20.0]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::UTurn]);
        assert!(!lanes[1].usable && !lanes[1].chosen);
    }

    #[test]
    fn no_entry_lanes_or_no_junction_gives_no_approach_lanes() {
        let (south, north) = ([0.0, 20.0], [0.0, -20.0]);
        // Only an outbound lane at the entry: no lane goes in.
        let outbound =
            approach_prefab(&[(south, [0.0, -1.0]), (north, [0.0, 1.0])], &[spec(1, [0.0, -20.0], 0, south, &[])]);
        assert_eq!(prefab_approach_lanes(&outbound, 0, 1, &placed_in_place(&outbound)), None);
        // Entry lanes far from their node aren't a road's (lanes_at's plausibility).
        let far =
            approach_prefab(&[(south, [0.0, -1.0]), (north, [0.0, 1.0])], &[spec(0, [50.0, 20.0], 1, north, &[])]);
        assert_eq!(prefab_approach_lanes(&far, 0, 1, &placed_in_place(&far)), None);
        // A span with no prefab in an empty game is none, and a span past the route is none.
        let junction = Junctions::new(GameFiles::new(Vec::new()), "europe").unwrap();
        let nodes = [RouteNode { uid: 1, position: south }, RouteNode { uid: 2, position: north }];
        assert_eq!(junction.approach_lanes(&nodes, 0), None);
        assert_eq!(junction.approach_lanes(&nodes, 1), None);
    }

    /// The node direction of a way out at `angle` degrees right of north (x east, z south).
    fn exit_node(angle: f32) -> Point {
        let (sin, cos) = angle.to_radians().sin_cos();
        [-sin, cos]
    }

    #[test]
    fn an_exit_ramp_diverges_from_the_main_line() {
        let (south, north, right) = ([0.0, 0.0], [0.0, -60.0], [15.5, -58.0]);
        // Three lanes in, two exits: straight north (the main line) and 15° right (the exit ramp).
        let prefab = approach_prefab(
            &[(south, [0.0, -1.0]), (north, [0.0, 1.0]), (right, exit_node(15.0))],
            &[
                spec(0, [-4.5, 0.0], 1, north, &[]), // left lane: straight only
                spec(0, [0.0, 0.0], 1, north, &[]),  // middle lane: straight
                spec(0, [0.0, 0.0], 2, right, &[]),  // and the exit
                spec(0, [4.5, 0.0], 2, right, &[]),  // right lane: the exit only
            ],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes.len(), 3);
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Straight, LaneDir::DivergeRight]);
        assert_eq!(lanes[2].dirs, vec![LaneDir::DivergeRight]);
        assert!(lanes[0].usable && lanes[1].usable && lanes[1].chosen);
        assert!(!lanes[2].usable && !lanes[2].chosen);
    }

    #[test]
    fn a_left_exit_ramp_diverges_left() {
        let (south, north, left) = ([0.0, 0.0], [0.0, -60.0], [-15.5, -58.0]);
        let prefab = approach_prefab(
            &[(south, [0.0, -1.0]), (north, [0.0, 1.0]), (left, exit_node(-15.0))],
            &[
                spec(0, [-4.5, 0.0], 1, north, &[]),
                spec(0, [-4.5, 0.0], 2, left, &[]), // left lane: straight or away left
                spec(0, [4.5, 0.0], 1, north, &[]), // right lane: straight only
            ],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight, LaneDir::DivergeLeft]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Straight]);
        assert!(lanes[0].chosen);
    }

    #[test]
    fn a_merging_ramp_gets_merge_directions() {
        let (main, exit, left_ramp, right_ramp) = ([0.0, 0.0], [0.0, -60.0], [-5.0, -30.0], [5.0, -30.0]);
        let (sin30, cos30) = (30f32.to_radians().sin(), 30f32.to_radians().cos());
        // Two main-line lanes and two 1-lane ramps, both heading to the same exit.
        let prefab = approach_prefab(
            &[
                (main, [0.0, -1.0]),
                (exit, [0.0, 1.0]),
                (left_ramp, [sin30, -cos30]), // heading 30° right of north: the exit is 30° left
                (right_ramp, [-sin30, -cos30]), // heading 30° left of north: the exit is 30° right
            ],
            &[
                spec(0, [-1.0, 0.0], 1, exit, &[]),
                spec(0, [2.0, 0.0], 1, exit, &[]),
                spec(2, left_ramp, 1, exit, &[]),
                spec(3, right_ramp, 1, exit, &[]),
            ],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Straight]);
        assert!(lanes[0].usable && lanes[0].chosen && lanes[1].usable && !lanes[1].chosen);
        let ramp = prefab_approach_lanes(&prefab, 2, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(ramp[0].dirs, vec![LaneDir::MergeLeft]);
        assert!(ramp[0].usable && ramp[0].chosen);
        let ramp = prefab_approach_lanes(&prefab, 3, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(ramp[0].dirs, vec![LaneDir::MergeRight]);
        assert!(ramp[0].usable && ramp[0].chosen);
    }

    #[test]
    fn a_t_junction_without_a_straight_way_keeps_left_and_right() {
        let (south, east, west) = ([0.0, 20.0], [20.0, 0.0], [-20.0, 0.0]);
        let prefab = approach_prefab(
            &[(south, [0.0, -1.0]), (east, [-1.0, 0.0]), (west, [1.0, 0.0])],
            &[spec(0, [-4.5, 20.0], 2, west, &[]), spec(0, [4.5, 20.0], 1, east, &[])],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes[0].dirs, vec![LaneDir::Left]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Right]);
        assert!(lanes[1].usable && lanes[1].chosen && !lanes[0].usable);
    }

    /// A synthetic two-lane roundabout: a 2-lane entry at node 0; right (node 1), straight (node 2) and
    /// left (node 3) exits. The outer lane reaches the right exit only; the inner lane can reach all.
    fn roundabout_two_lanes() -> Prefab {
        let (entry, right, straight, left) = ([0.0, 0.0], [20.0, -5.0], [0.0, -20.0], [-20.0, -5.0]);
        let internal = usize::MAX;
        approach_prefab(
            &[(entry, [0.0, -1.0]), (right, [-1.0, 0.0]), (straight, [0.0, 1.0]), (left, [1.0, 0.0])],
            &[
                // The outer lane, to the right exit only.
                spec(0, [8.0, 0.0], 1, right, &[]),
                // The inner lane: into the ring, a loop, leading on to the three exits.
                spec(0, [3.5, 0.0], internal, [3.5, -10.0], &[2]),
                spec(internal, [3.5, -10.0], internal, [10.0, -20.0], &[3, 4, 5, 6]),
                spec(internal, [10.0, -20.0], internal, [3.5, -30.0], &[2]),
                spec(internal, [10.0, -20.0], 1, right, &[]),
                spec(internal, [10.0, -20.0], 2, straight, &[]),
                spec(internal, [10.0, -20.0], 3, left, &[]),
            ],
        )
    }

    #[test]
    fn roundabout_lanes_get_their_exits_by_real_assignment() {
        let prefab = roundabout_two_lanes();
        let lanes = prefab_approach_lanes(&prefab, 0, 1, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes.len(), 2);
        // Left (inner) lane: straight and left; right (outer) lane: right only. No U-turn.
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight, LaneDir::Left]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Right]);
        assert_eq!((lanes[0].usable, lanes[0].chosen), (false, false));
        assert_eq!((lanes[1].usable, lanes[1].chosen), (true, true));
        assert!(lanes.iter().all(|lane| !lane.dirs.contains(&LaneDir::UTurn)));
        // The straight exit belongs to the inner lane.
        let lanes = prefab_approach_lanes(&prefab, 0, 2, &placed_in_place(&prefab)).unwrap();
        assert_eq!((lanes[0].usable, lanes[0].chosen), (true, true));
        assert_eq!((lanes[1].usable, lanes[1].chosen), (false, false));
        // When the outer lane can reach every exit too, a lane assigned none falls back to what it reaches.
        let mut all = roundabout_two_lanes();
        all.curves[0].next = vec![2];
        let lanes = prefab_approach_lanes(&all, 0, 1, &placed_in_place(&all)).unwrap();
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight, LaneDir::Left, LaneDir::Right]);
        assert_eq!(lanes[1].dirs, vec![LaneDir::Straight, LaneDir::Left, LaneDir::Right]);
        // If the route's own chain takes the inner lane to the right exit, the chosen lane is usable too.
        let mut long_outer = roundabout_two_lanes();
        long_outer.curves[0].length = 1000.0;
        let lanes = prefab_approach_lanes(&long_outer, 0, 1, &placed_in_place(&long_outer)).unwrap();
        assert!(lanes[0].usable && lanes[0].chosen);
        assert!(lanes[1].usable && !lanes[1].chosen);
    }

    #[test]
    fn a_single_lane_t_roundabout_has_straight_and_left_no_u_turn() {
        let (entry, left, straight) = ([0.0, 0.0], [-20.0, -5.0], [0.0, -20.0]);
        let internal = usize::MAX;
        let prefab = approach_prefab(
            &[(entry, [0.0, -1.0]), (left, [1.0, 0.0]), (straight, [0.0, 1.0])],
            &[
                spec(0, [-3.5, 0.0], internal, [-3.5, -10.0], &[1]),
                spec(internal, [-3.5, -10.0], internal, [5.0, -20.0], &[2, 3, 4]),
                spec(internal, [5.0, -20.0], internal, [-5.0, -20.0], &[1]),
                spec(internal, [5.0, -20.0], 1, left, &[]),
                spec(internal, [5.0, -20.0], 2, straight, &[]),
            ],
        );
        let lanes = prefab_approach_lanes(&prefab, 0, 2, &placed_in_place(&prefab)).unwrap();
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].dirs, vec![LaneDir::Straight, LaneDir::Left]);
        assert!(!lanes[0].dirs.contains(&LaneDir::UTurn));
    }
}

//! Characters walk the navigation mesh (`docs/design/navigation.md`): the engine plans the
//! corners of a route over the mesh and hands them to the simulation (`Sim::set_walk`), which
//! walks them.
//!
//! A behaviour asks for it with `path: "nav"` (`gm.order {path: "nav"}`, or the component
//! itself); nothing changes for a behaviour that does not, so every world made before walks as
//! it did. [`sync_walks`] runs after every World command on the running world, after a host's
//! derived data replaced it (`set_heightmap`, `set_model_bounds`, `set_model_parts`) and after
//! `sim.start`:
//!
//! - a character that patrols a route and asks for the mesh gets a walk when it has none;
//! - its walk is planned again when its route changed, or when a tile the rest of its way
//!   crosses is no longer current in the cache of the mesh (an edit touched it), or when its
//!   way is blocked somewhere ahead and an edit marked any tile since it was planned;
//! - a character that no longer patrols a route (hold, guard) loses its walk.
//!
//! The ways towards what moves (fighting, searching, returning) are planned between the ticks
//! by [`crate::steer`], which runs after this; a character held back by something the mesh
//! does not know is got round by [`crate::held`], after both.
//!
//! All of that is decided before any path is planned: a tile rebuilt for one character's way
//! must not hide the edit from another's. The first stretch is planned from where the
//! character stands, the others from the points of the route, all with the character's own
//! agent. Without ground (no terrain, a heightmap without samples) there is nothing to plan
//! over and the character walks in a straight line, as before. A stretch with no way is
//! blocked: the character holds when it gets there, and `gm.order` and `gm.overview` say why.

use crate::nav_cmds::{Source, character_agent, ground_place, standing_place};
use crate::session::Session;
use gamecraft_nav::AgentKey;
use gamecraft_nav::path::Found;
use gamecraft_nav::path::{self, DEFAULT_SNAP_M, PathResult};
use gamecraft_sim::{LinkStart, MAX_WALK_CORNERS, MAX_WALK_REASON_CHARS, Sim, Stretch};
use gamecraft_world::{Behaviour, BehaviourMode, Entity, EntityId, WalkStyle};
use std::collections::BTreeSet;

/// Most tiles along one side of the box of tiles a segment of a way is looked for in: beyond
/// that (16 km at 32 m tiles) only the tiles of its two ends count.
const MAX_SEGMENT_TILES: i64 = 512;

/// Whether a behaviour walks the mesh: it asks for it, and patrols a route.
pub(crate) fn asks(behaviour: Option<&Behaviour>) -> bool {
    behaviour.is_some_and(|b| {
        b.path == WalkStyle::Nav && b.mode == BehaviourMode::Patrol && !b.route.is_empty()
    })
}

/// Brings the walks of the running world up to date with its behaviours (the crate docs),
/// then the ways towards what moves ([`crate::steer::sync`]). Nothing while editing.
pub(crate) fn sync_walks(session: &mut Session) {
    sync_the_walks(session);
    crate::steer::sync(session);
    crate::held::sync(session);
}

/// The walks on their own: nothing when no character asks for the mesh or has a walk.
fn sync_the_walks(session: &mut Session) {
    let Some(sim) = session.live() else {
        return;
    };
    // Asked of the characters with a behaviour, which the simulation names
    // ([`Sim::brains`]: one for every character with a `behaviour`, kept level with the
    // world at every take-over), not of a walk over the world for them.
    let world = sim.world();
    let asked: Vec<EntityId> = sim
        .brains()
        .filter_map(|(id, _)| world.entity(id))
        .filter(|e| e.character().is_some() && asks(e.behaviour()))
        .map(|e| e.id)
        .collect();
    if asked.is_empty() && sim.walks().next().is_none() {
        return;
    }
    let plans = session.with_nav(|src| decide(src, sim, &asked));
    let Some(sim) = session.live_mut() else {
        return;
    };
    for (id, stretches) in plans {
        // A walk the simulation refuses was not one the planner meant to make: without one
        // the character walks in a straight line.
        match stretches {
            Some(stretches) => {
                if sim.set_walk(id, stretches).is_err() {
                    sim.clear_walk(id);
                }
            }
            None => sim.clear_walk(id),
        }
    }
}

/// For every character that asks for the mesh: the stretches of a walk to hand over, or
/// `None` to leave it without one (planned here). The walks of characters that stopped asking
/// are named too, to be dropped.
fn decide(
    src: &mut Source<'_>,
    sim: &Sim,
    asked: &[EntityId],
) -> Vec<(EntityId, Option<Vec<Stretch>>)> {
    let world = sim.world();
    let tile_m = src.slot.cache.tile_m();
    // First what to do for every character, on the cache as the edit left it.
    let mut todo: Vec<EntityId> = Vec::new();
    for &id in asked {
        let Some(entity) = world.entity(id) else {
            continue;
        };
        let Some(behaviour) = entity.behaviour() else {
            continue;
        };
        let Some(walk) = sim.walk(id) else {
            todo.push(id);
            continue;
        };
        if !walk.is_for(&behaviour.route) {
            todo.push(id);
            continue;
        }
        if walk.blocked_ahead() {
            if src.slot.planned.get(&id) != Some(&src.slot.edits) {
                todo.push(id);
            }
            continue;
        }
        let Some(key) = agent_key(entity) else {
            todo.push(id);
            continue;
        };
        let start = [entity.position[0], entity.position[2]];
        let stale = tiles_crossed(start, walk.remaining(), tile_m)
            .into_iter()
            .any(|tile| src.slot.cache.is_stale(tile, key));
        if stale {
            todo.push(id);
        }
    }
    // Then the paths, which build tiles as they go.
    let heights = src.heights;
    let mut out: Vec<(EntityId, Option<Vec<Stretch>>)> = Vec::new();
    for &id in asked {
        if todo.contains(&id) {
            let Some(entity) = world.entity(id) else {
                continue;
            };
            src.slot.planned.insert(id, src.slot.edits);
            out.push((
                id,
                plan(
                    src,
                    id,
                    entity,
                    sim.brain(id).map_or(0, |b| b.waypoint),
                    heights,
                    false,
                ),
            ));
        }
    }
    src.slot.planned.retain(|id, _| asked.contains(id));
    for (id, _) in sim.walks() {
        if !asked.contains(&id) {
            out.push((id, None));
        }
    }
    out
}

/// The key of a character's agent, `None` when its character is not one a mesh can be built
/// for.
fn agent_key(entity: &Entity) -> Option<AgentKey> {
    character_agent(entity).ok().and_then(|a| a.key().ok())
}

/// Plans the stretches of the walk of `entity`: from where it stands to the point of its route
/// it heads for (`waypoint`), then from each point of the route to the next, round the lap.
/// `None` when there is nothing to plan over (no ground, no valid agent): the character walks
/// in a straight line.
pub(crate) fn plan(
    src: &mut Source<'_>,
    who: EntityId,
    entity: &Entity,
    waypoint: usize,
    heights: Option<&gamecraft_world::HeightField>,
    keep_first: bool,
) -> Option<Vec<Stretch>> {
    let behaviour = entity.behaviour()?;
    if !asks(Some(behaviour)) {
        return None;
    }
    plan_route(
        src,
        who,
        entity,
        &behaviour.route,
        waypoint,
        heights,
        keep_first,
    )
}

/// [`plan`] for a route the character does not have (yet): the stretches of the way from
/// where `entity` stands to route point `waypoint` of `route`, then round its points, as its
/// walk would be were `route` its behaviour's and it asked for the mesh. `None` when there
/// is nothing to plan over (no ground, no valid agent, an empty route): the character would
/// walk in a straight line. Plans and hands nothing to the simulation (`query.plan` asks it;
/// the tiles it builds are the cache's).
pub(crate) fn plan_route(
    src: &mut Source<'_>,
    who: EntityId,
    entity: &Entity,
    route: &[[f64; 2]],
    waypoint: usize,
    heights: Option<&gamecraft_world::HeightField>,
    keep_first: bool,
) -> Option<Vec<Stretch>> {
    heights?;
    let key = character_agent(entity).ok().and_then(|a| a.key().ok())?;
    let here = standing_place(entity)?;
    let n = route.len();
    if n == 0 {
        return None;
    }
    let first = waypoint.min(n - 1);
    src.key = Some(key);
    let mut total = 0usize;
    let mut stretches = Vec::with_capacity(n.saturating_add(1));
    let mut budget =
        |from: path::Place, to: [f64; 2], index: usize, total: &mut usize| -> Stretch {
            let stretch = stretch(src, key, who, from, to, index, heights);
            *total = total.saturating_add(stretch.corners.len());
            if *total > MAX_WALK_CORNERS {
                return blocked(
                    index,
                    &format!(
                        "the walk has more than {MAX_WALK_CORNERS} corners with this stretch; \
                     bring the points of the route closer together"
                    ),
                );
            }
            stretch
        };
    let &first_point = route.get(first)?;
    if keep_first {
        // The caller brings the first stretch (`crate::held`): the rest of the lap is planned.
        stretches.push(Stretch::blocked_stretch(first, "not planned here"));
    } else {
        stretches.push(budget(here, first_point, first, &mut total));
    }
    if n >= 2 {
        for i in 0..n {
            let from = (first + i) % n;
            let to = (first + i + 1) % n;
            let (Some(&from_point), Some(&to_point)) = (route.get(from), route.get(to)) else {
                continue;
            };
            let Some(from) = ground_place(from_point[0], from_point[1], heights) else {
                stretches.push(blocked(
                    to,
                    "a point of the route is beyond a million metres from the origin",
                ));
                continue;
            };
            stretches.push(budget(from, to_point, to, &mut total));
        }
    }
    Some(stretches)
}

/// One stretch: the corners of the way from `from` to the route point `to` (the point itself
/// included), or blocked with the reason the search gave.
fn stretch(
    src: &mut Source<'_>,
    key: AgentKey,
    who: EntityId,
    from: path::Place,
    to: [f64; 2],
    index: usize,
    heights: Option<&gamecraft_world::HeightField>,
) -> Stretch {
    let Some(to_place) = ground_place(to[0], to[1], heights) else {
        return blocked(
            index,
            "a point of the route is beyond a million metres from the origin",
        );
    };
    let world = src.world;
    src.slot.ways = src.slot.ways.wrapping_add(1);
    match path::find_path_opening(src, key, from, to_place, DEFAULT_SNAP_M, &|door| {
        crate::nav_cmds::opens(world, Some(who), door)
    }) {
        PathResult::Found(found) => Stretch::linked(index, corners(&found), link_starts(&found)),
        PathResult::NotFound(miss) => blocked(index, &miss.reason),
    }
}

/// The corners of a found path, as a walk or a steer takes them: `[x, z]` per point.
pub(crate) fn corners(found: &Found) -> Vec<[f64; 2]> {
    found
        .points
        .iter()
        .map(|p| {
            let [x, _, z] = p.metres();
            [x, z]
        })
        .collect()
}

/// The links of a found path as a walk or a steer takes them: per corner, the link that
/// starts there with where it lands, or `None` for a corner walked on from. Shorter than the
/// corners when the last ones start none.
pub(crate) fn link_starts(found: &Found) -> Vec<Option<LinkStart>> {
    let mut kinds: Vec<Option<LinkStart>> = vec![None; found.points.len()];
    for link in &found.links {
        let landing = link.to.metres();
        if let Some(slot) = kinds.get_mut(link.at) {
            *slot = Some(LinkStart {
                kind: link.kind,
                landing,
                entity: link.entity,
            });
        }
    }
    kinds.truncate(
        kinds
            .iter()
            .rposition(|k| k.is_some())
            .map_or(0, |last| last + 1),
    );
    kinds
}

/// A stretch without a way, its reason cut to the length the simulation takes.
fn blocked(index: usize, reason: &str) -> Stretch {
    Stretch::blocked_stretch(index, &cut_reason(reason))
}

/// A reason cut to the most characters the simulation takes, on a character boundary.
pub(crate) fn cut_reason(reason: &str) -> String {
    let mut cut = reason;
    while cut.len() > MAX_WALK_REASON_CHARS {
        let mut end = MAX_WALK_REASON_CHARS;
        while !cut.is_char_boundary(end) {
            end -= 1;
        }
        cut = &cut[..end];
    }
    cut.to_owned()
}

/// The tiles a way crosses: from `start` through its `corners`, segment by segment, each
/// once.
pub(crate) fn tiles_crossed(
    start: [f64; 2],
    corners: Vec<[f64; 2]>,
    tile_m: f64,
) -> BTreeSet<[i64; 2]> {
    let mut out = BTreeSet::new();
    let mut from = start;
    for to in &corners {
        out.extend(segment_tiles(from, *to, tile_m));
        from = *to;
    }
    if corners.is_empty() {
        out.extend(segment_tiles(start, start, tile_m));
    }
    out
}

/// The tiles the segment from `a` to `b` meets, its ends included.
fn segment_tiles(a: [f64; 2], b: [f64; 2], tile_m: f64) -> Vec<[i64; 2]> {
    let tile_of = |v: f64| i64::try_from((v / tile_m).floor() as i128).ok();
    let (Some(tax), Some(taz), Some(tbx), Some(tbz)) =
        (tile_of(a[0]), tile_of(a[1]), tile_of(b[0]), tile_of(b[1]))
    else {
        return Vec::new();
    };
    let span = (tax - tbx).abs().max((taz - tbz).abs());
    if span > MAX_SEGMENT_TILES {
        return vec![[tax, taz], [tbx, tbz]];
    }
    let (x0, x1) = if tax < tbx { (tax, tbx) } else { (tbx, tax) };
    let (z0, z1) = if taz < tbz { (taz, tbz) } else { (tbz, taz) };
    let mut out = Vec::new();
    for tx in x0..=x1 {
        for tz in z0..=z1 {
            let min = [tx as f64 * tile_m, tz as f64 * tile_m];
            let max = [min[0] + tile_m, min[1] + tile_m];
            if meets(a, b, min, max) {
                out.push([tx, tz]);
            }
        }
    }
    out
}

/// Whether the segment from `a` to `b` meets the box from `min` to `max` of the ground plane,
/// ends included (Liang and Barsky 1984).
fn meets(a: [f64; 2], b: [f64; 2], min: [f64; 2], max: [f64; 2]) -> bool {
    let d = [b[0] - a[0], b[1] - a[1]];
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    for (p, q) in [
        (-d[0], a[0] - min[0]),
        (d[0], max[0] - a[0]),
        (-d[1], a[1] - min[1]),
        (d[1], max[1] - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return false;
                }
                t1 = t1.min(r);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{meets, segment_tiles, tiles_crossed};

    #[test]
    fn a_segment_meets_the_tiles_it_passes_through_and_no_others() {
        assert!(meets([0.0, 0.0], [10.0, 10.0], [4.0, 4.0], [8.0, 8.0]));
        assert!(!meets([0.0, 0.0], [10.0, 0.0], [4.0, 4.0], [8.0, 8.0]));
        // Along an edge and touching a corner count.
        assert!(meets([0.0, 0.0], [10.0, 0.0], [4.0, 0.0], [8.0, 4.0]));
        assert!(meets([0.0, 0.0], [10.0, 10.0], [10.0, 10.0], [12.0, 12.0]));
        assert!(meets([5.0, 5.0], [5.0, 5.0], [4.0, 4.0], [8.0, 8.0]));
        assert!(!meets([5.0, 5.0], [5.0, 5.0], [0.0, 0.0], [4.0, 4.0]));
        // A segment that ends inside the box starts outside beside it.
        assert!(meets([-5.0, 5.0], [5.0, 5.0], [4.0, 4.0], [8.0, 8.0]));
        assert!(!meets([-5.0, 9.0], [5.0, 9.0], [4.0, 4.0], [8.0, 8.0]));
    }

    #[test]
    fn the_tiles_of_a_way() {
        // Diagonal over 32 m tiles: the two end tiles and, depending on the exact line, the
        // two it clips.
        let tiles = segment_tiles([0.5, 0.5], [40.5, 40.5], 32.0);
        assert!(
            tiles.contains(&[0, 0]) && tiles.contains(&[1, 1]),
            "{tiles:?}"
        );
        assert!(tiles.len() <= 4, "{tiles:?}");
        // Straight along x: four tiles in a row.
        let tiles = segment_tiles([-10.0, 5.0], [70.0, 5.0], 32.0);
        assert_eq!(tiles, vec![[-1, 0], [0, 0], [1, 0], [2, 0]]);
        // A way from where the character stands through its corners.
        let tiles = tiles_crossed([0.0, 0.0], vec![[33.0, 1.0], [33.0, 40.0]], 32.0);
        assert_eq!(
            tiles.into_iter().collect::<Vec<_>>(),
            vec![[0, 0], [1, 0], [1, 1]]
        );
        // Without corners, the tile it stands in.
        assert_eq!(
            tiles_crossed([40.0, -3.0], Vec::new(), 32.0)
                .into_iter()
                .collect::<Vec<_>>(),
            vec![[1, -1]]
        );
        // Beyond the cap: the end tiles only.
        let tiles = segment_tiles([0.0, 0.0], [1.0e6, 0.0], 32.0);
        assert_eq!(tiles.len(), 2);
    }
}

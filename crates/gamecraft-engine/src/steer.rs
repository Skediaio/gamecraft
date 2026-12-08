//! Characters steer towards what moves over the navigation mesh (`docs/design/navigation.md`,
//! *Steering towards what moves*): the engine plans the way, between the ticks, and hands it
//! to the simulation ([`Sim::set_steer`]), which walks it.
//!
//! A behaviour with `path: "nav"` that fights, searches or returns asks for a way every tick
//! it has none for where it heads ([`Sim::wanted`]): a fighter closing on an enemy that moved,
//! a searcher, a character walking back to its route or post. [`sync`] runs after every tick
//! of `sim.step` (after the triggers of that tick) and after every World command on the
//! running world, as [`crate::walk`] does:
//!
//! - every character that asks gets a way, planned from where it stands to where it heads
//!   now, with its own agent and `nav.path`'s default snap, **at most
//!   [`MAX_PLANS_PER_TICK`] a tick, the lowest ids first**: the others go on as they did this
//!   tick (on the way they have, or in a straight line) and are the first to be served next
//!   tick;
//! - a way that has none (the search found no path) is kept until the character asks again
//!   (its goal moved), or an edit marked a tile since: then it is planned again;
//! - a way whose corners still to walk cross a tile an edit made stale is planned again from
//!   where the character stands;
//! - a character that no longer asks for the mesh (another `path`, no behaviour) loses its
//!   way, and without ground (no terrain, a heightmap without samples) there is nothing to
//!   plan over: the character walks straight.
//!
//! All of that is decided before any path is planned, as for walks. A replay of the journal
//! runs the same commands over the same worlds and ticks, so the plans are the same;
//! `gamecraft-wasmcheck`'s `steer-the-mesh` scenario proves it across targets.

use crate::nav_cmds::{Source, character_agent, standing_place};
use crate::session::Session;
use crate::walk::{corners, cut_reason, link_starts, tiles_crossed};
use gamecraft_nav::path::{self, DEFAULT_SNAP_M, PathResult, Place};
use gamecraft_nav::{AgentKey, quantise_mm, to_fixed};
use gamecraft_sim::{MAX_WALK_CORNERS, Sim, Steer};
use gamecraft_world::{Entity, EntityId, HeightField, WalkStyle};

/// Most ways towards what moves planned in one tick, the lowest ids first: a plan costs what
/// the tiles it enters cost to build (`design/navigation.md`, *Measured*).
pub const MAX_PLANS_PER_TICK: usize = 4;

/// Brings the ways towards what moves of the running world up to date (the crate docs).
/// Nothing while editing, and nothing when nobody asks and nobody has one.
pub(crate) fn sync(session: &mut Session) {
    let Some(sim) = session.live() else {
        return;
    };
    let wanted: Vec<(EntityId, [f64; 3])> = sim.wanted().collect();
    let steered: Vec<EntityId> = sim.steers().map(|(id, _)| id).collect();
    if wanted.is_empty() && steered.is_empty() {
        return;
    }
    let plans = session.with_nav(|src| decide(src, sim, &wanted, &steered));
    let Some(sim) = session.live_mut() else {
        return;
    };
    for (id, steer) in plans {
        // A way the simulation refuses was not one the planner meant to make: without one
        // the character walks in a straight line and asks again.
        match steer {
            Some(steer) => {
                if sim.set_steer(id, steer).is_err() {
                    sim.clear_steer(id);
                }
            }
            None => sim.clear_steer(id),
        }
    }
}

/// For the characters that need one: the way to hand over, or `None` to leave it without
/// one (planned here). Decided first for every character on the cache as the edit left it,
/// then the paths are planned, which build tiles as they go.
fn decide(
    src: &mut Source<'_>,
    sim: &Sim,
    wanted: &[(EntityId, [f64; 3])],
    steered: &[EntityId],
) -> Vec<(EntityId, Option<Steer>)> {
    let tick = sim.tick();
    if src.slot.steer_tick != Some(tick) {
        src.slot.steer_tick = Some(tick);
        src.slot.steer_plans = 0;
    }
    let world = sim.world();
    let tile_m = src.slot.cache.tile_m();
    let mut todo: Vec<(EntityId, [f64; 3])> = Vec::new();
    // What the simulation asks for: no way for where the character heads now.
    for &(id, goal) in wanted {
        let Some(entity) = world.entity(id) else {
            continue;
        };
        let served = sim.steer(id).is_some_and(|s| {
            s.is_for(goal) && !s.off_the_way(entity.position[0], entity.position[2])
        });
        if !served {
            todo.push((id, goal));
        }
    }
    // The others: no way and an edit since it was planned, or a stale tile under the way.
    for (id, steer) in sim.steers() {
        if wanted.iter().any(|(asks, _)| *asks == id) {
            continue;
        }
        let Some(entity) = world.entity(id) else {
            continue;
        };
        if steer.blocked.is_some() {
            if src.slot.steer_planned.get(&id) != Some(&src.slot.edits) {
                todo.push((id, steer.goal));
            }
            continue;
        }
        let Some(key) = agent_key(entity) else {
            continue;
        };
        let start = [entity.position[0], entity.position[2]];
        let stale = tiles_crossed(start, steer.remaining().to_vec(), tile_m)
            .into_iter()
            .any(|tile| src.slot.cache.is_stale(tile, key));
        if stale {
            todo.push((id, steer.goal));
        }
    }
    src.slot
        .steer_planned
        .retain(|id, _| steered.contains(id) || wanted.iter().any(|(asks, _)| asks == id));
    // Both lists are in id order; one character is in one of them.
    todo.sort_by_key(|(id, _)| *id);
    let heights = src.heights;
    let mut out: Vec<(EntityId, Option<Steer>)> = Vec::new();
    for (id, goal) in todo {
        if src.slot.steer_plans >= MAX_PLANS_PER_TICK as u32 {
            break;
        }
        let Some(entity) = world.entity(id) else {
            continue;
        };
        src.slot.steer_plans = src.slot.steer_plans.saturating_add(1);
        src.slot.steer_planned.insert(id, src.slot.edits);
        out.push((id, plan(src, id, entity, goal, heights)));
    }
    out
}

/// The key of a character's agent, `None` when its character is not one a mesh can be built
/// for.
fn agent_key(entity: &Entity) -> Option<AgentKey> {
    character_agent(entity).ok().and_then(|a| a.key().ok())
}

/// Plans the way of `entity` towards `goal` from where it stands. `None` when there is
/// nothing to plan over (the behaviour does not ask for the mesh, no ground, no valid agent,
/// a place beyond a million metres): the character walks in a straight line.
pub(crate) fn plan(
    src: &mut Source<'_>,
    who: EntityId,
    entity: &Entity,
    goal: [f64; 3],
    heights: Option<&HeightField>,
) -> Option<Steer> {
    let behaviour = entity.behaviour()?;
    if behaviour.path != WalkStyle::Nav {
        return None;
    }
    heights?;
    let key = character_agent(entity).ok().and_then(|a| a.key().ok())?;
    let from = standing_place(entity)?;
    let (Some(x), Some(z)) = (to_fixed(goal[0]), to_fixed(goal[2])) else {
        return None;
    };
    let to = Place {
        x,
        z,
        near_h: quantise_mm(goal[1]),
    };
    src.key = Some(key);
    let world = src.world;
    src.slot.ways = src.slot.ways.wrapping_add(1);
    Some(
        match path::find_path_opening(src, key, from, to, DEFAULT_SNAP_M, &|door| {
            crate::nav_cmds::opens(world, Some(who), door)
        }) {
            PathResult::Found(found) if found.points.len() <= MAX_WALK_CORNERS => {
                Steer::linked(goal, corners(&found), link_starts(&found))
            }
            PathResult::Found(_) => blocked(
                goal,
                &format!("the way has more than {MAX_WALK_CORNERS} corners; bring the goal closer"),
            ),
            PathResult::NotFound(miss) => blocked(goal, &miss.reason),
        },
    )
}

/// A way with no corners and a reason: the character holds and says why.
fn blocked(goal: [f64; 3], reason: &str) -> Steer {
    Steer::new(goal, Vec::new(), Some(cut_reason(reason)))
}

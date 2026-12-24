//! A character held back by something the navigation mesh does not know gets round it
//! (`docs/design/navigation.md`, *Held back by what the mesh does not know*).
//!
//! The simulation says who is held, since when and by what ([`gamecraft_sim::held_back`],
//! `nav.held`). [`sync`] runs after every tick of `sim.step`, after the triggers of that tick
//! and after the ways towards what moves ([`crate::steer`]), and after every World command on
//! the running world, as [`crate::walk`] does. For every character that is held and walks
//! the mesh, in id order, it does what the character's behaviour says (`held`,
//! `docs/decisions.md`, 2026-12-06):
//!
//! 1. Nothing while the blocker is a character still on its way: it goes first.
//! 2. The first try is a **sidestep**: a local detour over the mesh with the footprints of what
//!    holds the character kept out of the tiles it meets (the tiles are built for this plan,
//!    not cached). The corner where the way is rejoined lies past the blocker, a few metres
//!    on. A sidestep that finds no way changes nothing.
//! 3. Every later try is **a new way** to the same goal, with those footprints kept out: a
//!    patrol's stretch to its route point, a fighter's way to what it closes on. A new way
//!    that finds none fails the order at once.
//! 4. After `tries` tries the order **fails**: the stretch or the way is blocked with the
//!    reason, the character holds where it is, and `gm.order`, `gm.overview` and `sim.state`
//!    say why. Only a character that still makes no progress fails: one the last try got
//!    moving is let go, and the hold ends by itself.
//!
//! Each hold counts its own tries: tried once in a hold, and in the same hold again only after
//! the rule's seconds went by since the last try. What was tried is kept with the plan in hand
//! ([`gamecraft_sim::Chain`]): a plan handed over for any other reason starts over. A tile
//! the cache rebuilt meanwhile is taken as it is.
//!
//! **Only said so.** A held character that does not walk the mesh ([`HeldBack::walks_the_mesh`],
//! 2026-12-21) is left alone: one that walks straight (an order without `path: "nav"`, a
//! guard going back to its post) or as its input says (a player's character, one an agent took
//! over). It has no plan in hand to plan again and asked for no mesh, a straight walk often
//! gets round by sliding along what it touches, and a player decides for a player's character.
//! The simulation says so, in the event and the reports; nothing is sidestepped, replanned or
//! failed (`docs/decisions.md`, 2026-12-21).

use crate::nav_cmds::{Source, character_agent, ground_place, standing_place};
use crate::session::Session;
use gamecraft_nav::path::{self, DEFAULT_SNAP_M, PathResult, Place};
use gamecraft_nav::{AgentKey, blocker_solids, solid_bounds};
use gamecraft_sim::{
    Chain, HeldBack, MAX_WALK_CORNERS, SIDESTEP_M, Sim, Steer, Stretch, after_ticks,
};
use gamecraft_world::{Entity, EntityId, HeightField, HeldRule, WalkStyle};
use serde_json::{Value, json};

/// Most corners a sidestep may have: more is a way around the street, not around what stands
/// in the character's way.
pub const MAX_SIDESTEP_CORNERS: usize = 12;
/// How far past the far side of what holds the character the way is rejoined, metres.
pub const REJOIN_PAST_M: f64 = 2.0;
/// How much longer than the rejoin is far away the detour to it may be, and how much a
/// sidestep may add to the way that remains: a way that is longer goes around the block, and
/// is a new way, not a sidestep.
pub const SIDESTEP_SLACK: f64 = 1.5;
/// Furthest the way is rejoined from the character, metres: past a bus, not past a house.
pub const REJOIN_MAX_M: f64 = 16.0;
/// How far off its line a character looks for a way past the blocker, besides the blocker's
/// own width: metres, each side.
const SIDE_STEPS_M: [f64; 3] = [0.5, 2.0, 4.0];

/// What the engine does for one held character.
enum Try {
    /// The plan in hand stays, with its chain of tries: a sidestep that found nothing.
    Keep(Plan, Chain),
    /// A route with its chain.
    Walk(Vec<Stretch>, Chain),
    /// A way with its chain.
    Way(Steer, Chain),
    /// The order fails: the plan in hand gets its chain, and its stretch or way is blocked
    /// with the reason.
    Fail(Plan, Chain, String),
}

/// The plan in hand of a held character: what the next try is a detour of.
#[derive(Clone, Copy)]
enum Plan {
    /// A patrol's route, to the route point its brain heads for.
    Walk { waypoint: usize },
    /// A way towards what moves.
    Way { goal: [f64; 3] },
}

/// Brings every held character of the running world round what holds it (the crate docs).
/// Nothing while editing, and nothing when nobody is held.
pub(crate) fn sync(session: &mut Session) {
    let Some(sim) = session.live() else {
        return;
    };
    let held: Vec<(EntityId, HeldBack)> = sim.held_backs().map(|(id, h)| (id, *h)).collect();
    if held.is_empty() {
        return;
    }
    let plans = session.with_nav(|src| decide(src, sim, &held));
    let Some(sim) = session.live_mut() else {
        return;
    };
    for (id, try_) in plans {
        match try_ {
            // A plan the simulation refuses leaves the character with the one it has: it is
            // held, and the next try comes as the rule says.
            Try::Walk(stretches, chain) => {
                let _ = sim.set_walk_chained(id, stretches, chain);
            }
            Try::Way(steer, chain) => {
                let _ = sim.set_steer_chained(id, steer, chain);
            }
            Try::Keep(plan, chain) => {
                if matches!(plan, Plan::Walk { .. }) {
                    let _ = sim.chain_walk(id, chain);
                } else {
                    let _ = sim.chain_steer(id, chain);
                }
            }
            Try::Fail(plan, chain, reason) => {
                // The plan is the one `decide` saw: nothing stepped since, each character
                // comes once here, and setting another's plan touches only that one, so the
                // route or the way is still there, and the chain is the one the simulation
                // accepted when it was handed over (`check_chain`). Should it refuse all the
                // same, the character keeps the plan in hand, as the arms above leave it.
                let _ = match plan {
                    Plan::Walk { .. } => sim
                        .chain_walk(id, chain)
                        .and_then(|()| sim.block_walk(id, &reason)),
                    Plan::Way { .. } => sim
                        .chain_steer(id, chain)
                        .and_then(|()| sim.block_steer(id, &reason)),
                };
            }
        }
    }
}

/// For every held character, what to do: decided first for all of them on the cache as it
/// is, then planned, which builds tiles as it goes.
fn decide(src: &mut Source<'_>, sim: &Sim, held: &[(EntityId, HeldBack)]) -> Vec<(EntityId, Try)> {
    let world = sim.world();
    let tick = sim.tick();
    enum Decision {
        Try(Plan, Chain),
        Fail(Plan, Chain, String),
    }
    let mut todo: Vec<(EntityId, Decision)> = Vec::new();
    for &(id, held) in held {
        // One that walks straight, or as its input says, is only said to be held (the crate
        // docs): nothing is planned against what holds it, and no order fails.
        if !held.walks_the_mesh {
            continue;
        }
        if held.blocker_on_its_way {
            continue;
        }
        let Some(entity) = world.entity(id) else {
            continue;
        };
        let Some(behaviour) = entity.behaviour() else {
            continue;
        };
        if behaviour.path != WalkStyle::Nav {
            continue;
        }
        let rule = HeldRule::or_default(behaviour.held.as_ref());
        if rule.tries == 0 {
            // It only says so: a script or the game master decides.
            continue;
        }
        let (chain, plan): (Chain, Plan) =
            if let Some(walk) = sim.walk(id).filter(|_| crate::walk::asks(Some(behaviour))) {
                // One that gave up stays that way until its route is planned for another reason.
                if walk.blocked().is_some() {
                    continue;
                }
                (
                    walk.chain().clone(),
                    Plan::Walk {
                        waypoint: sim.brain(id).map_or(0, |b| b.waypoint),
                    },
                )
            } else if let Some(steer) = sim.steer(id) {
                if steer.blocked.is_some() {
                    continue;
                }
                (
                    steer.chain().clone(),
                    Plan::Way {
                        goal: sim
                            .wanted()
                            .find(|(asks, _)| *asks == id)
                            .map_or(steer.goal, |(_, goal)| goal),
                    },
                )
            } else {
                continue;
            };
        // Each hold counts its own tries; what was kept out of the way stays kept out.
        let chain = if chain.episode == Some(held.since) {
            chain
        } else {
            Chain {
                blockers: chain.blockers.clone(),
                ..Chain::default()
            }
        };
        if chain.tried_at.is_some() {
            // Tried in this hold already: again only once the rule's seconds went by, so a
            // try that changed nothing is not redone every tick, and is redone before long.
            let Some(tried_at) = chain.tried_at else {
                continue;
            };
            if tick.saturating_sub(tried_at) < after_ticks(&rule) {
                continue;
            }
        }
        if chain.tries >= rule.tries {
            // Nothing more to try. Only a character that still makes no progress fails its
            // order: one the last try got moving is let go, the hold ends by itself.
            if sim.held_back(id).is_some_and(|held| held.progress == 0) {
                todo.push((
                    id,
                    Decision::Fail(
                        plan,
                        chain.clone(),
                        format!(
                            "held back by {} and no way round it after {} {}; the order failed",
                            describe(world, held.by),
                            chain.tries,
                            if chain.tries == 1 { "try" } else { "tries" }
                        ),
                    ),
                ));
            }
            continue;
        }
        todo.push((id, Decision::Try(plan, chain.tried(held.by, held.since))));
    }
    let heights = src.heights;
    let mut out = Vec::with_capacity(todo.len());
    for (id, decision) in todo {
        let Some(entity) = world.entity(id) else {
            continue;
        };
        let plan = match &decision {
            Decision::Try(plan, _) | Decision::Fail(plan, _, _) => *plan,
        };
        let Decision::Try(_, chain) = decision else {
            let Decision::Fail(plan, chain, reason) = decision else {
                continue;
            };
            out.push((id, Try::Fail(plan, chain, reason)));
            continue;
        };
        // What holds it, kept out of the tiles this plan meets: the ones the chain remembers.
        src.extra = chain
            .blockers
            .iter()
            .filter_map(|blocker| world.entity(*blocker))
            .flat_map(|blocker| blocker_solids(world, blocker))
            .collect();
        src.rebuilt.clear();
        let chain = chain.handed_over_at(tick);
        let what = describe(world, held_by(sim, id));
        let found = if chain.tries == 1 {
            // The first try is a sidestep, and only that: one that found nothing changes
            // nothing, and the next try comes after the rule's seconds, as a new way.
            sidestep(src, sim, id, entity, plan, heights).map(Ok)
        } else {
            replan(src, id, entity, plan, heights, &what)
        };
        let found = match found {
            Some(Ok(found)) => found,
            // No way round it, with what holds it kept out: the order fails and says so.
            Some(Err(reason)) => {
                out.push((id, Try::Fail(plan, chain, reason)));
                continue;
            }
            None => {
                out.push((id, Try::Keep(plan, chain)));
                continue;
            }
        };
        // The plan counts as planned now: neither `walk` nor `steer` plans it again until an
        // edit or a new goal says so, which starts a chain over.
        src.slot.planned.insert(id, src.slot.edits);
        src.slot.steer_planned.insert(id, src.slot.edits);
        match found {
            Found::Walk(stretches) => out.push((id, Try::Walk(stretches, chain))),
            Found::Way(steer) => out.push((id, Try::Way(steer, chain))),
        }
    }
    out
}

/// `nav.held` in the report of a character (`sim.state`, `entity.get`, `gm.overview`): since
/// when, by what and where, and how many tries were made against it; `None` while the
/// character is not held, so every other report reads as it did.
pub(crate) fn held_fields(sim: &Sim, id: EntityId) -> Option<Vec<(&'static str, Value)>> {
    let held = sim.held_back(id)?;
    let tries = sim
        .walk(id)
        .map(|walk| walk.chain().tries)
        .or_else(|| sim.steer(id).map(|steer| steer.chain().tries))
        .unwrap_or(0);
    let by = match held.by.and_then(|by| sim.world().entity(by)) {
        Some(entity) => json!({"id": entity.id.0, "name": entity.name}),
        None => json!("unknown"),
    };
    Some(vec![(
        "nav.held",
        json!({
            "since_s": held.since as f64 / f64::from(gamecraft_sim::TICK_HZ),
            "by": by,
            "at": held.at,
            "tries": tries,
            "blocker_on_its_way": held.blocker_on_its_way,
        }),
    )])
}

/// A plan made: a route's stretches, or a way.
enum Found {
    Walk(Vec<Stretch>),
    Way(Steer),
}

/// What holds a character, in a sentence an agent reads: the entity by name and id, or
/// nothing it can name.
fn describe(world: &gamecraft_world::World, by: Option<EntityId>) -> String {
    match by.and_then(|by| world.entity(by)) {
        Some(entity) => format!(
            "{} `{}` (id {})",
            if entity.character().is_some() {
                "the character"
            } else {
                "the entity"
            },
            entity.name,
            entity.id.0
        ),
        None => "something the mesh does not know".to_owned(),
    }
}

/// The direction a held character was going: towards the first corner still to walk of its
/// plan, else towards its goal; `[1, 0]` when neither is a direction.
fn heading(sim: &Sim, id: EntityId, plan: Plan, at: [f64; 2]) -> [f64; 2] {
    let next: Option<[f64; 2]> = match plan {
        Plan::Walk { .. } => sim
            .walk(id)
            .and_then(|walk| walk.remaining().first().copied()),
        Plan::Way { goal } => sim
            .steer(id)
            .filter(|steer| !steer.remaining().is_empty())
            .and_then(|steer| steer.remaining().first().copied())
            .or(Some([goal[0], goal[2]])),
    };
    let d = next.map_or([1.0, 0.0], |to| [to[0] - at[0], to[1] - at[1]]);
    let n = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if n.is_finite() && n > 1e-6 {
        [d[0] / n, d[1] / n]
    } else {
        [1.0, 0.0]
    }
}

/// How far the plan in hand still goes from `at`: along the corners that remain of a route,
/// of a way, else straight to the goal.
fn remaining_m(sim: &Sim, id: EntityId, plan: Plan, at: [f64; 2]) -> f64 {
    let points: Vec<[f64; 2]> = match plan {
        Plan::Walk { .. } => sim.walk(id).map(|walk| walk.remaining().to_vec()),
        Plan::Way { goal } => Some(match sim.steer(id) {
            Some(steer) if !steer.remaining().is_empty() => steer.remaining().to_vec(),
            _ => vec![[goal[0], goal[2]]],
        }),
    }
    .unwrap_or_default();
    let mut total = 0.0;
    let mut from = at;
    for point in points {
        let (dx, dz) = (point[0] - from[0], point[1] - from[1]);
        total += (dx * dx + dz * dz).sqrt();
        from = point;
    }
    total
}

/// Where the plan in hand goes: the route point of a patrol's first stretch, the goal of a
/// way. `None` for a point beyond a million metres from the origin.
fn goal_place(plan: Plan, entity: &Entity, heights: Option<&HeightField>) -> Option<Place> {
    match plan {
        Plan::Walk { waypoint } => {
            let point = entity.behaviour()?.route.get(waypoint)?;
            ground_place(point[0], point[1], heights)
        }
        Plan::Way { goal } => Some(Place {
            x: gamecraft_nav::to_fixed(goal[0])?,
            z: gamecraft_nav::to_fixed(goal[2])?,
            near_h: gamecraft_nav::quantise_mm(goal[1]),
        }),
    }
}

/// The first try: a detour over the mesh from where the character stands, past what holds it,
/// back to where its plan was going. The tiles the detour meets are built with the blockers
/// kept out ([`Source::extra`]). `None` when no such way was found; then nothing changes.
fn sidestep(
    src: &mut Source<'_>,
    sim: &Sim,
    who: EntityId,
    entity: &Entity,
    plan: Plan,
    heights: Option<&HeightField>,
) -> Option<Found> {
    heights?;
    let key: AgentKey = character_agent(entity).ok().and_then(|a| a.key().ok())?;
    let from = standing_place(entity)?;
    let goal = goal_place(plan, entity, heights)?;
    let at = [entity.position[0], entity.position[2]];
    let dir = heading(sim, who, plan, at);
    let left = remaining_m(sim, who, plan, at);
    // The right-hand side of its course: facing north (-z) it is east (+x).
    let (rx, rz) = (-dir[1], dir[0]);
    // How far what holds it reaches along its way and across it: the way is rejoined past
    // it, and looked for off the line as wide as it is.
    let mut far = 0.0f64;
    let mut across = 0.0f64;
    for solid in &src.extra {
        let (lo, hi) = solid_bounds(solid);
        for corner in [
            [lo[0], lo[1]],
            [hi[0], lo[1]],
            [lo[0], hi[1]],
            [hi[0], hi[1]],
        ] {
            let d = [corner[0] - at[0], corner[1] - at[1]];
            far = far.max(d[0] * dir[0] + d[1] * dir[1]);
            across = across.max((d[0] * rx + d[1] * rz).abs());
        }
    }
    let ahead = (far + REJOIN_PAST_M).clamp(SIDESTEP_M, REJOIN_MAX_M);
    let mut sides: Vec<f64> = SIDE_STEPS_M.to_vec();
    sides.push(across + REJOIN_PAST_M);
    sides.sort_by(f64::total_cmp);
    sides.dedup();
    let world = src.world;
    let opens = |door| crate::nav_cmds::opens(world, Some(who), door);
    src.key = Some(key);
    for hand in [1.0, -1.0] {
        for side in &sides {
            let target = [
                at[0] + dir[0] * ahead + rx * hand * side,
                at[1] + dir[1] * ahead + rz * hand * side,
            ];
            let Some(place) = ground_place(target[0], target[1], heights) else {
                continue;
            };
            src.slot.ways = src.slot.ways.wrapping_add(1);
            let PathResult::Found(first) =
                path::find_path_opening(src, key, from, place, DEFAULT_SNAP_M, &opens)
            else {
                continue;
            };
            // A sidestep is short: a way round the block is a new way, tried as one.
            if first.points.len() > MAX_SIDESTEP_CORNERS
                || first.length_m > ahead * SIDESTEP_SLACK + REJOIN_PAST_M
            {
                continue;
            }
            // From there back to where the plan was going, the blockers still kept out.
            src.slot.ways = src.slot.ways.wrapping_add(1);
            let PathResult::Found(second) =
                path::find_path_opening(src, key, place, goal, DEFAULT_SNAP_M, &opens)
            else {
                continue;
            };
            // The way back from the rejoin is not a way round the block either: the whole
            // detour adds no more to what remains of the plan than the rejoin itself may be
            // long. (Found in a corridor: one that stood near its end sent the other out by
            // that end and back along the outside, twice the way it had to go.)
            if first.length_m + second.length_m > left + ahead * SIDESTEP_SLACK + REJOIN_PAST_M {
                continue;
            }
            let Some((corners, kinds)) = joined(&first, &second) else {
                continue;
            };
            return Some(match plan {
                Plan::Walk { waypoint } => {
                    // The rest of the lap as it was: only the stretch in hand is a detour.
                    let mut stretches =
                        crate::walk::plan(src, who, entity, waypoint, heights, true)?;
                    if let Some(first_stretch) = stretches.first_mut() {
                        *first_stretch = Stretch::linked(waypoint, corners, kinds);
                    }
                    Found::Walk(stretches)
                }
                Plan::Way { goal } => Found::Way(Steer::linked(goal, corners, kinds)),
            });
        }
    }
    None
}

/// The corners of a way over the mesh, with the link that starts on each of them.
type Corners = (Vec<[f64; 2]>, Vec<Option<gamecraft_sim::LinkStart>>);

/// Two ways joined at the corner they share: the corners and the links that start on them,
/// the shared corner once. `None` with more corners than a plan may have.
fn joined(first: &path::Found, second: &path::Found) -> Option<Corners> {
    let (c1, k1) = (crate::walk::corners(first), crate::walk::link_starts(first));
    let (c2, k2) = (
        crate::walk::corners(second),
        crate::walk::link_starts(second),
    );
    if c1.is_empty() || c2.is_empty() || c1.len() + c2.len() - 1 > MAX_WALK_CORNERS {
        return None;
    }
    let mut kinds = k1;
    kinds.resize(c1.len(), None);
    let mut corners = c1;
    corners.extend(c2.into_iter().skip(1));
    kinds.extend(k2.into_iter().skip(1));
    Some((corners, kinds))
}

/// What holds the character `id`, as the simulation knows it now.
fn held_by(sim: &Sim, id: EntityId) -> Option<EntityId> {
    sim.held_back(id).and_then(|held| held.by)
}

/// A new plan to the goal of the one in hand, with the blockers kept out of the tiles it
/// meets (`walk::plan`, `steer::plan`). `Err` with the reason when the stretch or the way in
/// hand found no way: the order fails and names what holds the character. `None` when there
/// is nothing to plan over.
fn replan(
    src: &mut Source<'_>,
    who: EntityId,
    entity: &Entity,
    plan: Plan,
    heights: Option<&HeightField>,
    what: &str,
) -> Option<Result<Found, String>> {
    src.key = character_agent(entity).ok().and_then(|a| a.key().ok());
    match plan {
        Plan::Walk { waypoint } => {
            let stretches = crate::walk::plan(src, who, entity, waypoint, heights, false)?;
            match stretches.first().and_then(|first| first.blocked.as_deref()) {
                Some(reason) => Some(Err(format!(
                    "held back by {what}: no way round it with it kept out ({reason})"
                ))),
                None => Some(Ok(Found::Walk(stretches))),
            }
        }
        Plan::Way { goal } => {
            let steer = crate::steer::plan(src, who, entity, goal, heights)?;
            match &steer.blocked {
                Some(reason) => Some(Err(format!(
                    "held back by {what}: no way round it with it kept out ({reason})"
                ))),
                None => Some(Ok(Found::Way(steer))),
            }
        }
    }
}

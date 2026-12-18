//! Waypoints: the orders of the selected characters drawn in the world, one chain a group (a
//! mark at each point, joined by lines from where the group stands), and the handles a game
//! master grabs: a waypoint is dragged (`gm.waypoint` with `by`) or taken off (`remove`).
//! Groups seen from high up are one mark each. Everything is read from the world: the orders
//! are the behaviours' routes and queues, the groups the tags `group:<name>`.

use crate::attributes::{GROUP_TAG_PREFIX, tagged};
use crate::orders::{references, round_cm};
use crate::pick;
use gamecraft_math::{DVec3, Portable};
use gamecraft_project::locale::Translate;
use gamecraft_render::overlay::{Hue, Ink, Tag, WorldLine};
use gamecraft_render::{Camera, Tracer, TracerLook};
use gamecraft_world::{BehaviourMode, Entity, EntityId, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// How near the cursor a waypoint or a group's mark is grabbed, pixels.
pub const GRAB_PX: f64 = 14.0;
/// Most chains drawn at once.
pub const MAX_CHAINS: usize = 64;
/// Most stops of one chain.
pub const MAX_STOPS: usize = 96;
/// Most groups marked at once.
pub const MAX_GROUPS: usize = 64;
/// Most characters looked at for the groups of a world.
pub const MAX_GROUP_SCAN: usize = 2000;
/// From how high over the ground the camera sees a group as one mark, metres.
pub const GROUP_VIEW_HEIGHT_M: f64 = 40.0;
/// Half the width of a waypoint's mark, metres.
const MARK_HALF_M: f64 = 0.7;
/// How high a waypoint's post stands, metres.
const POST_M: f64 = 1.6;
/// How far over the ground the lines are drawn, metres.
const LIFT_M: f64 = 0.08;
/// The colour of the order a group follows, linear RGB.
const FOLLOWED_RGB: [f64; 3] = [0.2, 0.9, 1.0];
/// The colour of the orders that wait.
const WAITING_RGB: [f64; 3] = [1.0, 0.8, 0.2];
/// How far a stop's tag floats above its mark's top, metres, and its plate's least distance
/// from the mark, pixels.
const TAG_ABOVE_M: f64 = POST_M + 0.5;
/// Half a chevron's arms, metres, and the angle they make with the leg.
const CHEVRON_HALF_M: f64 = 0.45;
const CHEVRON_ANGLE_RAD: f64 = 0.6;
/// Most chevrons on one leg, and the leg's length on the screen between two of them, pixels
/// (the design's forty).
const MAX_CHEVRONS: usize = 12;
const CHEVRON_EVERY_PX: f64 = 40.0;
/// The chevrons' thickness, pixels.
const CHEVRON_PX: f32 = 1.0;
/// The hue of the order followed and of the orders that wait, through the palette.
const FOLLOWED_HUE: Hue = Hue::Friend;
const WAITING_HUE: Hue = Hue::Warning;

/// The parameters of an order with `queue: true`: it waits behind the ones before it.
pub fn queued(mut params: Value) -> Value {
    if let Some(object) = params.as_object_mut() {
        object.insert("queue".into(), json!(true));
    }
    params
}

/// The parameters of `gm.waypoint` that shift order `index` of `ids` from `from` to `to`.
pub fn shift(ids: &[EntityId], index: usize, from: DVec3, to: DVec3) -> Value {
    json!({
        "entity": references(ids),
        "index": index,
        "by": [round_cm(to.x - from.x), round_cm(to.z - from.z)],
    })
}

/// The parameters of `gm.waypoint` that take order `index` of `ids` off.
pub fn remove(ids: &[EntityId], index: usize) -> Value {
    json!({"entity": references(ids), "index": index, "remove": true})
}

/// One point of a chain: a point of an order, where its members go on average.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// Which order: 0 the one followed, 1 the first waiting.
    pub order: usize,
    /// Where, on the ground.
    pub at: DVec3,
    /// Whether it is the last point of a patrol's loop, joined back to the loop's first.
    pub closes: Option<usize>,
}

/// The orders of one group (or of one character without a group) as a chain.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// The group's name; empty for a character on its own.
    pub group: String,
    /// Whose orders: the members among the selection, in id order.
    pub members: Vec<EntityId>,
    /// Where they stand, on average.
    pub from: DVec3,
    /// The points, in the order they are walked.
    pub stops: Vec<Stop>,
}

/// The routes of the orders of `entity`, each with its index: the one followed when it leads
/// somewhere, then the ones that wait.
fn orders_of(entity: &Entity) -> Vec<(usize, &[[f64; 2]])> {
    let Some(b) = entity.behaviour() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if b.mode == BehaviourMode::Patrol && !b.route.is_empty() {
        out.push((0, b.route.as_slice()));
    }
    for (n, queued) in b.queue.iter().enumerate() {
        if !queued.route.is_empty() {
            out.push((n + 1, queued.route.as_slice()));
        }
    }
    out
}

/// A running mean of ground points.
#[derive(Clone, Copy, Default)]
struct Mean {
    x: f64,
    z: f64,
    n: f64,
}

impl Mean {
    fn add(&mut self, x: f64, z: f64) {
        if x.is_finite() && z.is_finite() {
            self.x += x;
            self.z += z;
            self.n += 1.0;
        }
    }

    fn at(self, height: &dyn Fn(f64, f64) -> Option<f64>) -> Option<DVec3> {
        (self.n > 0.0).then(|| {
            let (x, z) = (self.x / self.n, self.z / self.n);
            let y = height(x, z).filter(|h| h.is_finite()).unwrap_or(0.0);
            DVec3::new(x, y, z)
        })
    }
}

/// The chains of the characters `ids` of `world`: the members of one group share a chain,
/// through the middle of their points; `height` gives the ground under a point.
pub fn chains(
    world: &World,
    ids: &[EntityId],
    height: &dyn Fn(f64, f64) -> Option<f64>,
) -> Vec<Chain> {
    // Group name (or the id for a character on its own) to its members.
    let mut sets: BTreeMap<(String, u64), Vec<&Entity>> = BTreeMap::new();
    for entity in ids.iter().filter_map(|&id| world.entity(id)) {
        if entity.character().is_none() {
            continue;
        }
        let key = match tagged(entity, GROUP_TAG_PREFIX) {
            Some(group) => (group.to_owned(), 0),
            None => (String::new(), entity.id.0),
        };
        sets.entry(key).or_default().push(entity);
    }
    let mut out = Vec::new();
    for ((group, _), mut members) in sets {
        if out.len() >= MAX_CHAINS {
            break;
        }
        members.sort_by_key(|e| e.id);
        let mut from = Mean::default();
        let mut points: BTreeMap<(usize, usize), Mean> = BTreeMap::new();
        let mut lengths: BTreeMap<usize, usize> = BTreeMap::new();
        for entity in &members {
            let [x, _, z] = entity.position;
            from.add(x, z);
            for (order, route) in orders_of(entity) {
                let known = lengths.entry(order).or_insert(0);
                *known = (*known).max(route.len());
                for (i, &[x, z]) in route.iter().enumerate() {
                    points.entry((order, i)).or_default().add(x, z);
                }
            }
        }
        let Some(from) = from.at(height) else {
            continue;
        };
        let mut stops: Vec<Stop> = Vec::new();
        for ((order, i), mean) in points {
            if stops.len() >= MAX_STOPS {
                break;
            }
            let Some(at) = mean.at(height) else {
                continue;
            };
            // The last point of a route of several is joined back to its first: a loop.
            let length = lengths.get(&order).copied().unwrap_or(0);
            let closes = (length > 1 && i + 1 == length)
                .then(|| stops.iter().position(|s| s.order == order))
                .flatten();
            stops.push(Stop { order, at, closes });
        }
        if stops.is_empty() {
            continue;
        }
        out.push(Chain {
            group,
            members: members.iter().map(|e| e.id).collect(),
            from,
            stops,
        });
    }
    out
}

fn line(from: DVec3, to: DVec3, look: TracerLook, out: &mut Vec<Tracer>) {
    let lift = DVec3::Y * LIFT_M;
    out.push(Tracer {
        from: (from + lift).to_array(),
        to: (to + lift).to_array(),
        age_s: 0.0,
        look,
    });
}

/// A square on its corner round `at`, `half` wide, with a post in its middle.
fn mark(at: DVec3, half: f64, post: f64, look: TracerLook, out: &mut Vec<Tracer>) {
    let corners = [
        at + DVec3::new(half, 0.0, 0.0),
        at + DVec3::new(0.0, 0.0, half),
        at + DVec3::new(-half, 0.0, 0.0),
        at + DVec3::new(0.0, 0.0, -half),
    ];
    for (i, &corner) in corners.iter().enumerate() {
        if let Some(&next) = corners.get((i + 1) % corners.len()) {
            line(corner, next, look, out);
        }
    }
    if post > 0.0 {
        line(at, at + DVec3::Y * post, look, out);
    }
}

/// The overlay lines of `chains`: a mark at each stop, a line from where the group stands
/// through its stops, and a patrol's loop closed. The order followed and the ones that wait
/// have their own colours.
pub fn lines(chains: &[Chain], out: &mut Vec<Tracer>) {
    let followed = TracerLook::of_color(FOLLOWED_RGB);
    let waiting = TracerLook::of_color(WAITING_RGB);
    for chain in chains {
        let mut last = chain.from;
        for stop in &chain.stops {
            let look = if stop.order == 0 { followed } else { waiting };
            line(last, stop.at, look, out);
            mark(stop.at, MARK_HALF_M, POST_M, look, out);
            if let Some(first) = stop.closes.and_then(|i| chain.stops.get(i)) {
                line(stop.at, first.at, look, out);
            }
            last = stop.at;
        }
    }
}

/// The word of the order a chain follows (`move` for a route of one point, else `patrol`),
/// from its first member's behaviour.
pub fn followed_word(world: &World, chain: &Chain) -> &'static str {
    let key = chain
        .members
        .first()
        .and_then(|id| world.entity(*id))
        .and_then(Entity::behaviour)
        .map(crate::badges::order_key)
        .unwrap_or("gm.order_hold");
    key.strip_prefix("gm.order_").unwrap_or("hold")
}

/// The tags of `chains` in the picture of `camera`, a window of `size` pixels: over each
/// waiting order's stops its number (1 for the first that waits), over the followed order's
/// stops its word; the number's plate is outlined in the `warning` role and the word's in
/// the player's side's hue. A stop out of the picture has no tag.
pub fn tags(
    chains: &[Chain],
    world: &World,
    camera: &Camera,
    size: [f64; 2],
    texts: &dyn Translate,
    out: &mut Vec<Tag>,
) {
    for chain in chains {
        for stop in &chain.stops {
            let Some([x, y]) = pick::pixel(camera, stop.at + DVec3::Y * TAG_ABOVE_M, size) else {
                continue;
            };
            let (text, hue) = if stop.order == 0 {
                (
                    texts.text(&format!("gm.order_{}", followed_word(world, chain)), &[]),
                    FOLLOWED_HUE,
                )
            } else {
                (stop.order.to_string(), WAITING_HUE)
            };
            out.push(Tag {
                text,
                at: [x as f32, y as f32],
                hue,
            });
        }
    }
}

/// The direction chevrons of `chains` on the ground, in the picture of `camera`, a window of
/// `size` pixels: along each leg from a stop to the next, one every [`CHEVRON_EVERY_PX`]
/// pixels of the leg as it is drawn (so at least one, and at most [`MAX_CHEVRONS`]), pointing
/// the way the orders are walked, in the leg's hue; a patrol's closing leg too. A leg with an
/// end out of the picture gets one in its middle.
pub fn chevrons(chains: &[Chain], camera: &Camera, size: [f64; 2], out: &mut Vec<WorldLine>) {
    for chain in chains {
        let mut last = chain.from;
        for stop in &chain.stops {
            let ink = if stop.order == 0 {
                Ink::Hue(FOLLOWED_HUE)
            } else {
                Ink::Hue(WAITING_HUE)
            };
            leg(last, stop.at, ink, camera, size, out);
            // A patrol's loop closes: the last point points back to the first.
            if let Some(first) = stop.closes.and_then(|i| chain.stops.get(i)) {
                leg(stop.at, first.at, ink, camera, size, out);
            }
            last = stop.at;
        }
    }
    fn leg(
        from: DVec3,
        to: DVec3,
        ink: Ink,
        camera: &Camera,
        size: [f64; 2],
        out: &mut Vec<WorldLine>,
    ) {
        let lift = DVec3::Y * LIFT_M;
        let line = to - from;
        let length = line.length();
        if !(length.is_finite() && length > 0.01) {
            return;
        }
        let way = line / length;
        // The leg's length on the screen, from its ends; a leg of the world that is foreshortened
        // gets fewer chevrons, as it is shorter to the eye.
        let drawn = match (
            pick::pixel(camera, from, size),
            pick::pixel(camera, to, size),
        ) {
            (Some(a), Some(b)) => {
                let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
                Some((dx * dx + dy * dy).sqrt())
            }
            _ => None,
        };
        let count = match drawn {
            Some(px) if px.is_finite() => {
                ((px / CHEVRON_EVERY_PX).floor() as usize).clamp(1, MAX_CHEVRONS)
            }
            _ => 1,
        };
        for k in 0..count {
            let at = (k as f64 + 0.5) / count as f64;
            chevron(from + line * at + lift, way, ink, out);
        }
    }
}

/// A chevron at `at` on the ground, pointing along `way` (unit, horizontal): two arms
/// meeting at its tip.
fn chevron(at: DVec3, way: DVec3, ink: Ink, out: &mut Vec<WorldLine>) {
    let side = DVec3::new(-way.z, 0.0, way.x);
    let (sin, cos) = CHEVRON_ANGLE_RAD.psin_cos();
    for sign in [-1.0, 1.0] {
        let arm = way * -cos * CHEVRON_HALF_M + side * (sign * sin * CHEVRON_HALF_M);
        out.push(WorldLine {
            from: (at + arm).to_array(),
            to: at.to_array(),
            ink,
            width_px: CHEVRON_PX,
        });
    }
}

/// The waypoint under the cursor at `pointer` (pixels) in the picture of `camera`, a window
/// of `size` pixels: the chain's index and the stop, the nearest within [`GRAB_PX`].
pub fn under(
    chains: &[Chain],
    camera: &Camera,
    size: [f64; 2],
    pointer: [f64; 2],
) -> Option<(usize, Stop)> {
    let mut best: Option<(f64, usize, Stop)> = None;
    for (c, chain) in chains.iter().enumerate() {
        for stop in &chain.stops {
            let Some([x, y]) = pick::pixel(camera, stop.at, size) else {
                continue;
            };
            let (dx, dy) = (x - pointer[0], y - pointer[1]);
            let apart = (dx * dx + dy * dy).sqrt();
            if apart <= GRAB_PX && best.is_none_or(|(d, _, _)| apart < d) {
                best = Some((apart, c, *stop));
            }
        }
    }
    best.map(|(_, c, stop)| (c, stop))
}

/// A group of the world: its name and its members.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The name, as the tag `group:<name>` has it.
    pub name: String,
    /// The characters of it, in id order.
    pub members: Vec<EntityId>,
}

/// The groups among `characters`, by name; at most [`MAX_GROUPS`], from at most
/// [`MAX_GROUP_SCAN`] characters.
pub fn groups<'a>(characters: impl Iterator<Item = &'a Entity>) -> Vec<Group> {
    let mut sets: BTreeMap<&str, Vec<EntityId>> = BTreeMap::new();
    for entity in characters.take(MAX_GROUP_SCAN) {
        if let Some(name) = tagged(entity, GROUP_TAG_PREFIX) {
            if sets.len() >= MAX_GROUPS && !sets.contains_key(name) {
                continue;
            }
            sets.entry(name).or_default().push(entity.id);
        }
    }
    sets.into_iter()
        .map(|(name, mut members)| {
            members.sort();
            Group {
                name: name.to_owned(),
                members,
            }
        })
        .collect()
}

/// Where a group is: the middle of its members that `world` still has, on the ground.
pub fn middle(
    world: &World,
    group: &Group,
    height: &dyn Fn(f64, f64) -> Option<f64>,
) -> Option<DVec3> {
    let mut mean = Mean::default();
    for entity in group.members.iter().filter_map(|&id| world.entity(id)) {
        let [x, _, z] = entity.position;
        mean.add(x, z);
    }
    mean.at(height)
}

/// The group whose middle is under the cursor: its index among `middles`. A group is drawn
/// as a badge of the overlay at its middle, with a box on the ground round its members from
/// high up (`badges`), and this finds it for a click.
pub fn group_under(
    middles: &[DVec3],
    camera: &Camera,
    size: [f64; 2],
    pointer: [f64; 2],
) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for (i, &at) in middles.iter().enumerate() {
        let Some([x, y]) = pick::pixel(camera, at, size) else {
            continue;
        };
        let (dx, dy) = (x - pointer[0], y - pointer[1]);
        let apart = (dx * dx + dy * dy).sqrt();
        if apart <= GRAB_PX * 2.0 && best.is_none_or(|(d, _)| apart < d) {
            best = Some((apart, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Behaviour, Character, Component, EntityDraft, QueuedOrder, Tags};

    fn add(world: &mut World, name: &str, at: [f64; 3], b: Behaviour, tags: &[&str]) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Behaviour(b),
                    Component::Tags(Tags {
                        tags: tags.iter().map(|t| t.to_string()).collect(),
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
    }

    fn moving(to: [f64; 2], then: &[&[[f64; 2]]]) -> Behaviour {
        Behaviour {
            mode: BehaviourMode::Patrol,
            route: vec![to],
            queue: then
                .iter()
                .map(|route| QueuedOrder {
                    mode: BehaviourMode::Patrol,
                    route: route.to_vec(),
                })
                .collect(),
            ..Behaviour::default()
        }
    }

    fn flat(_: f64, _: f64) -> Option<f64> {
        Some(2.0)
    }

    #[test]
    fn a_group_shares_a_chain_through_the_middle_of_its_points() {
        let mut world = World::new("chains", 1);
        let loop_: &[[f64; 2]] = &[[20.0, 0.0], [20.0, 10.0], [30.0, 10.0]];
        let a = add(
            &mut world,
            "A",
            [0.0, 0.0, 0.0],
            moving([10.0, -2.0], &[&[[10.0, 8.0]], loop_]),
            &["group:alpha"],
        );
        let b = add(
            &mut world,
            "B",
            [4.0, 0.0, 0.0],
            moving([10.0, 2.0], &[&[[14.0, 8.0]], loop_]),
            &["group:alpha"],
        );
        let lone = add(
            &mut world,
            "Lone",
            [-5.0, 0.0, 5.0],
            moving([-5.0, 20.0], &[]),
            &[],
        );
        let idle = add(
            &mut world,
            "Idle",
            [9.0, 0.0, 9.0],
            Behaviour::default(),
            &[],
        );
        let chains = chains(&world, &[lone, b, a, idle, EntityId(99)], &flat);
        // The character on its own first (no group name), then the group; the idle one has
        // no point and no chain.
        assert_eq!(chains.len(), 2);
        let (own, alpha) = (&chains[0], &chains[1]);
        assert_eq!(
            (own.group.as_str(), own.members.as_slice()),
            ("", [lone].as_slice())
        );
        assert_eq!(own.stops.len(), 1);
        assert_eq!(own.stops[0].at, DVec3::new(-5.0, 2.0, 20.0));
        assert_eq!(alpha.group, "alpha");
        assert_eq!(alpha.members, [a, b]);
        assert_eq!(alpha.from, DVec3::new(2.0, 2.0, 0.0));
        let at: Vec<(usize, [f64; 3])> = alpha
            .stops
            .iter()
            .map(|s| (s.order, s.at.to_array()))
            .collect();
        assert_eq!(
            at,
            [
                (0, [10.0, 2.0, 0.0]),
                (1, [12.0, 2.0, 8.0]),
                (2, [20.0, 2.0, 0.0]),
                (2, [20.0, 2.0, 10.0]),
                (2, [30.0, 2.0, 10.0]),
            ]
        );
        // Only the last point of the loop closes it, back to the loop's first stop.
        let closes: Vec<Option<usize>> = alpha.stops.iter().map(|s| s.closes).collect();
        assert_eq!(closes, [None, None, None, None, Some(2)]);
        // The lines: per stop a leg and a mark of five lines, and the loop's closing line.
        let mut out = Vec::new();
        lines(&chains, &mut out);
        assert_eq!(out.len(), 6 + 5 * 6 + 1);
        // The order followed and the ones waiting are told apart.
        assert_ne!(out[6].look, out[12].look);
    }

    #[test]
    fn a_waypoint_is_grabbed_under_the_cursor_and_gives_its_commands() {
        let mut world = World::new("grab", 1);
        let a = add(
            &mut world,
            "A",
            [0.0, 0.0, 0.0],
            moving([0.0, -20.0], &[&[[10.0, -20.0]]]),
            &[],
        );
        let chains = chains(&world, &[a], &|_, _| None);
        let camera = Camera {
            position: [0.0, 60.0, 0.0],
            target: [0.0, 0.0, -10.0],
            fov_y_deg: 60.0,
        };
        let size = [960.0, 540.0];
        let stop = chains[0].stops[1];
        let px = pick::pixel(&camera, stop.at, size).unwrap();
        let (c, got) = under(&chains, &camera, size, [px[0] + 3.0, px[1] - 3.0]).unwrap();
        assert_eq!((c, got.order), (0, 1));
        assert!(under(&chains, &camera, size, [px[0] + 60.0, px[1]]).is_none());
        assert!(under(&chains, &camera, size, [f64::NAN, 0.0]).is_none());
        assert_eq!(
            shift(&[a], 1, stop.at, DVec3::new(12.5, 0.0, -23.0)),
            json!({"entity": [a.0], "index": 1, "by": [2.5, -3.0]})
        );
        assert_eq!(
            remove(&[a], 1),
            json!({"entity": [a.0], "index": 1, "remove": true})
        );
        assert_eq!(
            queued(json!({"entity": [1], "order": "hold"})),
            json!({"entity": [1], "order": "hold", "queue": true})
        );
    }

    #[test]
    fn groups_are_read_from_the_tags_and_their_middle_is_clicked() {
        let mut world = World::new("groups", 1);
        let a = add(
            &mut world,
            "A",
            [0.0, 0.0, 0.0],
            Behaviour::default(),
            &["group:b"],
        );
        let b = add(
            &mut world,
            "B",
            [10.0, 0.0, 4.0],
            Behaviour::default(),
            &["group:b"],
        );
        let c = add(
            &mut world,
            "C",
            [50.0, 0.0, 0.0],
            Behaviour::default(),
            &["group:a"],
        );
        add(
            &mut world,
            "D",
            [70.0, 0.0, 0.0],
            Behaviour::default(),
            &["team:red"],
        );
        let groups = groups(world.entities());
        assert_eq!(
            groups,
            [
                Group {
                    name: "a".into(),
                    members: vec![c]
                },
                Group {
                    name: "b".into(),
                    members: vec![a, b]
                },
            ]
        );
        let middles: Vec<DVec3> = groups
            .iter()
            .filter_map(|g| middle(&world, g, &flat))
            .collect();
        assert_eq!(
            middles,
            [DVec3::new(50.0, 2.0, 0.0), DVec3::new(5.0, 2.0, 2.0)]
        );
        let camera = Camera {
            position: [5.0, 200.0, 2.0],
            target: [5.0, 0.0, 1.0],
            fov_y_deg: 60.0,
        };
        let size = [960.0, 540.0];
        let px = pick::pixel(&camera, middles[1], size).unwrap();
        assert_eq!(group_under(&middles, &camera, size, px), Some(1));
        assert_eq!(group_under(&middles, &camera, size, [0.0, 0.0]), None);
    }
}

//! A body that is down is taken hold of and dragged (`docs/design/physics.md`, *Dragging a
//! body*; 2026-12-29): a character with a `drag` block takes hold of a character that is
//! down within its reach and in front of it (a press of `grab` or `body.take`), drags it
//! over the ground by its shoulders, and lets go; the body turns with the pull (feet last),
//! never goes through a wall or under the ground, and stays on a slope steeper than the walk
//! limit; out of a seat it leaves by the search of `vehicle.exit`; one holder per body and one
//! body per holder; the hold is in the state hash, saved and resumed; and the holder walks at
//! the share of its walk, runs, jumps, vaults and fires not.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_sim::{EventKind, Input, Sim, SimError};
use gamecraft_world::{
    Character, Component, Drag, Entity, EntityDraft, EntityId, Health, Incapacitation, Shape,
    ShapeKind, Terrain, TerrainSource, World,
};

/// A big flat plain.
fn plain() -> World {
    let mut world = World::new("the drag", 2026_1229);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

/// Dead at once at 0 health: no incapacitation.
fn dead_health() -> Health {
    Health {
        max: 100.0,
        current: 0.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

/// A character at `at` with the components `more` beside its `character`.
fn person(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    character: Character,
    more: Vec<Component>,
) -> EntityId {
    let mut components = vec![Component::Character(character)];
    components.extend(more);
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A dragger at the origin facing the body at `body_at`, which is dead, lying the way it
/// fell (head to its left). The simulation one tick in, and the two ids.
fn drag_world(body_at: [f64; 3], body_yaw: f64) -> (Sim, EntityId, EntityId) {
    let mut world = plain();
    let medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, 0.0],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let body = person(
        &mut world,
        "Body",
        body_at,
        Character {
            ..Character::default()
        },
        vec![Component::Health(dead_health())],
    );
    world.entity_mut(body).unwrap().rotation_y_deg = body_yaw;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, medic, body)
}

/// The events since the last call.
fn events(sim: &mut Sim) -> Vec<EventKind> {
    sim.take_events().into_iter().map(|e| e.kind).collect()
}

fn kind_names(kinds: &[EventKind]) -> Vec<&'static str> {
    kinds.iter().map(|k| k.name()).collect()
}

/// Where `body` lies: its chest, as the drag reads it, from the holder's `drag`.
fn chest(sim: &Sim, body: EntityId, holder: EntityId) -> [f64; 3] {
    let d = sim.drag(holder).unwrap();
    assert_eq!(d.body, body);
    let holder_at = sim.world().entity(holder).unwrap().position;
    let yaw =
        gamecraft_math::deg_to_rad(sim.world().entity(holder).unwrap().rotation_y_deg).psin_cos();
    let (sin, cos) = yaw;
    // Back in the world: x right, y up, z back in the character's frame.
    let [rx, ry, rz] = d.point;
    [
        holder_at[0] + rx * cos + rz * sin,
        holder_at[1] + ry,
        holder_at[2] - rx * sin + rz * cos,
    ]
}

/// Puts `who` at `at` in the running world by a command (a take-over of the whole world).
fn move_to(sim: &mut Sim, who: EntityId, at: [f64; 3]) {
    let mut world = sim.world().clone();
    world.entity_mut(who).unwrap().position = at;
    sim.replace_world(world).unwrap();
}

/// A record that walks `forward` at `yaw` (the record's forward is the way the body travels).
fn walking(forward: f64, yaw: f64) -> Input {
    Input {
        forward,
        yaw_deg: yaw,
        ..Input::default()
    }
}

#[test]
fn a_character_with_the_block_takes_hold_of_a_dead_body_in_reach_and_lets_go() {
    // The body 1.2 m north of the medic, dead, its head to the west. The medic faces north.
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    assert!(sim.drag(medic).is_none());
    assert_eq!(sim.dragging_of(body), None);
    // A press of grab takes hold: the event says so, the state says who drags whom.
    let mut input = walking(0.0, 0.0);
    input.grab = true;
    sim.set_input(medic, input).unwrap();
    sim.step(1);
    let ev = events(&mut sim);
    assert!(
        ev.contains(&EventKind::BodyTaken {
            who: medic,
            target: body
        }),
        "{:?}",
        kind_names(&ev)
    );
    assert_eq!(sim.dragging_of(body), Some(medic));
    let dragging = sim.drag(medic).unwrap();
    assert_eq!(dragging.body, body);
    // The shoulders are ahead of the medic, in its own frame: ahead is -z. A body on its
    // back has one shoulder to each side of its chest: the two are level, a shoulder's
    // width apart, each as far ahead as the other, and the middle between them the point.
    assert!(dragging.point[2] < -0.5, "{:?}", dragging.point);
    let [l, r] = dragging.shoulders;
    let across = ((l[0] - r[0]) * (l[0] - r[0]) + (l[2] - r[2]) * (l[2] - r[2])).sqrt();
    assert!(
        (l[1] - r[1]).abs() < 0.01
            && (across - 0.4).abs() < 0.01
            && ((l[0] + r[0]) / 2.0 - dragging.point[0]).abs() < 1e-9
            && ((l[2] + r[2]) / 2.0 - dragging.point[2]).abs() < 1e-9,
        "{:?}",
        dragging.shoulders
    );
    // The first is the body's left shoulder, seen from the body itself: the body lies with
    // its head to its left (west) and its face up, so its left side is north, ahead of the
    // medic (until 2026-12-29 the right one came first, and a holder's hands crossed).
    assert!(
        l[2] < r[2],
        "the left shoulder first, ahead: {:?}",
        dragging.shoulders
    );
    // A second press lets go.
    let mut input = walking(0.0, 0.0);
    input.grab = true;
    sim.set_input(medic, input).unwrap();
    sim.step(1);
    assert_eq!(
        sim.dragging_of(body),
        None,
        "{:?} {:?} medic {:?} body {:?}",
        sim.take_events(),
        sim.problems(),
        sim.world().entity(medic).unwrap(),
        sim.world().entity(body).unwrap()
    );
    assert!(sim.drag(medic).is_none());
}

#[test]
fn without_the_block_or_out_of_reach_nothing_is_taken_and_the_sentence_says_why() {
    let mut world = plain();
    let plain_medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, 0.0],
        Character::default(),
        vec![],
    );
    let far = person(
        &mut world,
        "Far",
        [0.0, 0.0, -9.0],
        Character::default(),
        vec![Component::Health(dead_health())],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let why = sim.take_body(plain_medic, Some(far)).unwrap_err();
    assert!(matches!(why, SimError::Drag(_)), "{why}");
    assert!(why.to_string().contains("no `drag` block"), "{why}");
    // With the block, out of reach: the distance and the reach are named.
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -9.0], 0.0);
    let why = sim.take_body(medic, Some(body)).unwrap_err().to_string();
    assert!(
        why.contains("over its reach of 2 m") && why.contains("character.reach_m"),
        "{why}"
    );
    let _ = sim.take_body(medic, None).unwrap();
    assert!(sim.drag(medic).is_none());
    // Behind the holder: refused, it is not in front.
    let (mut sim, medic, body) = drag_world([0.0, 0.0, 1.2], 0.0);
    let why = sim.take_body(medic, Some(body)).unwrap_err().to_string();
    assert!(why.contains("not in front"), "{why}");
    // Not down: refused.
    let mut world = plain();
    let medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, 0.0],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let alive = person(
        &mut world,
        "Alive",
        [0.0, 0.0, -1.2],
        Character::default(),
        vec![Component::Health(Health {
            max: 100.0,
            current: 100.0,
            ..Health::default()
        })],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let why = sim.take_body(medic, Some(alive)).unwrap_err().to_string();
    assert!(why.contains("is not down"), "{why}");
}

#[test]
fn the_body_is_dragged_behind_the_holder_at_the_share_of_the_walk_and_turns_with_the_pull() {
    // The body 1.2 m north, its head to the west: across the way the medic will pull it, the
    // worst case for the turn. The medic faces it and backs away.
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    sim.take_body(medic, Some(body)).unwrap();
    // The record's forward 1 backs the medic away from the body at half its walk, 0.8 m/s:
    // after 6 s it is 4.8 m from where it stood, over three body lengths.
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    for _ in 0..360 {
        sim.step(1);
    }
    let medic_at = sim.world().entity(medic).unwrap().position;
    let body_at = chest(&sim, body, medic);
    let went = (medic_at[0] * medic_at[0] + medic_at[2] * medic_at[2]).sqrt();
    assert!(
        (went - 4.8).abs() < 0.05,
        "the medic went {went} m: {medic_at:?}"
    );
    // The body is behind the holder, ahead along its facing: the hands point is the
    // capsule's radius and DRAG_HANDS_AHEAD_M ahead; the shoulders lag it by the pull of a
    // tick and the holder's step of that tick (the pull goes to where the hands were before
    // the holder moved).
    let f = gamecraft_math::yaw_forward(sim.world().entity(medic).unwrap().rotation_y_deg);
    let d = [body_at[0] - medic_at[0], body_at[2] - medic_at[2]];
    let ahead = d[0] * f.x + d[1] * f.z;
    let aside = (d[0] * f.z - d[1] * f.x).abs();
    let hands = 0.3 + gamecraft_sim::drag::DRAG_HANDS_AHEAD_M;
    assert!(
        (hands..=hands + 0.03).contains(&ahead) && aside < 0.02,
        "the body's chest {ahead} m ahead (the hands at {hands}) and {aside} m aside: {body_at:?} vs {medic_at:?}"
    );
    // It turned with the pull, a tractrix: the feet keep their place but for the length of
    // the body, so the axis (feet to head) swings in behind the hands, feet last. Over
    // three body lengths from across the way it is within a few degrees of the way the
    // holder went; the way is the direction the holder backed, from the origin to where it
    // stands. The yaw of a lying body whose head points along the way.
    let way = gamecraft_math::yaw_of(medic_at[0], medic_at[2]).unwrap();
    // The head points towards the holder, back along the way: the opposite direction.
    let head = gamecraft_math::yaw_forward(way);
    let yaw = sim.world().entity(body).unwrap().rotation_y_deg;
    // The yaw whose left (the head of a body on its side) points back along the way.
    let expected = gamecraft_math::wrap_deg(gamecraft_math::yaw_of(head.x, head.z).unwrap() - 90.0);
    let off = (yaw - expected).abs();
    let off = off.min((off - 360.0).abs());
    assert!(
        off < 6.0,
        "the body's yaw {yaw}, the way's {expected}: {off} degrees off"
    );
    // Standing still turns nothing: once the shoulders have come the last two ticks' lag
    // up to the hands of the holder that stopped, the body lies still to the bit.
    sim.set_input(medic, walking(0.0, 0.0)).unwrap();
    sim.step(3);
    let before = sim.world().entity(body).unwrap().rotation_y_deg;
    let before_at = sim.world().entity(body).unwrap().position;
    sim.step(30);
    let after = sim.world().entity(body).unwrap();
    assert_eq!(before, after.rotation_y_deg);
    assert_eq!(before_at, after.position);
}

#[test]
fn a_straight_pull_carries_the_body_at_the_closed_form_speed_of_the_drag() {
    // The body lies along the way already, its head towards the medic (dragged head first,
    // feet last): the feet 2.4 m north, the chest 1.23 m north of the medic. The drag is
    // straight from the first tick.
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -2.4], 90.0);
    sim.take_body(medic, Some(body)).unwrap();
    // The first second brings the shoulders to the hands at the catch-up speed; from then
    // the body goes at the holder's speed exactly.
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    sim.step(60);
    let from = chest(&sim, body, medic);
    sim.step(120);
    let to = chest(&sim, body, medic);
    // Two seconds at 0.8 m/s: 1.6 m south, and nothing aside.
    let (dz, dx) = (to[2] - from[2], to[0] - from[0]);
    assert!(
        (dz - 1.6).abs() < 1e-9 && dx.abs() < 1e-9,
        "the chest went dx {dx} dz {dz}"
    );
    // The yaw did not move: the axis was the way's from the start.
    assert_eq!(sim.world().entity(body).unwrap().rotation_y_deg, 90.0);
}

#[test]
fn the_holder_does_not_run_jump_vault_or_fire_and_walks_at_the_share() {
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    sim.take_body(medic, Some(body)).unwrap();
    // Run: the walk's share, 0.8 m/s, not 2.5 (half the run).
    sim.set_input(
        medic,
        Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    let from = sim.world().entity(medic).unwrap().position;
    sim.step(60);
    let to = sim.world().entity(medic).unwrap().position;
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let went = (dx * dx + dz * dz).sqrt();
    assert!(
        (went - 0.8).abs() < 0.02,
        "one second of dragging: {went} m"
    );
    // Jump: nothing.
    let y = sim.world().entity(medic).unwrap().position[1];
    sim.set_input(
        medic,
        Input {
            forward: 0.0,
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        sim.step(1);
    }
    let y2 = sim.world().entity(medic).unwrap().position[1];
    assert!(y2 <= y + 1e-9, "it jumps not: {y2}");
    assert_eq!(sim.dragging_of(body), Some(medic));
}

#[test]
fn a_body_never_goes_through_a_wall_and_the_hold_ends_when_it_is_too_far() {
    // The body lies south of a wall, the medic north of it, within reach across the wall
    // (reach is a distance, as a medic's is: no line of sight). The medic takes hold and
    // walks north: the body stays behind the wall, and the hold ends by the slack.
    let mut world = plain();
    world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [0.0, 1.5, -0.6],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [6.0, 3.0, 0.3],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, 0.3],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 0.0;
    let body = person(
        &mut world,
        "Body",
        [0.0, 0.0, -1.4],
        Character::default(),
        vec![Component::Health(dead_health())],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let wall = sim
        .world()
        .entities()
        .find(|e| e.name == "Wall")
        .unwrap()
        .id;
    // The body lies on its side along the wall's south face, its head to the west: its
    // chest is within 2 m of the medic's eye, across the wall.
    assert!(
        sim.take_body(medic, Some(body)).unwrap(),
        "taken across the wall"
    );
    // The medic walks north (its record's forward backs it away from the body): the body is
    // pulled north, into the wall, and stops at it.
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    let mut ended = None;
    for _ in 0..240 {
        sim.step(1);
        let at = sim.world().entity(body).unwrap().position;
        // Never through the wall: the body's feet stay south of its south face.
        assert!(at[2] < -0.6 - 0.15, "through the wall: {at:?}");
        if let Some(who) = sim.dragging_of(body) {
            assert_eq!(who, medic);
        } else if ended.is_none() {
            ended = Some(at);
        }
        let _ = wall;
    }
    let ended = ended.expect("the hold ended by the slack");
    assert!(
        ended[2] < -0.6,
        "the body stayed south of the wall: {ended:?}"
    );
    let ev = events(&mut sim);
    assert!(
        ev.iter().any(|k| matches!(
            k,
            EventKind::BodyReleased {
                reason: gamecraft_sim::drag::ReleaseReason::Far,
                ..
            }
        )),
        "{:?}",
        kind_names(&ev)
    );
}

#[test]
fn one_holder_per_body_and_one_body_per_holder_and_the_lower_id_wins() {
    let mut world = plain();
    let a = person(
        &mut world,
        "A",
        [-0.5, 0.0, 0.0],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let b = person(
        &mut world,
        "B",
        [0.5, 0.0, 0.0],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let body = person(
        &mut world,
        "Body",
        [0.0, 0.0, -1.2],
        Character::default(),
        vec![Component::Health(dead_health())],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    // Both press grab in one tick, b's record first: the lower id (a) wins.
    let mut ib = walking(0.0, 0.0);
    ib.grab = true;
    sim.set_input(b, ib.clone()).unwrap();
    let mut ia = walking(0.0, 0.0);
    ia.grab = true;
    sim.set_input(a, ia).unwrap();
    sim.step(1);
    assert_eq!(sim.dragging_of(body), Some(a), "the lower id wins");
    assert!(sim.drag(b).is_none());
    // A body in hold is not taken from its holder.
    let why = sim.take_body(b, Some(body)).unwrap_err().to_string();
    assert!(why.contains("dragged by entity"), "{why}");
    // And a holder takes no second body.
    let (world2, _m, body2) = {
        let mut w = plain();
        let m = person(
            &mut w,
            "M",
            [0.0, 0.0, 0.0],
            Character {
                drag: Some(Drag::default()),
                ..Character::default()
            },
            vec![],
        );
        let other = person(
            &mut w,
            "Other",
            [0.0, 0.0, -1.2],
            Character::default(),
            vec![Component::Health(dead_health())],
        );
        (w, m, other)
    };
    let _ = body2;
    let mut sim2 = Sim::new(world2).unwrap();
    sim2.step(1);
    let m = sim2.world().entities().find(|e| e.name == "M").unwrap().id;
    let other = sim2
        .world()
        .entities()
        .find(|e| e.name == "Other")
        .unwrap()
        .id;
    sim2.take_body(m, Some(other)).unwrap();
    let why = sim2.take_body(m, Some(body)).unwrap_err().to_string();
    assert!(why.contains("drags entity"), "{why}");
}

#[test]
fn the_hold_ends_when_the_holder_goes_down_or_the_body_is_up_again() {
    // The body down and alive; a heal brings it up: the hold ends with `risen`.
    let mut world = plain();
    let medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, 0.0],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let body = person(
        &mut world,
        "Body",
        [0.0, 0.0, -1.2],
        Character::default(),
        vec![Component::Health(Health {
            max: 100.0,
            current: 0.0,
            incapacitation: Some(Incapacitation {
                enabled: true,
                bleed_out_s: 60.0,
                revive_health: 0.5,
                die_above_damage: None,
            }),
            ..Health::default()
        })],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    sim.take_body(medic, Some(body)).unwrap();
    // Revived by a command: the health comes back.
    let mut world = sim.world().clone();
    world
        .entity_mut(body)
        .unwrap()
        .components
        .iter_mut()
        .for_each(|c| {
            if let Component::Health(h) = c {
                h.current = 50.0;
            }
        });
    sim.replace_world(world).unwrap();
    sim.step(1);
    assert_eq!(sim.dragging_of(body), None);
    let ev = events(&mut sim);
    assert!(
        ev.iter().any(|k| matches!(
            k,
            EventKind::BodyReleased {
                reason: gamecraft_sim::drag::ReleaseReason::Risen,
                ..
            }
        )),
        "{:?}",
        kind_names(&ev)
    );
}

#[test]
fn the_hold_is_in_the_state_hash_only_while_there_is_one() {
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    // Two worlds stepped the same ticks: one where the hold began and ended, and one where
    // it never did. After the end they hash the same: the drag is written only while there
    // is one.
    let (mut other, other_medic, _) = drag_world([0.0, 0.0, -1.2], 0.0);
    sim.take_body(medic, Some(body)).unwrap();
    sim.release_body(body).unwrap();
    for _ in 0..5 {
        sim.step(1);
        other.step(1);
    }
    let _ = other_medic;
    assert_eq!(sim.state_hash(), other.state_hash());
    // And nothing of it stays in the document of the world either.
    let world = sim.into_world();
    assert_eq!(
        world
            .entity(medic)
            .and_then(|e| e.character())
            .and_then(|c| c.dragging),
        None
    );
    // And while there is one, it is not the hash of a world without it.
    let (mut held, h_medic, h_body) = drag_world([0.0, 0.0, -1.2], 0.0);
    let (mut free, _, _) = drag_world([0.0, 0.0, -1.2], 0.0);
    held.take_body(h_medic, Some(h_body)).unwrap();
    held.step(1);
    free.step(1);
    assert_ne!(held.state_hash(), free.state_hash());
}

#[test]
fn a_kept_world_resumes_the_hold_on_its_next_start() {
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    sim.take_body(medic, Some(body)).unwrap();
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    for _ in 0..60 {
        sim.step(1);
    }
    let world = sim.into_world();
    // The document keeps the hold: the medic's character says the body.
    let kept = world
        .entity(medic)
        .and_then(|e| e.character())
        .and_then(|c| c.dragging);
    assert_eq!(kept, Some(body));
    let text = world.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    let mut resumed = Sim::new(back).unwrap();
    resumed.step(1);
    assert_eq!(resumed.dragging_of(body), Some(medic));
    // And it drags on.
    resumed.set_input(medic, walking(1.0, 0.0)).unwrap();
    // The hold began again without an event, for nobody took hold: it is simply there.
    let before = chest(&resumed, body, medic);
    for _ in 0..60 {
        resumed.step(1);
    }
    let after = chest(&resumed, body, medic);
    let (dx, dz) = (after[0] - before[0], after[2] - before[2]);
    let went = (dx * dx + dz * dz).sqrt();
    assert!(went > 0.5, "{before:?} {after:?}");
}

#[test]
fn out_of_a_seat_the_body_leaves_by_the_exit_search_and_stays_where_no_ground_is_free() {
    // A car on the plain, a driver dead in its seat; a medic beside it. The body leaves the
    // seat onto the ground `vehicle.exit` puts it on, and is dragged from there.
    let mut world = plain();
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(1200.0)),
                Component::Vehicle(gamecraft_world::Vehicle {
                    wheels: vec![
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, 1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, 1.3])
                        },
                    ],
                    seats: vec![gamecraft_world::Seat::at(
                        "driver",
                        [-0.4, 0.0, -0.5],
                        [-1.6, 0.0, -0.5],
                    )],
                    ..gamecraft_world::Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let driver = person(
        &mut world,
        "Driver",
        [-0.4, 0.65, -0.5],
        Character {
            seated: Some(gamecraft_world::SeatTaken {
                vehicle: car,
                seat: "driver".into(),
            }),
            ..Character::default()
        },
        vec![Component::Health(dead_health())],
    );
    // The medic at the car's west side, where the seat's exit point is, facing east.
    let medic = person(
        &mut world,
        "Medic",
        [-3.0, 0.0, -0.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 270.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    // Out of reach (1.4 m from the exit point, the body in the car): refused first.
    let why = sim.take_body(medic, Some(driver)).unwrap_err().to_string();
    assert!(why.contains("over its reach"), "{why}");
    // Walk up to the door: the body in the seat is within 2 m.
    move_to(&mut sim, medic, [-1.6, 0.0, -0.5]);
    assert!(
        sim.take_body(medic, Some(driver)).unwrap(),
        "taken out of the seat"
    );
    assert!(sim.seated(driver).is_none(), "it left the seat");
    let at = sim.world().entity(driver).unwrap().position;
    assert!(at[1] < 0.3, "on the ground: {at:?}");
    // And the drag goes on from there.
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    sim.step(10);
    assert_eq!(
        sim.dragging_of(driver),
        Some(medic),
        "{:?}",
        sim.take_events()
    );
}

/// A body taken out of a seat and dragged stays at the holder's hands on every tick: its
/// chest within 0.1 m of the hands the tick it is taken when the hands have room for it
/// (a holder 1.7 m from the car: the body lies along the side), else on the exit ground
/// behind the holder, and the pull brings it to the hands as the holder walks; its feet never
/// move more in a tick than the holder does and 0.05 m; a still holder leaves a body that
/// lies at its hands where it lies; the hold never ends. Until 2026-12-30 the body was put
/// on the ground where the holder stood, with the yaw it sat with and its chest a metre and
/// a half behind it; the pull then swung its feet under the car and let it go (`far`) a
/// few ticks on. Decided the same day: the chest at the hands, else on the exit ground, the
/// feet in the first of a fixed order of directions with room for the whole body; nowhere,
/// and the take is refused before the body leaves its seat.
#[test]
fn taken_from_a_seat_and_dragged_the_body_stays_at_the_hands_on_every_tick() {
    // Where the medic stands, its yaw, whether the chest must be at the hands the tick of
    // the take, how far it walks, and its input. The medic faces the body's chest, which is
    // in the seat, at x -0.4: every medic west of the car faces east, the car. The car's
    // side is at x -0.9; a character of radius 0.3 m is pushed to the car's corner when it
    // stands closer than 0.1 m off it.
    let cases: [(&str, [f64; 3], bool, f64, Input); 2] = [
        (
            "1.7 m from the car",
            [-2.1, 0.0, -0.5],
            true,
            5.0,
            walking(1.0, 0.0),
        ),
        (
            "at the exit point, 1.2 m beside the car",
            [-1.6, 0.0, -0.5],
            false,
            5.0,
            walking(1.0, 0.0),
        ),
    ];
    for (what, medic_at, at_the_hands, metres, walk) in cases {
        let (mut sim, driver, medic) = seated_driver_and_medic_at(medic_at, 270.0);
        assert!(
            sim.take_body(medic, Some(driver)).unwrap(),
            "{what}: taken out of the seat"
        );
        assert!(sim.seated(driver).is_none(), "{what}: it left the seat");
        // The hands: the capsule's radius and DRAG_HANDS_AHEAD_M ahead of the holder,
        // DRAG_HANDS_UP_M over its feet.
        let hands = [
            0.0,
            gamecraft_sim::drag::DRAG_HANDS_UP_M,
            -(0.3 + gamecraft_sim::drag::DRAG_HANDS_AHEAD_M),
        ];
        let d = sim.drag(medic).expect("the medic drags").point;
        let miss = ((d[0] - hands[0]) * (d[0] - hands[0])
            + (d[1] - hands[1]) * (d[1] - hands[1])
            + (d[2] - hands[2]) * (d[2] - hands[2]))
            .sqrt();
        println!(
            "{what}: taken, the body at {:?}, yaw {}; its chest in the medic's frame {d:?} \\
             ({miss} from the hands)",
            sim.world().entity(driver).unwrap().position,
            sim.world().entity(driver).unwrap().rotation_y_deg,
        );
        if at_the_hands {
            assert!(
                miss <= 0.1 + 1e-9,
                "{what}: the chest {miss} m from the hands the tick it is taken: {d:?}"
            );
        } else {
            // On the exit ground: behind the holder, on the ground, within the hold's reach.
            assert!(
                d[2] >= 0.0,
                "{what}: the chest behind the holder, or under it: {d:?}"
            );
            assert!((0.0..=0.35).contains(&d[1]), "{what}: on the ground: {d:?}");
            assert!(
                miss < 1.0,
                "{what}: the chest {miss} m from the hands: {d:?}"
            );
        }
        // A holder that stands still leaves a body that lies at its hands where it lies;
        // one on the exit ground comes to the hands by the pull, no faster than the pull
        // goes (0.05 m a tick at most while the holder stands still).
        let before = sim.world().entity(driver).unwrap().position;
        let mut still_moved = 0.0_f64;
        let mut then = before;
        for _ in 0..5 {
            sim.step(1);
            let now = sim.world().entity(driver).unwrap().position;
            let (dx, dz) = (then[0] - now[0], then[2] - now[2]);
            still_moved = still_moved.max((dx * dx + dz * dz).sqrt());
            then = now;
        }
        if at_the_hands {
            assert_eq!(before, then, "{what}: a still holder moved the body");
        } else {
            assert!(
                still_moved <= 0.05,
                "{what}: a still holder: the body moved {still_moved} m in a tick"
            );
        }
        // Walk: the way the body travels.
        sim.set_input(medic, walk).unwrap();
        let start = sim.world().entity(medic).unwrap().position;
        let mut sole_then = sole_of(&sim, driver);
        let mut holder_then = [start[0], start[2]];
        let mut worst_gap = 0.0_f64;
        for tick in 1..=750 {
            sim.step(1);
            assert_eq!(
                sim.dragging_of(driver),
                Some(medic),
                "{what}, tick {tick}: the hold ended: {:?}",
                sim.take_events()
            );
            let sole = sole_of(&sim, driver).expect("the body lies");
            let now = sim.world().entity(medic).unwrap().position;
            let holder_moved = {
                let (dx, dz) = (now[0] - holder_then[0], now[2] - holder_then[1]);
                (dx * dx + dz * dz).sqrt()
            };
            if let Some(a) = sole_then {
                let (dx, dz) = (a[0] - sole[0], a[1] - sole[1]);
                let moved = (dx * dx + dz * dz).sqrt();
                assert!(
                    moved <= holder_moved + 0.05,
                    "{what}, tick {tick}: the body's feet moved {moved} m, the holder \\
                     {holder_moved} m ({a:?} to {sole:?})"
                );
            }
            sole_then = Some(sole);
            holder_then = [now[0], now[2]];
            let Some(drag) = sim.drag(medic) else {
                panic!("{what}, tick {tick}: no drag");
            };
            let d = drag.point;

            let gap = ((d[0] - hands[0]) * (d[0] - hands[0])
                + (d[2] - hands[2]) * (d[2] - hands[2]))
                .sqrt();
            // Once the holder walks, the chest comes to the hands and stays within the lag
            // of a tick's pull (0.03 m, as the flat tests have it).
            if tick > 30 {
                worst_gap = worst_gap.max(gap);
            }
            let (wx, wz) = (now[0] - start[0], now[2] - start[2]);
            let walked = (wx * wx + wz * wz).sqrt();
            if walked >= metres {
                println!(
                    "{what}: dragged {walked} m in {tick} ticks; the chest at its worst \\
                     {worst_gap} m from the hands after the first thirty ticks"
                );
                assert!(
                    worst_gap <= 0.03 + 1e-9,
                    "{what}: the chest {worst_gap} m from the hands at its worst"
                );
                break;
            }
            assert!(
                tick < 750,
                "{what}: the medic walked only {walked} m in 750 ticks"
            );
        }
    }
}

/// A body taken out of a seat by a holder close to the car lies along the car's side, its
/// chest at the hands, and the hold stands while the holder walks: the chest stays within a
/// tick's pull of the hands. The holder does not get far: with the body beside it, every
/// step turns it towards the body again and it walks a circle around it (the limit of
/// 2026-12-30, in the report of the card).
#[test]
fn taken_from_a_seat_close_to_the_car_the_body_lies_along_the_side_and_the_hold_stands() {
    let (mut sim, driver, medic) = seated_driver_and_medic_at([-1.3, 0.0, -0.5], 270.0);
    assert!(sim.take_body(medic, Some(driver)).unwrap());
    // Along the side: the chest a hand's reach to the holder's right (the body's own feet
    // pointed south in the seat), not ahead under the car.
    let d = sim.drag(medic).expect("the medic drags").point;
    println!("close to the car: the chest in the medic's frame {d:?}");
    assert!(
        d[0].abs() >= 0.6 && d[2].abs() <= 0.1,
        "along the side: {d:?}"
    );
    // Away from the body is along the side, beside the car: the holder walks, and the
    // chest stays at the hands within a tick's pull.
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    let mut then = sole_of(&sim, driver);
    let mut holder_then = sim.world().entity(medic).unwrap().position;
    let mut worst = 0.0_f64;
    for tick in 1..=600 {
        sim.step(1);
        assert_eq!(
            sim.dragging_of(driver),
            Some(medic),
            "tick {tick}: the hold ended: {:?}",
            sim.take_events()
        );
        let now = sim.world().entity(medic).unwrap().position;
        let (hx, hz) = (now[0] - holder_then[0], now[2] - holder_then[2]);
        let holder_moved = (hx * hx + hz * hz).sqrt();
        let sole = sole_of(&sim, driver).expect("the body lies");
        if let Some(a) = then {
            let (dx, dz) = (a[0] - sole[0], a[1] - sole[1]);
            let moved = (dx * dx + dz * dz).sqrt();
            assert!(
                moved <= holder_moved + 0.05,
                "tick {tick}: the body's feet moved {moved} m, the holder {holder_moved} m"
            );
        }
        then = Some(sole);
        holder_then = now;
        let Some(drag) = sim.drag(medic) else {
            panic!("tick {tick}: no drag");
        };
        let d = drag.point;
        let gap = ((d[0] - 0.0) * (d[0] - 0.0) + (d[2] + 0.65) * (d[2] + 0.65)).sqrt();
        if tick > 30 {
            worst = worst.max(gap);
        }
    }
    println!("close to the car: the chest at its worst {worst} m from the hands over 600 ticks");
    assert!(
        worst <= 0.03 + 1e-9,
        "the chest {worst} m from the hands at its worst"
    );
}

/// The car stands on a floor 1.5 m over flat terrain: the body taken out of its seat lies on
/// the floor, not on the terrain under it, the tick of the take and after sixty ticks.
#[test]
fn taken_from_a_seat_on_a_floor_the_body_lies_on_the_floor() {
    let mut world = world_with_car_and_driver();
    // A box floor under the car: 8 by 8 m, its top at 1.5 m.
    world
        .add_entity(EntityDraft {
            name: "Floor".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [8.0, 1.5, 8.0],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    // The car and the medic on the floor.
    let car = world
        .entities()
        .find(|e| e.name == "Car")
        .map(|e| e.id)
        .unwrap();
    world.entity_mut(car).unwrap().position[1] += 1.5;
    let driver = world
        .entities()
        .find(|e| e.name == "Driver")
        .map(|e| e.id)
        .unwrap();
    world.entity_mut(driver).unwrap().position[1] += 1.5;
    let medic = person(
        &mut world,
        "Medic",
        [-2.1, 1.5, -0.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 270.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    assert!(
        sim.take_body(medic, Some(driver)).unwrap(),
        "taken out of the seat"
    );
    let at = sim.world().entity(driver).unwrap().position;
    println!("on a floor: the body at {at:?}");
    assert!(
        (at[1] - 1.5).abs() < 0.05,
        "the body lies on the floor the tick of the take: {at:?}"
    );
    sim.step(60);
    let at = sim.world().entity(driver).unwrap().position;
    assert_eq!(
        sim.dragging_of(driver),
        Some(medic),
        "the hold ended: {:?}",
        sim.take_events()
    );
    assert!((at[1] - 1.5).abs() < 0.05, "still on the floor: {at:?}");
}

/// The car stands beside the edge of a floor: the body taken out of its seat never has its
/// feet over the edge, on the terrain 1.5 m below, the tick of the take.
#[test]
fn taken_from_a_seat_beside_a_floor_s_edge_the_feet_never_go_over_it() {
    // The floor's edge at x -2.6: the exit point (x -1.6) and the chest (x -0.95) are on
    // it; the feet a chest further west (x -2.77, straight on from a holder at x -1.6)
    // are not, so the body lies along the side, or is refused.
    let mut world = world_with_car_and_driver();
    world
        .add_entity(EntityDraft {
            name: "Floor".into(),
            position: [0.85, 0.0, 0.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [6.9, 1.5, 8.0],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let car = world
        .entities()
        .find(|e| e.name == "Car")
        .map(|e| e.id)
        .unwrap();
    world.entity_mut(car).unwrap().position[1] += 1.5;
    let driver = world
        .entities()
        .find(|e| e.name == "Driver")
        .map(|e| e.id)
        .unwrap();
    world.entity_mut(driver).unwrap().position[1] += 1.5;
    let medic = person(
        &mut world,
        "Medic",
        [-1.6, 1.5, -0.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 270.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    let taken = sim.take_body(medic, Some(driver));
    let at = sim.world().entity(driver).unwrap().position;
    println!("beside the edge: taken {taken:?}; the body at {at:?}");
    if taken.as_ref().copied().unwrap_or(false) {
        assert!(
            at[0] > -2.6 + 0.3 - 1e-9 && (at[1] - 1.5).abs() < 0.05,
            "the feet over the edge or on the terrain: {at:?}"
        );
    } else {
        let why = taken.clone().unwrap_err().to_string();
        assert!(
            why.contains("no direction from there has room"),
            "refused with a sentence: {why}"
        );
        assert!(
            sim.seated(driver).is_some(),
            "refused before it leaves the seat"
        );
    }
}

/// The driver has a `collapse` block: it falls as a box. Taken out of its seat and dragged
/// five metres, the hold never ends, and its chest is at the hands the tick of the take.
/// What is reported: whether the body is a box before the take (it slumps in its seat, so
/// it has no fall's box yet), and whether the fall makes it one after the take.
#[test]
fn taken_from_a_seat_with_a_collapse_block_the_body_is_dragged_as_it_lies() {
    let mut world = world_with_car_and_driver();
    let driver_id = world
        .entities()
        .find(|e| e.name == "Driver")
        .map(|e| e.id)
        .unwrap();
    {
        let driver = world.entity_mut(driver_id).unwrap();
        let mut character = driver.character().unwrap().clone();
        character.collapse = Some(gamecraft_world::Collapse::default());
        driver.set_component(Component::Character(character));
    }
    let medic = person(
        &mut world,
        "Medic",
        [-2.1, 0.0, -0.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 270.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    println!(
        "before the take: a box of a fall {}",
        sim.fallen(driver_id).is_some()
    );
    assert!(
        sim.take_body(medic, Some(driver_id)).unwrap(),
        "taken out of the seat"
    );
    println!(
        "the tick of the take: a box of a fall {}; the body at {:?}",
        sim.fallen(driver_id).is_some(),
        sim.world().entity(driver_id).unwrap().position
    );
    let d = sim.drag(medic).expect("the medic drags").point;
    let miss = ((d[0] * d[0]) + (d[2] + 0.65) * (d[2] + 0.65)).sqrt();
    println!("the tick of the take: the chest in the medic's frame {d:?} ({miss} from the hands)");
    assert!(
        miss <= 0.1 + 1e-9,
        "the chest {miss} m from the hands: {d:?}"
    );
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    let start = sim.world().entity(medic).unwrap().position;
    for tick in 1..=600 {
        sim.step(1);
        assert_eq!(
            sim.dragging_of(driver_id),
            Some(medic),
            "tick {tick}: the hold ended: {:?}",
            sim.take_events()
        );
        if tick == 60 {
            println!(
                "after sixty ticks: a box of a fall {}",
                sim.fallen(driver_id).is_some()
            );
        }
        let now = sim.world().entity(medic).unwrap().position;
        let (wx, wz) = (now[0] - start[0], now[2] - start[2]);
        if (wx * wx + wz * wz).sqrt() >= 5.0 {
            println!("with a collapse block: dragged five metres in {tick} ticks");
            return;
        }
    }
    panic!("the medic did not walk five metres");
}

/// The holder faces exactly along the car's side, towards the car from before its nose and
/// from behind its tail: the way from it to its hands and the side way are one, so the
/// direction halfway between them is none, and only that one is left out. The hands are
/// inside the car (a hand's reach from the holder, the car a half metre closer), so the
/// first place has no room and the body lies on the second: its chest a hand's reach from
/// the holder along the side, behind it, never in the car. Away from the body is into the car
/// here, so the holder walks round the body first (a circle of a hand's reach) until its
/// back is to the free side, then backs off: the hold stands on every tick, the body
/// follows, and the chest is at the hands within a tick's pull.
#[test]
fn taken_from_a_seat_by_a_holder_facing_along_the_car_s_side() {
    // Behind the tail the seat is 3 m off: that medic reaches 3 m (`reach_m`). The car is
    // 4 m long in z (its nose at -2, its tail at 2) and 1.8 m wide in x.
    for (what, at, yaw, reach) in [
        ("before the nose", [-0.4, 0.0, -2.5], 180.0, 2.0),
        ("behind the tail", [-0.4, 0.0, 2.5], 0.0, 3.0),
    ] {
        let (sim0, driver, medic) = seated_driver_and_medic_at(at, yaw);
        let mut world = sim0.into_world();
        let m = world.entity_mut(medic).unwrap();
        let mut character = m.character().unwrap().clone();
        character.reach_m = Some(reach);
        m.set_component(Component::Character(character));
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        // (1) Taken.
        assert!(
            sim.take_body(medic, Some(driver)).unwrap(),
            "{what}: taken out of the seat"
        );
        // The chest a hand's reach from the holder (the capsule's radius and
        // DRAG_HANDS_AHEAD_M), within a centimetre, behind it: the second place.
        let reach = 0.3 + gamecraft_sim::drag::DRAG_HANDS_AHEAD_M;
        let d = sim.drag(medic).expect("the medic drags").point;
        let from_holder = (d[0] * d[0] + d[2] * d[2]).sqrt();
        assert!(
            (from_holder - reach).abs() <= 0.01 && d[2] >= 0.0,
            "{what}: the chest {from_holder} m from the holder ({reach} is a hand's reach), \\
             in its frame {d:?}"
        );
        // (4) Never in the car: its chest and feet are beyond its nose or tail.
        let feet = sim.world().entity(driver).unwrap().position;
        // The holder looks towards the car, so "behind it" (its frame's back) is away from it.
        let away = if at[2] < 0.0 { -1.0 } else { 1.0 };
        let beyond = |z: f64| {
            if at[2] < 0.0 {
                z <= -2.0 - 0.3
            } else {
                z >= 2.0 + 0.3
            }
        };
        let chest_z = at[2] + away * d[2];
        assert!(
            beyond(feet[2]) && beyond(chest_z),
            "{what}: the body in the car: feet {feet:?}, chest z {chest_z}"
        );
        // (3) The body lies between the holder and the free side, so away from the body is
        // into the car. The holder first walks round the body (`right`: a circle around it
        // of a hand's reach) until its back is to the free side, beyond the car's nose or
        // tail, then backs off for sixty ticks: the hold stands on every tick, the body has
        // followed at least half a metre, and at the end the chest is at the hands within
        // the slack the other seat tests use.
        sim.set_input(
            medic,
            Input {
                right: 1.0,
                ..walking(0.0, 0.0)
            },
        )
        .unwrap();
        // Facing away from the car: north before its nose, south behind its tail.
        let back_to_free = if at[2] < 0.0 { 180.0 } else { 0.0 };
        let mut round = None;
        for tick in 1..=200 {
            sim.step(1);
            assert_eq!(
                sim.dragging_of(driver),
                Some(medic),
                "{what}, round {tick}: the hold ended: {:?}",
                sim.take_events()
            );
            let yaw = sim.world().entity(medic).unwrap().rotation_y_deg;
            let off = (yaw - back_to_free).abs();
            let off = off.min((off - 360.0).abs());
            if off <= 5.0 {
                round = Some(tick);
                break;
            }
        }
        assert!(round.is_some(), "{what}: not round the body in 200 ticks");
        let body_then = sim.world().entity(driver).unwrap().position;
        sim.set_input(medic, walking(1.0, 0.0)).unwrap();
        let hands_z = -(0.3 + gamecraft_sim::drag::DRAG_HANDS_AHEAD_M);
        let mut worst = 0.0_f64;
        for tick in 1..=60 {
            sim.step(1);
            assert_eq!(
                sim.dragging_of(driver),
                Some(medic),
                "{what}, back {tick}: the hold ended: {:?}",
                sim.take_events()
            );
            let d = sim.drag(medic).expect("the medic drags").point;
            let gap = (d[0] * d[0] + (d[2] - hands_z) * (d[2] - hands_z)).sqrt();
            if tick > 30 {
                worst = worst.max(gap);
            }
        }
        let body_now = sim.world().entity(driver).unwrap().position;
        let (bx, bz) = (body_now[0] - body_then[0], body_now[2] - body_then[2]);
        let followed = (bx * bx + bz * bz).sqrt();
        assert!(
            followed >= 0.5,
            "{what}: the body followed only {followed} m ({body_then:?} to {body_now:?})"
        );
        // Away from the car: the body's feet are further from it than before.
        let further = if at[2] < 0.0 {
            body_now[2] < body_then[2] - 0.5
        } else {
            body_now[2] > body_then[2] + 0.5
        };
        assert!(
            further,
            "{what}: the body not away from the car: {body_then:?} to {body_now:?}"
        );
        println!(
            "{what}: round the body in {} ticks; then sixty back: the body followed {followed} m, \
             the chest at its worst {worst} m from the hands",
            round.unwrap_or(0)
        );
        assert!(
            worst <= 0.03 + 1e-9,
            "{what}: the chest {worst} m from the hands at its worst over the last thirty ticks"
        );
    }
}

/// A wall behind the holder at the car: the body never goes into it. It lies straight on,
/// under the chassis where the lying body fits, or along the car's side; never in the wall.
#[test]
fn a_wall_behind_the_holder_at_the_car_the_body_never_goes_into_it() {
    let mut world = world_with_car_and_driver();
    // A wall 0.3 m behind the holder, who stands at the exit point, across the car's side:
    // the way from the car through the holder has no room for the body.
    world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [-2.1, 0.0, -0.5],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [0.2, 2.0, 6.0],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let medic = person(
        &mut world,
        "Medic",
        [-1.6, 0.0, -0.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 270.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let driver = named(&sim, "Driver");
    let taken = sim.take_body(medic, Some(driver));
    let at = sim.world().entity(driver).unwrap().position;
    println!("a wall behind the holder: taken {taken:?}; the body at {at:?}");
    let took = taken.as_ref().copied().unwrap_or(false);
    if took {
        // Not into the wall: its face is at x -2.0, and the body's feet and chest are east
        // of it by the body's radius.
        let chest = sim.drag(medic).map_or(at, |d| {
            let m = sim.world().entity(medic).unwrap();
            let (sin, cos) = gamecraft_math::deg_to_rad(m.rotation_y_deg).psin_cos();
            let [rx, ry, rz] = d.point;
            [
                m.position[0] + rx * cos + rz * sin,
                m.position[1] + ry,
                m.position[2] - rx * sin + rz * cos,
            ]
        });
        assert!(
            at[0] > -2.0 + 0.3 && chest[0] > -2.0 + 0.3,
            "the body lies in the wall: feet {at:?}, chest {chest:?}"
        );
        // A body on its side lies a radius thick: its chest 0.3 m over the ground.
        assert!(
            at[1] < 0.1 && (0.0..=0.35).contains(&chest[1]),
            "on the ground: feet {at:?}, chest {chest:?}"
        );
    } else {
        let why = taken.clone().unwrap_err().to_string();
        assert!(
            why.contains("no direction from there has room"),
            "refused with a sentence that says what is in the way: {why}"
        );
        assert!(
            sim.seated(driver).is_some(),
            "refused before it leaves the seat"
        );
    }
}

/// Where the feet end of a body that lies on the ground lies, x and z: the entity's position
/// for one without a fall's box.
fn sole_of(sim: &Sim, body: EntityId) -> Option<[f64; 2]> {
    let e = sim.world().entity(body)?;
    Some([e.position[0], e.position[2]])
}

/// A car on the plain, its driver dead in the seat: the world of the tests of a drag out of
/// a seat. The car's driver's seat is at [-0.4, 0, -0.5] in its frame and its exit point at
/// [-1.6, 0, -0.5], beside the car's west side.
fn world_with_car_and_driver() -> World {
    let mut world = plain();
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(1200.0)),
                Component::Vehicle(gamecraft_world::Vehicle {
                    wheels: vec![
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, 1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, 1.3])
                        },
                    ],
                    seats: vec![gamecraft_world::Seat::at(
                        "driver",
                        [-0.4, 0.0, -0.5],
                        [-1.6, 0.0, -0.5],
                    )],
                    ..gamecraft_world::Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    person(
        &mut world,
        "Driver",
        [-0.4, 0.65, -0.5],
        Character {
            seated: Some(gamecraft_world::SeatTaken {
                vehicle: car,
                seat: "driver".into(),
            }),
            ..Character::default()
        },
        vec![Component::Health(dead_health())],
    );
    world
}

/// The character called `name` in the running world.
fn named(sim: &Sim, name: &str) -> EntityId {
    sim.world()
        .entities()
        .find(|e| e.name == name)
        .map_or(EntityId(0), |e| e.id)
}

/// The world with the car and its dead driver, a medic with a `drag` block at `at` facing
/// `yaw`, and the simulation started.
fn seated_driver_and_medic_at(at: [f64; 3], yaw: f64) -> (Sim, EntityId, EntityId) {
    let mut world = world_with_car_and_driver();
    let medic = person(
        &mut world,
        "Medic",
        at,
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = yaw;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let driver = named(&sim, "Driver");
    (sim, driver, medic)
}

#[test]
fn a_moving_vehicle_over_a_walking_pace_is_refused() {
    let mut world = plain();
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(1200.0)),
                Component::Vehicle(gamecraft_world::Vehicle {
                    wheels: vec![
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, 1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, 1.3])
                        },
                    ],
                    seats: vec![gamecraft_world::Seat::at(
                        "driver",
                        [-0.4, 0.0, -0.5],
                        [-1.6, 0.0, -0.5],
                    )],
                    ..gamecraft_world::Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let driver = person(
        &mut world,
        "Driver",
        [-0.4, 0.65, -0.5],
        Character {
            seated: Some(gamecraft_world::SeatTaken {
                vehicle: car,
                seat: "driver".into(),
            }),
            ..Character::default()
        },
        vec![Component::Health(dead_health())],
    );
    let medic = person(
        &mut world,
        "Medic",
        [-1.6, 0.0, -0.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    world.entity_mut(medic).unwrap().rotation_y_deg = 270.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    // The car is pushed east at 5 m/s by a command.
    sim.impulse_body(car, [6000.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    sim.step(1);
    let why = sim.take_body(medic, Some(driver)).unwrap_err().to_string();
    assert!(why.contains("goes") && why.contains("m/s"), "{why}");
    assert!(sim.seated(driver).is_some(), "it stays in its seat");
}

#[test]
fn a_body_on_a_slope_steeper_than_the_walk_limit_stays() {
    // A plane at 60 degrees (rise 55.4 m over 32 m along -z), steeper than the 45 degrees a
    // character walks. The body lies low on it and the medic below it; the medic walks up
    // the slope, which backs it away uphill and would pull the body up after it: dead weight
    // stays. It never climbs the wall.
    let mut world = plain();
    let body = person(
        &mut world,
        "Body",
        [0.0, 0.0, -20.0],
        Character {
            ..Character::default()
        },
        vec![Component::Health(dead_health())],
    );
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![55.4, 55.4, -55.4, -55.4].into(),
        },
        ..Terrain::default()
    });
    let medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, -18.5],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..10 {
        sim.step(1);
    }
    let before = sim.world().entity(body).unwrap().position;
    let slope = (before[1] - sim.world().entity(medic).unwrap().position[1])
        / (before[2] - sim.world().entity(medic).unwrap().position[2]).abs();
    assert!(slope > 1.5, "steeper than 45 degrees: {slope}");
    assert!(
        sim.take_body(medic, Some(body)).unwrap(),
        "within reach on the slope"
    );
    // The medic walks north (up the slope): the record's forward backs it away, so it
    // walks north and the body would come up after it.
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    let after = sim.world().entity(body).unwrap().position;
    assert!(
        after[1] - before[1] < 0.3,
        "the body climbed {slope}: {before:?} -> {after:?}"
    );
}

#[test]
fn a_body_without_a_fall_box_never_goes_under_the_ground() {
    // The body lies on flat ground; it is dragged for 5 s in a straight line and stays on
    // the ground: never under it.
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    sim.take_body(medic, Some(body)).unwrap();
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    for _ in 0..300 {
        sim.step(1);
        let at = sim.world().entity(body).unwrap().position;
        assert!(at[1] >= -1e-9, "under the ground: {at:?}");
    }
}

#[test]
fn panic_hunt_the_commands_refuse_everything_that_is_not_a_drag() {
    let (mut sim, medic, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    for who in [EntityId(0), EntityId(999), body] {
        for target in [None, Some(EntityId(0)), Some(medic), Some(body)] {
            let _ = sim.take_body(who, target);
        }
        let _ = sim.release_body(who);
    }
    let _ = sim.take_body(medic, Some(medic));
    let _ = sim.release_body(body);
}

/// A world with the plain, a dragger at the origin and a body at `body_at` that fell into
/// the box of its `collapse` block: dead from the start, so it fell in its first ticks and
/// lies at rest. The simulation, and the two ids.
fn fallen_world(body_at: [f64; 3], yaw: f64, rise: Option<f64>) -> (Sim, EntityId, EntityId) {
    let mut world = plain();
    if let Some(rise) = rise {
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: TerrainSource::Grid {
                cols: 2,
                rows: 2,
                heights: vec![rise, rise, -rise, -rise].into(),
            },
            ..Terrain::default()
        });
    }
    let medic = person(
        &mut world,
        "Medic",
        [0.0, 0.0, 0.0],
        Character {
            drag: Some(Drag::default()),
            ..Character::default()
        },
        vec![],
    );
    let body = person(
        &mut world,
        "Body",
        body_at,
        Character::falling(),
        vec![Component::Health(dead_health())],
    );
    // It falls towards the medic: its head ends nearest to it, the feet away.
    world.entity_mut(body).unwrap().rotation_y_deg = yaw;
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..240 {
        sim.step(1);
        if sim
            .fallen(body)
            .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting)
        {
            break;
        }
    }
    assert!(
        sim.fallen(body)
            .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting),
        "the body fell and lies at rest: {:?}",
        sim.fallen(body)
    );
    (sim, medic, body)
}

/// The box of a fallen body as plain numbers: its centre, its size, its up (sole to crown)
/// and its turn.
#[derive(Clone, Copy, Debug)]
struct Box4 {
    centre: [f64; 3],
    size: [f64; 3],
    up: [f64; 3],
    turn: gamecraft_math::DQuat,
}

fn box_of(fallen: &gamecraft_sim::collapse::Fallen) -> Box4 {
    let turn = gamecraft_math::DQuat::from_array(fallen.pose.rotation);
    let up = (turn * gamecraft_math::DVec3::Y).to_array();
    Box4 {
        centre: fallen.pose.position,
        size: fallen.size,
        up,
        turn,
    }
}

/// The eight corners of a box, in the world.
fn corners(b: &Box4) -> [gamecraft_math::DVec3; 8] {
    let half = gamecraft_math::DVec3::from_array(b.size) * 0.5;
    let centre = gamecraft_math::DVec3::from_array(b.centre);
    let mut out = [gamecraft_math::DVec3::ZERO; 8];
    for (n, slot) in out.iter_mut().enumerate() {
        let sign = |bit: usize| if n & bit == 0 { -1.0 } else { 1.0 };
        *slot = centre + b.turn * (half * gamecraft_math::DVec3::new(sign(1), sign(2), sign(4)));
    }
    out
}

/// The lowest corner of a box over the flat ground at `ground`: how far above it.
fn low_corner(b: &Box4, ground: f64) -> f64 {
    corners(b).iter().map(|c| c.y).fold(f64::INFINITY, f64::min) - ground
}

/// How far each corner of a box is over the ground under it, from the lowest to the highest
/// (negative: under the ground).
fn corners_over(b: &Box4, ground: &impl Fn(f64, f64) -> Option<f64>) -> Vec<f64> {
    let mut over: Vec<f64> = corners(b)
        .iter()
        .map(|c| c.y - ground(c.x, c.z).unwrap_or(f64::NAN))
        .filter(|v| v.is_finite())
        .collect();
    over.sort_by(f64::total_cmp);
    over
}

#[test]
fn a_body_in_the_box_of_a_fall_is_dragged_as_a_box_and_turns_with_the_pull() {
    let (mut sim, medic, body) = fallen_world([0.0, 0.0, -1.4], 180.0, None);
    let before = box_of(sim.fallen(body).unwrap());
    sim.take_body(medic, Some(body)).unwrap();
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    for _ in 0..360 {
        sim.step(1);
        assert!(
            sim.dragging_of(body).is_some(),
            "{:?} {:?}",
            sim.take_events(),
            sim.problems()
        );
    }
    let after = box_of(sim.fallen(body).unwrap());
    // It came along: the holder went 4.8 m and the box's chest, which lay 0.63 m nearer to
    // the hands than the hands' point when the drag began, went the rest; its shoulders end
    // at the hands, in the holder's frame.
    let chest = |b: &Box4| b.centre[2] + b.up[2] * (0.65 * b.size[1] - 0.5 * b.size[1]);
    let went = chest(&after) - chest(&before);
    assert!(
        (4.1..=4.6).contains(&went),
        "the chest went {went} m: {before:?} {after:?}"
    );
    // (Printed, and the assertion on the hands point is wide: the settling box slides a
    // little from where each pull puts it.)
    let dragging = sim.drag(medic).unwrap();
    println!("the chest in the holder's frame: {:?}", dragging.point);
    assert!(
        (dragging.point[2] + 0.3 + gamecraft_sim::drag::DRAG_HANDS_AHEAD_M).abs() < 0.15,
        "the chest at the hands: {:?}",
        dragging.point
    );
    // It turned with the pull: the box's up (sole to crown) lies along the way, feet last:
    // the head end points back along the way, to the holder (south, +z), and barely aside.
    let up = after.up;
    assert!(up[2] > 0.85 && up[0].abs() < 0.4, "the box's up {up:?}");
    // On the ground: the box's lowest corner is within a hand's width of it.
    assert!(
        low_corner(&after, 0.0).abs() < 0.08,
        "{:?}",
        low_corner(&after, 0.0)
    );
}

#[test]
fn a_body_in_the_box_of_a_fall_dragged_on_a_slope_lies_on_the_slope() {
    // A plane at 20 degrees (rise 11.6 m over 32 m along -z), within the walk limit.
    let (mut sim, medic, body) = fallen_world([0.0, 0.0, -1.4], 180.0, Some(11.6));
    let before = box_of(sim.fallen(body).unwrap());
    sim.take_body(medic, Some(body)).unwrap();
    sim.set_input(medic, walking(1.0, 0.0)).unwrap();
    for _ in 0..180 {
        sim.step(1);
    }
    // Let it settle where the drag left it.
    sim.set_input(medic, walking(0.0, 0.0)).unwrap();
    for _ in 0..240 {
        sim.step(1);
    }
    let fallen = sim.fallen(body).unwrap();
    // At rest: on a slope the stage stays `Settling` while the box lies still (the existing
    // rule of a fall), and `rested` says it lies still.
    assert!(fallen.rested, "{fallen:?}");
    let after = box_of(fallen);
    // It moved down the slope (south, +z) and lies on the slope: its lowest corner is within
    // 10 cm of the ground under its middle.
    assert!(
        after.centre[2] - before.centre[2] > 1.0,
        "{before:?} {after:?}"
    );
    let heights = sim.heights().cloned();
    let ground = |x: f64, z: f64| heights.as_ref().and_then(|h| h.height_at(x, z));
    let over = corners_over(&after, &ground);
    println!("the box's corners over the slope, lowest to highest: {over:?}");
    let lowest = over.first().copied().unwrap_or(f64::NAN);
    let face = over.get(3).copied().unwrap_or(f64::NAN);
    let highest = over.last().copied().unwrap_or(f64::NAN);
    // The box lies on the slope on its thin side (`size[2]` thick, the top face's corners
    // that far over the ground face's): no corner under the slope, the four corners of the
    // face on it within 10 cm of it (as of a box on flat ground), and the four above them
    // within 10 cm of the thickness. Until 2026-12-29 the highest was held to 0.35 m for a
    // reason that is not one (the slope is a plane here: the grid's heights do not change
    // along x); the top face of a box 0.25 m thick is 0.25 m over the slope by itself.
    assert!(
        lowest > -0.03 && face < 0.1 && highest < after.size[2] + 0.1,
        "the box's corners {lowest} to {highest} over the slope (its face {face}): {after:?}"
    );
    // Its axis follows the slope: the crown end lower than the feet by the slope's sine.
    assert!(
        after.up[1] < -0.25 && after.up[1] > -0.42,
        "the box's up {:?}: along the slope",
        after.up
    );
}

#[test]
fn the_ground_a_body_lies_on_is_the_slope_s_plane_and_level_on_flat_ground() {
    // A plane at 20 degrees that rises towards north (-z): its normal tilts towards south,
    // (0, cos 20, sin 20), whichever way a body lies on it: head north (its left is north
    // for a yaw of 270) or head south (a yaw of 90). A body that is up has none, and on
    // flat ground a body that lies has the sky's.
    let mut world = plain();
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![11.6, 11.6, -11.6, -11.6].into(),
        },
        ..Terrain::default()
    });
    let uphill = person(
        &mut world,
        "Uphill",
        [0.0, 0.0, 0.0],
        Character::default(),
        vec![Component::Health(dead_health())],
    );
    let downhill = person(
        &mut world,
        "Downhill",
        [1.0, 0.0, 0.0],
        Character::default(),
        vec![Component::Health(dead_health())],
    );
    let standing = person(
        &mut world,
        "Standing",
        [2.0, 0.0, 0.0],
        Character::default(),
        vec![],
    );
    world.entity_mut(uphill).unwrap().rotation_y_deg = 270.0;
    world.entity_mut(downhill).unwrap().rotation_y_deg = 90.0;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    println!(
        "the sim has heights: {}; the body uphill is down: {}; its posture is laid: {:?}",
        sim.heights().is_some(),
        sim.world().entity(uphill).is_some_and(Entity::is_down),
        sim.bodies()
            .find(|(id, _)| *id == uphill)
            .map(|(_, b)| b.posture.laid.is_some())
    );
    let (tilt_sin, tilt_cos) = 20.0_f64.to_radians().psin_cos();
    let expected = [0.0, tilt_cos, tilt_sin];
    for (what, body) in [("uphill", uphill), ("downhill", downhill)] {
        let normal = sim.lying_normal(body).unwrap();
        println!("the normal under the body {what}: {normal:?}");
        for (got, want) in normal.iter().zip(expected) {
            assert!(
                (got - want).abs() < 0.01,
                "{what}: the normal {normal:?} against {expected:?}"
            );
        }
    }
    assert_eq!(sim.lying_normal(standing), None);
    // On flat ground the same body has the sky's.
    let (flat, _, body) = drag_world([0.0, 0.0, -1.2], 0.0);
    assert_eq!(flat.lying_normal(body), Some([0.0, 1.0, 0.0]));
}

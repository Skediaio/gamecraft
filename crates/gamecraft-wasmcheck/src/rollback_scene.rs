//! The rollback scene (`docs/design/rollback.md`): two peers in one process, each its own
//! `Session` of the same world, exchanging the engine's packets by hand over a link of three
//! frames, over a world with a seesaw. The pace is off in it: a peer steps a tick a frame
//! whatever the other said, as the scene has no hosts' clocks to catch up with.

use crate::Hashes;
use gamecraft_engine::Session;
use gamecraft_engine::rollback::{PeerPacket, RollbackSettings};
use gamecraft_world::joint::{Joint, JointKind, Revolute};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};
use serde_json::{Value, json};
use std::collections::VecDeque;

const SEED: u64 = 0xbb67_ae85_84ca_a73b;

/// The ticks every peer steps.
const END_TICKS: u64 = 180;

/// The input delay of both peers, in ticks.
const INPUT_DELAY_TICKS: u64 = 2;

/// The frames a packet is on its way.
const LINK_FRAMES: u64 = 3;

/// The frames the packets of peer `b` are dropped (its records come with its next packet,
/// late: the rollback of the scene).
const HELD_FROM: u64 = 60;
const HELD_TILL: u64 = 64;

/// A command, its error a sentence that says which peer ran it.
fn run(peer: &mut Session, who: &str, command: &str, params: &Value) -> Result<Value, String> {
    peer.run(command, params)
        .map_err(|e| format!("peer {who}: `{command}` failed: {e}"))
}

/// The world of the scene on flat ground: two characters, `Ann` facing east and `Bob` two
/// metres south of her, a seesaw four metres east of them (a plank of 4 m on a hinge about
/// z to the world at its centre, 25 degrees each way) and a ball of 30 kg two metres above
/// its far end, that falls on it a second into the play.
fn seesaw_world() -> Result<(World, EntityId, EntityId, EntityId), String> {
    let mut world = World::new("rollback-seesaw", SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let ann = world
        .add_entity(EntityDraft {
            name: "Ann".into(),
            rotation_y_deg: 90.0,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Ann is not a valid entity: {e}"))?;
    let bob = world
        .add_entity(EntityDraft {
            name: "Bob".into(),
            position: [0.0, 0.0, 2.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Bob is not a valid entity: {e}"))?;
    let plank = world
        .add_entity(EntityDraft {
            name: "Plank".into(),
            position: [6.0, 0.3, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [4.0, 0.1, 0.6],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(20.0)),
                Component::Joint(Joint::to_world(JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: Some([-25.0, 25.0]),
                    motor: None,
                    actuator: None,
                }))),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the plank is not a valid entity: {e}"))?;
    world
        .add_entity(EntityDraft {
            name: "Ball".into(),
            position: [7.6, 2.0, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [0.3; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(30.0)),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the ball is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the rollback scene is not a valid world: {e}"))?;
    Ok((world, ann, bob, plank))
}

/// The record of a character sent at frame `at`: `Ann` walks east (forward 1, a run every
/// thirteenth frame) and jumps at frame 30; `Bob` walks sideways (forward 0.5, his footing
/// changing every frame, for a record that changes is the only one a peer sends) from frame
/// 20 and jumps at frames 45 and 100.
fn record(who: char, at: u64) -> Option<Value> {
    match who {
        'a' => Some(if at == 30 {
            json!({"forward": 1, "jump": true})
        } else {
            json!({"forward": 1, "run": at.is_multiple_of(13)})
        }),
        _ => {
            if at < 20 {
                None
            } else if at == 45 || at == 100 {
                Some(json!({"forward": 0.5, "right": 1, "jump": true}))
            } else {
                Some(
                    json!({"forward": 0.5, "right": if at.is_multiple_of(2) { 1.0 } else { 0.75 }}),
                )
            }
        }
    }
}

/// The record with the trigger pulled, when `fires`.
fn pressed(record: Option<Value>, fires: bool) -> Option<Value> {
    if !fires {
        return record;
    }
    let mut record = record.unwrap_or_else(|| json!({}));
    if let Some(object) = record.as_object_mut() {
        object.insert("fire".to_owned(), json!(true));
    }
    Some(record)
}

/// A record with the entity it is for.
fn with_entity(mut input: Value, id: EntityId) -> Value {
    if let Some(object) = input.as_object_mut() {
        object.insert("entity".to_owned(), json!(id.0));
    }
    input
}

/// The packets on their way to a peer, each due at a frame.
type Wire = VecDeque<(u64, PeerPacket)>;

/// The two peers and what is on the wire between them.
struct Peers {
    a: Session,
    b: Session,
    ann: EntityId,
    bob: EntityId,
    to_a: Wire,
    to_b: Wire,
    frame: u64,
    /// The frame `bob` pulls a trigger in, in a scene that has one.
    fires_at: Option<u64>,
}

impl Peers {
    fn new() -> Result<Peers, String> {
        let (world, ann, bob, _) = seesaw_world()?;
        Self::of(&world, ann, bob)
    }

    /// Two peers of `world`, that play `ann` and `bob`.
    fn of(world: &World, ann: EntityId, bob: EntityId) -> Result<Peers, String> {
        let settings = RollbackSettings {
            input_delay_ticks: u8::try_from(INPUT_DELAY_TICKS)
                .map_err(|_| "the input delay does not fit a byte".to_owned())?,
            // Off: these peers step a tick a frame whatever the other said. They have no
            // hosts' clocks, and the pace (a host that waits, and catches up) is the command
            // line's and the window's to play (`net_relay`, `relay_page`).
            pace_ticks: 0,
            ..RollbackSettings::default()
        };
        let mut a = Session::new(world.clone());
        run(&mut a, "a", "sim.start", &json!({}))?;
        a.open_rollback(settings, Some(vec![ann]))
            .map_err(|e| format!("peer a: {e}"))?;
        a.rollback_peer_joined(1, Some(vec![bob]))
            .map_err(|e| format!("peer a: {e}"))?;
        let mut b = Session::new(world.clone());
        run(&mut b, "b", "sim.start", &json!({}))?;
        b.join_rollback(settings, 1, Some(vec![bob]))
            .map_err(|e| format!("peer b: {e}"))?;
        b.rollback_peer_joined(0, Some(vec![ann]))
            .map_err(|e| format!("peer b: {e}"))?;
        Ok(Peers {
            a,
            b,
            ann,
            bob,
            to_a: Wire::new(),
            to_b: Wire::new(),
            frame: 0,
            fires_at: None,
        })
    }

    /// The packets of a peer's outbox go on the wire, due in [`LINK_FRAMES`] frames.
    fn wire(from: &mut Session, to: &mut Wire, due: u64) -> Result<(), String> {
        for (_, packet) in from.rollback_take_outbox() {
            to.push_back((due, packet));
        }
        Ok(())
    }

    /// One frame: a record each, `a` steps and its packets go on the wire, `b` steps and
    /// its packets too (dropped while they are held back), and what is due is delivered.
    fn frame(&mut self, at: u64) -> Result<(), String> {
        if let Some(input) = record('a', at) {
            let input = with_entity(input, self.ann);
            run(&mut self.a, "a", "sim.input", &input)?;
        }
        if let Some(input) = pressed(record('b', at), self.fires_at == Some(at)) {
            let input = with_entity(input, self.bob);
            run(&mut self.b, "b", "sim.input", &input)?;
        }
        self.frame += 1;
        let due = self.frame + LINK_FRAMES;
        run(&mut self.a, "a", "sim.step", &json!({"ticks": 1}))?;
        Self::wire(&mut self.a, &mut self.to_b, due)?;
        run(&mut self.b, "b", "sim.step", &json!({"ticks": 1}))?;
        if !(HELD_FROM..=HELD_TILL).contains(&at) {
            Self::wire(&mut self.b, &mut self.to_a, due)?;
        } else {
            self.b.rollback_take_outbox();
        }
        self.deliver();
        Ok(())
    }

    /// Hands every peer the packets due by now, oldest first. Bytes the engine refuses are
    /// counted by it; the scene reads the count.
    fn deliver(&mut self) {
        let now = self.frame;
        while self.to_a.front().is_some_and(|(due, _)| *due <= now) {
            if let Some((_, packet)) = self.to_a.pop_front() {
                self.a.rollback_deliver(1, packet);
            }
        }
        while self.to_b.front().is_some_and(|(due, _)| *due <= now) {
            if let Some((_, packet)) = self.to_b.pop_front() {
                self.b.rollback_deliver(0, packet);
            }
        }
    }

    /// Frames in which neither steps: the links are read and the last ticks confirmed.
    fn settle(&mut self, frames: u64) -> Result<(), String> {
        for _ in 0..frames {
            self.frame += 1;
            let due = self.frame + LINK_FRAMES;
            run(&mut self.a, "a", "sim.step", &json!({"ticks": 0}))?;
            Self::wire(&mut self.a, &mut self.to_b, due)?;
            run(&mut self.b, "b", "sim.step", &json!({"ticks": 0}))?;
            Self::wire(&mut self.b, &mut self.to_a, due)?;
            self.deliver();
        }
        Ok(())
    }
}

/// The state hash of a session, as 16 hex digits.
fn hash_of(session: &mut Session) -> Result<String, String> {
    session
        .live()
        .map(|sim| crate::hex(sim.state_hash()))
        .ok_or_else(|| "the simulation stopped during the play".to_owned())
}

/// A field of the rollback block of `sim.state`, as text.
fn rollback_field(session: &mut Session, who: &str, field: &str) -> Result<String, String> {
    let answer = run(session, who, "sim.state", &json!({}))?;
    let block = answer
        .get("rollback")
        .ok_or_else(|| "sim.state has no `rollback` block".to_owned())?;
    let value = block
        .get(field)
        .ok_or_else(|| format!("the rollback block has no `{field}`"))?;
    Ok(value.to_string())
}

/// A session alone that plays both characters with the same records, to [`END_TICKS`]: a
/// record sent at frame `at` is for tick `at + INPUT_DELAY_TICKS`, and is stored the frame
/// that steps that tick.
fn one_session() -> Result<Session, String> {
    let (world, ann, bob, _) = seesaw_world()?;
    one_session_of(world, ann, bob, None)
}

/// [`one_session`] in `world`, `bob`'s trigger pulled in the record of frame `fires_at`.
fn one_session_of(
    world: World,
    ann: EntityId,
    bob: EntityId,
    fires_at: Option<u64>,
) -> Result<Session, String> {
    let mut session = Session::new(world);
    run(&mut session, "one", "sim.start", &json!({}))?;
    for tick in 1..=END_TICKS {
        if let Some(at) = tick.checked_sub(INPUT_DELAY_TICKS).filter(|at| *at >= 1) {
            for (who, id) in [('a', ann), ('b', bob)] {
                let fires = who == 'b' && fires_at == Some(at);
                if let Some(input) = pressed(record(who, at), fires) {
                    let input = with_entity(input, id);
                    run(&mut session, "one", "sim.input", &input)?;
                }
            }
        }
        run(&mut session, "one", "sim.step", &json!({"ticks": 1}))?;
    }
    Ok(session)
}

/// A number in thousandths, as text.
fn thousandths(value: f64) -> String {
    format!("{}", (value * 1_000.0).round() as i64)
}

/// A rollback over a joint (`docs/design/rollback.md`): two peers step the scene for three
/// seconds over a link of three frames, the packets of `b` are dropped for five frames in
/// the middle (its records come late and `a` steps again from a snapshot while the ball is on
/// the plank), and the hash of every 60 ticks is recorded. The oracle is three equal hashes
/// at the end: peer `a`, peer `b` and one session that plays both characters with the same
/// records; then the plank's angle, the rollbacks of both peers, the ticks `a` stepped again
/// and the problems. `cargo xtask wasm-hash` and CI compare these natively and in wasm: a
/// snapshot restored on wasm must give the same bits as one restored natively, Rapier's
/// seesaw included.
pub fn rollback_seesaw(hashes: &mut Hashes) -> Result<(), String> {
    let mut peers = Peers::new()?;
    for at in 1..=END_TICKS {
        peers.frame(at)?;
        if at.is_multiple_of(60) {
            let hash = hash_of(&mut peers.a)?;
            hashes.push((format!("tick {at}"), hash));
        }
    }
    peers.settle(LINK_FRAMES * 2)?;
    let hash_a = hash_of(&mut peers.a)?;
    let hash_b = hash_of(&mut peers.b)?;
    let mut one = one_session()?;
    let hash_one = hash_of(&mut one)?;
    hashes.push((format!("peer a tick {END_TICKS}"), hash_a.clone()));
    hashes.push((format!("peer b tick {END_TICKS}"), hash_b.clone()));
    hashes.push((format!("one session tick {END_TICKS}"), hash_one.clone()));
    let mut problems: Vec<String> = Vec::new();
    if hash_a != hash_one || hash_b != hash_one {
        problems.push("the peers ended on another hash than one session".to_owned());
    }
    for (who, peer) in [("a", &mut peers.a), ("b", &mut peers.b)] {
        let desync = rollback_field(peer, who, "desync")?;
        if desync != "null" {
            problems.push(format!("peer {who} is in desync: {desync}"));
        }
        let confirmed = rollback_field(peer, who, "confirmed_tick")?;
        if confirmed != END_TICKS.to_string() {
            problems.push(format!(
                "peer {who} confirmed tick {confirmed}, not {END_TICKS}"
            ));
        }
        let checks = rollback_field(peer, who, "hash_checks")?;
        let matched = rollback_field(peer, who, "hash_matched")?;
        if checks != matched {
            problems.push(format!(
                "peer {who} matched {matched} of {checks} hashes it checked"
            ));
        }
        let bad = rollback_field(peer, who, "bad_packets")?;
        if bad != "0" {
            problems.push(format!("peer {who} got {bad} bad packets"));
        }
    }
    let rollbacks_a = rollback_field(&mut peers.a, "a", "rollbacks")?;
    let rollbacks_b = rollback_field(&mut peers.b, "b", "rollbacks")?;
    let resim_a = rollback_field(&mut peers.a, "a", "resimulated_ticks")?;
    if rollbacks_a == "0" || rollbacks_b == "0" {
        problems.push("a peer never rolled back".to_owned());
    }
    let (_, _, _, plank) = seesaw_world()?;
    let answer = run(
        &mut peers.a,
        "a",
        "joint.inspect",
        &json!({"entity": plank}),
    )?;
    let angle = answer
        .get("angle_deg")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("joint.inspect said no `angle_deg`: {answer}"))?;
    hashes.push((
        "plank angle at the end, thousandths of a degree".to_owned(),
        thousandths(angle),
    ));
    hashes.push(("rollbacks of a".to_owned(), rollbacks_a));
    hashes.push(("rollbacks of b".to_owned(), rollbacks_b));
    hashes.push(("resimulated ticks of a".to_owned(), resim_a));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join(" | "))
    }
}

/// The frame `Bob` fires in, in the scene of a burst.
const FIRES_AT: u64 = 50;

/// The world of the scene of a burst: `Ann` and `Bob` of the seesaw's, a charge in Ann's pouch
/// whose fuze is drawn between half a second and a second and that a rule has her throw at 0.8 s,
/// a launcher in Bob's hands whose round arms between 5 and 25 m, and a wall 60 m north of him.
fn burst_world() -> Result<(World, EntityId, EntityId), String> {
    let (world, ann, bob, _) = seesaw_world()?;
    let mut session = Session::new(world);
    let mut said = |command: &str, params: Value| run(&mut session, "scene", command, &params);
    said(
        "entity.set_component",
        json!({"id": ann, "component": {"type": "container", "slots": [
            {"name": "pouch", "access_s": 0.05, "max_count": 4, "max_volume_l": 60,
             "max_mass_kg": 60}]}}),
    )?;
    said(
        "entity.set_component",
        json!({"id": bob, "component": {"type": "health"}}),
    )?;
    said(
        "entity.set_component",
        json!({"id": bob, "component": {"type": "launcher", "ammo": "shell", "magazine": 1,
            "reload_s": 60, "dispersion_mrad": 1, "max_flight_s": 5, "muzzle_height_m": 1.5}}),
    )?;
    said(
        "prefab.add",
        json!({"id": "charge", "name": "Charge", "components": [
        {"type": "item", "mass_kg": 0.4, "volume_l": 0.4, "fuze": {
            "after_s": [0.5, 1.0], "burst": {
                "pressure": {"charge_kg": 0.2, "end_m": 20},
                "fragments": {"count": 60, "mass_kg": 0.0005, "speed_mps": 900,
                              "ballistic_coefficient": 12}
            }}}]}),
    )?;
    said(
        "inventory.spawn",
        json!({"prefab": "charge", "into": {"container": ann, "slot": "pouch"}}),
    )?;
    said(
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -62], "components": [
            {"type": "shape", "kind": "box", "size": [60, 6, 0.4], "solid": true}]}),
    )?;
    said(
        "trigger.add",
        json!({"id": "throw", "when": {"event": "time", "at_s": 0.8}, "do": [
            {"command": "inventory.throw", "params": {"who": "Ann", "item": "Charge",
             "speed_mps": 10, "toward": [9, 6, 0]}}]}),
    )?;
    let mut world = session.document().clone();
    let shell = json!({"id": "shell", "name": "a shell", "calibre": "wide",
        "muzzle_velocity_mps": 150, "mass_kg": 0.2, "ballistic_coefficient": 5000,
        "arm_m": [5, 25], "burst": {
            "pressure": {"charge_kg": 0.05, "end_m": 5},
            "fragments": {"count": 40, "mass_kg": 0.0005, "speed_mps": 800,
                          "ballistic_coefficient": 50}}});
    world.set_ammo_catalog(vec![
        serde_json::from_value(shell).map_err(|e| format!("the shell is no round: {e}"))?,
    ]);
    world
        .validate()
        .map_err(|e| format!("the scene of a burst is not a valid world: {e}"))?;
    Ok((world, ann, bob))
}

/// What of a burst runs in the world: how many fuzes, and how many rounds that will burst.
fn on_their_way(session: &Session) -> Result<(usize, usize), String> {
    let sim = session
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    let armed = sim
        .projectiles()
        .iter()
        .filter(|p| p.bursts.is_some())
        .count();
    Ok((sim.lit_fuzes().len(), armed))
}

/// A rollback and a save between what sets a burst off and the burst (`docs/design/burst.md`):
/// a drawn fuze runs and a round flies armed when peer `a` steps again from a snapshot
/// ([`rollback_seesaw`] says how), and when a session is saved and resumed. The oracle is one
/// session that plays both: peers and resumed end on its hash. Recorded: its hash every ten
/// ticks from the throw on, natively and in wasm.
pub fn burst_between(hashes: &mut Hashes) -> Result<(), String> {
    let (world, ann, bob) = burst_world()?;
    let mut peers = Peers::of(&world, ann, bob)?;
    peers.fires_at = Some(FIRES_AT);
    let mut held = (0, 0);
    for at in 1..=END_TICKS {
        peers.frame(at)?;
        if at == HELD_TILL {
            held = on_their_way(&peers.a)?;
        }
        if at >= 50 && at.is_multiple_of(10) {
            hashes.push((format!("tick {at}"), hash_of(&mut peers.a)?));
        }
    }
    peers.settle(LINK_FRAMES * 2)?;
    if held != (1, 1) {
        return Err(format!(
            "the packets were held while {held:?} fuzes ran and armed rounds flew, not one each"
        ));
    }
    if rollback_field(&mut peers.a, "a", "rollbacks")? == "0" {
        return Err("peer a never rolled back".into());
    }
    let mut one = one_session_of(world, ann, bob, Some(FIRES_AT))?;
    let end = hash_of(&mut one)?;
    for (who, peer) in [("a", &mut peers.a), ("b", &mut peers.b)] {
        let mine = hash_of(peer)?;
        if mine != end {
            return Err(format!("peer {who} ended on {mine}, one session on {end}"));
        }
    }
    // The bursts of the charge and of the shell, and no other.
    let bursts = one.live().map_or(0, gamecraft_sim::Sim::bursts_done);
    hashes.push(("bursts".into(), bursts.to_string()));
    if bursts != 2 {
        return Err(format!(
            "{bursts} bursts went off, not the two of the scene"
        ));
    }

    // The same world saved in that moment.
    let (world, _, bob) = burst_world()?;
    let mut session = Session::new(world);
    run(&mut session, "saved", "sim.start", &json!({}))?;
    // Bob walks from behind Ann, who stands in his line, before he fires.
    let input = |fire: bool| json!({"entity": bob, "right": 1, "fire": fire});
    run(&mut session, "saved", "sim.input", &input(false))?;
    run(
        &mut session,
        "saved",
        "sim.step",
        &json!({"ticks": FIRES_AT}),
    )?;
    run(&mut session, "saved", "sim.input", &input(true))?;
    run(&mut session, "saved", "sim.step", &json!({"ticks": 12}))?;
    if on_their_way(&session)? != (1, 1) {
        return Err("no fuze runs and no armed round flies where the session is saved".into());
    }
    let mut resumed = crate::save_resume::rewind(&mut session)?;
    if on_their_way(&resumed)? != (1, 1) {
        return Err("the resumed session lost the fuze or the round".into());
    }
    crate::save_resume::step_ticks(&mut session, &mut resumed, 118, |tick, hash| {
        if tick.is_multiple_of(20) {
            hashes.push((format!("resumed, tick {tick}"), crate::hex(hash)));
        }
    })?;
    if resumed.live().map(gamecraft_sim::Sim::bursts_done) != Some(2) {
        return Err("the resumed session did not have its two bursts".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_comes_the_same_after_a_rollback_and_a_resumed_save() {
        let mut hashes = Vec::new();
        burst_between(&mut hashes).unwrap();
        assert!(hashes.contains(&("bursts".to_owned(), "2".to_owned())));
    }

    #[test]
    fn the_scene_gives_its_three_equal_hashes() {
        let mut hashes = Vec::new();
        rollback_seesaw(&mut hashes).unwrap();
        let labels: Vec<&str> = hashes.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "tick 60",
                "tick 120",
                "tick 180",
                "peer a tick 180",
                "peer b tick 180",
                "one session tick 180",
                "plank angle at the end, thousandths of a degree",
                "rollbacks of a",
                "rollbacks of b",
                "resimulated ticks of a",
                "problems",
            ]
        );
        assert_eq!(hashes[3].1, hashes[5].1);
        assert_eq!(hashes[4].1, hashes[5].1);
    }
}

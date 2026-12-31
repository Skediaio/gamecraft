//! Playing: `sim.start`, `sim.stop`, `sim.step`, `sim.undo`, `sim.input`, `sim.listen`,
//! `sim.state`. A treatment is an input too (`sim.input` `treat`:
//! `docs/design/ballistics.md`, *Bleeding*). A world that steps on its input
//! (`view.turn_based`, `docs/design/turns.md`) steps a tick for an input record with a control
//! on only,
//! and its turns are kept for `sim.undo`.

use std::collections::BTreeMap;

use crate::body_cmds::{BODY_DOC, bodies_json, put_problems};
use crate::burst_cmds::BURSTS_DOC;
use crate::combat_cmds::{
    PROJECTILE_DOC, behaviour_json, health_json, magazine_json, projectiles_json,
};
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::parts_cmds::LOOSE_DOC;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use crate::triggers::{self, Happening};
use gamecraft_sim::pace::{self, SLOWEST};
use gamecraft_sim::stance::{HEAD_YAW_LIMIT_DEG, HEAD_YAW_LIMIT_PRONE_DEG};
use gamecraft_sim::{
    EventKind, Face, Input, Limbs, MAX_PITCH_DEG, MAX_STEP_TICKS, MAX_TREAT_S, Posture, Sim,
    Stance, TICK_HZ, Treat, TreatKind, Treating, release_damage,
};
use gamecraft_world::{Entity, EntityId, Limb, Terrain, World};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: start_spec,
        handler: Handler::Play(start),
    },
    Registration {
        spec: stop_spec,
        handler: Handler::Play(stop),
    },
    Registration {
        spec: step_spec,
        handler: Handler::Play(step),
    },
    Registration {
        spec: undo_spec,
        handler: Handler::Play(undo),
    },
    Registration {
        spec: input_spec,
        handler: Handler::Play(input),
    },
    Registration {
        spec: state_spec,
        handler: Handler::Play(state),
    },
    Registration {
        spec: listen_spec,
        handler: Handler::Play(listen),
    },
];

/// Below this horizontal distance, metres, a `face` point is the character's own position.
const MIN_FACE_DISTANCE_M: f64 = 1e-9;

const CHARACTERS_DOC: &str = "[{id, name, position, rotation_y_deg, heading_deg (the same \
    facing as a compass bearing: degrees clockwise from north, 0 to 359), pitch_deg (always 0: a \
    character stands upright), roll_deg (0), velocity, grounded, \
    water_depth_m: number | null (the water it stands in), water_flow_mps?: [x, z] (only while it \
    stands in water that flows: how fast the water carries it, metres per second on the world's \
    axes; absent in still water and on dry land), water_entry_mps?: number (only while it \
    falls under the surface of water deep enough to swim in: the speed its feet crossed it with, \
    metres per second, which is what its landing hurts by; `design/falls.md`, *In water*), \
    swimming?: true | false (only while its \
    `character` has a `swim` block: whether it floats in deep water; `design/water.md`), \
    diving?: {under, eye_depth_m, breath_left_s, breath_s, share} (a diver: from the tick its eye went under water until its breath is whole again, so every other report reads as it did before diving existed; whether its eye is under the surface now, how deep, the breath it has left and how long it is, and the share of it, 0 to 1: `design/water.md`, *Diving and breath*), \
    health: {max, current, armor, down} | \
    null, behaviour: {state, ...} | null, magazine: {left, shots, ready_in_s, reloading} | \
    null, parts?: {cover, bolt, selector} (its launcher's held parts; only while it declares \
    them), stance: \"stand\" | \"crouch\" | \"prone\", stance_height: 0 to 1, lean: -1 to 1, \
    head_yaw_deg, head_pitch_deg, eye: [x, y, z], pace: 0.25 to 1, vault: {kind, height_m, \
     ticks, done, from, to} | null (the move it is on, from the press to the landing), \
     limbs?: {arm_left, arm_right, leg_left, leg_right, broken?: [limb, ...], splinted?: \
     [limb, ...], lost?: [limb, ...]} (how much function each limb has left, 1 sound to 0 \
     disabled, only while any is below 1; `lost`, only while a tourniquet left on cost a limb \
     it for good: it works never again), \
     down_at_tick?: number (the tick a wound's clock will down the character in; only while \
     one runs: `design/ballistics.md`, *Bodies*), down_since_tick?: number, downed_by?: id, \
     down_dies_in_s?: number | null, died?: {tick, cause: \"clock\" | \"damage\" | \
     \"reperfusion\"} (only while its \
     `health` has an `incapacitation` block that is on and it went down: since when it is down, \
     who downed it, how long it has before it dies (null while it is stabilised, nothing of its \
     wounds bleeding) and, once it died, when and of what: `design/ballistics.md`, *Down, revive \
     and die*), up_since_tick?: number (the tick it came back up in after lying down and alive, \
     by a revive or by a command that gave it its health; only while it is up again, for half a \
     minute: a picture blends its getting up from it: `design/animation.md`, *Down and alive, \
     and getting up*), blood_lost_ml?: number, bleed_ml_per_min?: \
     number (what its bleeding wounds cost so far and how fast it bleeds; from its first \
     bleeding wound or tourniquet until it dies: a character down and alive goes on bleeding: \
     `design/ballistics.md`, *Bleeding*), \
     wounds?: [{zone, ml_per_min, lost_ml, tourniquet, dressed, splinted?}] (its bleeding \
     wounds, each with how fast it bleeds now and whether a tourniquet or a dressing is on it \
     and whether its limb is splinted: `splinted` only while it is), \
     ischaemia?: [{limb, zone, without_blood_s, function, lost}] (what its limbs remember of \
     the tourniquets on them, one per limb that was ever without blood: how long it has been, \
     added up over the tourniquets on it, how much of what its wounds leave it the ischaemia \
     leaves it (0 once it is lost), and whether it is lost for good; `zone`, the first zone of \
     that limb with an `ischaemia` block; only while any limb remembers: design/ballistics.md, \
     *Treatment and healing*), \
     reperfusion?: [{limb, zone, without_blood_s, damage}] (what a release of each limb would \
     cost the body now, one per limb that carries a load: how long it has been without blood \
     since the blood last came back to it, and what taking the last tourniquet that starves it \
     off would take off the health, at once, by the `reperfusion` block of the first zone of \
     that limb with one; only while any limb carries a load: design/ballistics.md, \
     *Reperfusion*), \
     tourniquets?: [zone, ...], dressings?: [zone, ...] (only while it has one), treating?: \
     {treater, zone, kind, started_tick, out_at_tick, done_at_tick, progress, left_s, phase, \
     remove?} (the treatment on it that will be done first; only while one is applied), \
     applying?: {target, zone, kind, started_tick, out_at_tick, done_at_tick, progress, left_s, \
     phase, remove?} (the treatment it applies itself; only while it applies one; `progress` is \
     how far, 0 to 1, by the end of the last tick, the access part included; `out_at_tick` is \
     the tick the item is out of its slot at the start of, `started_tick` at once where there \
     is nothing to get out; `phase` is \"access\" until then and \"application\" from that tick; \
     `left_s` is the seconds until it is done: `design/ballistics.md`, *Treatment and healing*), \
     fire_mode?: \"safe\" | \"semi\" | \"burst\" | \"auto\" (its launcher declares modes), \
     zero_m?: number (the zero it aims with), breath?: {held_s, recover_s, spread} (only while \
     it holds its breath or gets it back), attachment_factors?: {recoil_scale, sway_scale, \
     aim_zoom} (what the mounts of the launcher it acts with change about it: the share of \
     the kick of its shots, of the wander of its sight line and the magnification of its aim \
     while it aims, the factors of every mount of the weapon's tree multiplied in the order \
     of the tree; only while a mount declares one: design/attachments.md, *What an attachment \
     changes about its weapon*), sway_mrad?: [pitch, yaw] (where its sight line \
     wanders from its look this tick, milliradians: by stance, its breath, its load and the run \
     it took; what its shots leave along; only while it has a launcher to act and any sway: \
     `design/ballistics.md`, *The sway of the sight line*), kick_mrad?: [up, side] (how far the \
     shots of a launcher with `recoil` kicked its aim, positive up and to the left; only while \
     any is left: `design/ballistics.md`, *Recoil*), rested?: boolean (whether its weapon is \
     rested, so that its shots kick and its sight line wanders by the shares of its launcher's \
     `rest`; only while the launcher has one: `design/ballistics.md`, *A rested weapon*), lamp_on?: boolean (only while it carries a light), \
     actions?: {name: value} (the actions a pack declares that are on), weapons?: {active, \
     switching_s?, slots: [{name, rounds}]} (the weapons it carries, `design/held-weapon.md`, \
     *Carried in slots*: the slot in its hands, the switch under way while one is, and the \
     rounds left in each), plates?: [{index, zone, material, thickness_m, wear, uniform, hits, \
     absorbed_j, failed, spots: [{along, right, front, lost_m}]}] (the plates it wears whose \
     material wears and that a round or a game master damaged: its wear, 0 to 1, is the \
     greatest share of its thickness lost anywhere; `plate.set_wear`, `plate.replace`: \
     design/ballistics.md, *Plates wear*), reload?: {done, total_s, left_s, empty} (the reload \
     under way, for the picture: how far it is, 0 to 1, its whole time and whether the weapon \
     was empty; only while one is: `design/held-weapon.md`, *A visible reload*), \
     weapon_down?: {by, raising_s, raise_s} (its weapon is down: by `lowered` on a toggle, \
     by `run` while it runs or by `seat` while it sits in a seat whose `weapons` is false, \
     since 2026-12-09, or at a ring mount it serves, since 2026-12-22; `raising_s` is the time until it is up, 0 while it stays down, \
     over the whole `raise_s`; nothing fires until then; only while it is: \
     `design/held-weapon.md`, *Lowered on a toggle*), \
     seated?: {vehicle, seat, role, weapons, active_weapon, throttle, steer, brake, \
     handbrake?, clutch?, gear_up?, gear_down?, diff_lock?} (only while it sits in a seat of a \
     vehicle: which, whether the seat lets it use its own weapon (`weapons`: false keeps it \
     quiet while it sits there, since 2026-12-09), which weapon its `fire` acts on \
     (`active_weapon`: `mount` at a seat's ring mount whatever it holds, `own`, or `none`; \
     since 2026-12-22), and what its input asks of the vehicle, \
     which drives it from a driver's seat; `design/physics.md`, *Seats*)]";

const INPUT_DOC: &str = "{entity, forward, right, yaw_deg, pitch_deg, run, jump, interact, fire, \
    aiming, face: [x, z] | null, face_entity: id | null, face_pitch, stance, stance_height, \
    stance_adjust, lean, lean_adjust, head_yaw_deg, head_pitch_deg, vault, pace, pace_adjust, \
    fire_mode, zero_adjust, hold_breath, flashlight, weapon?: \"next\" | \"previous\" | <slot name> \
    | <index>, actions?: {name: value}}";

/// The notation of a vehicle in `sim.state`, as `vehicle.inspect` shows one.
const VEHICLE_DOC: &str = "{entity, speed_mps, yaw_rate_dps, sleeping, input, wheels: [{index, \
    position, contact, on, point, normal, suspension_m, steer_deg, force_n, spin_rad_s, \
    slip_ratio, slip_angle_deg, longitudinal_force_n, lateral_force_n, surface, grip}]}";

/// The notation of an actuator that hangs from no vehicle in `sim.state`, as `joint.inspect`
/// shows one.
const ACTUATOR_DOC: &str = crate::joint_cmds::ACTUATOR_READ_DOC;

/// The notation of a door in `sim.state`, as `door.inspect` shows one.
const DOOR_DOC: &str = "{entity, open, locked, angle_deg, swing_deg, open_s, key, on_the_way, \
    asked_by, held_by, close_after_s, closes_in_s, closes_by}";

/// The `treat` of `sim.input`, as its parameter says it.
const TREAT_DOC: &str = "{target?, zone?, item | kind, duration_s, remove?}: a treatment the \
    character applies, itself allowed (self-aid), to the zone `zone` of `target`'s body \
    (`target` left out: the character itself; a heal takes no zone: it is for the whole body). \
    One of two forms, or neither: `zone` and `item` left out are chosen by the simulation's one \
    rule, as `body.treat` chooses them (design/ballistics.md, *Treatment by one key*): the \
    zone is the worst wound the kind can treat, ranked by what the kind mends (a tourniquet and \
    a dressing on the zone that bleeds most, a splint on the limb that works worst; ties by the \
    body's zone order), and the item, with no kind named, is chosen with its zone, the worst
    wound first: the worst zone where a carried tourniquet or a dressing has work is the zone
    treated, with a tourniquet when a carried one goes on it and it bleeds heavy (alone it
    would down the body within ten minutes), else with a dressing (ties by slot order); where
    only a tourniquet goes on the worst zone and it bleeds light, the dressing goes on the
    worst zone where one has work; with `kind` and no `item`, the carried item of that
    kind. `item` names a treatment item the \
    character carries (its prefab's id or its name, in a slot of a container it carries): its \
    `treatment` component says the kind (`tourniquet`, `dressing`, `splint`, `heal`, `revive`), the zones it \
    goes on, how long the application takes and its effect, and one unit of it is used up when it \
    is done. Or `kind` is \"tourniquet\" with `duration_s` (0 to 600), the game's seconds: a \
    tourniquet has no numbers but the time (as built on 2026-12-01); any other kind by name is \
    refused, its numbers are an item's. `remove: true` with a tourniquet takes it off the zone \
    instead. What is done when the application is done, at the start of the tick ceil(seconds * \
    60) on: a tourniquet stops its zone's bleeding whole and a later wound there opens none, and \
    taken off lets its wounds bleed again, less what a dressing stops; a dressing stops a share of \
    what the zone bleeds then (junctional and truncal zones too); a splint raises the limb's \
    function to a share, a broken bone included; a heal restores health and blood from the next \
    tick on, up to its cap, and on a character that is down and alive gives blood only and buys \
    its clock again; a revive, by an item, stands a character that is down and alive up with a \
    share of its max health (the item's `revive_health`, or the share its own `health` names), \
    and ends its down with a `revived` event. With an item, the treater first takes the time to \
    get it out of the slot it is in (the slot's `access_s`), then the item's `duration_s`: a \
    slot without `access_s` takes the item's own time only, and a heal restores nothing until the \
    item is out. The treater stands still within reach of the target the whole time: \
    an input that moves, jumps, vaults or fires, a hit or a fall on it, or a target out of reach \
    interrupts it (a `treatment_interrupted` event with the reason; the progress is lost). One \
    application per character at a time: a new `treat` of the same character replaces it (a \
    `treatment_dropped` event, reason \"replaced\"); if the treater goes down, or the target goes \
    down (a character down and alive keeps its treatment) or leaves, it is dropped (\"down\", \
    \"removed\"), as \"item\" when the item is gone from the slot it was found in before the \
    treater got it out, and as \"dead\" when the target dies while it is down and alive. A \
    `treating` event says when it started and a \
    `treated` event when it is done, with the tick the character will still go down at (null when \
    nothing will). Refused, naming the field: both forms at once, neither, a kind that is not, a \
    kind but a tourniquet without an item, an item the character does not carry or that is no \
    treatment, a zone the target does not have or that the treatment does not go on, a zone with \
    nothing to dress or to splint, a tourniquet to take off where none is, a zone being treated by \
    another, a target out of reach, and a treater that is moving, in the air or firing; and for \
    what was left out, nothing the kind can treat and nothing of the kind carried (a light \
    bleeding with a tourniquet only: the sentence says `kind` forces one). `treat` is \
    not kept in the stored input; `sim.state` lists a character's wounds (what each zone bleeds, \
    whether a tourniquet or a dressing is on it), the splints on its limbs, the application on it \
    as `treating` and the one it applies as `applying`, each with its progress, the tick the \
    item is out of its slot (`out_at_tick`), which part is on (`phase`) and the seconds until it \
    is done (`left_s`) (design/ballistics.md, Treatment and healing, Treatment by one key). In a \
    session of peers `treat` is refused: a key treats through an action and a trigger that runs \
    `body.treat` inside the tick, on every peer alike.";

/// The fields `treat` takes, as its errors name them.
const TREAT_FIELDS: [&str; 6] = ["target", "zone", "item", "kind", "duration_s", "remove"];

/// The stances `sim.input` and `gm.order` take by name.
pub(crate) const STANCES: [&str; 3] = ["stand", "crouch", "prone"];

/// The vault of a character as `sim.state` shows it: `null` when it is on none.
fn vault_json(vault: Option<gamecraft_sim::Vault>) -> Value {
    match vault {
        Some(v) => json!({
            "kind": v.kind.name(),
            "height_m": v.height_m(),
            "ticks": v.ticks,
            "done": v.done,
            "from": v.from,
            "to": v.to,
        }),
        None => Value::Null,
    }
}

/// The posture of the character `id` as the running simulation knows it: its body's while it
/// plays, the default (standing tall) otherwise or for anything that is not a character.
pub(crate) fn posture_of(session: &Session, id: EntityId) -> Posture {
    session
        .live()
        .and_then(|sim| sim.posture(id))
        .copied()
        .unwrap_or_default()
}

/// The state hash as 16 lowercase hex digits (a JSON number cannot hold a `u64` exactly).
fn hash(sim: &Sim) -> String {
    format!("{:016x}", sim.state_hash())
}

/// Every character of the running world, in id order. They come from the simulation's bodies,
/// `Some(count)` for an entity whose character has a jump with a grace after an edge
/// (`gamecraft_world::Jump::coyote_ticks` above 0): the ticks its feet have been off the
/// ground since they left it by walking off an edge. `None` for every other entity: its
/// report has no such field, so a report pinned before a grace existed reads as it did.
pub(crate) fn grace_ticks(entity: &Entity, count: u32) -> Option<u32> {
    entity
        .character()
        .and_then(|c| c.jump.as_ref())
        .filter(|jump| jump.coyote_ticks > 0)
        .map(|_| count)
}

/// What a character's report says of its breath under water, a diver's or a wader's, only
/// while it keeps one (the same words as in [`CHARACTERS_DOC`]).
pub(crate) const DIVING_DOC: &str = "diving?: {under, eye_depth_m, breath_left_s, breath_s, share} (from the tick its head went under water, wading, swimming or diving, until its breath is whole again, so every other report reads as it did before diving existed; whether its eye is under the surface now, how deep, the breath it has left and how long it is, and the share of it, 0 to 1: `design/water.md`, *Diving and breath*)";

/// Puts what is said of a character under water in the `fields` of its report, only while
/// it keeps a breath ([`DIVING_DOC`]). Nothing for every other character.
pub(crate) fn put_diving(fields: &mut serde_json::Map<String, Value>, sim: &Sim, id: EntityId) {
    let Some(diving) = sim.diving(id) else {
        return;
    };
    fields.insert(
        "diving".to_owned(),
        json!({
            "under": diving.under,
            "eye_depth_m": diving.eye_depth_m,
            "breath_left_s": diving.left_s,
            "breath_s": diving.breath_s,
            "share": diving.share,
        }),
    );
}

/// one per character, so the work follows the number of characters, not of entities.
fn characters(sim: &Sim) -> Vec<Value> {
    sim.bodies()
        .filter_map(|(id, body)| {
            let e = sim.world().entity(id).filter(|e| e.character().is_some())?;
            let grace = grace_ticks(e, body.off_ground_ticks);
            let mut listed = json!({
                "id": e.id.0,
                "name": e.name,
                "position": e.position,
                "rotation_y_deg": e.rotation_y_deg,
                "heading_deg": gamecraft_math::wrap_deg(-e.rotation_y_deg) + 0.0,
                "pitch_deg": e.pitch_deg,
                "roll_deg": e.roll_deg,
                "velocity": body.velocity,
                "grounded": body.grounded,
                "water_depth_m": sim.water_depth(e.id),
                "health": health_json(e),
                "behaviour": behaviour_json(sim, e.id),
                "magazine": magazine_json(sim, e.id),
                "stance": body.posture.stance().name(),
                "stance_height": body.posture.stance_height(),
                "lean": body.posture.lean,
                "head_yaw_deg": body.posture.head_yaw_deg,
                "head_pitch_deg": body.posture.head_pitch_deg,
                "eye": sim.eye(e.id),
                "pace": sim.input(e.id).map_or(pace::DEFAULT, |i| i.pace),
                "vault": vault_json(body.vaulting),
                "load": sim.world().load_report(e.id),
            });
            // Only a character whose jump has a grace after an edge lists how long its feet
            // have been off it: every other report reads as it did before the grace existed.
            if let (Some(ticks), Value::Object(fields)) = (grace, &mut listed) {
                fields.insert("off_ground_ticks".to_owned(), json!(ticks));
            }
            // Only while a limb is wounded: a sound body lists none.
            if body.limbs.wounded()
                && let Value::Object(fields) = &mut listed
            {
                fields.insert("limbs".to_owned(), limbs_json(body.limbs));
            }
            // Only a launcher with held parts lists their state; only a character whose
            // plate took something, its plates; only a weapon with a mount that declares a
            // factor, what its mounts leave of it.
            if let Value::Object(fields) = &mut listed {
                crate::parts_cmds::put_parts(fields, sim, e.id);
                crate::plate_cmds::put_plates(fields, sim, e.id);
                crate::attachment_cmds::put_factors(fields, sim, e.id);
            }
            // Only while it holds a body in its hands: what, and how far a throw is charged
            // (`docs/design/physics.md`, *Pick up and throw*).
            if let Value::Object(fields) = &mut listed {
                crate::throw_cmds::put_held(fields, sim, e.id);
            }
            // Only while it drags a body that is down, or is dragged: which and by whom
            // (`docs/design/physics.md`, *Dragging a body*).
            if let Value::Object(fields) = &mut listed {
                crate::drag_cmds::put_dragging(fields, sim, e.id);
            }
            // Only while a wound's clock runs: it goes when the character is down.
            if let Some(pending) = sim.pending_down(id)
                && let Value::Object(fields) = &mut listed
            {
                fields.insert("down_at_tick".to_owned(), json!(pending.at_tick));
            }
            let Value::Object(fields) = &mut listed else {
                return Some(listed);
            };
            // Whether it swims, only while the document gives its character a `swim` block
            // (`design/water.md`, *Swimming*).
            if let Some(swimming) = sim.swimming(id) {
                fields.insert("swimming".to_owned(), json!(swimming));
            }
            // Its dive, only while it keeps a breath (`design/water.md`, *Diving and breath*).
            put_diving(fields, sim, id);
            // How fast the water carries it, only while it stands in water that flows
            // (`design/water.md`, *Flow*): still water and dry land list nothing new.
            if let Some([fx, fz]) = sim.water_flow(id).filter(|f| *f != [0.0; 2]) {
                fields.insert("water_flow_mps".to_owned(), json!([fx, fz]));
            }
            // The speed it is falling into deep water with, only while it is under the surface
            // of such a fall (`design/falls.md`, *In water*): every other report reads as it
            // did.
            if let Some(entry_mps) = sim.water_entry(id) {
                fields.insert("water_entry_mps".to_owned(), json!(entry_mps));
            }
            // The settings of its launcher and its breath, only where there is something to
            // say (a launcher without modes has none, a breath at rest is not kept).
            if let Some(mode) = sim.fire_mode(id) {
                fields.insert("fire_mode".to_owned(), json!(mode.name()));
            }
            if let Some(zero_m) = sim.zero_range(id) {
                fields.insert("zero_m".to_owned(), json!(zero_m));
            }
            // The speed its next shot leaves at: the round's card at its launcher's barrel
            // (`docs/design/ballistics.md`, *The barrel*), while a launcher acts for it.
            if let Some(speed) = sim.shot_velocity_mps(id) {
                fields.insert("muzzle_velocity_mps".to_owned(), json!(speed));
            }
            if let Some(breath) = sim.breath(id) {
                fields.insert(
                    "breath".to_owned(),
                    json!({
                        "held_s": breath.held_s,
                        "recover_s": breath.recover_s,
                        "spread": breath.spread(),
                    }),
                );
            }
            if sim.world().entity(id).is_some_and(|e| e.light().is_some()) {
                fields.insert("lamp_on".to_owned(), json!(sim.lamp_on(id)));
            }
            if let Some(on) = sim.actions_on(id) {
                fields.insert("actions".to_owned(), json!(on));
            }
            // Only while it sits in a seat: the vehicle, the seat and what it asks of it.
            if let Some(seated) = sim.seated(id)
                && let Some((seat, _)) = crate::seat_cmds::seated(sim, id)
            {
                let input = sim.input(id);
                let mut seated_shown = json!({
                    "vehicle": seated.vehicle.0,
                    "seat": seat.id,
                    "role": seat.role,
                    "weapons": seat.weapons,
                    "active_weapon": active_weapon(sim, id),
                    "throttle": input.map_or(0.0, |i| i.throttle),
                    "steer": input.map_or(0.0, |i| i.steer),
                    "brake": input.map_or(0.0, |i| i.brake),
                });
                if let Some(object) = seated_shown.as_object_mut()
                    && let Some(input) = input
                    && let Some(pedals) = pedals_json(
                        input.handbrake,
                        input.clutch,
                        input.gear_up,
                        input.gear_down,
                        input.diff_lock,
                    )
                    .as_object()
                {
                    object.extend(pedals.clone());
                }
                fields.insert("seated".to_owned(), seated_shown);
            }
            // The weapons it carries: the slot in the hands (the simulation's word once a
            // switch moved it), the switch under way and the rounds left in each slot.
            if let Some(weapons) = e.weapons() {
                let carried = sim.carried(id);
                let mut said = json!({
                    "active": carried.map_or(weapons.active, |kept| kept.active),
                    "slots": weapons
                        .slots
                        .iter()
                        .enumerate()
                        .map(|(index, slot)| {
                            json!({
                                "name": slot.name,
                                "rounds": sim
                                    .slot_magazine(id, index)
                                    .map_or(slot.launcher.magazine, |kept| kept.left),
                            })
                        })
                        .collect::<Vec<_>>(),
                });
                if let Some(switching) = carried.and_then(|kept| kept.switching)
                    && let Value::Object(fields) = &mut said
                {
                    fields.insert("switching_s".to_owned(), json!(switching.left_s()));
                }
                fields.insert("weapons".to_owned(), said);
            }
            // The weapons it holds as items: the weapon slot in the hands, the chambered round,
            // the reload magazines by their rounds and a switch under way.
            if let Some(kit) = sim.kit(id) {
                fields.insert("held".to_owned(), json!(kit.held));
                fields.insert("held_item".to_owned(), json!(kit.item));
                fields.insert("chambered".to_owned(), json!(kit.chambered));
                fields.insert("pouch".to_owned(), json!(kit.pouch));
                if let Some(left_s) = kit.reloading_s {
                    fields.insert("reloading_s".to_owned(), json!(left_s));
                }
                if let Some((to, left_s)) = kit.switching {
                    fields.insert("switching".to_owned(), json!({"to": to, "left_s": left_s}));
                }
            }
            // Only while its launcher reloads: how far the reload is, for the picture.
            if let Some(reload) = sim.reload_of(id)
                && let Value::Object(fields) = &mut listed
            {
                fields.insert(
                    "reload".to_owned(),
                    json!({
                        "done": reload.done,
                        "total_s": reload.total_s,
                        "left_s": reload.left_s,
                        "empty": reload.empty,
                    }),
                );
            }
            // Where its rounds leave from its look: the wander of its sight line while it has a
            // launcher to act and any sway, and the kick of its shots while any is left.
            if sim.launcher_of(id).is_some() {
                let sway = sim.sway_mrad(id);
                if sway.iter().any(|v| *v != 0.0)
                    && let Value::Object(fields) = &mut listed
                {
                    fields.insert("sway_mrad".to_owned(), json!([sway[0], sway[1]]));
                }
            }
            // Whether its weapon is rested, only while its launcher has a rest.
            if sim.mount_at(id).is_none()
                && sim.launcher_of(id).is_some_and(|l| l.rest.is_some())
                && let Value::Object(fields) = &mut listed
            {
                fields.insert("rested".to_owned(), json!(sim.rested(id).is_some()));
            }
            if let Some(kick) = sim.kick(id)
                && let Value::Object(fields) = &mut listed
            {
                fields.insert(
                    "kick_mrad".to_owned(),
                    json!([kick.up_mrad, kick.side_mrad]),
                );
            }
            // Only while its weapon is down or coming up: what put it down, for the picture.
            if let Some(down) = sim.weapon_down(id)
                && let Value::Object(fields) = &mut listed
            {
                fields.insert(
                    "weapon_down".to_owned(),
                    json!({"by": down.by, "raising_s": down.raising_s, "raise_s": down.raise_s}),
                );
            }
            // Only while its `health` has an `incapacitation` block that is on and it went
            // down: since when, who downed it, how long it has (null: stabilised), and when
            // and of what it died ([`downed_fields`]).
            if let Value::Object(fields) = &mut listed {
                for (key, value) in downed_fields(sim, id).into_iter().flatten() {
                    fields.insert(key.to_owned(), value);
                }
            }
            // Only while something the navigation mesh does not know holds it back: since
            // when, by what and where (`design/navigation.md`, *Held back by what the mesh
            // does not know*).
            if let Value::Object(fields) = &mut listed {
                for (key, value) in crate::held::held_fields(sim, id).into_iter().flatten() {
                    fields.insert(key.to_owned(), value);
                }
            }
            // Only while it keeps a record of blood lost: from its first bleeding wound or
            // its first tourniquet until it dies. The loss is counted to the end of the
            // last tick; the rate is 0 under tourniquets.
            if let Some(blood) = sim.bleeding(id)
                && let Value::Object(fields) = &mut listed
            {
                fields.insert("blood_lost_ml".to_owned(), json!(blood.lost_ml));
                fields.insert("bleed_ml_per_min".to_owned(), json!(blood.ml_per_min));
            }
            // Only while it has one, and only while one is being applied to it. Each wound
            // with what it bleeds now and what is on it; the application with its progress.
            let tourniquets: Vec<&str> = sim.tourniquets(id).collect();
            let dressings: Vec<&str> = sim.dressings(id).collect();
            let wounds: Vec<Value> = sim
                .wounds(id)
                .map(|w| {
                    let mut wound = json!({
                        "zone": w.zone,
                        "ml_per_min": w.ml_per_min,
                        "lost_ml": w.lost_ml,
                        "tourniquet": w.tourniquet,
                        "dressed": w.dressed,
                    });
                    // A splint is on the limb the wound's zone is a zone of.
                    let splinted = sim.world().entity(id).is_some_and(|e| {
                        e.zones().iter().any(|z| {
                            z.name == w.zone
                                && z.limb.is_some_and(|limb| {
                                    sim.body(id).is_some_and(|b| b.limbs.is_splinted(limb))
                                })
                        })
                    });
                    if splinted && let Value::Object(fields) = &mut wound {
                        fields.insert("splinted".to_owned(), json!(true));
                    }
                    wound
                })
                .collect();
            // What its limbs remember of the tourniquets on them, in `Limb::ALL` order.
            let ischaemia: Vec<Value> = Limb::ALL
                .iter()
                .filter(|limb| body.limbs.was_starved(**limb))
                .map(|limb| {
                    let zone = e
                        .zones()
                        .iter()
                        .find(|z| z.limb == Some(*limb) && z.ischaemia.is_some())
                        .map_or(Value::Null, |z| json!(z.name));
                    json!({
                        "limb": limb.name(),
                        "zone": zone,
                        "without_blood_s": body.limbs.without_blood_ticks(*limb) as f64
                            / f64::from(TICK_HZ),
                        "function": body.limbs.ischaemia_share(*limb),
                        "lost": body.limbs.is_lost(*limb),
                    })
                })
                .collect();
            if let Value::Object(fields) = &mut listed {
                if !tourniquets.is_empty() {
                    fields.insert("tourniquets".to_owned(), json!(tourniquets));
                }
                if !dressings.is_empty() {
                    fields.insert("dressings".to_owned(), json!(dressings));
                }
                if !wounds.is_empty() {
                    fields.insert("wounds".to_owned(), Value::Array(wounds));
                }
                // Only while any limb of its body was ever without blood under a tourniquet.
                if !ischaemia.is_empty() {
                    fields.insert("ischaemia".to_owned(), Value::Array(ischaemia));
                }
                // Only while any limb carries a load: what a release of it would cost now.
                let reperfusion: Vec<Value> = Limb::ALL
                    .iter()
                    .filter(|limb| body.limbs.carries_a_load(**limb))
                    .map(|limb| {
                        // The first zone of the limb whose block says what a release costs.
                        let zones = e.zones();
                        let block = zones.iter().find(|z| {
                            z.limb == Some(*limb)
                                && z.ischaemia
                                    .as_ref()
                                    .is_some_and(|i| i.reperfusion.is_some())
                        });
                        let without_blood = body.limbs.load_ticks(*limb);
                        json!({
                            "limb": limb.name(),
                            "zone": block.map_or(Value::Null, |z| json!(z.name)),
                            "without_blood_s": without_blood as f64 / f64::from(TICK_HZ),
                            "damage": block.map_or(0.0, |z| {
                                z.ischaemia
                                    .as_ref()
                                    .and_then(|i| i.reperfusion)
                                    .map_or(0.0, |block| {
                                        release_damage(
                                            &block,
                                            without_blood,
                                            e.health().map_or(0.0, |h| h.max),
                                        )
                                    })
                            }),
                        })
                    })
                    .collect();
                if !reperfusion.is_empty() {
                    fields.insert("reperfusion".to_owned(), Value::Array(reperfusion));
                }
                if let Some(treating) = sim.treating(id) {
                    fields.insert(
                        "treating".to_owned(),
                        treating_json(&treating, sim.tick(), false),
                    );
                }
                // What the character applies itself, to another or to itself.
                if let Some(applying) = sim.applying(id) {
                    fields.insert(
                        "applying".to_owned(),
                        treating_json(&applying, sim.tick(), true),
                    );
                }
                // Only while a plate that wears took something: a fresh one lists none.
                crate::plate_cmds::put_plates(fields, sim, e.id);
            }
            Some(listed)
        })
        .collect()
}

/// `{arm_left, arm_right, leg_left, leg_right}`: how much function each limb has left, 1
/// sound to 0 disabled; `broken`, only while any bone is, the limbs whose bone a round broke
/// (`leg_right`): a broken leg keeps the body prone; `lost`, only while any is, the limbs a
/// tourniquet left on cost for good: they work never again, and a lost leg carries no weight.
fn limbs_json(limbs: Limbs) -> Value {
    let mut json = json!({
        "arm_left": limbs.arm_left,
        "arm_right": limbs.arm_right,
        "leg_left": limbs.leg_left,
        "leg_right": limbs.leg_right,
    });
    if let Value::Object(fields) = &mut json
        && limbs.any_broken()
    {
        let broken: Vec<&str> = limbs.broken().iter().map(|l| l.name()).collect();
        fields.insert("broken".to_owned(), json!(broken));
    }
    // Only while a splint is on a limb: the limb's function is its splint's share.
    if let Value::Object(fields) = &mut json
        && !limbs.splinted().is_empty()
    {
        let splinted: Vec<&str> = limbs.splinted().iter().map(|l| l.name()).collect();
        fields.insert("splinted".to_owned(), json!(splinted));
    }
    // Only while a limb is lost to ischaemia: its function, 0, is the others' already.
    if let Value::Object(fields) = &mut json
        && limbs.any_lost()
    {
        let lost: Vec<&str> = limbs.lost().iter().map(|l| l.name()).collect();
        fields.insert("lost".to_owned(), json!(lost));
    }
    json
}

/// An application in progress as `sim.state` and `entity.get` show it: the one on a character
/// (`treating`, with who applies it) or the one a character applies (`applying`, with who is
/// treated), each with how far it is, 0 to 1, by the end of the last tick, which part is on
/// (`phase`: getting the item out of its slot until `out_at_tick`, then the application) and
/// the seconds until it is done.
pub(crate) fn treating_json(treating: &Treating, tick: u64, by_treater: bool) -> Value {
    let mut json = json!({
        "zone": treating.zone,
        "kind": treating.kind.name(),
        "started_tick": treating.started_tick,
        "out_at_tick": treating.out_at_tick,
        "done_at_tick": treating.done_at_tick,
        "progress": treating.progress(tick),
        "left_s": treating.left_s(tick),
        "phase": treating.phase(tick).name(),
    });
    if let Value::Object(fields) = &mut json {
        let other = if by_treater {
            treating.target.0
        } else {
            treating.treater.0
        };
        fields.insert(
            if by_treater { "target" } else { "treater" }.to_owned(),
            json!(other),
        );
        if treating.remove {
            fields.insert("remove".to_owned(), json!(true));
        }
    }
    json
}

/// The `hash` parameter shared by `sim.step` and `sim.state`.
fn hash_param() -> crate::spec::ParamSpec {
    param(
        "hash",
        T::Boolean,
        "Whether the answer carries the state hash (default true). The hash walks every entity \
         that has health, so a host that steps often and does not read it (a window) sends \
         false and the answer has no `hash`.",
    )
    .default(json!(true))
}

/// Puts the state hash in `result` unless the caller asked for none (`hash: false`).
fn put_hash(
    result: &mut Map<String, Value>,
    sim: &Sim,
    p: &Params<'_>,
) -> Result<(), CommandError> {
    if p.bool("hash")?.unwrap_or(true) {
        result.insert("hash".into(), json!(hash(sim)));
    }
    Ok(())
}

fn not_playing() -> CommandError {
    failed("no simulation is running; start one with sim.start")
}

fn running(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session.live_mut().ok_or_else(not_playing)
}

/// Refuses while the world's terrain names a heightmap whose samples the host has not handed
/// over: there is no ground to stand on, and every character would fall forever, silently.
/// `then` says what cannot happen until the samples come.
fn needs_ground(world: &World, then: &str) -> Result<(), CommandError> {
    if world.terrain.as_ref().is_some_and(Terrain::needs_samples) {
        return Err(failed(format!(
            "the terrain's heightmap has no samples yet, so there is no ground to stand on; \
             the host hands them over (terrain.import over gamecraft-cli, or project.open for a \
             project) before {then}"
        )));
    }
    Ok(())
}

fn start_spec() -> CommandSpec {
    spec(
        "sim.start",
        "Play",
        "Starts a simulation on a copy of the document. World commands then change the running \
         world, not the document, until sim.stop. Triggers and scripts waiting for `start` run. \
         A new journal starts (journal.get): it records the commands sent to change the running \
         world and rederives rule actions on replay. The entities with a `body` component become the rigid bodies \
         (body.add). A character the document has seated (the `seated` of its character, as a \
         kept run leaves it) begins the run in that seat, posed and seen from it as before, and \
         its input drives at once. Refused while the terrain names a heightmap that has no samples yet: \
         there is no ground to stand on.",
        vec![],
        "{tick: 0, hash, characters: [ids], bodies: [ids], problems: [sentences], \
         problems_omitted?, events: [{tick, event, script?, error?}], fired: \
         [{trigger or script, tick, event, ok, error?}]}",
        json!({}),
    )
    .play()
}

fn start(session: &mut Session, _p: Params<'_>) -> Result<Value, CommandError> {
    crate::starting::whole(session)
}

/// What `sim.start` says of the world it began with, before anything that waits for the start.
#[derive(Clone)]
pub(crate) struct Begun {
    characters: Vec<u64>,
    bodies: Vec<u64>,
}

/// The first part of `sim.start`: the simulation of the document, before the triggers and the
/// scripts that wait for the start ([`crate::starting`]).
pub(crate) fn begin(session: &mut Session) -> Result<Begun, CommandError> {
    if session.is_playing() {
        return Err(failed(
            "a simulation is already running; stop it first with sim.stop",
        ));
    }
    needs_ground(session.document(), "a simulation can start")?;
    let world = session.document().clone();
    let graphs = crate::graph_cmds::behaviour_graphs(&session.pack_graphs());
    let mut sim = Sim::with_plants(
        world.clone(),
        session.document_ground_shared(),
        session.plant_species(),
    )
    .map_err(failed)?;
    // The graphs the packs gave: a behaviour that names one it cannot run keeps the engine's
    // own, said in the problems of this answer.
    let _ = sim.set_behaviour_graphs(graphs);
    let begun = Begun {
        characters: sim.bodies().map(|(id, _)| id.0).collect(),
        bodies: sim.rigid_bodies().map(|b| b.id.0).collect(),
    };
    session.start_live(sim, world);
    // The vehicles' engines at tick 0: one running from the first tick starts here.
    session.engines_tick();
    triggers::begin_report(session);
    Ok(begun)
}

/// The last part of `sim.start`, once everything that waits for the start ran: its answer.
pub(crate) fn finish(session: &mut Session, begun: Begun) -> Result<Value, CommandError> {
    let report = triggers::take_report(session);
    // The behaviours that walk the navigation mesh get their routes before the first tick.
    crate::walk::sync_walks(session);
    // The standing emitters of the world start at tick 0.
    crate::effects::tick(session, 0);
    session.mark_journal_start();
    // A world played in turns keeps where it started: the oldest state sim.undo gives back.
    if session
        .live()
        .is_some_and(|sim| sim.world().view.turn_based)
    {
        session.keep_turn_start();
    }
    let sim = running(session)?;
    let mut result = Map::new();
    result.insert("tick".into(), json!(sim.tick()));
    result.insert("hash".into(), json!(hash(sim)));
    result.insert("characters".into(), json!(begun.characters));
    result.insert("bodies".into(), json!(begun.bodies));
    put_problems(&mut result, sim);
    report.into_answer(&mut result);
    Ok(Value::Object(result))
}

fn stop_spec() -> CommandSpec {
    spec(
        "sim.stop",
        "Stop",
        "Stops the simulation and throws the running world away, or with `keep` makes it the \
         document, as one undo step, with what the run left of the vehicles' zones and of who \
         sits in which seat (each seated character's `seated`); a `once` trigger the run \
         disabled is enabled again in \
         that document (it had run in that run; a world that starts again from the document is \
         a new run). Its journal stays readable until the next sim.start.",
        vec![
            param(
                "keep",
                T::Boolean,
                "Make the running world (moved characters, game-master changes) the document.",
            )
            .default(json!(false)),
        ],
        "{tick, kept}",
        json!({"keep": false}),
    )
    .play()
    .undoable()
}

fn stop(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let keep = p.bool("keep")?.unwrap_or(false);
    let sim = session.take_live().ok_or_else(not_playing)?;
    session.mixer_mut().engines.clear();
    session.mixer_mut().tools.clear();
    let tick = sim.tick();
    if keep {
        let world = session.rearm_once_triggers(sim.into_world());
        if world != *session.document() {
            session.set_document(world, None);
        }
    }
    Ok(json!({"tick": tick, "kept": keep}))
}

fn step_spec() -> CommandSpec {
    spec(
        "sim.step",
        "Step",
        "Advances the simulation by whole ticks of 1/60 s: `ticks`, or `seconds` rounded to \
         whole ticks (not both); at most 36000 ticks (600 s) per call. In a world that steps \
         on its input (`view.turn_based`, design/turns.md) a step is one tick at the most, and \
         only for a move: an input record stored since the last tick has a control on (a \
         button let go or a look alone is none), a script asked for a turn (`request_turn()`), \
         or this step is asked to be one (`move: true`: the move of a menu's button, of a game \
         master, of a host that passes a turn). 0 ticks otherwise, \
         whatever `ticks` or `seconds` asks above one; send sim.input, then sim.step for each \
         move, or sim.step with `move: true`. After each tick the \
         scenario's triggers and scripts run for the events of that tick, including due `tick` \
         scripts. Variables changed by commands since the last step fire their rules first. \
         The answer lists the events and the rules that fired (at most 1000 of each; \
         `events_omitted` and `fired_omitted` count \
         the rest). Projectiles fly, hit (`hit` events), go through what they can (`penetrate`) \
         or bounce off a surface they meet at a grazing angle (`ricochet`; design/ballistics.md), \
         take health (`down` at 0) and are heard (`heard`); in a character with hit zones a \
         round asks which `zone` it entered, meets the `plate` over it first and takes the \
         zone's share of the damage (design/ballistics.md, Bodies); behaviours decide; started \
         zone's share of the damage (design/ballistics.md, Bodies); a press of `vault` starts \
         a move over or onto an obstacle (`vault` events); behaviours decide; started timers \
         run down (`timer` events); the rigid bodies move, and each one's pose is written into \
         its entity (`bodies`). Refused \
         while the terrain names a heightmap that has no samples yet: there is no ground to \
         stand on.",
        vec![
            param("ticks", T::Integer, "Ticks to advance, 0 to 36000.").default(json!(1)),
            param("seconds", T::Number, "Simulated time to advance, 0 to 600.").unit("s"),
            param(
                "frame_ticks",
                T::Integer,
                "How many ticks of time the frame that steps took, 0 to 36000: a host whose \
                 frames are longer than a tick says so (a page that frames twice a second says \
                 30), and the clock of a session of peers counts it, so that the hosts measure \
                 their links in the same time (design/rollback.md). In a world that is no \
                 session of peers it changes nothing. Default 1.",
            )
            .default(json!(1)),
            param(
                "move",
                T::Boolean,
                "Makes this step a move whatever the records say: in a world that steps on \
                 its input the tick comes though no record has a control on (the move of a \
                 menu's button, of a game master, of a host that passes a turn; a menu sends it \
                 after the button's command); with `ticks` 0 the move waits for the next step. \
                 In a world that steps by the clock it changes nothing: every step ticks.",
            )
            .default(json!(false)),
            hash_param(),
        ],
        &format!(
            "{{tick, time_s, hash?, characters: {CHARACTERS_DOC}, bodies: [{BODY_DOC}], \
             problems: [sentences], problems_omitted?, projectiles: [{PROJECTILE_DOC}], \
             shots: [{{entity, tick, at_s, point, shot: [fire?, reload?, dry?, selector?], \
             mode?, round?, mount?}}], events: [{{tick, event, who?, zone?, plate?, target?, at_s?, name?, \
             timer?, projectile?, shooter?, point?, normal?, speed_mps?, energy_j?, material?, \
             depth_m?, exit?, thickness_m?, entry_speed_mps?, entry_energy_j?, medium?, \
             script?, error?}}], fired: [{{trigger or script, tick, event, ok, error?, turn?}}]}}"
        ),
        json!({"seconds": 0.5}),
    )
    .play()
}

/// Keeps the holes, the scuffs and the dust the events of one tick leave ([`crate::MarkRing`]),
/// with the diameters of the rounds that were in flight before the tick, and what each mark
/// stays on: a character's body or an entity's frame as it was at the hit
/// ([`crate::marks::anchored`]). `before` is how each character's body stood before the tick
/// ([`note_postures`]): the capsule a round met when a leg it broke put the body on the ground
/// later in the same tick. `marked` tells the fragments of a burst.
fn note_marks(
    session: &mut Session,
    events: &[gamecraft_sim::Event],
    calibres: &[(u64, f64)],
    before: &[(EntityId, Posture)],
    marked: &crate::effects::Marked,
) {
    let mut marks = std::mem::take(&mut session.play_mut().marks);
    if let Some(sim) = session.live() {
        let fell = |id: EntityId| {
            events
                .iter()
                .any(|e| matches!(e.kind, EventKind::Down { target, .. } if target == id))
        };
        for event in events {
            let id = match &event.kind {
                EventKind::Hit { projectile, .. }
                | EventKind::Penetrate { projectile, .. }
                | EventKind::Ricochet { projectile, .. } => *projectile,
                _ => continue,
            };
            // A burst's fragments mark the bodies they hit and nothing else: hundreds of holes
            // would push every other mark out of the ring. What a burst leaves where it went
            // off is the pack's.
            let on_a_body = event
                .kind
                .target()
                .and_then(|target| sim.world().entity(target))
                .is_some_and(|e| e.character().is_some());
            if !on_a_body && marked.of(id).is_some_and(|m| m.part_of_a_burst()) {
                continue;
            }
            let calibre = calibres
                .iter()
                .find(|(p, _)| *p == id)
                .map(|(_, mm)| *mm)
                .or_else(|| {
                    sim.projectiles()
                        .iter()
                        .find(|p| p.id == id)
                        .and_then(|p| p.diameter_mm)
                });
            marks.note(
                event.tick,
                &event.kind,
                calibre,
                |target, point, normal, along| {
                    crate::marks::anchored(
                        sim,
                        |id| {
                            before
                                .iter()
                                .find(|(who, _)| *who == id)
                                .map(|(_, posture)| *posture)
                        },
                        fell(target),
                        target,
                        point,
                        normal,
                        along,
                    )
                },
            );
        }
    }
    session.play_mut().marks = marks;
}

/// How every character's body stands before a tick is stepped, for the marks a round leaves in
/// it ([`note_marks`]): only those not standing tall (the default is understood), from the
/// simulation's own list of bodies, so the world is never walked for it (AGENTS.md rule 18).
/// Kept in the play log from one tick to the next so that nothing is allocated per tick.
fn note_postures(sim: &Sim, out: &mut Vec<(EntityId, Posture)>) {
    out.clear();
    out.extend(
        sim.bodies()
            .filter(|(_, body)| !body.posture.is_default())
            .map(|(id, body)| (id, body.posture)),
    );
}

pub(crate) fn step_ticks(p: Params<'_>) -> Result<u32, CommandError> {
    let max = u64::from(MAX_STEP_TICKS);
    let max_s = max / u64::from(TICK_HZ);
    let ticks = match (p.u64("ticks")?, p.f64("seconds")?) {
        (Some(_), Some(_)) => {
            return Err(bad("give `ticks` or `seconds`, not both"));
        }
        (Some(t), None) => {
            if t > max {
                return Err(bad(format!(
                    "`ticks` is {t}; at most {max} ticks ({max_s} s) per call; step again for \
                     more"
                )));
            }
            t
        }
        (None, Some(s)) => {
            let t = (s * f64::from(TICK_HZ)).round();
            if !(0.0..=max as f64).contains(&t) {
                return Err(bad(format!(
                    "`seconds` is {s}; it must be from 0 to {max_s} ({max} ticks) per call; \
                     step again for more"
                )));
            }
            t as u64
        }
        (None, None) => 1,
    };
    Ok(u32::try_from(ticks).unwrap_or(MAX_STEP_TICKS))
}

/// What a step of more than one tick is told in a world that steps on its input.
fn turns_only(what: &str, given: impl std::fmt::Display) -> CommandError {
    bad(format!(
        "`{what}` is {given}; this world steps on its input (`view.turn_based`), so a step is \
         one tick at the most, and only for a move: send sim.input, then sim.step for each \
         move, or sim.step with `move: true` for a move that is no player's control \
         (docs/design/turns.md)"
    ))
}

fn step(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let ticks = step_ticks(p)?;
    // The time the frame took, for the clock of a session of peers: at most a step's worth.
    let frame_ticks = p
        .u64("frame_ticks")?
        .unwrap_or(1)
        .min(u64::from(MAX_STEP_TICKS));
    let sim = running(session)?;
    needs_ground(sim.world(), "the simulation can step")?;
    let turn_based = sim.world().view.turn_based;
    let start = sim.tick();
    if turn_based && ticks > 1 {
        return match (p.u64("ticks")?, p.f64("seconds")?) {
            (Some(given), _) => Err(turns_only("ticks", given)),
            (_, Some(given)) => Err(turns_only("seconds", given)),
            _ => Err(turns_only("ticks", ticks)),
        };
    }
    let in_rollback = session.rollback().is_some();
    // A session of peers steps one tick a frame (docs/design/rollback.md, *The frame loop*),
    // and more only while it catches up with the present after a late join.
    let catching_up = session
        .rollback()
        .map_or(0, |rollback| rollback.catch_up_ticks());
    let ticks = u64::from(ticks);
    if in_rollback && ticks > 1 + catching_up {
        let one_tick = format!(
            "a session of peers steps one tick a frame, its frame loop \
             (docs/design/rollback.md): sim.step with `ticks: 1` for each frame, and up to \
             `ticks: {}` only while it catches up with the present after a late join",
            1 + crate::rollback::CATCH_UP_TICKS_PER_FRAME
        );
        return match (p.u64("ticks")?, p.f64("seconds")?) {
            (Some(given), _) => Err(bad(format!("`ticks` is {given}; {one_tick}"))),
            (_, Some(given)) => Err(bad(format!(
                "`seconds` is {given} ({ticks} ticks); {one_tick}"
            ))),
            _ => Err(bad(format!("`ticks` is {ticks}; {one_tick}"))),
        };
    }
    // A step asked to be a move is one, whatever the records say: the move of a menu's button,
    // of a game master, of a host that passes a turn (`docs/design/turns.md`).
    if p.bool("move")?.unwrap_or(false) {
        running(session)?.note_move();
    }
    // A session of peers reads its inbox first: a late input that differs from what was
    // stepped puts the snapshot back and steps the ticks again here, before the frame's own
    // work, so that the frame starts (the `var` events of the tick before, the answer) as it
    // does on every peer (`crate::rollback::prepare`).
    if in_rollback {
        crate::rollback::prepare(session, ticks, frame_ticks)?;
    }
    gamecraft_sim::profile::mark("engine: the command's start");
    triggers::begin_report(session);
    triggers::run_pending(session, start)?;
    let mut shots = Vec::new();
    if in_rollback {
        crate::rollback::frame(session, ticks, &mut shots)?;
    } else {
        for _ in 0..ticks {
            if !step_one_tick(session, true, &mut shots)? {
                break;
            }
        }
    }
    let report = triggers::take_report(session);
    let sim = running(session)?;
    let mut result = Map::new();
    result.insert("tick".into(), json!(sim.tick()));
    result.insert("time_s".into(), json!(sim.time_s()));
    gamecraft_sim::profile::mark("engine: before the answer");
    put_hash(&mut result, sim, &p)?;
    gamecraft_sim::profile::mark("engine: the answer's state hash");
    result.insert("characters".into(), json!(characters(sim)));
    result.insert("bodies".into(), json!(bodies_json(sim)));
    put_problems(&mut result, sim);
    result.insert("projectiles".into(), json!(projectiles_json(sim)));
    result.insert("shots".into(), json!(shots_json(&shots)));
    report.into_answer(&mut result);
    if ticks > 0 {
        session.bump_view();
    }
    gamecraft_sim::profile::mark("engine: the answer");
    Ok(Value::Object(result))
}

fn undo_spec() -> CommandSpec {
    spec(
        "sim.undo",
        "Undo turns",
        "Takes the running simulation back by `turns` turns (default 1): the state, the tick \
         and the state hash are those the earlier turn ended with, exactly, as if the moves \
         after it had not been made; a move made again from there gives the same hash again. \
         Only in a world that steps on its input (`view.turn_based`, docs/design/turns.md), \
         where each tick is a move (a record sent with a control on, a step asked with `move`, \
         a turn a script asked for): the session keeps the \
         simulation as it stood at the end of each of its last turns, and where the run \
         started (at most 256; `sim.state` says how many under `turns`); what was changed \
         since that turn goes with the turns after it. The journal \
         keeps every entry, this one included: a replay runs the undo as it ran. Refused \
         without a simulation, in a world that steps by the clock, and for more turns than \
         are kept.",
        vec![
            param(
                "turns",
                T::Integer,
                "Turns to take back, 0 to the number kept (default 1); 0 changes nothing.",
            )
            .default(json!(1)),
        ],
        "{tick, hash, turns}",
        json!({"turns": 1}),
    )
    .play()
}

/// Steps one tick of the running simulation and runs what comes after a tick: the marks, the
/// effects, the notes of the HUD and the screens, the triggers of its events, the order
/// queues, the ways planned for the next tick. Whether a tick stepped: in a world that steps
/// on its input, only a move steps (`docs/design/turns.md`). With `notes` false the tick is
/// stepped again after a rollback (`crate::rollback`): what is the world's runs as ever, what
/// is the host's own (the marks, the effects, the sounds, the notes of the picture, the
/// shots) is left as the first pass left it.
pub(crate) fn step_one_tick(
    session: &mut Session,
    notes: bool,
    shots: &mut Vec<gamecraft_sim::Shots>,
) -> Result<bool, CommandError> {
    // From outside any command nothing of the tick runs (`Session::require_nested`): a
    // session of peers would refuse what its scripts emit and journal them as sent from
    // outside.
    session.require_nested("a tick stepped")?;
    let turn_based = session
        .live()
        .is_some_and(|sim| sim.world().view.turn_based);
    // A world that steps on its input ticks for a move and for nothing else: a record sent
    // with a control on, a step asked to be one, a turn a script asked for
    // (`docs/design/turns.md`); the rules of what changed since the last step have run
    // above, as for any step, and may have asked.
    if turn_based && !session.live().is_some_and(Sim::move_pending) {
        return Ok(false);
    }
    if turn_based {
        session.keep_turn_start();
    }
    // How each body stands now, for a mark on a body that drops within the tick (the
    // scratch list of the play log, so that nothing is allocated per tick).
    let postures = if notes {
        let mut postures = std::mem::take(&mut session.play_mut().postures);
        if let Some(sim) = session.live() {
            note_postures(sim, &mut postures);
        }
        Some(postures)
    } else {
        None
    };
    let sim = running(session)?;
    // The diameters of the rounds in flight, for the marks they leave: a round that hits is
    // gone from the list by the time its event is out.
    let calibres: Vec<(u64, f64)> = if notes {
        sim.projectiles()
            .iter()
            .filter_map(|p| Some((p.id, p.diameter_mm?)))
            .collect()
    } else {
        Vec::new()
    };
    let mut marked = crate::effects::Marked::default();
    if notes {
        marked.add(sim, &[]);
    }
    gamecraft_sim::profile::mark("engine: before the tick");
    sim.step(1);
    let tick = sim.tick();
    let events = sim.take_events();
    let fired = sim.take_fired();
    if notes {
        session.debug.get_mut().step();
        session.mixer_mut().tick();
        session.engines_tick();
        let postures = postures.unwrap_or_default();
        if let Some(sim) = session.live() {
            marked.add(sim, &events);
        }
        note_marks(session, &events, &calibres, &postures, &marked);
        session.play_mut().postures = postures;
        crate::effects::note(session, &events, &marked);
        session.play_mut().note_bursts(&events);
        crate::effects::tick(session, tick);
        crate::hud_cmds::note(session, &events, &fired);
        crate::ui_cmds::note(session, &events);
        // What the launchers did, for the pictures of a host that has no window to hand them
        // over (`Session::shots`): the last second's.
        session
            .play_mut()
            .note_shots(&fired, tick as f64 * gamecraft_sim::DT);
        shots.extend(fired);
        session.note_gaits();
    }
    gamecraft_sim::profile::mark("engine: marks, effects, HUD notes");
    for event in events {
        triggers::happen(session, event.tick, Happening::Sim(event.kind))?;
    }
    triggers::run_pending(session, tick)?;
    triggers::ticking(session, tick)?;
    triggers::expire_messages(session, tick);
    gamecraft_sim::profile::mark("engine: triggers and scripts");
    // A character whose order is done takes the next one of its queue.
    crate::order_queue::sync(session, tick);
    // The ways towards what moves, asked for by this tick's decisions, are planned over
    // the mesh for the next one.
    crate::steer::sync(session);
    // A character the last ticks held back by something the mesh does not know gets a way
    // round it, or its order fails and says why.
    crate::held::sync(session);
    gamecraft_sim::profile::mark("engine: orders and ways");
    // A world that steps on its input keeps the tick that just ended as a turn: the
    // simulation as it stands now is what sim.undo gives back for it. The first one
    // keeps where it started too.
    if turn_based && let Some(end) = session.live().cloned() {
        session.keep_turn(end);
    }
    Ok(true)
}

fn undo(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    if !sim.world().view.turn_based {
        return Err(failed(
            "this world steps by the clock, so it has no turns: sim.undo takes back the moves \
             of a world that steps on its input (view.set {turn_based: true}, \
             docs/design/turns.md)",
        ));
    }
    let turns = p.u64("turns")?;
    if let Some(given) = turns.filter(|given| i64::try_from(*given).is_ok_and(|n| n < 0)) {
        return Err(bad(format!(
            "`turns` is negative ({given}); it must be 0 or more"
        )));
    }
    if turns.unwrap_or(1) == 0 {
        // Nothing changes, and the answer says where the run stands.
        return Ok(json!({"tick": sim.tick(), "hash": hash(sim), "turns": 0}));
    }
    let kept = session.turns_kept();
    let given = turns.unwrap_or(1);
    if given > kept as u64 {
        let how_many = match kept {
            0 => "no turn is kept".to_string(),
            1 => "at most 1 turn is kept".to_string(),
            n => format!("at most {n} turns are kept"),
        };
        return Err(bad(format!(
            "`turns` is {given}; {how_many} for sim.undo: the simulation has stepped {kept} \
             tick{} since it started (sim.start) or was loaded (sim.load)",
            if kept == 1 { "" } else { "s" }
        )));
    }
    let back = session
        .take_turns(usize::try_from(given).unwrap_or(usize::MAX))
        .ok_or_else(|| failed("the turn to go back to is not kept"))?;
    let Some(sim) = session.restore_turn(back) else {
        return Err(failed(
            "the simulation did not come back from its earlier turn",
        ));
    };
    let tick = sim.tick();
    let hash = hash(sim);
    // What changed since the last tick waited for a step; it came after the turn that is
    // undone, and goes with it. A tick stepped again has a script budget of its own. The
    // journal's end is the restored state's, as `record` writes it after this command.
    session.play_mut().pending_vars.clear();
    session.play_mut().script_operations = None;
    session.take_gaits_back();
    let mut result = Map::new();
    result.insert("tick".into(), json!(tick));
    result.insert("hash".into(), json!(hash));
    result.insert("turns".into(), json!(given));
    session.bump_view();
    Ok(Value::Object(result))
}

/// What the launchers did in the steps, for the picture: a weapon's clips, a flash, a kick,
/// the fire mode its selector lever moved to (`selector`, with `mode`) and the ammunition
/// each shot named (`round`), and `mount` (true) for a shot of the mount of the seat `entity`
/// sits on. Never part of the state hash.
fn shots_json(shots: &[gamecraft_sim::Shots]) -> Vec<Value> {
    shots
        .iter()
        .map(|s| {
            let mut shot = Vec::new();
            if s.fired.fires() {
                shot.push("fire");
            }
            if s.fired.reloads() {
                shot.push("reload");
            }
            if s.fired.is_dry() {
                shot.push("dry");
            }
            if s.fired.selects() {
                shot.push("selector");
            }
            let mut row = json!({
                "entity": s.entity,
                "tick": s.tick,
                "at_s": s.tick as f64 * gamecraft_sim::DT,
                "point": s.point,
                "shot": shot,
            });
            if let Some(mode) = s.selector
                && let Some(object) = row.as_object_mut()
            {
                object.insert("mode".into(), json!(mode.name()));
            }
            // The ammunition the launcher named for the shot, while it names any.
            if let Some(round) = &s.round
                && let Some(object) = row.as_object_mut()
            {
                object.insert("round".into(), json!(round));
            }
            // The mount of its seat fired, not its own weapon.
            if s.mount
                && let Some(object) = row.as_object_mut()
            {
                object.insert("mount".into(), json!(true));
            }
            row
        })
        .collect()
}

fn input_spec() -> CommandSpec {
    spec(
        "sim.input",
        "Input",
        "Stores what a character is asked to do; it holds until replaced. Fields left out keep \
         their last value; a character's first input starts from standing still, facing its \
         current rotation. `face` and `face_entity` are held: every tick, before anybody \
         moves, the character turns towards the point or the entity (a character's chest), and \
         with `face_entity` and a launcher it also aims the pitch at it, allowing for the drop \
         in a vacuum (query.aim gives the exact solution against drag and wind); `pitch_deg` \
         given takes the pitch back. `yaw_deg` replaces a held facing, and `face: null` or \
         `face_entity: null` clears it, keeping the current facing. A character with a \
         behaviour is taken over: its behaviour stops deciding until sim.release. A character \
         that is down takes no input. The posture goes where `stance`, `stance_adjust`, `lean`, \
         `lean_adjust`, `head_yaw_deg` and `head_pitch_deg` ask, at its own pace: a crouch in \
         about 0.4 s, the ground in 1.2 s, a lean in 0.25 s (design/stance.md). The walking \
         pace is a share of the walking speed: `pace` sets it, `pace_adjust` moves it a step \
         of 0.25 at a time; `run` overrides it while held. A lean and a \
         rise stop where the eye would come within 12 cm of a wall or the ground. `jump` while \
         the stance asked for is not standing asks for standing tall instead: the character \
         straightens up, and that press does not jump. `vault` is a press: the character \
         vaults over or climbs onto the obstacle along its facing, in 0.6 to 1.2 s by its \
         height (design/vault.md). `treat` makes the character apply a treatment to a zone of \
        a body, or to a whole body, over a number of ticks (a tourniquet, a dressing, a splint or \
        a heal: an item's data or a tourniquet's seconds; with an item, the time to get it out of \
        its slot, the slot's `access_s`, comes first; design/ballistics.md, Treatment and \
        healing); it is not kept in the stored input: it starts the application at once, with a \
        `treating` event, and `sim.state` lists it under the one treated and under the treater, \
        with its phase (`access`, then `application`) and the time left. \
        A vehicle, an entity with a `vehicle` component, takes `throttle`, `steer` and `brake` \
        instead, by its own id, and none of the character's fields: they hold until replaced, \
        like a character's (design/physics.md, Vehicles). A character seated in a driver's \
        seat (vehicle.enter) takes the three as well, beside its own fields: they drive that \
        vehicle, added to its own input, and go when it leaves the seat and from the tick it \
        goes down (since 2026-12-28: a seat whose occupant is down asks nothing, as an empty \
        seat, and no brake or parking brake comes on; the whole record is let go, a record \
        given while it is down does not stay, and once it is up again it drives by a new \
        input only); one on foot or in \
        another seat is refused them, by name (design/physics.md, Seats). A character in a \
        seat whose `weapons` is false (since 2026-12-09) keeps the weapon it carries of its \
        own quiet while it sits there: `fire`, `aiming`, `reload` and `fire_mode` act on \
        nothing of it, and the answer's `note` says so; a seat's ring mount is served as ever. \
        A vehicle with a \
        `drivetrain` block takes the `handbrake` and the `clutch` pedal too, and the buttons \
        `gear_up` and `gear_down` of a manual gearbox and `diff_lock` of lockable \
        differentials, which act once each time they turn true (design/vehicle-dynamics.md, \
        Step 3); refused, by name, for a vehicle without what they need. The actuators of a \
        body, a vehicle's or any body's (the joints below it with an `actuator`; \
        design/physics.md, *Actuators*), take `axes` and `targets` by the body's own id, with \
        nothing else: an axis, -1 to 1, moves its actuator's target at the actuator's speed \
        every tick and holds until replaced (the whole set replaces the last: one left out is \
        let go, `{}` lets all go), and a target sends it there now, within the joint's limits. \
        In a session of peers an input carries records only: `axes` and `targets` are refused, \
        and the actuators are driven by the seats' `controls` through the driver's record.",
        vec![
            param("entity", T::Entity, "The character, the vehicle or the body whose actuators are driven: its id or name.").required(),
            param(
                "forward",
                T::Number,
                "-1 (back) to 1 (forward), along the facing.",
            ),
            param(
                "throttle",
                T::Number,
                "Of a vehicle, or of a character seated in a driver's seat: the engine, -1 \
                 (reverse) to 1 (full force).",
            ),
            param(
                "steer",
                T::Number,
                "Of a vehicle, or of a seated driver: the steering wheels, -1 (right) to 1 \
                 (left), times the vehicle's `max_steer_deg`.",
            ),
            param(
                "brake",
                T::Number,
                "Of a vehicle, or of a seated driver: the brakes, 0 (off) to 1 (full force).",
            ),
            param(
                "handbrake",
                T::Number,
                "Of a vehicle, or of a seated driver: the handbrake, 0 (off) to 1, on the \
                 wheels the `brakes` block names (without the block: the wheels furthest \
                 back, by the force of the brakes).",
            ),
            param(
                "clutch",
                T::Number,
                "Of a vehicle with a `drivetrain` block, or of its seated driver: the clutch \
                 pedal, 0 (engaged) to 1 (open).",
            ),
            param(
                "gear_up",
                T::Boolean,
                "Of a vehicle with a manual gearbox, or of its seated driver: the gear up \
                 button. A press: it shifts once, when it turns true, let go and pressed again \
                 between two ticks included.",
            ),
            param(
                "gear_down",
                T::Boolean,
                "The gear down button, to neutral and to reverse: a press, when it turns true, \
                let go and pressed again between two ticks included.",
            ),
            param(
                "diff_lock",
                T::Boolean,
                "The differential lock button: it locks and unlocks every differential the \
                 `drivetrain` block marks lockable: a press, when it turns true, let go and \
                 pressed again between two ticks included.",
            ),
            param(
                "axes",
                T::Object,
                "Of a body with actuators below it (joints with an `actuator`; \
                 design/physics.md, *Actuators*): `{<actuator>: -1..1}` by each actuator's id or \
                 name. Every tick an axis moves its actuator's target at the actuator's speed, \
                 within the joint's limits, and holds until replaced; the whole set replaces the \
                 last, an actuator left out is let go where its target stands, and `{}` lets all \
                 go. Refused, by name, for a value outside -1 to 1 or an entity that is no \
                 actuator of this body. Not for a character's or a vehicle's other fields.",
            ),
            param(
                "targets",
                T::Object,
                "Of a body with actuators below it: `{<actuator>: number}` in degrees of a hinge \
                 or metres of a slider, from the pose the joint was made at, within the joint's \
                 limits (the error names them): each actuator goes there now, at its speed, and \
                 holds. Same refusals as `axes`.",
            ),
            param(
                "seat_next",
                T::Boolean,
                "Of a character seated in a vehicle: the button that moves it to the next \
                seat of the vehicle, the first free one round the list: a press, when it turns \
                true, let go and pressed again between two ticks included. Refused by name for \
                a character on foot.",
            ),
            param(
                "seat_previous",
                T::Boolean,
                "Of a character seated in a vehicle: the button that moves it to the seat \
                before, round the list; a press, as `seat_next`.",
            ),
            param(
                "right",
                T::Number,
                "-1 (left) to 1 (right), across the facing.",
            ),
            param(
                "yaw_deg",
                T::Number,
                "The facing, counter-clockwise from north seen from above; replaces a held \
                 `face` or `face_entity`. Give one of the three.",
            )
            .unit("deg"),
            param(
                "face",
                T::Point2,
                "Held: the character keeps turning towards the ground point [x, z], every tick; \
                 null clears a held facing, keeping the current one.",
            )
            .unit("m"),
            param(
                "face_entity",
                T::Entity,
                "Held: the character keeps turning towards this entity (its id or name; a \
                 character's chest), every tick, and aims its launcher's pitch at it; null \
                 clears a held facing, keeping the current one.",
            ),
            param("run", T::Boolean, "Run instead of walk."),
            param(
                "jump",
                T::Boolean,
                "Held: a jump starts whenever the character stands on the ground.",
            ),
            param(
                "interact",
                T::Boolean,
                "Held: interacts once, when it turns true, with the nearest interactable \
                 within reach that the character faces; with none in reach, a character with a \
                 `throw` block takes the nearest light dynamic body it reaches and faces in \
                 its hands, and with a body in its hands it puts it down.",
            ),
            param(
                "pitch_deg",
                T::Number,
                "Where the character aims, up from level, -89 to 89; it does not turn the body. \
                 It takes the pitch back from a held `face_entity`.",
            )
            .unit("deg"),
            param(
                "fire",
                T::Boolean,
                "Held: the character's launcher fires every `rate_s` while it has shots. With \
                 a body in its hands (a `throw` block) the hold charges a throw instead, and \
                 letting it go throws the body along the look. A seat whose `weapons` is false \
                 keeps the launcher quiet while the character sits in it (design/physics.md, \
                 *Seats*): the value is kept and counts again once it is out.",
            ),
            param(
                "aiming",
                T::Boolean,
                "Held: the character aims down its sights. Its launcher's shots then disperse \
                 over a quarter of the cone its posture and motion leave (hip fire is four times \
                 as wide). It does not turn the body; a window also holds what the character \
                 carries up to its eye.",
            ),
            param(
                "stance",
                T::String,
                "The stance the body goes to: \"stand\" (standing tall), \"crouch\" (the \
                 middle crouch) or \"prone\" (up on the elbows). It sets `stance_height` to that \
                 notch. Crouched it walks slower and shoots steadier, prone it crawls, shoots \
                 steadiest and may not run or jump; standing up under a low ceiling stops where \
                 the head would hit it.",
            )
            .allowed(&STANCES),
            param(
                "stance_adjust",
                T::Integer,
                "While it is 1 or -1, one notch higher or lower every tick, as far as the nine \
                 notches go (two prone, three crouched, four standing); the stance asked for \
                 moves with it. Give 1 or -1 once for one notch; 0 (the default) stops.",
            ),
            param(
                "pace",
                T::Number,
                "The walking pace: a share of the character's walking speed, 0.25 to 1 (1 is \
                 its whole walk, the default). It multiplies what the stance leaves of the \
                 speed, so a prone character crawls slower at a lower pace too, and it stays \
                 until replaced. `run` overrides it while held.",
            ),
            param(
                "pace_adjust",
                T::Integer,
                "While it is 1 or -1, one step of the pace ladder (0.25, 0.5, 0.75, 1) faster \
                 or slower every tick, from the step nearest to `pace`, as far as its ends. \
                 Give 1 or -1 once for one step; 0 (the default) stops.",
            ),
            param(
                "lean",
                T::Number,
                "The lean the character keeps, -1 (left) to 1 (right).",
            ),
            param(
                "lean_adjust",
                T::Integer,
                "Held at 1 or -1: leans on from `lean` towards that side, progressively (a \
                 little each tick); back to 0 it returns to `lean`. The eye and the muzzle move \
                 sideways, the feet stay.",
            ),
            param(
                "head_yaw_deg",
                T::Number,
                "Free look: where the head turns apart from the body, counter-clockwise from its \
                 facing (negative turns it to the right), -100 to 100 standing or crouched and \
                 -60 to 60 prone. The eye, the camera and what the character sees follow the \
                 head; the body, the feet and the muzzle do not.",
            )
            .unit("deg"),
            param(
                "head_pitch_deg",
                T::Number,
                "Free look: where the head looks, up from level, -89 to 89.",
            )
            .unit("deg"),
            param(
                "vault",
                T::Boolean,
                "True for one tick: the character vaults over the obstacle along its facing \
                 (a wall whose top is 0.35 to 1.3 m above its feet, within 0.8 m of it) when \
                 there is standing room within 1.5 m beyond, or climbs onto it when its top \
                 can be walked and there is none. The tick that tries it clears the field, \
                 vault or none: true again for another. Refused prone, in the air and by a \
                 higher wall; while it lasts the character cannot fire or aim \
                 (design/vault.md).",
            ),
            param(
                "grab",
                T::Boolean,
                "True for one tick: the character takes hold of the nearest character that is \
                 down within its reach and in front of it, to drag it by its shoulders, or \
                 lets go of the one it drags (body.take, body.release). The tick that tries \
                 it clears the field, taken or not: true again for another. A character \
                 whose `character` has a `drag` block; while it drags it walks backwards \
                 facing the body at the block's share of its walk, and `forward` is the way \
                 the body travels; it does not run, jump, vault, fire or treat \
                 (design/physics.md, Dragging a body).",
            ),
            param(
                "fire_mode",
                T::Boolean,
                "True for one tick: the character's launcher steps to the next of the fire \
                 modes it declares (`fire_modes`: safe, semi, burst, auto), around to the \
                 first. A launcher without modes keeps firing as it did, and the press changes \
                 nothing (sim.state shows the mode as `fire_mode`; design/ballistics.md, *Fire \
                 modes and zeroes*).",
            ),
            param(
                "zero_adjust",
                T::Integer,
                "While it is 1 or -1, the zero of the character's launcher moves one setting \
                 further or nearer every tick, through the ranges it declares (`zeros_m`); \
                 nothing without a list. Give 1 or -1 once for one setting; 0 (the default) \
                 stops. The bore is raised over the aim for the setting in use (sim.state shows \
                 it as `zero_m`).",
            ),
            param(
                "hold_breath",
                T::Boolean,
                "Held: while the character also aims, its shots steady to 0.4 of their spread \
                 over 0.3 s, for up to 8 s; held longer they sway 1.6 times as wide until its \
                 breath is back (6 s for a whole breath, less for less). Without `aiming` it \
                 does nothing (design/ballistics.md, *Hold breath*; the numbers are estimates).",
            ),
            param(
                "flashlight",
                T::Boolean,
                "True for one tick: the character switches the `light` it carries on or off \
                 (a `lamp` event). The tick that tries it clears the field, a change or none: \
                 true again for another. Without a light nothing happens \
                 (design/controls.md, *The flashlight*).",
            ),
            param(
                "weapon",
                T::Any,
                "A press, for a character that carries `weapons`: the next slot (\"next\"), the \
                 previous one (\"previous\"), around to the first and the last, or a slot by its \
                 name or its index (0 the first). The tick that takes it starts the switch, which \
                 lasts the slot drawn's `switch_s` (0.8 s by default) and clears the field, a \
                 change or none: during it the character fires nothing, and a reload of the slot \
                 put away is cancelled. Each slot keeps its own rounds, fire mode and zero. \
                 Refused, naming the slot and the slots it carries, for one it does not have; \
                 nothing for a character with a plain `launcher` (sim.state shows what is carried \
                 as `weapons`; design/held-weapon.md, *Carried in slots*).",
            ),
            param(
                "weapon_slot",
                T::Integer,
                "A press, for a character whose container has weapon slots (a slot with a \
                 `weapon_key`): the weapon slot with this key, 1 to 8, is drawn and the one in \
                 the hands put away. It takes the held item's `hold.holster_s` plus the drawn \
                 item's `hold.draw_s` (0.5 s each by default), in whole ticks, during which \
                 nothing fires and the weapon is not aimed; `weapon_switched` says when the new \
                 weapon is in the hands. An empty slot, the slot in the hands and the one being \
                 drawn do nothing; a new press during a switch replaces its target and a reload \
                 under way is cancelled. The tick that takes it clears the field. Refused for a \
                 key outside 1 to 8 and for a character without weapon slots (design/inventory.md, \
                 *Weapons*).",
            ),
            param(
                "weapon_switch",
                T::Boolean,
                "True for one tick: as `weapon_slot`, the next non-empty weapon slot by key after \
                 the one held or being drawn, around to the first.",
            ),
            param(
                "weapon_previous",
                T::Boolean,
                "True for one tick: as `weapon_slot`, the weapon slot that was held before the last \
                 switch ended.",
            ),
            param(
                "reload",
                T::Boolean,
                "True for one tick: the character reloads the launcher in its hands. A fed weapon \
                 (an item with a `well` slot) takes the fullest magazine of the slots its \
                 container's `reload_from` names, when that one holds more rounds than the one \
                 in the well: it takes `reload_s` (`reload_empty_s` for an empty weapon) plus the \
                 source slot's `access_s`, in whole ticks, during which nothing fires; then the \
                 old magazine goes back to the slot the new one came from and `reloaded` is \
                 said. Any other launcher (a plain `launcher` component, a `weapons` slot, an \
                 item without a well) refills: `reload_s` with rounds left, `reload_empty_s` \
                 when empty (else `reload_s`; never less than `rate_s`); `reload` in sim.state \
                 says how far it is. A press during a reload, during a switch, on a full \
                 magazine or by a character that is down changes nothing. Refused for an entity \
                 without a launcher to reload.",
            ),
            param(
                "raise_held",
                T::Boolean,
                "True for one tick: a toggle. The weapon in the character's hands is lowered \
                 against its chest (the muzzle down), or comes up again over the weapon's \
                 `raise_s` (0.25 s by default). While it is down nothing fires, and a `fire` \
                 while it is down raises it and fires once it is up, so a lowered weapon never \
                 eats a shot; `sim.state` lists `weapon_down` while it is. A run keeps the \
                 weapon down too and it comes up by itself when the run stops. The tick that \
                 takes it clears the field; nothing for a character without a weapon in its \
                 hands.",
            ),
            param(
                "actions",
                T::Object,
                "The actions a pack declares that are on, by name: `true` or 1 for a button, a \
                 held axis's value (-1 to 1), a relative axis's change over the tick. The \
                 whole set replaces the one before; `{}` turns all off, a name left out is \
                 off. An event `action` is given for each that turns on or off, and a trigger \
                 reads them (`action`, `action_went_on`; design/controls.md, *A pack's own \
                 actions*). Part of the state hash only while any is on.",
            ),
            param("treat", T::Object, TREAT_DOC),
        ],
        &format!(
            "{INPUT_DOC}: the stored input, with `note` when look fields are given that the \
             world's camera does not take (design/camera.md, *Look*): they move the character, \
             its head and its aim, never the view"
        ),
        json!({"entity": "Scout", "forward": 1, "face": [0, -60], "run": true}),
    )
    .play()
}

fn input_json(id: u64, i: &Input) -> Value {
    let mut map = json!({
        "entity": id,
        "forward": i.forward,
        "right": i.right,
        "yaw_deg": i.yaw_deg,
        "run": i.run,
        "jump": i.jump,
        "interact": i.interact,
        "pitch_deg": i.pitch_deg,
        "fire": i.fire,
        "aiming": i.aiming,
        "face": match i.face {
            Some(Face::Point(p)) => json!(p),
            _ => Value::Null,
        },
        "face_entity": match i.face {
            Some(Face::Entity { id, .. }) => json!(id.0),
            _ => Value::Null,
        },
        "face_pitch": matches!(i.face, Some(Face::Entity { pitch: true, .. })),
        "stance": i.stance.name(),
        "stance_height": i.stance_height,
        "stance_adjust": i.stance_adjust,
        "lean": i.lean,
        "lean_adjust": i.lean_adjust,
        "head_yaw_deg": i.head_yaw_deg,
        "head_pitch_deg": i.head_pitch_deg,
        "vault": i.vault,
        "pace": i.pace,
        "pace_adjust": i.pace_adjust,
        "fire_mode": i.fire_mode,
        "zero_adjust": i.zero_adjust,
        "hold_breath": i.hold_breath,
        "flashlight": i.flashlight,
    });
    // Only while it is on, as the document, the wire and the state hash have it: an input
    // without a press lists none, and the answer for a world that never presses is what it
    // was, to the bit.
    if i.grab
        && let Value::Object(fields) = &mut map
    {
        fields.insert("grab".into(), json!(true));
    }
    // Only while any is on: an input without them lists none.
    if !i.actions.is_empty()
        && let Value::Object(fields) = &mut map
    {
        fields.insert("actions".into(), json!(i.actions));
    }
    // Only while a press waits for its tick: the tick that takes it clears the field.
    if let Some(ask) = &i.weapon
        && let Value::Object(fields) = &mut map
    {
        fields.insert("weapon".into(), json!(ask));
    }
    if let Value::Object(fields) = &mut map {
        if let Some(key) = i.weapon_slot {
            fields.insert("weapon_slot".into(), json!(key));
        }
        for (name, on) in [
            ("weapon_switch", i.weapon_switch),
            ("weapon_previous", i.weapon_previous),
            ("reload", i.reload),
            ("raise_held", i.raise_held),
            ("seat_next", i.seat_next),
            ("seat_previous", i.seat_previous),
        ] {
            if on {
                fields.insert(name.into(), json!(true));
            }
        }
    }
    map
}

/// What the getters of a `treat` field say, with `treat.` in front of the field's name.
fn of_treat<T>(read: Result<T, CommandError>) -> Result<T, CommandError> {
    read.map_err(|e| match e {
        CommandError::BadParams(m) => CommandError::BadParams(m.replacen('`', "`treat.", 1)),
        CommandError::Failed(m) => CommandError::Failed(m.replacen('`', "`treat.", 1)),
        other => other,
    })
}

/// The `treat` parameter of `sim.input`, when given, read against the running world: every
/// field is checked, and named as `treat.<field>` when it is wrong. Which form it is, and
/// what the running world says of it, the simulation checks when it starts the treatment,
/// naming the field the same way.
fn treat_param(p: &Params<'_>, sim: &Sim, id: EntityId) -> Result<Option<Treat>, CommandError> {
    let Some(v) = p.value("treat") else {
        return Ok(None);
    };
    let Some(object) = v.as_object() else {
        return Err(bad(format!(
            "`treat` must be an object {{target, zone?, item | kind, duration_s, remove?}}, got {}",
            crate::spec::kind_of(v)
        )));
    };
    for key in object.keys() {
        if !TREAT_FIELDS.contains(&key.as_str()) {
            let known = TREAT_FIELDS.join(", ");
            return Err(bad(format!("`treat` takes {known}; it has no `{key}`")));
        }
    }
    let inner = Params::new(Some(object));
    // The character treated: the one named, else the character whose input it is (self-aid).
    let target = of_treat(inner.entity_named("target", sim.world()))?.unwrap_or(id);
    let zone = of_treat(inner.str("zone"))?.map(str::to_owned);
    let item = of_treat(inner.str("item"))?.map(str::to_owned);
    let remove = of_treat(inner.bool("remove"))?.unwrap_or(false);
    let kind = match of_treat(inner.str("kind"))? {
        Some(name) => {
            let kinds = TreatKind::ALL.iter().map(|k| k.name());
            let names: Vec<&str> = kinds.clone().collect();
            Some(TreatKind::parse(name).ok_or_else(|| {
                let hint = crate::spec::nearest(name, kinds)
                    .map(|n| format!("; did you mean `{n}`?"))
                    .unwrap_or_default();
                bad(format!(
                    "`treat.kind` is {}, which is not a treatment; the kinds are {}{hint}",
                    crate::spec::excerpt(name),
                    names.join(", ")
                ))
            })?)
        }
        None => None,
    };
    let duration_s = of_treat(inner.f64("duration_s"))?;
    if let Some(seconds) = duration_s
        && !(0.0..=MAX_TREAT_S).contains(&seconds)
    {
        return Err(bad(format!(
            "`treat.duration_s` is {seconds}; it must be from 0 to {MAX_TREAT_S} seconds, how \
             long the application takes"
        )));
    }
    Ok(Some(Treat {
        target,
        zone,
        item,
        kind,
        duration_s,
        remove,
    }))
}

/// The parameters of `sim.input` that are not a control: the character, where it looks, and
/// the levels it keeps. A command that names any other parameter names a control.
const NOT_A_CONTROL: [&str; 8] = [
    "entity",
    "yaw_deg",
    "pitch_deg",
    "head_yaw_deg",
    "head_pitch_deg",
    "stance",
    "stance_height",
    "pace",
];

/// Whether an input command names a control ([`NOT_A_CONTROL`]).
fn names_a_control(p: &Params<'_>) -> bool {
    p.map_of().is_some_and(|map| {
        map.keys()
            .any(|name| !NOT_A_CONTROL.contains(&name.as_str()))
    })
}

fn input(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    // A session of peers carries input records only, for the characters this peer plays: the
    // record is kept for the tick it is for (the input delay), not stored on the simulation
    // (`docs/design/rollback.md`). What is refused is refused before anything is read.
    let in_rollback = session.rollback().is_some();
    let (early_id, kept, mut look_follows, tick_now) = if in_rollback {
        let Some(sim) = session.live() else {
            return Err(not_playing());
        };
        let tick_now = sim.tick();
        let id = p.required_entity("entity", sim.world())?;
        let Some(entity) = sim.world().entity(id) else {
            return Err(failed(format!("no entity {id} in the running world")));
        };
        if entity.vehicle().is_some() {
            return Err(failed(format!(
                "entity {id} has no `character` component and a `vehicle` one: in a session of \
                 peers a vehicle is driven through its driver's record (sim.input for the \
                 character in its seat, with `throttle`, `steer` and `brake`), never on its own \
                 (docs/design/rollback.md)"
            )));
        }
        if p.has("treat") {
            return Err(failed(
                "`treat`: a session of peers carries input records only, so a treatment asked \
                 for here would not reach the other peers. Bind a key to an action of the \
                 pack (controls.json, *A pack's own actions*) and let a trigger on that \
                 action run `body.treat` with `by: \"$who\"` inside the tick: every peer runs \
                 it alike, and the simulation chooses the zone and the item on each. Or \
                 net.leave first (docs/design/rollback.md, Limits and open)",
            ));
        }
        let Some(rollback) = session.rollback() else {
            return Err(not_playing());
        };
        let stored = sim.input(id).cloned();
        let kept = rollback.kept_input(id, tick_now);
        // Whether the host has a look to patch: the record kept for a tick to come, else the
        // one the simulation stores. Without either the character has no record, and the
        // look the host does not give is its facing when the record's tick steps
        // (`EntityInput::look_follows`), not the facing of now: a peer samples `1 + d` ticks
        // early, and a seat turns the character as its machine turns.
        let look_follows = kept
            .as_ref()
            .map_or(stored.is_none(), |kept| kept.look_follows);
        if entity.character().is_some() && !rollback.owns(id) {
            let who = rollback
                .peer_of(id)
                .map(|seat| format!("peer {seat} plays it"))
                .unwrap_or_else(|| "nobody does".to_owned());
            return Err(failed(format!(
                "entity {id} is not played by this peer (seat {}): {who}. In a session of \
                 peers sim.input drives the characters this peer plays; sim.state's `rollback` \
                 lists them under `own` (docs/design/rollback.md)",
                rollback.seat()
            )));
        }
        if p.has("axes") || p.has("targets") {
            return Err(failed(
                "`axes` and `targets`: a session of peers carries input records only, and \
                 actuators driven on their own would be the host's hand on the moment, which \
                 the other peers would not see; give the seats `controls` and drive them \
                 through the driver's record (docs/design/rollback.md, Limits and open)",
            ));
        }
        (
            Some(id),
            kept.map(|kept| kept.input).or(stored),
            look_follows,
            tick_now,
        )
    } else {
        (None, None, false, 0)
    };
    let sim = running(session)?;
    let id = match early_id {
        Some(id) => id,
        None => p.required_entity("entity", sim.world())?,
    };
    let entity = sim
        .world()
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id} in the running world")))?;
    let actuator_input_given =
        |field: &str| p.has(field) || p.is_null(field) || (p.has("axes") && p.has("targets"));
    if actuator_input_given("axes") || actuator_input_given("targets") {
        return actuator_input(sim, id, &p);
    }
    if entity.character().is_none() {
        if entity.vehicle().is_some() {
            return vehicle_input(sim, id, &p);
        }
        if ACTUATOR_FIELDS.into_iter().any(|field| p.has(field)) {
            return Err(bad(format!(
                "entity {id} has neither a `character` nor a `vehicle` component, so it takes \
                 no input; an input with `axes` or `targets` drives the actuators below a body"
            )));
        }
        if let Some(field) = VEHICLE_FIELDS.into_iter().find(|field| p.has(field)) {
            return Err(bad(format!(
                "`{field}` is a vehicle's input, for an entity with a `vehicle` component; \
                 entity {id} has neither a character nor a vehicle, so it takes no input"
            )));
        }
        return Err(failed(format!(
            "entity {id} (\"{}\") has no `character` component, so it takes no input; add one \
             with entity.set_component",
            entity.name
        )));
    }
    // A character's `throttle`, `steer` and `brake` drive the vehicle of the driver's seat it
    // sits in: the simulation refuses them, by name, for one on foot or in another seat.
    // What is refused comes before anything changes: the input and the treatment of one
    // command are applied together or not at all. The treatment is checked against the
    // input this command is about to store (a character asked to walk here treats nobody),
    // once that input is built.
    let treat = treat_param(&p, sim, id)?;
    let [ex, _, ez] = entity.position;
    // The record a further `sim.input` patches: the one stored on the simulation or, in a
    // session of peers, the newest this peer kept for the tick it is for.
    let base = kept.unwrap_or_else(|| {
        sim.input(id).cloned().unwrap_or(Input {
            yaw_deg: entity.rotation_y_deg,
            ..Input::default()
        })
    });
    let mut record = base.clone();
    let facings = ["yaw_deg", "face", "face_entity"]
        .into_iter()
        .filter(|name| p.has(name))
        .count();
    if facings > 1 {
        return Err(bad(
            "give one of `yaw_deg`, `face` and `face_entity`, not both or all three",
        ));
    }
    let face_entity = p.entity_named("face_entity", sim.world())?;
    if face_entity == Some(id) {
        return Err(bad(format!(
            "`face_entity` is the character itself (entity {id}); give another entity"
        )));
    }
    if let Some(v) = p.f64("forward")? {
        record.forward = v;
    }
    if let Some(v) = p.f64("right")? {
        record.right = v;
    }
    if let Some(v) = p.f64("yaw_deg")? {
        record.yaw_deg = v;
        record.face = None;
        look_follows = false;
    }
    if p.is_null("face") || p.is_null("face_entity") {
        record.face = None;
    }
    if let Some([x, z]) = p.point2("face")? {
        let (dx, dz) = (x - ex, z - ez);
        let distance = (dx * dx + dz * dz).sqrt();
        if !(distance.is_finite() && distance > MIN_FACE_DISTANCE_M) {
            return Err(bad(format!(
                "`face` [{x}, {z}] is where the character stands; give a point away from it"
            )));
        }
        // The simulation turns the stored input towards it, now and every tick.
        record.face = Some(Face::Point([x, z]));
        look_follows = false;
    }
    if let Some(target) = face_entity {
        record.face = Some(Face::Entity {
            id: target,
            pitch: (entity.launcher().is_some() || entity.weapons().is_some())
                && !p.has("pitch_deg"),
        });
        look_follows = false;
    } else if p.has("pitch_deg")
        && let Some(Face::Entity { id: target, .. }) = record.face
    {
        record.face = Some(Face::Entity {
            id: target,
            pitch: false,
        });
    }
    if let Some(v) = p.bool("run")? {
        record.run = v;
    }
    if let Some(v) = p.bool("jump")? {
        record.jump = v;
    }
    if let Some(v) = p.bool("interact")? {
        record.interact = v;
    }
    if let Some(v) = p.f64("pitch_deg")? {
        if !(-MAX_PITCH_DEG..=MAX_PITCH_DEG).contains(&v) {
            return Err(bad(format!(
                "`pitch_deg` is {v}; it must be from -{MAX_PITCH_DEG} to {MAX_PITCH_DEG} degrees"
            )));
        }
        record.pitch_deg = v;
    }
    // What a seated driver asks of its vehicle; the simulation checks it against its seat.
    for (name, field) in [
        ("throttle", &mut record.throttle),
        ("steer", &mut record.steer),
        ("brake", &mut record.brake),
        ("handbrake", &mut record.handbrake),
        ("clutch", &mut record.clutch),
    ] {
        if let Some(v) = p.f64(name)? {
            *field = v;
        }
    }
    for (name, field) in [
        ("gear_up", &mut record.gear_up),
        ("gear_down", &mut record.gear_down),
        ("diff_lock", &mut record.diff_lock),
        ("seat_next", &mut record.seat_next),
        ("seat_previous", &mut record.seat_previous),
    ] {
        if let Some(v) = p.bool(name)? {
            *field = v;
        }
    }
    // What needs a drivetrain, or a manual box, is refused before anything is stored.
    if let Some(seated) = sim
        .seated(id)
        .filter(|_| DRIVETRAIN_FIELDS.iter().any(|field| asked(&p, field)))
    {
        check_drivetrain_fields(sim, seated.vehicle, &p)?;
    }
    if let Some(v) = p.bool("fire")? {
        record.fire = v;
    }
    if let Some(v) = p.bool("aiming")? {
        record.aiming = v;
    }
    if let Some(name) = p.str("stance")? {
        // Among the allowed ones (the parameter says so): the notch it is asked for by name.
        if let Some(stance) = Stance::parse(name) {
            record.stance = stance;
            record.stance_height = stance.default_height();
        }
    }
    if let Some(v) = p.f64("pace")? {
        if !(SLOWEST..=pace::DEFAULT).contains(&v) {
            return Err(bad(format!(
                "`pace` is {v}; it must be from {SLOWEST} to {}, a share of the walking speed",
                pace::DEFAULT
            )));
        }
        record.pace = v;
    }
    for (name, field) in [
        ("stance_adjust", &mut record.stance_adjust),
        ("lean_adjust", &mut record.lean_adjust),
        ("pace_adjust", &mut record.pace_adjust),
        ("zero_adjust", &mut record.zero_adjust),
    ] {
        if let Some(v) = p.f64(name)? {
            if !(-1.0..=1.0).contains(&v) || v.fract() != 0.0 {
                return Err(bad(format!("`{name}` is {v}; it must be -1, 0 or 1")));
            }
            *field = if v < 0.0 {
                -1
            } else if v > 0.0 {
                1
            } else {
                0
            };
        }
    }
    if let Some(v) = p.f64("lean")? {
        if !(-1.0..=1.0).contains(&v) {
            return Err(bad(format!(
                "`lean` is {v}; it must be from -1 (leaning left) to 1 (leaning right)"
            )));
        }
        record.lean = v;
    }
    if let Some(v) = p.f64("head_yaw_deg")? {
        if !(-HEAD_YAW_LIMIT_DEG..=HEAD_YAW_LIMIT_DEG).contains(&v) {
            return Err(bad(format!(
                "`head_yaw_deg` is {v}; it must be from -{HEAD_YAW_LIMIT_DEG} to \
                 {HEAD_YAW_LIMIT_DEG} degrees ({HEAD_YAW_LIMIT_PRONE_DEG} prone)"
            )));
        }
        record.head_yaw_deg = v;
    }
    if let Some(v) = p.f64("head_pitch_deg")? {
        if !(-MAX_PITCH_DEG..=MAX_PITCH_DEG).contains(&v) {
            return Err(bad(format!(
                "`head_pitch_deg` is {v}; it must be from -{MAX_PITCH_DEG} to {MAX_PITCH_DEG} \
                 degrees"
            )));
        }
        record.head_pitch_deg = v;
    }
    if let Some(v) = p.bool("vault")? {
        record.vault = v;
    }
    if let Some(v) = p.bool("grab")? {
        record.grab = v;
    }
    if let Some(v) = p.bool("fire_mode")? {
        record.fire_mode = v;
    }
    if let Some(v) = p.bool("hold_breath")? {
        record.hold_breath = v;
    }
    if let Some(v) = p.bool("flashlight")? {
        record.flashlight = v;
    }
    if let Some(given) = p.value("weapon") {
        record.weapon = Some(serde_json::from_value(given.clone()).map_err(|_| {
            bad(format!(
                "`weapon` is {}; it must be \"next\", \"previous\", a slot's name or its index \
                 (0 the first)",
                kind_of(given)
            ))
        })?);
    }
    if let Some(v) = p.f64("weapon_slot")? {
        if !(1.0..=8.0).contains(&v) || v.fract() != 0.0 {
            return Err(bad(format!(
                "`weapon_slot` is {v}; it must be the key of a weapon slot, a whole number from \
                 1 to 8"
            )));
        }
        record.weapon_slot = Some(v as u8);
    }
    if let Some(v) = p.bool("weapon_switch")? {
        record.weapon_switch = v;
    }
    if let Some(v) = p.bool("weapon_previous")? {
        record.weapon_previous = v;
    }
    if let Some(v) = p.bool("reload")? {
        record.reload = v;
    }
    if let Some(v) = p.bool("raise_held")? {
        record.raise_held = v;
    }
    if let Some(given) = p.value("actions") {
        record.actions = actions_on(given, "actions")?;
    }
    if let Some(treat) = &treat {
        sim.check_treat_with(id, treat, &record).map_err(failed)?;
    }
    // Input as data: the record is stored whole, whatever the camera. Where the world's camera
    // takes none (or only the heading) of the look, the answer says so for the look fields
    // this call gave: they move the character, its head and its aim, never the view.
    // In a seat whose `weapons` is false, the weapon fields given here say so too: they act
    // on nothing while the character sits there (`design/physics.md`, *Seats*).
    let mut notes: Vec<String> = look_note(sim.world(), &p).into_iter().collect();
    notes.extend(crate::seat_cmds::weapons_note(sim, id, &p));
    let stored = if in_rollback {
        // Kept for the tick it is for (the tick the simulation is at, plus one and the
        // delay), and written into the simulation when that tick steps, here and on every
        // peer (`crate::rollback`). Kept as the simulation stores it: a record the host
        // gives again while it is held is then no change, whatever the simulation brings it
        // to (an action of 0 off, a yaw wrapped), and not a new record on the wire each
        // time the tick that stored it passed (2026-12-21).
        let tidied = sim.tidied_input(id, &record).map_err(failed)?;
        let facing = entity.rotation_y_deg;
        let record = crate::rollback::EntityInput {
            entity: id,
            input: tidied,
            look_follows,
        };
        let base = crate::rollback::EntityInput {
            entity: id,
            input: base,
            look_follows,
        };
        let Some(rollback) = session.rollback_mut() else {
            return Err(not_playing());
        };
        rollback
            .queue_input(rollback.input_tick(tick_now), record.clone(), &base)
            .map_err(failed)?;
        // Answered as kept: a look that follows the character's facing is shown as the
        // facing of now; the one it steps with is the facing of its tick.
        if look_follows {
            Input {
                yaw_deg: facing,
                ..record.input
            }
        } else {
            record.input
        }
    } else {
        sim.set_input(id, record.clone()).map_err(failed)?;
        // A move for a turn-based world: the command names a control and the record it leaves is
        // not idle (`docs/design/turns.md`). A command that names none keeps a held record as it
        // was, and one that leaves an idle record (a button let go, a look alone) is no move.
        if names_a_control(&p) && !record.is_idle() {
            sim.note_move();
        }
        if let Some(treat) = treat {
            sim.treat(id, treat).map_err(failed)?;
        }
        sim.input(id).cloned().unwrap_or(record)
    };
    let mut answer = input_json(id.0, &stored);
    if !notes.is_empty()
        && let Some(map) = answer.as_object_mut()
    {
        map.insert("note".into(), Value::String(notes.join(" ")));
    }
    Ok(answer)
}

/// The note of `sim.input` when `p` gives look fields the camera of `world` does not take
/// (`docs/design/camera.md`, *Look*); `None` when it takes them all or none was given. The
/// values are stored as ever: the character, its head and its aim follow them, the view of a
/// camera the world places does not.
fn look_note(world: &World, p: &Params<'_>) -> Option<String> {
    let camera = world.view.camera.as_ref()?;
    let look = camera.look();
    let (untaken, does): (&[&str], &str) = match look {
        gamecraft_world::CameraLook::Free => return None,
        gamecraft_world::CameraLook::Yaw => (
            &["pitch_deg", "head_pitch_deg"],
            "tilts the character's aim or its head, never the view; only the heading turns \
             what the camera follows, and the view does not look up or down",
        ),
        gamecraft_world::CameraLook::None => (
            &["yaw_deg", "pitch_deg", "head_yaw_deg", "head_pitch_deg"],
            "moves the character, its head and its aim, never the view",
        ),
    };
    let given: Vec<String> = untaken
        .iter()
        .filter(|field| p.has(field))
        .map(|field| format!("`{field}`"))
        .collect();
    if given.is_empty() {
        return None;
    }
    Some(format!(
        "the camera of this world is `{}` and takes look `{}`: the look given here ({}) {does} \
         (design/camera.md, Look)",
        camera.mode_name(),
        look.name(),
        given.join(", ")
    ))
}

/// The fields of a vehicle's input, as `sim.input` takes them.
const VEHICLE_FIELDS: [&str; 8] = [
    "throttle",
    "steer",
    "brake",
    "handbrake",
    "clutch",
    "gear_up",
    "gear_down",
    "diff_lock",
];

/// The fields of a vehicle's input that need the component's `drivetrain` block.
const DRIVETRAIN_FIELDS: [&str; 4] = ["clutch", "gear_up", "gear_down", "diff_lock"];

/// Whether `p` asks for the field `name`: given, and on (a number that is not 0, or true).
/// Off, a pedal or a button is nothing, so a window may send its zeros to any vehicle.
pub(crate) fn asked(p: &Params<'_>, name: &str) -> bool {
    match p.value(name) {
        Some(Value::Bool(on)) => *on,
        Some(v) => v.as_f64().is_some_and(|v| v != 0.0),
        None => false,
    }
}

/// The fields of the input that need a `drivetrain` block, refused by name for the vehicle
/// `id` when it has none, and the gear buttons for a gearbox that shifts by itself: only
/// where they are asked for. Read before anything is stored.
fn check_drivetrain_fields(sim: &Sim, id: EntityId, p: &Params<'_>) -> Result<(), CommandError> {
    let Some(drivetrain) = sim
        .world()
        .entity(id)
        .and_then(|e| e.vehicle())
        .and_then(|v| v.drivetrain.as_ref())
    else {
        if let Some(field) = DRIVETRAIN_FIELDS.into_iter().find(|field| asked(p, field)) {
            return Err(bad(format!(
                "`{field}` needs a drivetrain: vehicle {id} has no `drivetrain` block, its \
                 engine is `engine_force_n`; give it one with vehicle.set"
            )));
        }
        return Ok(());
    };
    for (field, way) in [("gear_up", "up"), ("gear_down", "down")] {
        if asked(p, field) && drivetrain.gearbox.mode == gamecraft_world::GearboxMode::Automatic {
            return Err(bad(format!(
                "`{field}` needs a manual gearbox: the drivetrain of vehicle {id} shifts by \
                 itself; give its gearbox `mode` \"manual\" with vehicle.set to shift {way} by \
                 hand"
            )));
        }
    }
    Ok(())
}

/// The fields of an actuator input, as `sim.input` takes them for any body with actuators
/// below it.
const ACTUATOR_FIELDS: [&str; 2] = ["axes", "targets"];

/// The input of the actuators below the body `id` (`docs/design/physics.md`, *Actuators*):
/// `axes` and `targets`, with nothing else; the whole set of axes replaces the last, the
/// targets are set now. The answer says what was given.
fn actuator_input(sim: &mut Sim, id: EntityId, p: &Params<'_>) -> Result<Value, CommandError> {
    if let Some(map) = p.map_of() {
        for field in map.keys() {
            if !matches!(field.as_str(), "entity" | "axes" | "targets") {
                return Err(bad(format!(
                    "`{field}` is a character's or a vehicle's input; with `axes` or \
                     `targets` an input drives the actuators below the body it names and takes \
                     nothing else"
                )));
            }
        }
    }
    let axes = crate::actuator_cmds::actuators_map(p, "axes", sim.world())?;
    let targets = crate::actuator_cmds::actuators_map(p, "targets", sim.world())?;
    if axes.is_none() && targets.is_none() {
        return Err(bad(
            "give `axes`, `targets` or both: an object from an actuator's id or name to a \
             number",
        ));
    }
    // Both are checked before anything changes: the simulation refuses what is wrong by
    // name, and leaves the rest as it was.
    let axes = axes.unwrap_or_default();
    let targets = targets.unwrap_or_default();
    sim.set_actuator_axes(id, axes.clone()).map_err(failed)?;
    sim.set_actuator_targets(id, targets.clone())
        .map_err(failed)?;
    let shown = |given: &BTreeMap<EntityId, f64>| {
        given
            .iter()
            .map(|(id, value)| (id.0.to_string(), json!(value)))
            .collect::<Map<String, Value>>()
    };
    Ok(json!({
        "entity": id.0,
        "axes": shown(&axes),
        "targets": shown(&targets),
    }))
}

/// The input of a vehicle (`docs/design/physics.md`, *Vehicles*): `throttle`, `steer` and
/// `brake`, and with a `drivetrain` block the handbrake, the clutch and the buttons, by the
/// vehicle's own id, held until replaced; a field left out keeps its value. Any other field
/// is a character's and refused.
fn vehicle_input(sim: &mut Sim, id: EntityId, p: &Params<'_>) -> Result<Value, CommandError> {
    if let Some(map) = p.map_of() {
        for field in map.keys() {
            if field != "entity" && !VEHICLE_FIELDS.contains(&field.as_str()) {
                return Err(bad(format!(
                    "`{field}` is a character's input; a vehicle takes `throttle`, `steer`, \
                     `brake`, `handbrake`, `clutch`, `gear_up`, `gear_down` and `diff_lock`"
                )));
            }
        }
    }
    check_drivetrain_fields(sim, id, p)?;
    let mut record = sim.vehicle_input(id).copied().unwrap_or_default();
    for (name, field) in [
        ("throttle", &mut record.throttle),
        ("steer", &mut record.steer),
        ("brake", &mut record.brake),
        ("handbrake", &mut record.handbrake),
        ("clutch", &mut record.clutch),
    ] {
        if let Some(v) = p.f64(name)? {
            *field = v;
        }
    }
    for (name, field) in [
        ("gear_up", &mut record.gear_up),
        ("gear_down", &mut record.gear_down),
        ("diff_lock", &mut record.diff_lock),
    ] {
        if let Some(v) = p.bool(name)? {
            *field = v;
        }
    }
    sim.set_vehicle_input(id, record).map_err(failed)?;
    if names_a_control(p) && record != gamecraft_sim::physics::VehicleInput::ZERO {
        sim.note_move();
    }
    Ok(vehicle_input_json(id.0, &record))
}

/// The pedals and the buttons of a driver as the answers show them, each while it is on.
fn pedals_json(
    handbrake: f64,
    clutch: f64,
    gear_up: bool,
    gear_down: bool,
    diff_lock: bool,
) -> Value {
    let mut shown = json!({});
    let Some(object) = shown.as_object_mut() else {
        return shown;
    };
    for (name, given) in [
        ("handbrake", (handbrake != 0.0).then(|| json!(handbrake))),
        ("clutch", (clutch != 0.0).then(|| json!(clutch))),
        ("gear_up", gear_up.then_some(json!(true))),
        ("gear_down", gear_down.then_some(json!(true))),
        ("diff_lock", diff_lock.then_some(json!(true))),
    ] {
        if let Some(given) = given {
            object.insert(name.to_owned(), given);
        }
    }
    shown
}

/// The input of a vehicle as the answers show it: its entity and its fields, the handbrake,
/// the clutch and the buttons while they are on.
pub(crate) fn vehicle_input_json(id: u64, input: &gamecraft_sim::VehicleInput) -> Value {
    let mut shown = json!({
        "entity": id,
        "throttle": input.throttle,
        "steer": input.steer,
        "brake": input.brake,
    });
    if let Some(object) = shown.as_object_mut()
        && let Some(pedals) = pedals_json(
            input.handbrake,
            input.clutch,
            input.gear_up,
            input.gear_down,
            input.diff_lock,
        )
        .as_object()
    {
        object.extend(pedals.clone());
    }
    shown
}

/// The actions a pack declares that an input says are on, from the object `given` of the
/// parameter `name`: a name and `true`, `false` or a number each. `false` is off, so left out;
/// a name that is not an action's name or a value that is not a boolean or a finite number is
/// an error naming it.
fn actions_on(given: &Value, name: &str) -> Result<gamecraft_sim::actions::On, CommandError> {
    let Some(pairs) = given.as_object() else {
        return Err(bad(format!(
            "`{name}` must be an object of an action's name and true, false or a number, got {}",
            kind_of(given)
        )));
    };
    let mut on = gamecraft_sim::actions::On::new();
    for (action, value) in pairs {
        if !gamecraft_sim::actions::is_action_name(action) {
            return Err(bad(format!(
                "`{name}.{action}` is not an action's name: 1 to {} characters, a lowercase \
                 letter, then lowercase letters, digits and `_`",
                gamecraft_sim::actions::MAX_NAME_CHARS
            )));
        }
        let value = match value {
            Value::Bool(v) if *v => 1.0,
            Value::Bool(_) => continue,
            Value::Number(n) => n
                .as_f64()
                .filter(|v| v.is_finite())
                .ok_or_else(|| bad(format!("`{name}.{action}` must be true, false or a number")))?,
            other => {
                return Err(bad(format!(
                    "`{name}.{action}` must be true, false or a number, got {}",
                    kind_of(other)
                )));
            }
        };
        on.insert(action.clone(), value);
    }
    Ok(on)
}

fn listen_spec() -> CommandSpec {
    spec(
        "sim.listen",
        "Listen",
        "Puts the host's ear at `at`: a listener without a body that hears, as a character \
         there would, what reaches it in a world with `sound` settings: `heard` events with \
         no `who` (a shot's blast with its `distance_band`, the crack of a round passing \
         within 50 m with its `miss_m`, steps and impacts), each with the tick it arrives \
         (`arrive_tick`, `arrive_offset_s`), from how far and from where. A window plays \
         what the ear hears while it follows nobody (design/sound.md). `at: null` takes the \
         ear away. The ear is nobody's: nothing sounds from it, no behaviour acts on what it \
         hears and no trigger fires for it; the journal records its position, which is outside the state hash. In a world \
         without `sound` settings it is kept and hears nothing, as everybody does.",
        vec![
            param(
                "at",
                T::Point3,
                "Where to listen from, a character's eye or anywhere else; null stops listening.",
            )
            .unit("m"),
        ],
        "{at: [x, y, z] | null, tick}",
        json!({"at": [0, 1.65, -40]}),
    )
    .play()
}

fn listen(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let at = if p.is_null("at") {
        None
    } else {
        p.point3("at")?
    };
    sim.listen(at).map_err(failed)?;
    Ok(json!({ "at": at, "tick": sim.tick() }))
}

/// What `sim.state` and `gm.overview` list for a character whose `health` has an
/// `incapacitation` block that is on and that went down: since when it is down, who downed
/// it, and how long it has before it dies (null while it is stabilised, nothing of its wounds
/// bleeding) or, once it died, when and of what (`design/ballistics.md`, *Down, revive and
/// die*); and the tick it came back up in, while that is kept (half a minute after a revive or
/// a command that gave it its health: a picture blends its getting up from it,
/// `design/animation.md`, *Down and alive, and getting up*). `None` for a character with no
/// such record and no such tick (on its feet, or dead at once in a world without the block).
pub(crate) fn downed_fields(sim: &Sim, id: EntityId) -> Option<Vec<(&'static str, Value)>> {
    let mut fields = Vec::new();
    if let Some(downed) = sim.downed(id) {
        fields.push(("down_since_tick", json!(downed.since_tick)));
        fields.push(("downed_by", json!(downed.who)));
        if let Some((tick, cause)) = downed.death {
            fields.push(("died", json!({"tick": tick, "cause": cause.name()})));
        } else {
            fields.push(("down_dies_in_s", json!(downed.dies_in_s(sim.tick()))));
        }
    }
    if let Some(tick) = sim.up_since_tick(id) {
        fields.push(("up_since_tick", json!(tick)));
    }
    // Where its body fell and lies ([`crate::collapse_cmds`]).
    if let Some(fallen) = crate::collapse_cmds::fallen_of(sim, id) {
        fields.push(("fallen", fallen));
    }
    (!fields.is_empty()).then_some(fields)
}

fn state_spec() -> CommandSpec {
    spec(
        "sim.state",
        "Play State",
        "Whether a simulation runs and, if so, its tick, hash, characters (with health, \
         behaviour, magazine, stance, lean, head, eye and pace, the tick a wound's clock will \
         down one at while it runs, what it has bled, the zones a tourniquet is on and the \
         treatment being applied to it; a launcher's `magazine` names the round it fires next), \
         the vehicles (speed, yaw rate, input and each wheel's contact and suspension; \
         vehicle.inspect reads one), the doors (how far the panel has turned, whether it is \
         on its way, who asked and who holds it; door.inspect reads one), the trunks felled and \
         still hanging on their stumps (`fellings`, written only while there is one: the stump, \
         the trunk, the way it fell and how far it leans; plant.fell; one released is a body \
         like any other), the rigid bodies \
         (pose, velocity, sleeping), the items a character dropped or threw and that are still \
         moving (`loose_items`: who let go, how long ago, how fast now and at its fastest; the \
         same items as `bodies`), what could \
         not be done (`problems`: a body that could not be built), projectiles in flight, \
         stored \
         inputs, objectives, timers \
         with how long they have left, the messages showing, the last 20 rule errors, the \
         script operation budget, \
         the work of the last tick (`work`: the solids the characters' steps tested, the \
         characters the projectiles tested, and the physics': the bodies awake and asleep, \
         the contact pairs and those touching, the joints and the wheel casts: counts, the \
         same on every target, where a clock cannot be read) and \
         the clock: the date, the time of day and the rate it runs at while the world plays \
         (`clock.set`, design/clock.md), and in a world that steps on its input how many turns \
         sim.undo can take back (`turns`) and whether a move waits for its tick (`move_pending`: \
         a record with a control on not stepped yet, a step asked with `move`, a turn a script \
         asked for). With `for`, the messages are those that character \
         sees: the ones for everyone, for it, or for a tag it has.",
        vec![
            param(
                "for",
                T::Entity,
                "A character (its id or name): list only the messages it sees, as its player \
                 would.",
            ),
            hash_param(),
        ],
        &format!(
            "{{playing: false}} or {{playing: true, tick, time_s, hash?, characters: \
             {CHARACTERS_DOC}, vehicles: [{VEHICLE_DOC}], doors: [{DOOR_DOC}], fellings?: \
             [{{plant, trunk, direction_deg, lean_deg, hinged}}], bodies: [{BODY_DOC}], problems: \
             [sentences], problems_omitted?, actuators?: [{ACTUATOR_DOC}] (only where actuators hang \
             from a body that is no vehicle; a vehicle's are in its own), \
             projectiles: [{PROJECTILE_DOC}], loose: [{LOOSE_DOC}], loose_items: [{{item, who, \
             ticks, speed_mps, fastest_mps}}], bursts?: {BURSTS_DOC} (once anything went off \
             or a fuze runs), inputs: [{INPUT_DOC}], \
             objectives: [{{id, title, status, hidden}}], timers: [{{id, duration_s, state, \
             remaining_s}}], messages: [{{text, to, recipients, shown_at_s, until_s}}], \
             trigger_errors: [{{trigger or script, tick, error}}], \
             script_budget: {{limit, used, remaining}}, work: {{solid_tests, character_tests, \
             task_looks, cover_rays, cover_weighs, physics: {{awake_bodies, sleeping_bodies, \
             contact_pairs, touching_pairs, joints, wheel_casts}}, poses_written?, \
             actuator_commands?, fall_probes?}}, ruts: {{cells, cap, \
             evicted}}, compaction?: {{pending, writes, samples, settled_m3}}, clock: {{date, \
             time_of_day_h, time_scale}}, wetness?, turns?, move_pending?}}"
        ),
        json!({}),
    )
    .play()
}

fn state(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let Some(sim) = session.live() else {
        if p.has("for") {
            p.entity_named("for", session.document())?;
        }
        return Ok(json!({"playing": false}));
    };
    let only = p.entity_named("for", sim.world())?;
    if let Some(id) = only
        && sim.world().entity(id).and_then(|e| e.character()).is_none()
    {
        return Err(bad(format!(
            "`for` names entity {id}, which is not a character; give a character's id or name"
        )));
    }
    let inputs: Vec<Value> = sim
        .bodies()
        .filter_map(|(id, _)| sim.input(id).map(|i| input_json(id.0, i)))
        .collect();
    let used = triggers::script_operations(session.play(), sim.tick());
    let limit = triggers::MAX_SCRIPT_OPERATIONS_PER_TICK;
    let mut answer = json!({
        "playing": true,
        "tick": sim.tick(),
        "time_s": sim.time_s(),
        "characters": characters(sim),
        "vehicles": crate::vehicle_cmds::vehicles_json(sim)?,
        "doors": crate::door_cmds::doors_json(sim)?,
        "bodies": bodies_json(sim),
        "projectiles": projectiles_json(sim),
        "loose": crate::parts_cmds::loose_json(sim),
        "loose_items": serde_json::to_value(sim.loose_items()).map_err(failed)?,
        "inputs": inputs,
        "objectives": serde_json::to_value(&sim.world().objectives).map_err(failed)?,
        "clock": crate::world_cmds::clock_json(&sim.world().environment),
        "timers": crate::timer_cmds::timers_json(sim.world(), Some(sim)),
        "clips": crate::anim_cmds::plays_json(sim),
        "messages": crate::scenario_cmds::messages_json(session, only),
        "trigger_errors": session.play().errors.iter().cloned().collect::<Vec<_>>(),
        "script_budget": {"limit": limit, "used": used, "remaining": limit.saturating_sub(used)},
        "work": work_json(sim),
        "ruts": {
            "cells": sim.ruts().len(),
            "cap": gamecraft_sim::Ruts::cap(),
            "evicted": sim.ruts().evicted(),
        },
    });
    // The actuators that hang from a body that is no vehicle: only where there is one, so a
    // world without keeps the answer, and so the hash of its text, that it always had.
    let loose_actuators = crate::actuator_cmds::loose_actuators_json(sim);
    if !loose_actuators.is_empty()
        && let Some(map) = answer.as_object_mut()
    {
        map.insert("actuators".into(), Value::Array(loose_actuators));
    }
    // The tools, only where there is one, for the same reason.
    let tools = crate::tool_cmds::tools_json(sim);
    if !tools.is_empty()
        && let Some(map) = answer.as_object_mut()
    {
        map.insert("tools".into(), Value::Array(tools));
    }
    if let (Some(map), Some(sim)) = (answer.as_object_mut(), session.live()) {
        // What goes off and waits to, only once anything did (`design/burst.md`).
        if let Some(bursts) = crate::burst_cmds::bursts_json(sim) {
            map.insert("bursts".into(), bursts);
        }
        // The loose soil the wheels packed: how many samples wait to be written, and the
        // writes made so far (`design/soil.md`, *Fewer writes*). Only once a wheel noted or
        // wrote something, as `wetness` is: a world on firm ground, or one whose wheels are
        // still on it, keeps the answer, and the hash of its text, that it always had.
        let compaction = sim.compaction().work();
        if compaction.pending > 0 || compaction.writes > 0 {
            map.insert(
                "compaction".into(),
                json!({
                    "pending": compaction.pending,
                    "writes": compaction.writes,
                    "samples": compaction.samples,
                    "settled_m3": compaction.settled_m3,
                }),
            );
        }
        // Only where the ground is not as wet as it rains: a world of steady rain keeps the
        // answer, and so the hash of its text, that it always had.
        if let Some(wetness) = sim.wetness_apart_from_rain() {
            map.insert("wetness".into(), json!(wetness));
        }
        // Only while water stands on the ground or the ground under it is soaked: a world
        // without keeps the answer, and so the hash of its text, that it always had.
        if !sim.runoff().is_empty() {
            let sheet = sim.runoff().sheet_len();
            let mut runoff = json!({
                "cells": sim.runoff().len(),
                "on_grid_m3": sim.runoff().on_grid_m3(),
                "cap": gamecraft_world::limits::RUNOFF_CELLS_MAX,
            });
            // Only while the sheet holds water: a map without a sheet keeps the answer it
            // always had.
            if sheet > 0
                && let Some(runoff) = runoff.as_object_mut()
                && let Some(cell_m) = sim.runoff().sheet_cell_m()
            {
                runoff.insert("sheet_cells".into(), json!(sheet));
                runoff.insert("sheet_cell_m".into(), json!(cell_m));
                runoff.insert(
                    "sheet_cap".into(),
                    json!(gamecraft_world::limits::SHEET_CELLS_MAX),
                );
            }
            map.insert("runoff".into(), runoff);
        }
        // Only while a trunk hangs on its stump: a world without a felling keeps the answer,
        // and so the hash of its text, that it always had.
        let fellings = sim.fellings();
        if !fellings.is_empty() {
            map.insert(
                "fellings".into(),
                serde_json::to_value(fellings).map_err(failed)?,
            );
        }
        put_hash(map, sim, &p)?;
        put_problems(map, sim);
        // Only where a world asks for it: a world that steps by the clock keeps the answer it
        // always had.
        if sim.world().view.turn_based
            && let Some(map) = answer.as_object_mut()
        {
            map.insert("turns".into(), json!(session.turns_kept()));
            map.insert("move_pending".into(), json!(sim.move_pending()));
        }
        // Only in a session of peers: what this peer knows of the others and what it counted
        // (`docs/design/rollback.md`).
        if let Some(rollback) = session.rollback()
            && let Some(map) = answer.as_object_mut()
        {
            map.insert("rollback".into(), rollback.json());
        }
    }
    Ok(answer)
}

/// What the simulation did in its last tick, as counts (AGENTS.md rule 18): the solids the
/// characters' steps tested, the characters the projectiles tested, the tasks the workers
/// looked at, the rays the cover queries of the behaviours cast and the places they weighed
/// (`gamecraft_sim::cover::CoverWork`; 2026-12-11), and the physics' own work
/// (`gamecraft_sim::physics::Work`): the dynamic bodies awake and asleep as the step left
/// them, the contact pairs the narrow phase holds and those that touch, the joints solved and
/// the wheel casts made. `sim.state` lists it, so an agent sees what a tick costs without a
/// clock.
pub(crate) fn work_json(sim: &Sim) -> Value {
    let work = sim.tick_work();
    let (work_runoff_cells, work_runoff_visits) = (work.runoff_cells, work.runoff_visits);
    let work_poses_written = work.poses_written;
    let work_actuator_commands = work.actuator_commands;
    let work_fall_probes = work.fall_probes;
    let mut work = json!({
        "solid_tests": work.solid_tests,
        "character_tests": work.character_tests,
        "task_looks": work.task_looks,
        "cover_rays": work.cover_rays,
        "cover_weighs": work.cover_weighs,
        "physics": {
            "awake_bodies": work.physics.awake_bodies,
            "sleeping_bodies": work.physics.sleeping_bodies,
            "contact_pairs": work.physics.contact_pairs,
            "touching_pairs": work.physics.touching_pairs,
            "joints": work.physics.joints,
            "wheel_casts": work.physics.wheel_casts,
        },
    });
    // The water layer's work only in a tick that stepped it: a world without water on the
    // ground keeps the answer it always had.
    if let Some(map) = work.as_object_mut() {
        if work_runoff_cells > 0 {
            map.insert("runoff_cells".into(), json!(work_runoff_cells));
        }
        if work_runoff_visits > 0 {
            map.insert("runoff_visits".into(), json!(work_runoff_visits));
        }
        // The poses of rigid bodies the tick wrote and the actuators it told, only in a tick
        // that did: a world whose bodies all rest keeps the answer it always had.
        if work_poses_written > 0 {
            map.insert("poses_written".into(), json!(work_poses_written));
        }
        if work_actuator_commands > 0 {
            map.insert("actuator_commands".into(), json!(work_actuator_commands));
        }
        // The boxes the falls that began in the tick were tested with.
        if work_fall_probes > 0 {
            map.insert("fall_probes".into(), json!(work_fall_probes));
        }
    }
    work
}

/// Which weapon `fire` acts on for the seated character `id` (`sim.state`'s
/// `seated.active_weapon`; design/physics.md, *Seats* and *A ring mount*): `mount` in a seat
/// with a ring mount (its own weapon down, whatever it holds), `own` in a seat that lets it use
/// its own, `none` in one whose `weapons` is false.
fn active_weapon(sim: &gamecraft_sim::Sim, id: gamecraft_world::EntityId) -> &'static str {
    if sim.mount_at(id).is_some() {
        "mount"
    } else if sim.may_use_own_weapon(id) {
        "own"
    } else {
        "none"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that plays the example world.
    fn playing() -> Session {
        let mut session = Session::new(crate::example_world());
        session.run("sim.start", &Value::Null).unwrap();
        session
    }

    /// A tick steps inside a command (2026-12-21, the audit of every path that steps a tick):
    /// from outside one it is refused before anything of it runs, with a sentence that names
    /// the path and the depth. Stepped from there, a session of peers would refuse what the
    /// tick's scripts emit and the journal would keep their commands as sent from outside,
    /// without the tick. An error in every build, not an assertion: nothing in the engine
    /// panics (`AGENTS.md`).
    #[test]
    fn a_tick_that_steps_outside_a_command_is_refused() {
        let mut session = playing();
        let before = session.live().map(Sim::state_hash);
        let err = step_one_tick(&mut session, true, &mut Vec::new())
            .expect_err("a tick does not step from outside any command");
        assert_eq!(
            err.to_string(),
            "a tick stepped from outside any command (depth 0): nest the call in a command \
             (`Session::nested`), as a step's handler and a late join's replay are"
        );
        assert_eq!(
            session.live().map(Sim::tick),
            Some(0),
            "nothing of the tick ran"
        );
        assert_eq!(
            session.live().map(Sim::state_hash),
            before,
            "the world is as it was"
        );
    }

    /// Nested in a command ([`Session::nested`]), as a late join's replay steps its ticks,
    /// the same tick steps.
    #[test]
    fn a_tick_nested_in_a_command_steps() {
        let mut session = playing();
        let stepped = session.nested(|session| step_one_tick(session, true, &mut Vec::new()));
        assert!(stepped.unwrap(), "the tick stepped");
        assert_eq!(session.live().unwrap().tick(), 1);
    }
}

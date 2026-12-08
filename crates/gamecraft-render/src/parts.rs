//! Separable parts of a launcher in a picture (`docs/design/clips.md`): the parts the
//! simulation holds at a state, the parts that came loose into the world, and the nodes of a
//! weapon's own model that are out while their parts are. The host hands them over after
//! every tick ([`crate::WorldRenderer::set_held_parts`],
//! [`crate::WorldRenderer::set_loose_parts`], [`crate::WorldRenderer::set_out_nodes`]);
//! nothing of them is kept in a document or hashed.
//!
//! A part's node is named by its base name: the node's name without a `_LOD<n>` suffix, so
//! every level of detail of it is meant.
//!
//! In the first person the viewer's own loose parts are handed over from the drawn weapon to
//! the simulation ([`Handover`], *Loose parts*): the simulation throws a case from the port of
//! the weapon as the character's body carries it, and a view through its eyes draws that
//! weapon on the eye's frame, somewhere else. For its first [`HANDOVER_S`] the part is drawn
//! moved by the distance between the two ports, so it flies as the simulation flies it out of
//! the weapon as it is drawn, and the move fades to nothing; only while the two ports are
//! within [`HANDOVER_MAX_M`] of each other, one weapon drawn at two places a hand's width
//! apart on a body that stands, crouches or lies. The picture only: where a part flies, lands
//! and rests is the simulation's.

use gamecraft_world::EntityId;
use glam::{DMat4, DQuat, DVec3};

/// A held part of a launcher's model: the node it is, and the clip whose last pose it holds
/// (the clip its state names in `launcher.parts`). A state without a clip is data only: the
/// node is drawn as it rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldPart {
    /// The node, by base name.
    pub node: String,
    /// The clip whose last pose the part holds, by name; `None` for a state without one.
    pub clip: Option<String>,
}

/// A loose part in the world, as the simulation has it: the node's mesh of a launcher's model,
/// drawn where the part's body lies.
#[derive(Clone, Debug, PartialEq)]
pub struct LoosePart {
    /// The model the node is of, by its asset path (a pack's `assets/` folder).
    pub asset: String,
    /// The node, by base name.
    pub node: String,
    /// Where the node's frame is in the world, metres.
    pub position: [f64; 3],
    /// How the node's frame is turned: a unit quaternion, `(x, y, z, w)`.
    pub rotation: [f64; 4],
    /// How it came loose, when the simulation threw it out of a socket of a weapon
    /// ([`Thrown`]); `None` for a part a host sets by hand. Only the viewer's own thrown parts
    /// are handed over in the first person ([`Handover`]): every other part is drawn where the
    /// simulation has it.
    pub thrown: Option<Thrown>,
}

/// How the simulation threw a loose part out of a weapon's socket, as a picture needs to know
/// to draw it out of the weapon the viewer holds (`docs/design/clips.md`, *Loose parts*).
#[derive(Clone, Debug, PartialEq)]
pub struct Thrown {
    /// The entity whose launcher threw it.
    pub entity: EntityId,
    /// The simulation's number of the part, from 1: the picture knows a part from one frame
    /// to the next by it.
    pub id: u64,
    /// How long the part has flown, the simulation's seconds: how long ago the shot was; a
    /// tick when the simulation's step that threw it is over (it flies one tick in the step
    /// it is thrown in).
    pub age_s: f64,
    /// The socket it came out of, by name without the `socket_` prefix (`eject_port`,
    /// `magazine_well`): the one socket the handover looks for on the drawn weapon.
    pub socket: String,
    /// Where that socket was in the world at the shot, as the simulation had it: on the
    /// weapon a picture draws at rest on the character's body.
    pub outlet: [f64; 3],
    /// How that socket was turned at the shot, `(x, y, z, w)`.
    pub outlet_rotation: [f64; 4],
}

impl LoosePart {
    /// The node's frame in the world: world space from the node's own axes.
    pub fn frame(&self) -> DMat4 {
        DMat4::from_rotation_translation(
            DQuat::from_array(self.rotation).normalize(),
            DVec3::from_array(self.position),
        )
    }

    /// The part's pose as the simulation has it: its place and a unit turn.
    pub(crate) fn simulated(&self) -> (DVec3, DQuat) {
        (
            DVec3::from_array(self.position),
            normalised(DQuat::from_array(self.rotation)),
        )
    }
}

/// How many loose parts a picture draws at most: the simulation keeps at most as many
/// ([`crate::WorldRenderer::set_loose_parts`] drops the rest, in the order given).
pub const LOOSE_DRAWN_MAX: usize = 256;

/// How long the picture of a loose part of the held weapon takes to hand it over from the
/// drawn weapon to the simulation: the part is drawn where the simulation has it, moved by
/// the distance from the port it came out of on the body's weapon to that port on the weapon
/// as the view holds it, and the move fades to nothing over this time; from [`HANDOVER_S`]
/// after the shot on the part is where the simulation has it. An **estimate**, to be matched
/// by a play test (`decisions.md`, 2026-12-03): short enough that no part of a held weapon
/// lands within it (a magazine leaves at 0.5 m/s downwards from a socket a metre and more
/// up; only one under 13 cm would land within 0.12 s), so a part is never drawn resting
/// away from where the simulation has it, and long enough for seven frames at sixty a second,
/// that the eye does not see the move. The move is at most the distance between the two
/// ports, at its fastest in the middle 1.5 times that distance over this time.
pub const HANDOVER_S: f64 = 0.12;

/// How far apart the port on the body's weapon and the port of the weapon as the view draws
/// it may be for a part to be handed over at all. Half a metre is one weapon drawn at two
/// places on a body: at the hip (14 cm right, 20 cm low and 10 cm ahead of where the body
/// carries it), aimed, leaning, and since the simulation's weapon frame follows the stance
/// (2026-12-08) crouched and lying too, where the hip's offsets are the same as standing's
/// and a lying body's is the height between the bore and the sight line the view rests on
/// (the simulation has the port level with the bore, the picture the sight level with the
/// eye: 2.5 cm for a weapon that declares its sight, 9 cm for the engine's example weapon,
/// which declares none and is rested on the default line; 16 cm in all for it). Further
/// apart the simulation's weapon is not the weapon as drawn (a mount the picture does not
/// know, a weapon of another model):
/// a part moved that far in [`HANDOVER_S`] would be seen to jump, so there it is where the
/// simulation has it from the first frame (`decisions.md`, 2026-12-03 and 2026-12-08).
pub const HANDOVER_MAX_M: f64 = 0.5;

/// The share of the handover still in the picture of a loose part `age_s` after the shot: 1
/// at the shot, eased off to 0 at [`HANDOVER_S`] and 0 from there on, with no slope at either
/// end, so the handover neither starts with a jump nor ends with a jerk. An age that is not a
/// number or lies before the shot hands nothing over: the part is where the simulation has
/// it. Finite for any age.
pub fn handover(age_s: f64) -> f64 {
    if !(age_s.is_finite() && age_s >= 0.0) {
        return 0.0;
    }
    let s = (age_s / HANDOVER_S).min(1.0);
    1.0 - s * s * (3.0 - 2.0 * s)
}

/// The handover of one loose part of the held weapon: how far the port it came out of is on
/// the weapon as the view draws it from where the simulation had it on the weapon the body
/// carries (taken at the shot, kept for the part's life), and how it is turned there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handover {
    /// From the port on the body's weapon to the drawn weapon's, in the world.
    offset: DVec3,
    /// The turn from the socket's frame at the shot to the drawn port's.
    turn: DQuat,
}

impl Handover {
    /// The handover of a part that came out of the socket at `outlet` (its frame in the world
    /// at the shot, as the simulation had it) where the weapon as it is drawn has it at
    /// `drawn`. `None` when either place is not finite, either turn has no length, or the two
    /// places are further apart than [`HANDOVER_MAX_M`]: the part is drawn as the simulation
    /// has it then.
    pub fn between(drawn: (DVec3, DQuat), outlet: (DVec3, DQuat)) -> Option<Self> {
        let (at, turn) = (drawn.0, drawn.1);
        let from = outlet.1;
        if !at.is_finite()
            || !outlet.0.is_finite()
            || !turn.is_finite()
            || !from.is_finite()
            || turn.length_squared() <= 0.0
            || from.length_squared() <= 0.0
        {
            return None;
        }
        let offset = at - outlet.0;
        if offset.length() > HANDOVER_MAX_M {
            return None;
        }
        Some(Self {
            offset,
            turn: normalised(turn) * normalised(from).inverse(),
        })
    }

    /// From the port on the body's weapon to the drawn weapon's: what the simulated pose is
    /// moved by at the shot.
    pub fn offset(&self) -> DVec3 {
        self.offset
    }

    /// The part's pose `age_s` after the shot: the simulated pose moved by the offset with
    /// [`handover`]'s share of it, its turn likewise from the socket's frame at the shot
    /// towards the drawn port's (a slerp by the same share); the simulated pose itself,
    /// untouched, from [`HANDOVER_S`] on, and when the simulated pose is not finite.
    pub fn pose(&self, simulated: (DVec3, DQuat), age_s: f64) -> (DVec3, DQuat) {
        let share = handover(age_s);
        if share <= 0.0 || !simulated.0.is_finite() || !simulated.1.is_finite() {
            return simulated;
        }
        let from = normalised(simulated.1);
        let turned = normalised(self.turn * from);
        (
            simulated.0 + self.offset * share,
            normalised(from.slerp(turned, share)),
        )
    }
}

/// A loose part as the last frame or picture drew it
/// ([`crate::WorldRenderer::drawn_loose_parts`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnPart {
    /// The model the node is of, by its asset path.
    pub asset: String,
    /// The node, by base name.
    pub node: String,
    /// The simulation's number of the part, when it threw it.
    pub id: Option<u64>,
    /// Where the part's frame was drawn, metres.
    pub position: [f64; 3],
    /// How it was drawn turned: a unit quaternion, `(x, y, z, w)`.
    pub rotation: [f64; 4],
    /// The share of the handover still in the pose ([`handover`]): 0 for a part drawn where
    /// the simulation has it, nearly 1 for one the tick after the shot.
    pub handover: f64,
}

/// A unit quaternion, whatever its length was; the identity when it has none.
fn normalised(q: DQuat) -> DQuat {
    let length_sq = q.length_squared();
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return DQuat::IDENTITY;
    }
    q * (1.0 / length_sq.sqrt())
}

/// A node's base name: its name without a `_LOD<n>` suffix.
pub(crate) fn base_name(name: &str) -> &str {
    gamecraft_project::lod::lod_name(name).map_or(name, |(base, _)| base)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    /// The share is 1 at the shot, 0 at and after the handover's time, and falls from the one
    /// to the other without rising: a monotone curve with no slope at either end.
    #[test]
    fn the_handover_share_falls_from_one_to_zero_over_its_time() {
        assert_eq!(handover(0.0), 1.0);
        assert_eq!(handover(-0.0), 1.0, "the shot itself");
        assert_eq!(handover(HANDOVER_S), 0.0);
        assert_eq!(handover(HANDOVER_S + 1e-9), 0.0);
        assert_eq!(handover(60.0), 0.0);
        let mut before = 1.0;
        for step in 1..=600 {
            let share = handover(HANDOVER_S * f64::from(step) / 600.0);
            assert!(
                share <= before && (0.0..=1.0).contains(&share),
                "step {step}: {share} after {before}"
            );
            before = share;
        }
        // The middle of the time is the middle of the way, and the ends are flat: the first
        // and the last sixtieth move the share by less than a thousandth.
        assert!(close(handover(HANDOVER_S * 0.5), 0.5));
        assert!(1.0 - handover(HANDOVER_S / 60.0) < 1e-3);
        assert!(handover(HANDOVER_S * 59.0 / 60.0) < 1e-3);
    }

    /// An age that is not a number, lies before the shot or is infinite hands nothing over,
    /// and never gives a share that is not a number.
    #[test]
    fn an_age_that_makes_no_sense_hands_nothing_over() {
        for age in [f64::NAN, f64::NEG_INFINITY, -1.0, -1e-300, f64::INFINITY] {
            let share = handover(age);
            assert_eq!(share, 0.0, "age {age}");
        }
    }

    /// At the shot the part is drawn where the simulation has it moved by the distance from
    /// the body's port to the drawn one, turned as the drawn weapon is turned against the
    /// body's; from the handover's time on it is where the simulation has it, bit for bit; in
    /// between the move shrinks and the turn is still a unit one, halfway round.
    #[test]
    fn a_part_leaves_the_drawn_port_and_lands_where_the_simulation_has_it() {
        let drawn = (
            DVec3::new(0.3, 1.5, -0.4),
            DQuat::from_xyzw(0.0, 0.1, 0.0, 1.0),
        );
        let outlet = (
            DVec3::new(0.1, 1.6, -0.1),
            DQuat::from_xyzw(0.0, 0.3, 0.0, 1.0),
        );
        let h = Handover::between(drawn, outlet).expect("both places are finite");
        let simulated = (
            DVec3::new(0.15, 1.6, -0.1),
            DQuat::from_xyzw(0.2, 0.0, 0.0, 1.0),
        );
        assert_eq!(h.offset(), drawn.0 - outlet.0);
        // At the shot: the simulated place moved by the ports' offset, and the part turned
        // from the socket's frame at the shot to the drawn one's.
        let (at, turn) = h.pose(simulated, 0.0);
        assert!(
            (at - (simulated.0 + drawn.0 - outlet.0)).length() < 1e-12,
            "{at}"
        );
        let want = normalised(drawn.1 * outlet.1.inverse() * simulated.1);
        assert!((turn - want).length() < 1e-12, "{turn} against {want}");
        // The handover over: the simulated pose, untouched.
        for age in [HANDOVER_S, HANDOVER_S * 2.0, 1.0] {
            assert_eq!(h.pose(simulated, age), simulated, "age {age}");
        }
        assert_eq!(h.pose(simulated, f64::NAN), simulated);
        // Halfway: half the offset, the turn a unit quaternion halfway round.
        let (mid, turn) = h.pose(simulated, HANDOVER_S * 0.5);
        assert!(
            (mid - (simulated.0 + h.offset() * 0.5)).length() < 1e-12,
            "{mid}"
        );
        assert!((turn.length() - 1.0).abs() < 1e-12);
        let from = normalised(simulated.1);
        let angle = |a: DQuat, b: DQuat| 2.0 * a.dot(b).abs().acos().to_degrees();
        let whole = angle(from, want);
        assert!(
            whole > 10.0 && whole < 40.0,
            "{whole} degrees between the two"
        );
        assert!((angle(from, turn) - whole * 0.5).abs() < 1e-6);
        assert!((angle(want, turn) - whole * 0.5).abs() < 1e-6);
    }

    /// A place or a turn that makes no sense gives no handover, and a simulated pose that is
    /// not finite is given back as it is: the handover never makes a number that is not one.
    #[test]
    fn a_handover_is_refused_or_left_alone_where_nothing_is_finite() {
        let there = DVec3::new(0.3, 1.5, -0.4);
        let turn = DQuat::IDENTITY;
        assert!(Handover::between((DVec3::NAN, turn), (there, turn)).is_none());
        assert!(Handover::between((there, turn), (DVec3::NAN, turn)).is_none());
        let none = DQuat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        assert!(Handover::between((there, none), (there, turn)).is_none());
        assert!(Handover::between((there, turn), (there, none)).is_none());
        let infinite = DQuat::from_xyzw(f64::NAN, 0.0, 0.0, 1.0);
        assert!(Handover::between((there, infinite), (there, turn)).is_none());
        assert!(Handover::between((there, turn), (there, infinite)).is_none());
        assert!(Handover::between((there, turn), (there, turn)).is_some());
        let near = there - DVec3::new(0.1, 0.05, 0.05);
        let h = Handover::between((there, turn), (near, turn)).expect("finite");
        let (at, given) = h.pose((DVec3::NAN, turn), 0.0);
        assert!(at.is_nan() && given == turn, "given back as it is");
        let (at, given) = h.pose((there, DQuat::from_xyzw(f64::NAN, 0.0, 0.0, 1.0)), 0.0);
        assert!(at == there && given.is_nan());
    }

    /// The handover is for one weapon drawn at two places a hand's width apart: within
    /// [`HANDOVER_MAX_M`] of each other the ports are handed over (the hip, the sights, a
    /// lean, a body crouched or lying: the simulation's frame follows the stance), further
    /// apart they are not, and the part is where the simulation has it from the first frame.
    #[test]
    fn a_handover_is_refused_when_the_ports_are_further_apart_than_half_a_metre() {
        let outlet = (DVec3::new(0.02, 1.655, -0.2), DQuat::IDENTITY);
        let port = |x: f64, y: f64, z: f64| (DVec3::new(x, y, z), DQuat::IDENTITY);
        assert!(
            Handover::between(port(0.147, 1.608, -0.249), outlet).is_some(),
            "the hip"
        );
        let within = HANDOVER_MAX_M * 0.98;
        let beyond = HANDOVER_MAX_M * 1.02;
        assert!(
            Handover::between(port(0.02 + within, 1.655, -0.2), outlet).is_some(),
            "just within"
        );
        assert!(
            Handover::between(port(0.02 + beyond, 1.655, -0.2), outlet).is_none(),
            "just beyond"
        );
        // A crouched body: the simulation has the port as low as its eyes are (0.91 m for the
        // middle crouch), the view draws it at the hip of that eye, as it does standing: 15 cm.
        let crouched = outlet.0 - DVec3::new(0.0, 0.7425, 0.0);
        let drawn_crouched = crouched + DVec3::new(0.14, -0.05, 0.0);
        assert!(
            Handover::between(
                (drawn_crouched, DQuat::IDENTITY),
                (crouched, DQuat::IDENTITY)
            )
            .is_some(),
            "crouched, {:.2} m apart",
            (drawn_crouched - crouched).length()
        );
        // A lying body: the simulation has the port level with the bore, 1.2 m ahead of the
        // feet where the eye is; the view rests the weapon at the height of its sight, here
        // 13 cm over its origin: 14 cm.
        let lying = DVec3::new(0.02, 0.33, -1.4);
        let drawn_lying = lying + DVec3::new(0.14, 0.025, 0.0);
        assert!(
            Handover::between((drawn_lying, DQuat::IDENTITY), (lying, DQuat::IDENTITY)).is_some(),
            "lying, {:.2} m apart",
            (drawn_lying - lying).length()
        );
        // Not the same weapon: a port two thirds of a metre under where the simulation has
        // it.
        let elsewhere = port(0.1, 1.0, -0.25);
        assert!(
            Handover::between(elsewhere, outlet).is_none(),
            "that far under: {:.2} m apart",
            (elsewhere.0 - outlet.0).length()
        );
    }
}

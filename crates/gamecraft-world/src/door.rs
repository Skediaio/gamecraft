//! A door that opens: the `door` component (`docs/design/navigation.md`, *Doors*).
//!
//! The component is `{"type": "door", "open"?, "locked"?, "open_s"?, "swing_deg"?, "hinge"?,
//! "key"?, "close_after_s"?}` on an entity whose `shape` is a solid box: the panel. **The entity's position and
//! `rotation_y_deg` are the panel's closed pose**, always: standing in its frame, the box's x
//! along the wall and its z through it. `open` says whether it stands open, `locked` whether
//! only a key or `door.unlock` moves it, `open_s` how long the swing takes, `swing_deg` how
//! far it turns (its sign: into the entity's front (-z) when positive and its back (+z) when
//! negative on a `left` hinge, the other way on a `right` hinge), `hinge` which of its two
//! vertical edges stays (`left`: its -x edge, seen from its own front), `key` the item that
//! unlocks it and `close_after_s` after how many seconds
//! standing open it closes by itself (the simulation's, `gamecraft_sim::doors`).
//!
//! **It swings by its own animation, not on a joint.** While the simulation runs it turns
//! about its hinge from the closed pose to the open one over `open_s` seconds, and its
//! entity's pose in the running world is written every tick it moves ([`Door::pose`]), so
//! every solid test, ray, line of sight, shot and the navigation mesh meet the panel where it
//! stands, as they meet a rigid body where the physics put it. A door on a `body` is refused
//! (`Entity::validate`): a body is pushed open by a walking character, a closed door holds.
//!
//! Nothing else is stored: where the panel is on the way follows from the closed pose, the
//! hinge and the angle ([`Door::pose`]), and whether it is on the way of a character from
//! [`sweep_meets`].

use crate::WorldError;
use crate::entity::{Entity, EntityId};
use crate::error::Ctx;
use crate::limits::{
    DOOR_CLOSE_AFTER_S_MAX, DOOR_CLOSE_AFTER_S_MIN, DOOR_OPEN_S_DEFAULT, DOOR_OPEN_S_MAX,
    DOOR_OPEN_S_MIN, DOOR_SWING_DEFAULT_DEG, DOOR_SWING_MAX_DEG,
};
use gamecraft_math::{Portable, deg_to_rad, rad_to_deg, wrap_deg, wrap_deg_signed};
use serde::{Deserialize, Serialize};

/// The time a door takes to swing when its component gives none.
fn default_open_s() -> f64 {
    DOOR_OPEN_S_DEFAULT
}

/// How far a door swings when its component gives none, degrees.
fn default_swing() -> f64 {
    DOOR_SWING_DEFAULT_DEG
}

/// Whether a flag is off ([`Door::open`], [`Door::locked`]): only an on flag is written.
fn is_off(set: &bool) -> bool {
    !*set
}

/// Bit equality: the default of a number is left out, so a text that leaves it out and one
/// that names it read the same.
fn is_default(value: &f64, default: f64) -> bool {
    *value == default
}

fn is_default_open_s(value: &f64) -> bool {
    is_default(value, DOOR_OPEN_S_DEFAULT)
}

fn is_default_swing(value: &f64) -> bool {
    is_default(value, DOOR_SWING_DEFAULT_DEG)
}

/// Which vertical edge of the panel stays put: the hinge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hinge {
    /// The panel's -x edge, seen from the entity's own front: the default.
    #[default]
    Left,
    /// The panel's +x edge.
    Right,
}

impl Hinge {
    /// Every side, in the order the engine lists them.
    pub const ALL: [Hinge; 2] = [Hinge::Left, Hinge::Right];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Hinge::Left => "left",
            Hinge::Right => "right",
        }
    }

    /// The side of its name, `None` for any other text.
    pub fn parse(name: &str) -> Option<Hinge> {
        Self::ALL.iter().copied().find(|h| h.name() == name)
    }

    /// Where the hinge is along the panel's own x, as a share of its width from the centre:
    /// -0.5 for `left`, +0.5 for `right`.
    pub(crate) fn share(self) -> f64 {
        match self {
            Hinge::Left => -0.5,
            Hinge::Right => 0.5,
        }
    }
}

/// A door: a panel that swings about one of its edges (`docs/design/navigation.md`, *Doors*).
/// The entity's `shape` is the panel (a solid box; `Entity::validate` refuses a door without
/// one), and the entity's pose is its closed pose.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Door {
    /// Whether it stands open: where the panel is, or where it is on its way to while the
    /// simulation swings it. Default false; written only when true.
    #[serde(skip_serializing_if = "is_off")]
    pub open: bool,
    /// Whether it is locked: `door.open` and `interact` are refused, with the `key` named,
    /// unless the one who tries holds the key; `door.unlock` opens the lock. Default false;
    /// written only when true.
    #[serde(skip_serializing_if = "is_off")]
    pub locked: bool,
    /// How long the swing takes, seconds: [`DOOR_OPEN_S_MIN`] to [`DOOR_OPEN_S_MAX`].
    /// Default [`DOOR_OPEN_S_DEFAULT`]; written only when another.
    #[serde(default = "default_open_s", skip_serializing_if = "is_default_open_s")]
    pub open_s: f64,
    /// How far it turns from its closed pose, degrees: -[`DOOR_SWING_MAX_DEG`] to
    /// [`DOOR_SWING_MAX_DEG`], never 0. Positive: the panel swings into the entity's front
    /// (-z) on a `left` hinge and into its back (+z) on a `right` hinge; negative: the other
    /// way. Default [`DOOR_SWING_DEFAULT_DEG`]; written only when another.
    #[serde(default = "default_swing", skip_serializing_if = "is_default_swing")]
    pub swing_deg: f64,
    /// Which of the panel's vertical edges stays. Default `left`; written only when `right`.
    #[serde(skip_serializing_if = "Hinge::is_left")]
    pub hinge: Hinge,
    /// The item that unlocks it while it is locked: the id of an entity with an `item`
    /// component, which a character holds when it is inside its container at any depth. Left
    /// out (written `null`): nothing unlocks a locked door but `door.unlock`. Not written
    /// when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<EntityId>,
    /// After how many seconds standing open it closes by itself, while the simulation runs:
    /// [`DOOR_CLOSE_AFTER_S_MIN`] to [`DOOR_CLOSE_AFTER_S_MAX`]. The same swing back over
    /// `open_s`, never on a character (it waits until nobody stands where the panel sweeps,
    /// and until whoever opened it has passed), and never before the one who opened it on its
    /// way passed or went away. Left out (written `null` in `door.set`): it stands open until
    /// somebody closes it. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_after_s: Option<f64>,
}

impl Hinge {
    fn is_left(&self) -> bool {
        *self == Hinge::Left
    }
}

impl Default for Door {
    fn default() -> Self {
        Door {
            open: false,
            locked: false,
            open_s: DOOR_OPEN_S_DEFAULT,
            swing_deg: DOOR_SWING_DEFAULT_DEG,
            hinge: Hinge::Left,
            key: None,
            close_after_s: None,
        }
    }
}

/// The panel of a door as its entity's `shape` gives it: a box of `width` along the entity's
/// own x, `thickness` along its z and `height` up, in metres with the entity's scale applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    /// Along the entity's own x, metres: how far the panel is from the hinge to its latch.
    pub width_m: f64,
    /// Along the entity's own z, metres.
    pub thickness_m: f64,
    /// Up the entity's own y, metres.
    pub height_m: f64,
}

/// The panel of a door at an angle of its swing: where its entity is and how it is turned in
/// the world ([`Door::pose`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorPose {
    /// The entity's position, world metres: the base centre of the panel as it stands.
    pub position: [f64; 3],
    /// The entity's `rotation_y_deg`.
    pub rotation_y_deg: f64,
}

impl Door {
    /// A closed, unlocked door that swings 90 degrees in a second, hinged on its left.
    pub fn new() -> Door {
        Door::default()
    }

    /// The panel of the door on `entity`: its solid box `shape` with the entity's scale;
    /// `None` for anything else (no shape, a sphere, a cylinder, a shape that is not solid,
    /// or an entity tilted by a pitch or a roll, which a door may not be).
    pub fn panel(entity: &Entity) -> Option<Panel> {
        let shape = entity.shape()?;
        if shape.kind != crate::ShapeKind::Box || !shape.solid || !entity.orientation().is_upright()
        {
            return None;
        }
        let [sx, sy, sz] = entity.scale.times(shape.size);
        let panel = Panel {
            width_m: sx,
            thickness_m: sz,
            height_m: sy,
        };
        (panel.width_m.is_finite()
            && panel.thickness_m.is_finite()
            && panel.height_m.is_finite()
            && panel.width_m > 0.0)
            .then_some(panel)
    }

    /// How far the panel has turned, in degrees from its closed pose, when it is open.
    pub fn open_angle(&self) -> f64 {
        self.swing_deg
    }

    /// How far the panel of a door with the swing `swing_deg` has turned from its closed
    /// pose where it stands as `open` says: its whole swing when it stands open, nothing
    /// when it stands closed. The one place that says so. A simulation gives a door this
    /// angle at its take-over and as the end of its swing (`gamecraft_sim::doors`), and the
    /// queries of a document put the panel there for a door that stands open
    /// ([`Door::standing_pose`]), so the two cannot meet the panel in two places.
    pub fn standing_angle(open: bool, swing_deg: f64) -> f64 {
        if open { swing_deg } else { 0.0 }
    }

    /// Where the entity of the door stands as `open` says it stands: [`Door::pose`] on the
    /// closed pose `entity` has, turned by [`Door::standing_angle`]. `open` is the
    /// component's own for a door as its component says it stands; a simulation gives the
    /// flag a door was asked to. `None` as for [`Door::pose`]: no panel to swing, or a place
    /// outside the world.
    pub fn standing_pose(&self, open: bool, entity: &Entity) -> Option<DoorPose> {
        self.pose(entity, Self::standing_angle(open, self.swing_deg))
    }

    /// Where the entity of the door stands when its panel has turned `angle_deg` from its
    /// closed pose (0: as the document puts it; [`Door::open_angle`]: open), about the hinge
    /// edge named by `hinge`: for a door whose closed pose is [`Door::closed_of`] `closed`
    /// and whose panel is `panel`. `None` when the place is not within the world's
    /// coordinate limit.
    pub fn pose_from(&self, closed: &DoorPose, panel: &Panel, angle_deg: f64) -> Option<DoorPose> {
        if !angle_deg.is_finite() {
            return None;
        }
        // In the panel's own frame, x along the wall: the hinge, and the centre turned about
        // it by the angle (counter-clockwise seen from above, as `rotation_y_deg` turns).
        let hinge_x = self.hinge.share() * panel.width_m;
        let dx = -hinge_x;
        let (sin, cos) = deg_to_rad(angle_deg).psin_cos();
        let local = [hinge_x + dx * cos, -dx * sin];
        let (sin, cos) = deg_to_rad(closed.rotation_y_deg).psin_cos();
        let x = local[0] * cos + local[1] * sin;
        let z = -local[0] * sin + local[1] * cos;
        let position = [
            closed.position[0] + x,
            closed.position[1],
            closed.position[2] + z,
        ];
        let rotation = wrap_deg(closed.rotation_y_deg + angle_deg);
        let within = position
            .iter()
            .all(|v| v.is_finite() && v.abs() <= crate::limits::MAX_COORDINATE_M);
        (within && rotation.is_finite()).then_some(DoorPose {
            position,
            rotation_y_deg: rotation,
        })
    }

    /// [`Door::pose_from`] for the door on `entity`, at its closed pose.
    pub fn pose(&self, entity: &Entity, angle_deg: f64) -> Option<DoorPose> {
        self.pose_from(&Self::closed_of(entity), &Self::panel(entity)?, angle_deg)
    }

    /// The closed pose of the door on `entity`: where the document puts it.
    pub fn closed_of(entity: &Entity) -> DoorPose {
        DoorPose {
            position: entity.position,
            rotation_y_deg: entity.rotation_y_deg,
        }
    }

    /// The two sides of the doorway, in world metres on the ground: `[front, back]`, each
    /// `stand_m` from the panel's centre along the entity's own -z (its front) and +z (its
    /// back), turned as the entity is, with the entity's y; for a door whose closed pose is
    /// `closed`. `None` when a point is not within the world's coordinate limit.
    pub fn sides_from(closed: &DoorPose, stand_m: f64) -> Option<[[f64; 3]; 2]> {
        if !(stand_m.is_finite() && stand_m > 0.0) {
            return None;
        }
        let (sin, cos) = deg_to_rad(closed.rotation_y_deg).psin_cos();
        let mut out = [[0.0; 3]; 2];
        for (slot, local_z) in out.iter_mut().zip([-stand_m, stand_m]) {
            let x = local_z * sin;
            let z = local_z * cos;
            *slot = [
                closed.position[0] + x,
                closed.position[1],
                closed.position[2] + z,
            ];
            if !slot
                .iter()
                .all(|v| v.is_finite() && v.abs() <= crate::limits::MAX_COORDINATE_M)
            {
                return None;
            }
        }
        Some(out)
    }

    /// [`Door::sides_from`] for the door on `entity`.
    pub fn sides(&self, entity: &Entity, stand_m: f64) -> Option<[[f64; 3]; 2]> {
        Self::panel(entity)?;
        Self::sides_from(&Self::closed_of(entity), stand_m)
    }

    /// Its own fields, each within its range.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "door.open_s",
            self.open_s,
            DOOR_OPEN_S_MIN,
            DOOR_OPEN_S_MAX,
            " seconds",
        )?;
        if self.swing_deg == 0.0 {
            return Err(ctx.invalid(
                "door.swing_deg",
                0.0,
                format!(
                    "a door swings; give how far it turns, -{DOOR_SWING_MAX_DEG} to \
                     {DOOR_SWING_MAX_DEG} degrees, its sign saying whether it swings into the \
                     entity's front (positive) or its back (negative); {DOOR_SWING_DEFAULT_DEG} \
                     is a quarter turn"
                ),
            ));
        }
        ctx.range(
            "door.swing_deg",
            self.swing_deg,
            -DOOR_SWING_MAX_DEG,
            DOOR_SWING_MAX_DEG,
            " degrees",
        )?;
        if let Some(close_after_s) = self.close_after_s {
            ctx.range(
                "door.close_after_s",
                close_after_s,
                DOOR_CLOSE_AFTER_S_MIN,
                DOOR_CLOSE_AFTER_S_MAX,
                " seconds",
            )?;
        }
        Ok(())
    }

    /// How many ticks a door stands open after it arrived open before it closes by itself, at
    /// `tick_hz` ticks a second: [`Self::close_after_s`] rounded up to whole ticks. `None`
    /// when it does not close by itself.
    pub fn close_after_ticks(&self, tick_hz: u32) -> Option<u64> {
        let seconds = self.close_after_s?;
        let ticks = (seconds * f64::from(tick_hz)).ceil();
        (ticks.is_finite() && ticks >= 1.0).then_some(ticks as u64)
    }
}

/// What somebody wants a door to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorWant {
    /// Swing to its open angle.
    Open,
    /// Swing back to its closed pose.
    Close,
    /// Open when it stands closed or is closing, close otherwise: what `interact` wants.
    Toggle,
}

impl DoorWant {
    /// What `want` comes to for a door whose panel is on its way to, or stands at, `open`
    /// (the component's flag).
    pub fn resolves_to(self, open: bool) -> DoorWant {
        match self {
            DoorWant::Open | DoorWant::Close => self,
            DoorWant::Toggle => {
                if open {
                    DoorWant::Close
                } else {
                    DoorWant::Open
                }
            }
        }
    }
}

/// Why a door does not move as somebody wants it to ([`check_move`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorRefusal {
    /// No entity of the world has that id, or it has no `door` component.
    NotADoor(EntityId),
    /// The character is not in the world or is not a character.
    NotACharacter(EntityId),
    /// The door is locked and the one who tries holds no key of it: the item that would, when
    /// there is one.
    Locked {
        /// The key, when the door has one.
        key: Option<EntityId>,
    },
    /// The one who tries is further from the panel than [`crate::limits::DOOR_REACH_M`].
    OutOfReach,
}

/// Whether door `door` of `world` may do `want` as `who` tries it (`None`: the game master,
/// who reaches as far as need be and holds every key): the entity is a door, `who` is a
/// character of the world within [`crate::limits::DOOR_REACH_M`] of its panel, and a locked
/// door is opened by `who` only when it holds the key (the key is inside a container `who`
/// holds, at any depth). Whether the swing would meet a character is the simulation's to say
/// ([`gamecraft_sim::Sim::door_blocked_by`]): it knows where the panel is on its way.
pub fn check_move(
    world: &crate::World,
    door: EntityId,
    who: Option<EntityId>,
    want: DoorWant,
) -> Result<(), DoorRefusal> {
    let Some(entity) = world.entity(door).filter(|e| e.door().is_some()) else {
        return Err(DoorRefusal::NotADoor(door));
    };
    let Some(who) = who else {
        return Ok(());
    };
    let Some(character) = world.entity(who).filter(|e| e.character().is_some()) else {
        return Err(DoorRefusal::NotACharacter(who));
    };
    if !within_reach(entity, character.position, crate::limits::DOOR_REACH_M) {
        return Err(DoorRefusal::OutOfReach);
    }
    let Some(component) = entity.door().copied() else {
        return Err(DoorRefusal::NotADoor(door));
    };
    if want.resolves_to(component.open) == DoorWant::Open && component.locked {
        let holds = component.key.is_some_and(|key| world.holder_of(key) == who);
        if !holds {
            return Err(DoorRefusal::Locked { key: component.key });
        }
    }
    Ok(())
}

/// Whether the point `from` (a character's position) is within `reach_m` of the panel of a
/// door at the pose `at` with the panel `panel`: the distance from the point to the nearest
/// point of the panel's upright extent (its base to its top), as an `interactable` is
/// reached.
pub fn within_reach_from(panel: &Panel, at: &DoorPose, from: [f64; 3], reach_m: f64) -> bool {
    let half = panel.width_m / 2.0;
    let (sin, cos) = deg_to_rad(at.rotation_y_deg).psin_cos();
    // The point in the panel's own frame.
    let (dx, dz) = (from[0] - at.position[0], from[2] - at.position[2]);
    let along = dx * cos - dz * sin;
    let across = dx * sin + dz * cos;
    // How far the point is from the panel's box: along its width, through its thickness, and
    // over its height.
    let d_along = (along.abs() - half).max(0.0);
    let d_across = (across.abs() - panel.thickness_m / 2.0).max(0.0);
    let base = at.position[1];
    let d_up = if from[1] < base {
        base - from[1]
    } else {
        (from[1] - (base + panel.height_m)).max(0.0)
    };
    (d_along * d_along + d_across * d_across + d_up * d_up).sqrt() <= reach_m
}

/// [`within_reach_from`] for the door on `entity`, as it stands: `false` for no door.
pub fn within_reach(entity: &Entity, from: [f64; 3], reach_m: f64) -> bool {
    entity.door().is_some()
        && Door::panel(entity)
            .is_some_and(|panel| within_reach_from(&panel, &Door::closed_of(entity), from, reach_m))
}

/// A character as the sweep of a closing panel meets it: a disc on the ground plane between
/// its feet and the top of its collider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    /// The centre of the disc, world metres (the character's position).
    pub centre: [f64; 3],
    /// Its radius, metres (the character's `radius_m`).
    pub radius_m: f64,
    /// The top of its collider over its feet, metres (its posture's height).
    pub height_m: f64,
}

/// Whether the panel of a door at its closed pose `closed` (its entity as the document
/// puts it) with the panel `panel`, turning from `from_deg` to `to_deg` of its swing, meets
/// the disc `disc`: the region the panel sweeps is the sector about its hinge, from the one
/// angle to the other, and the disc meets it within its thickness. Characters the panel
/// would close on. The two angles may be given in either order; `false` for a number that
/// is not finite.
pub fn sweep_meets_from(
    door: &Door,
    closed: &DoorPose,
    panel: &Panel,
    from_deg: f64,
    to_deg: f64,
    disc: Disc,
) -> bool {
    if !(from_deg.is_finite() && to_deg.is_finite() && disc.radius_m.is_finite()) {
        return false;
    }
    let base = closed.position[1];
    let top = base + panel.height_m;
    let feet = disc.centre[1];
    if !(feet < top && feet + disc.height_m > base) {
        return false;
    }
    // In the panel's own frame, with the hinge at the origin and x along the closed panel
    // towards its latch: the panel at angle `a` points along the direction that a
    // `rotation_y_deg` of `a` gives to (1, 0), and a point's angle is read the same way.
    let hinge_x = door.hinge.share() * panel.width_m;
    let (sin, cos) = deg_to_rad(closed.rotation_y_deg).psin_cos();
    let (dx, dz) = (
        disc.centre[0] - closed.position[0],
        disc.centre[2] - closed.position[2],
    );
    // The inverse of the entity's turn, less the hinge.
    let p = [dx * cos - dz * sin - hinge_x, dx * sin + dz * cos];
    let latch = match door.hinge {
        Hinge::Left => 0.0,
        Hinge::Right => 180.0,
    };
    let a = latch + from_deg;
    let b = latch + to_deg;
    let reach = panel.width_m;
    let thick = disc.radius_m + panel.thickness_m / 2.0;
    let turn = wrap_deg_signed(b - a);
    if turn.abs() <= 1e-9 {
        // It does not move: the panel where it stands meets the disc, or it does not.
        return segment_distance([0.0, 0.0], direction(a, reach), p) <= thick;
    }
    // The sector from the lower angle to the higher, the short way round, as the panel turns
    // from the one to the other; the point's angle beside that range, unwrapped.
    let (lo, hi) = if turn >= 0.0 {
        (a, a + turn)
    } else {
        (b, b - turn)
    };
    let d = (p[0] * p[0] + p[1] * p[1]).sqrt();
    let mut angle = rad_to_deg((-p[1]).patan2(p[0]));
    while angle < lo - 180.0 {
        angle += 360.0;
    }
    while angle > hi + 180.0 {
        angle -= 360.0;
    }
    let nearest = if angle >= lo && angle <= hi {
        // Inside the sector's angle: within the panel's reach, or as far beyond its end.
        (d - reach).max(0.0)
    } else {
        // Outside it: the nearer of the sector's two edges.
        segment_distance([0.0, 0.0], direction(lo, reach), p).min(segment_distance(
            [0.0, 0.0],
            direction(hi, reach),
            p,
        ))
    };
    nearest <= thick
}

/// [`sweep_meets_from`] for the door on `entity`, at its closed pose.
pub fn sweep_meets(door: &Door, entity: &Entity, from_deg: f64, to_deg: f64, disc: Disc) -> bool {
    match Door::panel(entity) {
        Some(panel) => sweep_meets_from(
            door,
            &Door::closed_of(entity),
            &panel,
            from_deg,
            to_deg,
            disc,
        ),
        None => false,
    }
}

/// Where a point of length `length` along the direction of `angle_deg` lies, in the panel's
/// own frame.
fn direction(angle_deg: f64, length: f64) -> [f64; 2] {
    let (sin, cos) = deg_to_rad(angle_deg).psin_cos();
    [length * cos, -length * sin]
}

/// The distance from `p` to the segment `a`-`b`.
fn segment_distance(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let length2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if length2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / length2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    ((p[0] - q[0]) * (p[0] - q[0]) + (p[1] - q[1]) * (p[1] - q[1])).sqrt()
}

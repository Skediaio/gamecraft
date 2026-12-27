//! Where the characters stand at the last two ticks, and the picture in between: the display
//! is interpolated, the simulation is not touched.

use gamecraft_math::{wrap_deg, wrap_deg_signed};
use gamecraft_sim::{DT, Posture};
use gamecraft_world::{EntityId, World};
use std::collections::{BTreeMap, VecDeque};

/// Above this distance between two ticks, metres, a character jumped (a game master moved
/// it) and is shown where it is now instead of sliding there.
pub const SNAP_DISTANCE_M: f64 = 5.0;

/// A character's position (its base), facing and posture (its stance, lean and head).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The base, metres.
    pub position: [f64; 3],
    /// The facing, degrees counter-clockwise from north.
    pub yaw_deg: f64,
    /// How upright the body is, how far it leans and where the head looks: what the simulation
    /// keeps of it, or the default (standing tall) when nothing plays.
    pub posture: Posture,
}

/// The posture of a character by id, as a running simulation knows it (`None` when nothing
/// plays or it is nobody's body: standing tall then).
pub type Postures<'a> = &'a dyn Fn(EntityId) -> Option<Posture>;

/// The pose of each of `ids` that is a character of `world`, by id, each with the posture
/// `postures` gives it. One lookup per id: the caller names the characters (the simulation's
/// bodies), so no entity is searched for.
pub fn characters(
    world: &World,
    ids: impl IntoIterator<Item = EntityId>,
    postures: Postures<'_>,
) -> BTreeMap<EntityId, Pose> {
    ids.into_iter()
        .filter_map(|id| world.entity(id))
        .filter(|e| e.character().is_some())
        .map(|e| {
            (
                e.id,
                Pose {
                    position: e.position,
                    yaw_deg: e.rotation_y_deg,
                    posture: postures(e.id).unwrap_or_default(),
                },
            )
        })
        .collect()
}

/// The pose `alpha` (0 to 1, clamped; NaN counts as 1) of the way from `from` to `to`: the
/// position along the line, the facing the short way round, and the box of a body that lies
/// between where it lay in the two ticks ([`laid_between`]). A step longer than
/// [`SNAP_DISTANCE_M`] or a non-finite pose gives `to`.
pub fn interpolate(from: &Pose, to: &Pose, alpha: f64) -> Pose {
    let alpha = if alpha.is_nan() {
        1.0
    } else {
        alpha.clamp(0.0, 1.0)
    };
    let [a, b] = [from.position, to.position];
    let distance = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
    let finite = a.iter().chain(&b).all(|v| v.is_finite())
        && from.yaw_deg.is_finite()
        && to.yaw_deg.is_finite();
    if !finite || distance > SNAP_DISTANCE_M {
        return *to;
    }
    let lerp = |p: f64, q: f64| p + (q - p) * alpha;
    let turn = wrap_deg_signed(to.yaw_deg - from.yaw_deg);
    let (was, now) = (&from.posture, &to.posture);
    let laid = laid_between(was.laid, now.laid, alpha);
    Pose {
        position: [lerp(a[0], b[0]), lerp(a[1], b[1]), lerp(a[2], b[2])],
        yaw_deg: wrap_deg(from.yaw_deg + turn * alpha),
        posture: Posture {
            upright: lerp(was.upright, now.upright),
            lean: lerp(was.lean, now.lean),
            // The head is where the mouse looks: not lagged.
            head_yaw_deg: now.head_yaw_deg,
            head_pitch_deg: now.head_pitch_deg,
            laid,
        },
    }
}

/// The box of a body that lies `alpha` of the way from where it lay in the tick before to
/// where it lies in the last: its sole and its size along the line, its axes turned the short
/// way. The body went down between the ticks (no box before), or the two lie so much another
/// way that nothing between them is a box: as it is now. It came up between them, or lies
/// nowhere now: no box. The box moves with the picture between two ticks, as every other body
/// does, and not a tick at a time (`docs/design/death.md`, *The picture*).
pub fn laid_between(
    was: Option<gamecraft_sim::stance::Laid>,
    now: Option<gamecraft_sim::stance::Laid>,
    alpha: f64,
) -> Option<gamecraft_sim::stance::Laid> {
    use gamecraft_sim::stance::Laid;
    let now = now?;
    let between = || -> Option<Laid> {
        let was = was?;
        let lerp = |p: [f64; 3], q: [f64; 3]| {
            [
                p[0] + (q[0] - p[0]) * alpha,
                p[1] + (q[1] - p[1]) * alpha,
                p[2] + (q[2] - p[2]) * alpha,
            ]
        };
        let unit = |v: [f64; 3]| -> Option<[f64; 3]> {
            let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            (length.is_finite() && length > 1e-9).then(|| v.map(|c| c / length))
        };
        let up = unit(lerp(was.up, now.up))?;
        // Out of the chest: between the two, made square to `up` again.
        let front = lerp(was.front, now.front);
        let dot = front[0] * up[0] + front[1] * up[1] + front[2] * up[2];
        let front = unit([
            front[0] - up[0] * dot,
            front[1] - up[1] * dot,
            front[2] - up[2] * dot,
        ])?;
        let finite = |v: [f64; 3]| v.iter().all(|c| c.is_finite());
        let sole = lerp(was.sole, now.sole);
        let size = lerp(was.size, now.size);
        (finite(sole) && finite(size) && finite(up) && finite(front)).then_some(Laid {
            sole,
            up,
            front,
            size,
        })
    };
    // The body went down between the ticks (no box before), or the two boxes lie so much
    // another way that nothing between them is a box (opposite axes): as it is now.
    between().or(Some(now))
}

/// Over how many ticks a character's turn rate is measured: the simulation turns a character
/// in one tick, so the rate of one tick is a spike; over these it is the net turn of a turn in
/// place, and nothing for a character that stands (`docs/design/animation.md`).
pub const TURN_TICKS: usize = 5;

/// The characters' poses at the tick before the last and at the last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Poses {
    before: BTreeMap<EntityId, Pose>,
    last: BTreeMap<EntityId, Pose>,
    /// The facings of the last [`TURN_TICKS`] ticks, the oldest first, per character.
    turns: BTreeMap<EntityId, VecDeque<f64>>,
}

impl Poses {
    /// Both ticks as `world` stands now, for the characters `ids`, in the postures `postures`
    /// gives them.
    pub fn new(
        world: &World,
        ids: impl IntoIterator<Item = EntityId>,
        postures: Postures<'_>,
    ) -> Poses {
        let now = characters(world, ids, postures);
        Poses {
            turns: now
                .iter()
                .map(|(id, pose)| (*id, VecDeque::from([pose.yaw_deg])))
                .collect(),
            before: now.clone(),
            last: now,
        }
    }

    /// A tick ran: the last becomes the one before, `world` the last, for the characters
    /// `ids`, in the postures `postures` gives them.
    pub fn ticked(
        &mut self,
        world: &World,
        ids: impl IntoIterator<Item = EntityId>,
        postures: Postures<'_>,
    ) {
        self.before = std::mem::replace(&mut self.last, characters(world, ids, postures));
        self.turns.retain(|id, _| self.last.contains_key(id));
        for (id, pose) in &self.last {
            let turns = self.turns.entry(*id).or_default();
            turns.push_back(pose.yaw_deg);
            while turns.len() > TURN_TICKS {
                turns.pop_front();
            }
        }
    }

    /// No tick ran, but `world` may have changed by a command: a character that is not where
    /// the last tick left it is shown where it is now, without sliding. `ids` are the
    /// characters of `world`, in the postures `postures` gives them.
    pub fn observe(
        &mut self,
        world: &World,
        ids: impl IntoIterator<Item = EntityId>,
        postures: Postures<'_>,
    ) {
        let now = characters(world, ids, postures);
        if now != self.last {
            *self = Poses::new_from(now);
        }
    }

    /// How fast the facing of character `id` turned over the ticks kept, degrees per second,
    /// positive counter-clockwise: the net turn from the oldest facing to the last over the
    /// ticks between them; 0 with one tick or none, or for a character it does not have.
    pub fn turn_rate_deg(&self, id: EntityId) -> f64 {
        let Some(turns) = self.turns.get(&id) else {
            return 0.0;
        };
        let (Some(&first), Some(&last)) = (turns.front(), turns.back()) else {
            return 0.0;
        };
        if turns.len() < 2 || !first.is_finite() || !last.is_finite() {
            return 0.0;
        }
        wrap_deg_signed(last - first) / (DT * (turns.len() - 1) as f64)
    }

    /// Both ticks the poses `now`, with one facing kept.
    fn new_from(now: BTreeMap<EntityId, Pose>) -> Poses {
        Poses {
            turns: now
                .iter()
                .map(|(id, pose)| (*id, VecDeque::from([pose.yaw_deg])))
                .collect(),
            before: now.clone(),
            last: now,
        }
    }

    /// The characters the poses keep, by id.
    pub fn ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.last.keys().copied()
    }

    /// Character `id`'s pose `alpha` of the way from the tick before to the last.
    pub fn at(&self, id: EntityId, alpha: f64) -> Option<Pose> {
        let last = self.last.get(&id)?;
        Some(match self.before.get(&id) {
            Some(before) => interpolate(before, last, alpha),
            None => *last,
        })
    }

    /// Character `id`'s posture `alpha` of the way from the tick before to the last (that of
    /// the last when it has no tick before).
    pub fn posture_at(&self, id: EntityId, alpha: f64) -> Option<Posture> {
        Some(self.at(id, alpha)?.posture)
    }

    /// Puts every character of `world` at its interpolated pose (for display only).
    pub fn apply(&self, world: &mut World, alpha: f64) {
        for &id in self.last.keys() {
            let Some(pose) = self.at(id, alpha) else {
                continue;
            };
            if let Some(e) = world.entity_mut(id) {
                e.position = pose.position;
                e.rotation_y_deg = pose.yaw_deg;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_of_a_body_that_went_down_or_came_up_between_two_ticks_is_as_it_is_now() {
        use gamecraft_sim::stance::Laid;
        let flat = Laid {
            sole: [0.0, 0.125, 0.0],
            up: [0.0, 0.0, 1.0],
            front: [0.0, 1.0, 0.0],
            size: [0.6, 1.8, 0.25],
        };
        let turned = Laid {
            sole: [0.0, 0.125, 0.0],
            up: [0.0, 0.0, -1.0],
            front: [0.0, -1.0, 0.0],
            size: [0.6, 1.8, 0.25],
        };
        // The first tick of a fall: the body lay nowhere before, it lies somewhere now.
        assert_eq!(laid_between(None, Some(flat), 0.5), Some(flat));
        // The tick it came up in: it lies nowhere now.
        assert_eq!(laid_between(Some(flat), None, 0.5), None);
        assert_eq!(laid_between(None, None, 0.5), None);
        // Two boxes whose axes are opposite: there is no way between them that is a box.
        assert_eq!(laid_between(Some(flat), Some(turned), 0.5), Some(turned));
        // And between two boxes that lie the same way, half way.
        let next = Laid {
            sole: [1.0, 0.125, 0.0],
            ..flat
        };
        let half = laid_between(Some(flat), Some(next), 0.5).expect("a box between");
        assert!((half.sole[0] - 0.5).abs() < 1e-9, "{half:?}");
        assert_eq!(half.up, flat.up);
        assert_eq!(half.front, flat.front);
    }

    #[test]
    fn the_posture_is_interpolated_with_the_position() {
        let a = Pose {
            position: [0.0; 3],
            yaw_deg: 0.0,
            posture: Posture {
                upright: 1.0,
                lean: -1.0,
                head_yaw_deg: 0.0,
                head_pitch_deg: 0.0,
                laid: None,
            },
        };
        let b = Pose {
            position: [0.0, 0.0, -1.0],
            yaw_deg: 0.0,
            posture: Posture {
                upright: 0.2,
                lean: 1.0,
                head_yaw_deg: 40.0,
                head_pitch_deg: 10.0,
                laid: None,
            },
        };
        let half = interpolate(&a, &b, 0.5);
        assert_eq!(half.posture.upright, 0.6);
        assert_eq!(half.posture.lean, 0.0);
        assert_eq!(
            (half.posture.head_yaw_deg, half.posture.head_pitch_deg),
            (40.0, 10.0)
        );
        assert_eq!(interpolate(&a, &b, 0.0).posture.upright, 1.0);
    }
}

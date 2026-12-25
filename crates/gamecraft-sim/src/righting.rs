//! A vehicle set back on its wheels (`vehicle.right`, `docs/design/vehicle-dynamics.md`,
//! *Righting*): what a crane does for a machine that lies over. The vehicle comes to stand
//! where it lies, or on the nearest free ground beside it, level with that ground and at rest,
//! with every body its joints hang on it in its place as the joint was made: a machine's arm
//! or a trailer comes along, where a teleport of the vehicle alone would leave it behind.

use gamecraft_math::glam::DQuat;
use gamecraft_math::{DVec3, Orientation, Portable, rad_to_deg};
use gamecraft_world::EntityId;

use crate::physics::Pose;
use crate::{Sim, SimError, read_angles};

/// The rings round where the vehicle lies that are looked over for free ground, metres, the
/// nearest first.
const SPOT_RINGS_M: [f64; 5] = [0.0, 1.5, 3.0, 4.5, 6.0];
/// The places looked at on each ring: an eighth of a turn apart.
const SPOTS_A_RING: u32 = 8;
/// The steepest ground a vehicle is set on, degrees: on more it could go over again.
pub const RIGHTING_SLOPE_MAX_DEG: f64 = 20.0;
/// How far over its ground every wheel hangs at least when it is set down, metres.
const SET_DOWN_M: f64 = 0.01;

/// How a righted vehicle stands ([`Sim::right_vehicle`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Righted {
    /// Where its base is, metres.
    pub position: [f64; 3],
    /// How it is turned.
    pub orientation: Orientation,
    /// How far it leaned from upright before, degrees.
    pub leaned_deg: f64,
    /// How far over the ground it was moved, metres.
    pub moved_m: f64,
    /// The vehicle and what came along with it, the vehicle first.
    pub parts: Vec<EntityId>,
}

/// Where a wheel at the full length of its spring would touch, in the vehicle's frame.
type Foot = DVec3;

impl Sim {
    /// Sets the vehicle `id` back on its wheels, at rest, facing `yaw_deg` or as it faces:
    /// where it lies, or on the nearest ground within 6 m where neither it nor anything that
    /// hangs from it by a joint meets something else and the slope is at most
    /// [`RIGHTING_SLOPE_MAX_DEG`]. What hangs from it stands as its joint was made (0 of its
    /// angle or offset), its actuators hold there, and the parking brake of a vehicle that
    /// has one is on. [`SimError::NoVehicle`] when the physics holds none for `id`; refused
    /// for a vehicle that itself hangs from a joint, one that is held, and when there is no
    /// such ground; nothing changes then.
    pub fn right_vehicle(
        &mut self,
        id: EntityId,
        yaw_deg: Option<f64>,
    ) -> Result<Righted, SimError> {
        if !self.physics.vehicle_ids().any(|vehicle| vehicle == id) {
            return Err(SimError::NoVehicle(id));
        }
        self.check_not_held(id)?;
        if self.world.entity(id).is_some_and(|e| e.joint().is_some()) {
            return Err(SimError::BadInput(format!(
                "entity {id} hangs from a joint of its own; right what it hangs from, or take \
                 the joint away with joint.remove"
            )));
        }
        let lies = self.physics.pose(id)?;
        let turned = DQuat::from_array(lies.rotation);
        let ahead = turned * DVec3::NEG_Z;
        // Nose up or down there is no way it faces along the ground: its roof's way it is.
        let along = if ahead.x.phypot(ahead.z) > 0.1 {
            ahead
        } else {
            turned * DVec3::NEG_Y * ahead.y.signum()
        };
        let yaw_deg = yaw_deg.unwrap_or_else(|| rad_to_deg((-along.x).patan2(-along.z)));
        if !yaw_deg.is_finite() {
            return Err(SimError::BadInput(format!(
                "`yaw_deg` is {yaw_deg}; it must be a finite number of degrees"
            )));
        }
        let feet = self.feet_of_vehicle(id);
        let hanging = self.hanging_as_made(id);
        let middle = DVec3::from_array(self.physics.centre_of_mass(id)?);
        let mut free = None;
        'rings: for ring in SPOT_RINGS_M {
            for spot in 0..if ring > 0.0 { SPOTS_A_RING } else { 1 } {
                let turn = std::f64::consts::TAU * f64::from(spot) / f64::from(SPOTS_A_RING);
                let at = middle + DVec3::new(turn.psin(), 0.0, turn.pcos()) * ring;
                let Some(stands) = self.standing_on(at, yaw_deg, &feet) else {
                    continue;
                };
                let mut poses = vec![(id, stands)];
                for (part, holder, of_holder) in &hanging {
                    if let Some((_, held)) = poses.iter().find(|(there, _)| there == holder) {
                        poses.push((*part, compose(*held, *of_holder)));
                    }
                }
                if !self.physics.would_meet(&poses)? {
                    free = Some((poses, ring));
                    break 'rings;
                }
            }
        }
        let Some((poses, moved_m)) = free else {
            return Err(SimError::BadInput(format!(
                "entity {id} cannot be set on its wheels: within {} m of it there is no free \
                 ground of at most {RIGHTING_SLOPE_MAX_DEG} degrees; move what stands in its \
                 way, or put it elsewhere with body.teleport",
                SPOT_RINGS_M.into_iter().fold(0.0, f64::max)
            )));
        };
        let leaned_deg = rad_to_deg((turned * DVec3::Y).y.clamp(-1.0, 1.0).pacos());
        let mut stands = (lies.position, Orientation::yaw(yaw_deg));
        for (part, pose) in &poses {
            let orientation = read_angles(pose.rotation);
            self.teleport_body_still(*part, Some(pose.position), Some(orientation), true)?;
            self.rest_actuator(*part);
            if *part == id {
                stands = (pose.position, orientation);
            }
        }
        if self.has_parking_brake(id) {
            self.parking_brakes.insert(id);
        }
        Ok(Righted {
            position: stands.0,
            orientation: stands.1,
            leaned_deg,
            moved_m,
            parts: poses.into_iter().map(|(part, _)| part).collect(),
        })
    }

    /// Where the wheels of the vehicle would touch with their springs at full length.
    fn feet_of_vehicle(&self, id: EntityId) -> Vec<Foot> {
        self.world
            .entity(id)
            .and_then(|entity| entity.vehicle())
            .map(|vehicle| {
                vehicle
                    .wheels
                    .iter()
                    .map(|wheel| {
                        DVec3::from_array(wheel.position)
                            - DVec3::Y * (wheel.suspension_m + wheel.radius_m)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every body whose chain of joints ends at `id`, each after what it hangs from, with the
    /// pose in the frame of what it hangs from that its joint was made in.
    fn hanging_as_made(&self, id: EntityId) -> Vec<(EntityId, EntityId, Pose)> {
        let mut out: Vec<(EntityId, EntityId, Pose)> = Vec::new();
        let mut holders = vec![id];
        for _ in 0..gamecraft_world::limits::ACTUATOR_CHAIN_MAX {
            let mut next = Vec::new();
            for &part in self.joints.iter() {
                let Some(holder) = self
                    .world
                    .entity(part)
                    .and_then(|entity| entity.joint())
                    .and_then(|joint| joint.other)
                    .filter(|holder| holders.contains(holder))
                else {
                    continue;
                };
                let Some(frames) = self.physics.joint_frames(part) else {
                    continue;
                };
                if part == id || out.iter().any(|(there, _, _)| *there == part) {
                    continue;
                }
                out.push((part, holder, compose(frames.holder, inverse(frames.entity))));
                next.push(part);
            }
            if next.is_empty() {
                break;
            }
            holders = next;
        }
        out
    }

    /// How a vehicle whose wheels touch at `feet` stands on the ground round `at`, facing
    /// `yaw_deg`: along the plane that fits the ground under its wheels best, every wheel
    /// just over its ground. `None` where a wheel has no ground, and on a slope over
    /// [`RIGHTING_SLOPE_MAX_DEG`].
    fn standing_on(&self, at: DVec3, yaw_deg: f64, feet: &[Foot]) -> Option<Pose> {
        let upright = Orientation::yaw(yaw_deg).quaternion();
        let under = |foot: DVec3| -> Option<f64> {
            let (x, z) = (at.x + foot.x, at.z + foot.z);
            let ground = self.heights().and_then(|field| field.height_at(x, z));
            let deck = self.physics.deck_below([x, at.y, z]);
            match (ground, deck) {
                (Some(ground), Some(deck)) => Some(ground.max(deck)),
                (ground, deck) => ground.or(deck),
            }
        };
        let mut samples = Vec::with_capacity(feet.len());
        for foot in feet {
            samples.push((*foot, under(upright * *foot)?));
        }
        let count = f64::from(u32::try_from(samples.len()).ok().filter(|n| *n > 0)?);
        let (mut mean, mut height) = (DVec3::ZERO, 0.0);
        for (foot, ground) in &samples {
            mean += *foot / count;
            height += *ground / count;
        }
        // The slopes of the plane along the vehicle's x and z, by least squares; none across
        // wheels that stand in one line.
        let (mut xx, mut zz, mut xz, mut xh, mut zh) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (foot, ground) in &samples {
            let (x, z, h) = (foot.x - mean.x, foot.z - mean.z, *ground - height);
            xx += x * x;
            zz += z * z;
            xz += x * z;
            xh += x * h;
            zh += z * h;
        }
        let spread = xx * zz - xz * xz;
        let (right, back) = if spread > 1.0e-6 {
            ((xh * zz - zh * xz) / spread, (zh * xx - xh * xz) / spread)
        } else if zz > 1.0e-6 {
            (0.0, zh / zz)
        } else if xx > 1.0e-6 {
            (xh / xx, 0.0)
        } else {
            (0.0, 0.0)
        };
        if rad_to_deg(right.phypot(back).patan()) > RIGHTING_SLOPE_MAX_DEG {
            return None;
        }
        let pitch = (-back).patan();
        let turned = Orientation {
            yaw_deg,
            pitch_deg: rad_to_deg(pitch),
            roll_deg: rad_to_deg((right * pitch.pcos()).patan()),
        }
        .quaternion();
        // High enough that no wheel is in its ground; the tilt moves a wheel over the ground
        // by next to nothing, and what it moves is looked at again.
        let mut base = f64::NEG_INFINITY;
        for (foot, _) in &samples {
            let foot = turned * *foot;
            base = base.max(under(foot)? - foot.y + SET_DOWN_M);
        }
        Some(Pose {
            position: [at.x, base, at.z],
            rotation: turned.to_array(),
        })
    }
}

/// `inner`, given in the frame of `outer`, in the frame `outer` is given in.
fn compose(outer: Pose, inner: Pose) -> Pose {
    let turned = DQuat::from_array(outer.rotation);
    let at = DVec3::from_array(outer.position) + turned * DVec3::from_array(inner.position);
    Pose {
        position: at.to_array(),
        rotation: (turned * DQuat::from_array(inner.rotation))
            .normalize()
            .to_array(),
    }
}

/// The frame `pose` is given in, in the frame of `pose`.
fn inverse(pose: Pose) -> Pose {
    let turned = DQuat::from_array(pose.rotation).conjugate();
    Pose {
        position: (turned * -DVec3::from_array(pose.position)).to_array(),
        rotation: turned.to_array(),
    }
}

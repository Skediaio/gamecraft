//! What the picture needs of a vehicle's ring mounts (`docs/design/physics.md`, *A ring
//! mount*): for every seat of every vehicle in the world that has a `mount`, the frames its
//! `ring` and `cradle` nodes are drawn with, from the document (the nodes' names, the
//! `trunnion`) and from what the simulation says of the mount ([`MountPose`]: the ring's
//! bearing and the cradle's elevation, `gamecraft_sim::MountState`). The ring turns about the
//! vehicle's own up through its axis (`ring_axis`, else the trunnion) and the cradle about the
//! ring's own lateral axis through the trunnion it carries, with the same turns the simulation gives the bore
//! ([`gamecraft_world::RingMount::orientation`]), so the muzzle the picture draws is the
//! muzzle the round leaves. The GPU-free half, as [`crate::wheels`]: the frames are worked out
//! here and in unit tests, and `renderer.rs` hands them to the renderer.

use gamecraft_math::deg_to_rad;
use gamecraft_sim::MountState;
use gamecraft_world::{Entity, EntityId, Model, RingMount, World};
use glam::{DMat4, DQuat, DVec3};

/// What the simulation says of one mount, for the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MountPose {
    /// The ring's bearing in the vehicle's own frame, degrees: positive to the left, as a
    /// yaw.
    pub bearing_deg: f64,
    /// The cradle's elevation, degrees up from level.
    pub elevation_deg: f64,
}

impl MountPose {
    /// As the document shows it: the ring at its rest, the cradle level.
    pub const AT_REST: MountPose = MountPose {
        bearing_deg: 0.0,
        elevation_deg: 0.0,
    };

    /// From the simulation's state of the mount.
    pub fn of(state: &MountState) -> MountPose {
        MountPose {
            bearing_deg: state.bearing_deg,
            elevation_deg: state.elevation_deg,
        }
    }

    /// With numbers that are not finite back at the rest: a picture never draws a NaN.
    pub fn sane(self) -> MountPose {
        MountPose {
            bearing_deg: if self.bearing_deg.is_finite() {
                self.bearing_deg
            } else {
                0.0
            },
            elevation_deg: if self.elevation_deg.is_finite() {
                self.elevation_deg
            } else {
                0.0
            },
        }
    }
}

/// One vehicle of the world whose mounts are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleMounts {
    pub entity: EntityId,
    /// The model it shows, whose nodes the mounts' `ring` and `cradle` name.
    pub model: Option<Model>,
    /// Its mounts, in the order of its seats that have one.
    pub mounts: Vec<RingMount>,
}

/// The vehicles of the world that have a mount on a seat, in the order the entities come.
pub fn vehicles_of(world: &World) -> Vec<VehicleMounts> {
    world.entities().filter_map(vehicle_of).collect()
}

/// The mounts of `e` when it is a vehicle with a mount on a seat.
pub fn vehicle_of(e: &Entity) -> Option<VehicleMounts> {
    let mounts: Vec<RingMount> = e
        .vehicle()?
        .seats
        .iter()
        .filter_map(|seat| seat.mount.clone())
        .collect();
    (!mounts.is_empty()).then(|| VehicleMounts {
        entity: e.id,
        model: e.visible_model().cloned(),
        mounts,
    })
}

/// The frame of the mount's `ring` node in the entity's own frame: the ring's turn about the
/// entity's up through the ring's own axis ([`RingMount::axis`]). Everything the ring's node
/// carries beside the cradle turns with it.
pub fn ring_frame(mount: &RingMount, pose: &MountPose) -> DMat4 {
    about(
        mount.axis(),
        DQuat::from_rotation_y(deg_to_rad(pose.bearing_deg)),
    )
}

/// The frame of the mount's `cradle` node in the entity's own frame: raised by the elevation
/// about the ring's lateral axis through the `trunnion`, then carried with the ring's turn.
pub fn cradle_frame(mount: &RingMount, pose: &MountPose) -> DMat4 {
    ring_frame(mount, pose)
        * about(
            mount.trunnion,
            DQuat::from_rotation_x(deg_to_rad(pose.elevation_deg)),
        )
}

/// A turn about `at` in the entity's own frame, in metres.
fn about(at: [f64; 3], turn: DQuat) -> DMat4 {
    let at = DVec3::from_array(at);
    DMat4::from_translation(at) * DMat4::from_quat(turn) * DMat4::from_translation(-at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    fn mount() -> RingMount {
        serde_json::from_value(serde_json::json!({
            "ring": "ring", "cradle": "cradle",
            "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
            "launcher": {}
        }))
        .unwrap()
    }

    #[test]
    fn the_frames_turn_the_muzzle_where_the_simulation_puts_it() {
        let m = mount();
        let rest = MountPose::AT_REST;
        let at =
            |frame: DMat4, p: [f64; 3]| frame.transform_point3(DVec3::from_array(p)).to_array();
        assert_eq!(
            at(ring_frame(&m, &rest), [0.0, 1.2, -0.8]),
            [0.0, 1.2, -0.8]
        );
        for (bearing, elevation) in [(90.0, 0.0), (0.0, 90.0), (-35.0, 20.0), (150.0, -10.0)] {
            let pose = MountPose {
                bearing_deg: bearing,
                elevation_deg: elevation,
            };
            let drawn = at(cradle_frame(&m, &pose), [0.0, 1.2, -0.8]);
            let fired = m.muzzle_at(bearing, elevation);
            for i in 0..3 {
                assert!(
                    (drawn[i] - fired[i]).abs() < 1e-9,
                    "{bearing}/{elevation}: drawn {drawn:?} vs fired {fired:?}"
                );
            }
            // The ring turns about its own axis: the trunnion stays where it is.
            let stayed = at(ring_frame(&m, &pose), [0.0, 1.1, 0.2]);
            assert!((stayed[1] - 1.1).abs() < 1e-9, "{stayed:?}");
        }
    }

    /// A weapon on a pintle ahead of the ring's axis (request 111): the ring's frame turns its
    /// collar about the ring's own axis, so the collar stays on the hatch's ring at every
    /// bearing, and the cradle's frame still puts the muzzle where the round leaves.
    #[test]
    fn a_ring_with_its_own_axis_keeps_its_collar_on_the_hatch() {
        let mut m = mount();
        m.trunnion = [0.0, 1.84, -0.365];
        m.muzzle = [0.0, 1.9, -1.6];
        m.ring_axis = Some([0.0, 1.495, 0.1]);
        let at =
            |frame: DMat4, p: [f64; 3]| frame.transform_point3(DVec3::from_array(p)).to_array();
        let collar = [-0.43, 1.52, 0.1];
        for bearing in [0.0, 90.0, 113.0, 270.0] {
            for elevation in [0.0, 25.0] {
                let pose = MountPose {
                    bearing_deg: bearing,
                    elevation_deg: elevation,
                };
                let drawn = at(ring_frame(&m, &pose), collar);
                let off = drawn[0].phypot(drawn[2] - 0.1);
                assert!(
                    (off - 0.43).abs() < 1e-9 && (drawn[1] - 1.52).abs() < 1e-9,
                    "{bearing}: the collar drawn at {drawn:?}, {off} m from the axis"
                );
                let muzzle = at(cradle_frame(&m, &pose), m.muzzle);
                let fired = m.muzzle_at(bearing, elevation);
                for k in 0..3 {
                    assert!(
                        (muzzle[k] - fired[k]).abs() < 1e-9,
                        "{bearing}/{elevation}: drawn {muzzle:?} vs fired {fired:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_worlds_mounts_are_listed_and_a_pose_is_sane() {
        let mut world = World::new("m", 1);
        world
            .add_entity(gamecraft_world::EntityDraft {
                name: "Car".into(),
                components: vec![
                    serde_json::from_value(serde_json::json!({"type": "body"})).unwrap(),
                    serde_json::from_value(serde_json::json!({
                        "type": "shape", "kind": "box", "size": [2.0, 1.0, 4.0]
                    }))
                    .unwrap(),
                    serde_json::from_value(serde_json::json!({
                        "type": "vehicle",
                        "wheels": [{"position": [0.8, 0.0, -1.3]}],
                        "seats": [
                            {"id": "driver", "role": "driver", "position": [0.0, 0.0, 0.0], "exit": [1.0, 0.0, 0.0]},
                            {"id": "gunner", "role": "gunner", "position": [0.0, 0.0, 0.0], "exit": [1.0, 0.0, 0.0],
                             "mount": {"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 1.1, 0.2],
                                       "muzzle": [0.0, 1.2, -0.8], "launcher": {}}}
                        ]
                    }))
                    .unwrap(),
                ],
                ..gamecraft_world::EntityDraft::default()
            })
            .unwrap();
        let vehicles = vehicles_of(&world);
        assert_eq!(vehicles.len(), 1);
        assert_eq!(vehicles[0].mounts.len(), 1, "only the seats with a mount");
        assert!(vehicles[0].model.is_none());
        let sane = MountPose {
            bearing_deg: f64::NAN,
            elevation_deg: 12.0,
        }
        .sane();
        assert_eq!(
            sane,
            MountPose {
                bearing_deg: 0.0,
                elevation_deg: 12.0
            }
        );
    }
}

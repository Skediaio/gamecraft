//! What the picture needs of a vehicle's wheels (`docs/design/physics.md`, *Vehicles*, *Wheels
//! drawn*): for every wheel of every vehicle in the world, the frame its node (`wheel_<i>`,
//! `hub_<i>`) or its plain cylinder is drawn with, from the document and from what the
//! simulation says of the wheel ([`WheelPose`]): the state of the wheel model of vehicle
//! dynamics step 1 (`gamecraft_sim::WheelState`: the strut's compression, the steer, the
//! rolling). The simulation's own wheel model is not touched here: this module reads it and
//! places what it says. It is the GPU-free half: the
//! frames are worked out here and in unit tests, and `renderer.rs` hands them to the
//! renderer.

use gamecraft_math::deg_to_rad;
use gamecraft_sim::physics::WheelState;
use gamecraft_world::{Entity, EntityId, Model, Wheel, World};
use glam::{DMat4, DQuat, DVec3};

/// What the simulation says of one wheel, for the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelPose {
    /// How long the suspension is, metres: the wheel's centre hangs this far under the
    /// wheel's `position` ([`centre`]).
    pub suspension_m: f64,
    /// How far the wheel is turned, degrees: positive to the left, as a yaw.
    pub steer_deg: f64,
    /// How far the wheel has rolled, degrees within 0 to 360: growing as the vehicle goes
    /// forward.
    pub spin_deg: f64,
}

/// How wide a wheel drawn as a plain cylinder is, as a share of its radius: the component
/// has no width, and a tyre of a car or a lorry is about three fifths of its radius wide.
pub const WIDTH_SHARE: f64 = 0.6;

impl WheelPose {
    /// A wheel as the document has it, untouched by the simulation: its spring at its rest
    /// length, straight, unrolled.
    pub fn at_rest(wheel: &Wheel) -> WheelPose {
        WheelPose {
            suspension_m: wheel.suspension_m,
            steer_deg: 0.0,
            spin_deg: 0.0,
        }
    }

    /// What the simulation says of the wheel ([`WheelState`]), as the wheel model of vehicle
    /// dynamics step 1 left it: the strut's length (`suspension_m`, its rest length less the
    /// compression the model keeps), the steer the input gave it and how far it rolled. The
    /// tyre's squash is not drawn: the wheel dips into the ground by its deflection, which
    /// reads as the tyre's contact patch.
    pub fn of(state: &WheelState) -> WheelPose {
        WheelPose {
            suspension_m: state.suspension_m,
            steer_deg: state.steer_deg,
            spin_deg: state.spin_deg,
        }
    }

    /// The same with hostile numbers made harmless: a suspension that is not a number is the
    /// wheel's rest length; a steer or a spin that is not a number is none; a spin is within
    /// 0 to 360, however far it was counted.
    pub fn settled(self, wheel: &Wheel) -> WheelPose {
        WheelPose {
            suspension_m: if self.suspension_m.is_finite() {
                self.suspension_m
            } else {
                wheel.suspension_m
            },
            steer_deg: if self.steer_deg.is_finite() {
                self.steer_deg
            } else {
                0.0
            },
            spin_deg: if self.spin_deg.is_finite() {
                self.spin_deg.rem_euclid(360.0)
            } else {
                0.0
            },
        }
    }
}

/// One vehicle of the world whose wheels are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleWheels {
    pub entity: EntityId,
    /// The model it shows, whose nodes `wheel_<i>` and `hub_<i>` are drawn as its wheels
    /// where the file has them.
    pub model: Option<Model>,
    /// Its wheels, in the document's order.
    pub wheels: Vec<Wheel>,
}

/// The vehicles of the world that have a wheel, in the order the entities come.
pub fn vehicles_of(world: &World) -> Vec<VehicleWheels> {
    world.entities().filter_map(vehicle_of).collect()
}

/// The wheels of `e` when it is a vehicle with wheels.
pub fn vehicle_of(e: &Entity) -> Option<VehicleWheels> {
    let wheels = e.vehicle()?.wheels.clone();
    (!wheels.is_empty()).then(|| VehicleWheels {
        entity: e.id,
        model: e.visible_model().cloned(),
        wheels,
    })
}

/// The entity's own frame in the world: where it is and how it is turned, at a scale of
/// one (the document gives a wheel's place and radius in metres).
pub fn entity_frame(e: &Entity) -> DMat4 {
    DMat4::from_rotation_translation(e.orientation().quaternion(), DVec3::from_array(e.position))
}

/// A wheel's centre in the entity's own frame: under its `position` by the length of its
/// suspension.
pub fn centre(wheel: &Wheel, pose: &WheelPose) -> [f64; 3] {
    (DVec3::from_array(wheel.position) - DVec3::Y * pose.suspension_m).to_array()
}

/// The wheel's own frame in the entity's frame: its origin at the centre, its axle along
/// the entity's x. A positive steer turns the wheel to the left, as a positive yaw turns
/// the entity. A wheel that rolls forward (towards -z) turns about +x the negative way (its
/// top comes forward), so a spin that grows is drawn as a negative turn about the axle.
pub fn wheel_frame(wheel: &Wheel, pose: &WheelPose) -> DMat4 {
    let turn = DQuat::from_rotation_y(deg_to_rad(pose.steer_deg))
        * DQuat::from_rotation_x(-deg_to_rad(pose.spin_deg));
    DMat4::from_rotation_translation(turn, DVec3::from_array(centre(wheel, pose)))
}

/// The frame of the wheel's hub (`hub_<i>`): steered with the wheel, never spun.
pub fn hub_frame(wheel: &Wheel, pose: &WheelPose) -> DMat4 {
    DMat4::from_rotation_translation(
        DQuat::from_rotation_y(deg_to_rad(pose.steer_deg)),
        DVec3::from_array(centre(wheel, pose)),
    )
}

/// Where the unit wheel ([`crate::mesh::wheel`], a metre in radius) is drawn as this wheel:
/// the entity's frame, then the wheel's, then the radius on every axis.
pub fn cylinder_frame(e: &Entity, wheel: &Wheel, pose: &WheelPose) -> DMat4 {
    entity_frame(e) * wheel_frame(wheel, pose) * DMat4::from_scale(DVec3::splat(wheel.radius_m))
}

/// Where the model's node of this wheel is drawn. The parts of a node are read in model
/// space, as the model rests ([`crate::parts`]): `from_node` brings them into the node's own
/// frame, `axes` is the node's rest turn with its place left out, so that together they
/// take the node's origin away and leave its turn. Then the wheel's frame (or its hub's)
/// puts that origin where the wheel is, turned by its steer and spin; the model's scale,
/// as the entity's row draws it, and the entity's frame. The node's origin is the wheel's
/// centre.
pub fn node_frame(
    e: &Entity,
    frame: DMat4,
    scale: [f64; 3],
    from_node: DMat4,
    axes: DMat4,
) -> DMat4 {
    entity_frame(e) * frame * DMat4::from_scale(DVec3::from_array(scale)) * axes * from_node
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft};
    use glam::DVec4;

    fn wheel() -> Wheel {
        Wheel {
            position: [1.0, 0.5, -1.0],
            radius_m: 0.3,
            suspension_m: 0.25,
            ..Wheel::default()
        }
    }

    fn at(frame: DMat4, p: [f64; 3]) -> [f64; 3] {
        frame.transform_point3(DVec3::from_array(p)).to_array()
    }

    fn near(a: [f64; 3], b: [f64; 3]) {
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-9, "{a:?} is not {b:?}");
        }
    }

    #[test]
    fn a_wheel_at_rest_hangs_under_its_position_by_its_suspension() {
        let w = wheel();
        let pose = WheelPose::at_rest(&w);
        assert_eq!(
            pose,
            WheelPose {
                suspension_m: 0.25,
                steer_deg: 0.0,
                spin_deg: 0.0
            }
        );
        near(centre(&w, &pose), [1.0, 0.25, -1.0]);
        let pressed = WheelPose {
            suspension_m: 0.1,
            ..pose
        };
        near(centre(&w, &pressed), [1.0, 0.4, -1.0]);
    }

    #[test]
    fn a_steer_turns_the_wheel_to_the_left_as_a_yaw() {
        let w = wheel();
        let straight = wheel_frame(&w, &WheelPose::at_rest(&w));
        near(at(straight, [0.0, 0.0, -1.0]), [1.0, 0.25, -2.0]);
        let left = wheel_frame(
            &w,
            &WheelPose {
                steer_deg: 90.0,
                ..WheelPose::at_rest(&w)
            },
        );
        // Its forward (-z) now points to the entity's left (-x), from the wheel's centre.
        near(at(left, [0.0, 0.0, -1.0]), [0.0, 0.25, -1.0]);
        // The hub turns with it.
        let hub = hub_frame(
            &w,
            &WheelPose {
                steer_deg: 90.0,
                spin_deg: 180.0,
                ..WheelPose::at_rest(&w)
            },
        );
        near(at(hub, [0.0, 0.0, -1.0]), [0.0, 0.25, -1.0]);
    }

    #[test]
    fn a_spin_brings_the_top_of_the_wheel_forward() {
        let w = wheel();
        let frame = wheel_frame(
            &w,
            &WheelPose {
                spin_deg: 90.0,
                ..WheelPose::at_rest(&w)
            },
        );
        // The top (its own +y) comes forward (-z) by a quarter turn; the axle is not moved.
        near(at(frame, [0.0, 1.0, 0.0]), [1.0, 0.25, -2.0]);
        near(at(frame, [1.0, 0.0, 0.0]), [2.0, 0.25, -1.0]);
    }

    #[test]
    fn a_cylinder_is_the_wheel_s_frame_by_its_radius_in_the_entity_s_frame() {
        let mut world = World::new("yard", 1);
        world
            .add_entity(EntityDraft {
                name: "Car".into(),
                position: [10.0, 0.0, 4.0],
                rotation_y_deg: 90.0,
                ..EntityDraft::default()
            })
            .unwrap();
        let e = world.entity(EntityId(1)).unwrap();
        let w = wheel();
        let frame = cylinder_frame(e, &w, &WheelPose::at_rest(&w));
        // The wheel's centre, turned 90 degrees to the left with the entity: its +x is the
        // world's -z, its -z the world's -x.
        near(at(frame, [0.0, 0.0, 0.0]), [10.0 - 1.0, 0.25, 4.0 - 1.0]);
        near(
            at(frame, [1.0, 0.0, 0.0]),
            [10.0 - 1.0, 0.25, 4.0 - 1.0 - 0.3],
        );
    }

    #[test]
    fn a_pose_that_is_not_a_number_is_the_rest_pose() {
        let w = wheel();
        let pose = WheelPose {
            suspension_m: f64::NAN,
            steer_deg: f64::INFINITY,
            spin_deg: -30.0,
        }
        .settled(&w);
        assert_eq!(
            pose,
            WheelPose {
                suspension_m: 0.25,
                steer_deg: 0.0,
                spin_deg: 330.0
            }
        );
    }

    #[test]
    fn the_vehicles_of_the_world_are_listed_with_their_wheels_and_model() {
        let mut world = World::new("yard", 1);
        for (name, at, vehicle) in [
            ("Car", [0.0, 0.0, 0.0], true),
            ("Crate", [4.0, 0.0, 0.0], false),
        ] {
            let components_old: Vec<Component> = vehicle
                .then(|| {
                    serde_json::from_value(serde_json::json!({
                        "type": "vehicle",
                        "wheels": [
                            {"position": [1.0, 0.4, 1.0]},
                            {"position": [-1.0, 0.4, 1.0]},
                            {"position": [1.0, 0.4, -1.0]},
                            {"position": [-1.0, 0.4, -1.0]}
                        ]
                    }))
                    .unwrap()
                })
                .into_iter()
                .collect();
            // A vehicle is the body's: the body comes first.
            let mut components = Vec::new();
            if vehicle {
                for part in [
                    serde_json::json!({"type": "shape", "kind": "box", "size": [3.0, 0.8, 4.0]}),
                    serde_json::json!({"type": "body"}),
                ] {
                    components.push(serde_json::from_value(part).unwrap());
                }
            }
            components.extend(components_old);
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: at,
                    components,
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world.validate().unwrap();
        let listed = vehicles_of(&world);
        assert_eq!(listed.len(), 1, "only the vehicle has wheels");
        assert_eq!(listed[0].entity, EntityId(1));
        assert_eq!(listed[0].model, None);
        assert_eq!(listed[0].wheels.len(), 4);
        assert_eq!(listed[0].wheels[1].position, [-1.0, 0.4, 1.0]);
        assert!(world.entity(EntityId(2)).unwrap().vehicle().is_none());
    }

    #[test]
    fn a_node_at_its_rest_place_draws_as_its_row_does() {
        let mut world = World::new("yard", 1);
        world
            .add_entity(EntityDraft {
                name: "Car".into(),
                position: [3.0, 1.0, -2.0],
                rotation_y_deg: 30.0,
                ..EntityDraft::default()
            })
            .unwrap();
        let e = world.entity(EntityId(1)).unwrap();
        let w = wheel();
        // The file's node: turned a quarter about its axle, twice its size, its origin where
        // the document has the wheel at rest.
        let rest = DMat4::from_rotation_translation(
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::from_array(centre(&w, &WheelPose::at_rest(&w))),
        ) * DMat4::from_scale(DVec3::new(2.0, 2.0, 2.0));
        let frame = node_frame(
            e,
            wheel_frame(&w, &WheelPose::at_rest(&w)),
            [1.0; 3],
            rest.inverse(),
            rest_axes(rest),
        );
        // A point of the model at the wheel's centre stays where the row puts it: the
        // entity's frame alone (a node at rest is as the row draws it).
        let own = e.orientation().quaternion()
            * DVec3::from_array(centre(&w, &WheelPose::at_rest(&w)))
            + DVec3::from_array(e.position);
        near(
            at(frame, centre(&w, &WheelPose::at_rest(&w))),
            own.to_array(),
        );
        // And a point beside it is turned as the entity is turned: the quarter turn of the
        // node and the scale of its file are undone by its own frame, then applied by it.
        let beside =
            DVec3::from_array(centre(&w, &WheelPose::at_rest(&w))) + DVec3::new(0.0, 0.0, -1.0);
        let own_beside = e.orientation().quaternion() * beside + DVec3::from_array(e.position);
        near(at(frame, beside.to_array()), own_beside.to_array());
    }

    fn rest_axes(rest: DMat4) -> DMat4 {
        DMat4::from_cols(rest.x_axis, rest.y_axis, rest.z_axis, DVec4::W)
    }

    #[test]
    fn a_node_frame_scales_the_node_after_the_wheel() {
        let mut world = World::new("yard", 1);
        world
            .add_entity(EntityDraft {
                name: "Car".into(),
                position: [0.0, 1.0, 0.0],
                ..EntityDraft::default()
            })
            .unwrap();
        let e = world.entity(EntityId(1)).unwrap();
        let w = wheel();
        let frame = node_frame(
            e,
            wheel_frame(&w, &WheelPose::at_rest(&w)),
            [0.5; 3],
            DMat4::IDENTITY,
            DMat4::IDENTITY,
        );
        // A node's own point 2 metres out is one metre out from the wheel's centre (x 1),
        // over the entity's base (y 1) at the wheel's z.
        near(at(frame, [2.0, 0.0, 0.0]), [1.0 + 1.0, 1.0 + 0.25, -1.0]);
    }
}

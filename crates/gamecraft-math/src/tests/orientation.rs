use crate::{MAX_TILT_DEG, Orientation, Portable, deg_to_rad, wrap_deg, yaw_forward};
use glam::{DQuat, DVec3};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| close(*x, y))
}

fn angles() -> impl Iterator<Item = f64> {
    (0..400).map(|i| f64::from(i) * 1.7 - 340.0)
}

#[test]
fn an_upright_orientation_turns_as_the_yaw_formulas_do_to_the_bit() {
    for yaw in [
        -725.0, -90.0, -0.0, 0.0, 30.0, 45.0, 90.0, 123.4, 271.7, 359.9, 1e6,
    ] {
        let o = Orientation::yaw(yaw);
        assert!(o.is_upright() && o.is_finite());
        // The formulas every consumer used before pitch and roll existed.
        let (s, c) = deg_to_rad(yaw).psin_cos();
        for v in [
            [0.7, -1.3, 2.9],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            [-0.3, 0.5, 0.8],
            [0.0, 0.0, 0.0],
        ] {
            let turned = o.turn(v);
            assert_eq!(
                turned,
                [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c],
                "{yaw} {v:?}"
            );
            let back = o.unturn(turned);
            assert_eq!(
                back,
                [
                    turned[0] * c - turned[2] * s,
                    turned[1],
                    turned[0] * s + turned[2] * c
                ]
            );
        }
        // The front (-Z) turns as `yaw_forward` says.
        let f = o.turn([0.0, 0.0, -1.0]);
        let y = yaw_forward(yaw);
        assert_eq!((f[0], f[2]), (y.x, y.z));
    }
}

#[test]
fn zero_pitch_or_roll_is_upright_however_it_is_written() {
    assert!(Orientation::default().is_upright());
    assert!(Orientation::yaw(12.0).is_upright());
    let tilted = |pitch_deg: f64, roll_deg: f64| Orientation {
        yaw_deg: 0.0,
        pitch_deg,
        roll_deg,
    };
    // However small, a pitch or a roll is a tilt; a negative zero is not.
    assert!(!tilted(0.0, 1e-300).is_upright());
    assert!(!tilted(1e-300, 0.0).is_upright());
    assert!(!tilted(90.0, 0.0).is_upright());
    assert!(tilted(-0.0, 0.0).is_upright());
    assert!(tilted(0.0, -0.0).is_upright());
}

#[test]
fn each_angle_alone_is_glams_rotation_about_its_axis() {
    for a in angles() {
        let rad = deg_to_rad(a);
        assert_eq!(
            Orientation::yaw(a).quaternion(),
            DQuat::from_rotation_y(rad),
            "{a}"
        );
        let pitch = Orientation {
            yaw_deg: 0.0,
            pitch_deg: a,
            roll_deg: 0.0,
        };
        let q = pitch.quaternion();
        let g = DQuat::from_rotation_x(rad);
        assert!(
            (q.x - g.x).abs() < 1e-15 && (q.w - g.w).abs() < 1e-15 && q.y == 0.0 && q.z == 0.0,
            "{a}: {q} vs {g}"
        );
        let roll = Orientation {
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: a,
        };
        let q = roll.quaternion();
        let g = DQuat::from_rotation_z(rad);
        assert!(
            (q.z - g.z).abs() < 1e-15 && (q.w - g.w).abs() < 1e-15 && q.x == 0.0 && q.y == 0.0,
            "{a}: {q} vs {g}"
        );
    }
}

#[test]
fn together_it_is_yaws_then_pitch_then_roll_each_about_the_entities_own_axis() {
    // The same quaternion as glam's intrinsic Y-X-Z, and so glTF's and VisionCraft's.
    for (yaw, pitch, roll) in [
        (30.0, 20.0, -40.0),
        (-120.0, 70.0, 10.0),
        (200.0, -89.0, 150.0),
        (45.5, 33.25, 12.125),
    ] {
        let o = Orientation {
            yaw_deg: yaw,
            pitch_deg: pitch,
            roll_deg: roll,
        };
        let q = o.quaternion();
        let g = DQuat::from_euler(
            glam::EulerRot::YXZ,
            deg_to_rad(yaw),
            deg_to_rad(pitch),
            deg_to_rad(roll),
        );
        let d = q - g;
        assert!(
            [d.x, d.y, d.z, d.w].iter().all(|v| v.abs() < 1e-14),
            "{o:?}: {q} vs {g}"
        );
        assert!((q.length() - 1.0).abs() < 1e-14, "unit: {o:?}");
    }
    // Step by step: the front (-Z) of a yawed, pitched entity is `yaw_forward` raised by
    // the pitch; a roll leaves the front where it is and tips the top to the entity's left.
    let pitched = Orientation {
        yaw_deg: 90.0,
        pitch_deg: 30.0,
        roll_deg: 0.0,
    };
    let f = pitched.turn([0.0, 0.0, -1.0]);
    assert!(close3(f, [-30f64.to_radians().pcos(), 0.5, 0.0]), "{f:?}");
    let rolled = Orientation {
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 90.0,
    };
    assert!(close3(rolled.turn([0.0, 0.0, -1.0]), [0.0, 0.0, -1.0]));
    assert!(close3(rolled.turn([0.0, 1.0, 0.0]), [-1.0, 0.0, 0.0]));
    // An entity pitched 90 degrees lies on its back: its top points north, its front up.
    let flat = Orientation {
        yaw_deg: 0.0,
        pitch_deg: 90.0,
        roll_deg: 0.0,
    };
    assert!(close3(flat.turn([0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]));
    assert!(close3(flat.turn([0.0, 0.0, -1.0]), [0.0, 1.0, 0.0]));
}

#[test]
fn turning_and_unturning_are_inverse() {
    for o in [
        Orientation {
            yaw_deg: 30.0,
            pitch_deg: 20.0,
            roll_deg: -40.0,
        },
        Orientation {
            yaw_deg: -75.0,
            pitch_deg: -60.0,
            roll_deg: 140.0,
        },
        Orientation {
            yaw_deg: 10.0,
            pitch_deg: 89.9999,
            roll_deg: 5.0,
        },
    ] {
        for v in [[0.7, -1.3, 2.9], [0.0, 0.0, -1.0], [1000.0, 0.25, -3.0]] {
            let t = o.turn(v);
            let back = o.unturn(t);
            assert!(close3(back, v), "{o:?}: {v:?} -> {t:?} -> {back:?}");
            // Turning keeps the length.
            let l = |a: [f64; 3]| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
            assert!(close(l(t), l(v)));
        }
    }
}

#[test]
fn a_yaw_then_a_relative_yaw_adds_to_the_bit_and_a_tilt_goes_through_the_quaternion() {
    for (a, b) in [(30.0f64, 45.0f64), (123.4, -300.2), (0.0, 0.0)] {
        let parent = Orientation::yaw(a);
        let child = parent.then(Orientation::yaw(b));
        assert_eq!(child.yaw_deg.to_bits(), (a + b).to_bits());
        assert!((child.pitch_deg, child.roll_deg) == (0.0, 0.0));
        let back = child.relative_to(parent);
        assert!(
            (back.yaw_deg - b).abs() < 1e-12 && back.is_upright(),
            "{back:?}"
        );
    }
    // Where the sum is exact, so is the way back.
    for (a, b) in [(30.0, 45.0), (0.0, 0.0), (123.5, -300.25)] {
        let parent = Orientation::yaw(a);
        assert_eq!(
            parent
                .then(Orientation::yaw(b))
                .relative_to(parent)
                .yaw_deg
                .to_bits(),
            b.to_bits()
        );
    }
    // A child turned a quarter relative to a parent on its back lies on its back too, its
    // front (west, where the parent's right was) up: the composition is a rotation, whatever
    // angles describe it.
    let parent = Orientation {
        yaw_deg: 0.0,
        pitch_deg: 90.0,
        roll_deg: 0.0,
    };
    let child = parent.then(Orientation::yaw(90.0));
    let top = child.turn([0.0, 1.0, 0.0]);
    let front = child.turn([0.0, 0.0, -1.0]);
    assert!(close3(top, [0.0, 0.0, 1.0]), "{top:?}");
    assert!(close3(front, [-1.0, 0.0, 0.0]), "{front:?}");
    // And it comes back: the child relative to the parent is that quarter turn, as a
    // rotation.
    let back = child.relative_to(parent);
    assert!(
        close3(back.turn([0.0, 0.0, -1.0]), [-1.0, 0.0, 0.0]),
        "{back:?}"
    );
    assert!(close3(back.turn([0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]));
}

#[test]
fn angles_read_back_from_a_quaternion_turn_the_same_way() {
    for o in [
        Orientation {
            yaw_deg: 30.0,
            pitch_deg: 20.0,
            roll_deg: -40.0,
        },
        Orientation {
            yaw_deg: -75.0,
            pitch_deg: -60.0,
            roll_deg: 140.0,
        },
        Orientation {
            yaw_deg: 10.0,
            pitch_deg: 89.99,
            roll_deg: 5.0,
        },
        Orientation {
            yaw_deg: 0.0,
            pitch_deg: 90.0,
            roll_deg: 0.0,
        },
        Orientation {
            yaw_deg: 200.0,
            pitch_deg: -90.0,
            roll_deg: 0.0,
        },
        Orientation::yaw(271.7),
    ] {
        let back = Orientation::of_quaternion(o.quaternion());
        assert!(back.is_finite(), "{o:?} -> {back:?}");
        assert!(
            back.pitch_deg >= -90.0 && back.pitch_deg <= 90.0,
            "{back:?}"
        );
        assert!(wrap_deg(back.yaw_deg) == back.yaw_deg, "{back:?}");
        assert!(back.roll_deg > -180.0 && back.roll_deg <= 180.0, "{back:?}");
        for v in [
            [0.7, -1.3, 2.9],
            [0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ] {
            let a = o.turn(v);
            let b = back.turn(v);
            assert!(close3(a, b), "{o:?} -> {back:?}: {a:?} vs {b:?}");
        }
    }
    // Straight up and down are where yaw and roll are one: the roll is read as 0.
    let up = Orientation {
        yaw_deg: 30.0,
        pitch_deg: 90.0,
        roll_deg: 0.0,
    };
    let back = Orientation::of_quaternion(up.quaternion());
    assert!(
        close(back.roll_deg, 0.0) && close3(back.turn([0.0, 1.0, 0.0]), up.turn([0.0, 1.0, 0.0]))
    );
}

#[test]
fn hostile_numbers_never_panic() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let o = Orientation {
            yaw_deg: bad,
            pitch_deg: bad,
            roll_deg: bad,
        };
        assert!(!o.is_finite());
        assert!(!o.turn([1.0, 2.0, 3.0]).iter().all(|v| v.is_finite()));
        let q = o.quaternion();
        assert!(q.x.is_nan() || q.y.is_nan() || q.z.is_nan() || q.w.is_nan());
        assert!(!Orientation::of_quaternion(o.quaternion()).is_finite());
        assert!(!o.then(Orientation::yaw(1.0)).is_finite());
        assert!(!o.relative_to(Orientation::default()).is_finite());
        let _ = q * DVec3::new(1.0, 0.0, 0.0);
    }
    // A huge finite angle is turned like any other: finite, a unit quaternion.
    for big in [1e300, -1e300, 1e15, f64::MAX] {
        let o = Orientation {
            yaw_deg: big,
            pitch_deg: big,
            roll_deg: big,
        };
        assert!(o.is_finite());
        let t = o.turn([1.0, 2.0, 3.0]);
        assert!(t.iter().all(|v| v.is_finite()));
        let q = o.quaternion();
        assert!((q.length() - 1.0).abs() < 1e-12);
        let back = Orientation::of_quaternion(q);
        assert!(back.is_finite(), "{big}");
    }
    // The identity reads back as zeros.
    let zero = Orientation::of_quaternion(DQuat::IDENTITY);
    assert_eq!(
        (zero.yaw_deg, zero.pitch_deg, zero.roll_deg),
        (0.0, 0.0, 0.0)
    );
    assert_eq!(MAX_TILT_DEG, 180.0);
}

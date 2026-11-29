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

/// The unit normal of a plane that descends `slope_deg` towards the horizontal direction
/// `(dx, dz)`: its horizontal part points downhill.
fn plane_normal(slope_deg: f64, downhill: [f64; 2]) -> [f64; 3] {
    let (s, c) = deg_to_rad(slope_deg).psin_cos();
    [s * downhill[0], c, s * downhill[1]]
}

/// The angle between two unit vectors, degrees.
fn angle_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    crate::rad_to_deg(dot.clamp(-1.0, 1.0).pacos())
}

#[test]
fn leaning_lays_the_up_axis_on_the_slope_and_spins_the_yaw_about_it() {
    let east = [1.0, 0.0];
    for slope in [5.0, 20.0, 45.0, 70.0] {
        for downhill in [east, [0.0, 1.0], [-0.6, 0.8], [0.6, -0.8]] {
            let normal = plane_normal(slope, downhill);
            for yaw in [0.0, 90.0, 137.25, -60.0, 359.0, 740.5] {
                let o = Orientation::leaning(normal, slope, yaw);
                assert!(o.is_finite() && !o.is_upright(), "{o:?}");
                // Its +Y is the normal.
                let up = o.turn([0.0, 1.0, 0.0]);
                assert!(close3(up, normal), "{slope} {downhill:?} {yaw}: {up:?}");
                // Independently: the shortest arc from +Y to the normal (the lean, downhill),
                // then a turn about the normal by the yaw, as a yaw turns an upright thing
                // about +Y.
                let n = DVec3::new(normal[0], normal[1], normal[2]);
                let expected = DQuat::from_axis_angle(n, deg_to_rad(yaw))
                    * DQuat::from_rotation_arc(DVec3::Y, n);
                let got = o.quaternion();
                for v in [
                    [0.7, -1.3, 2.9],
                    [1.0, 0.0, 0.0],
                    [0.0, 0.0, -1.0],
                    [0.0, 1.0, 0.0],
                ] {
                    let a = o.turn(v);
                    let b = expected * DVec3::new(v[0], v[1], v[2]);
                    assert!(
                        close3(a, [b.x, b.y, b.z]),
                        "{slope} {downhill:?} {yaw}: {v:?} -> {a:?} vs {b:?}"
                    );
                }
                assert!((got.length() - 1.0).abs() < 1e-12);
            }
        }
    }
}

#[test]
fn leaning_less_than_the_slope_keeps_the_downhill_and_the_lean_asked() {
    let normal = plane_normal(35.0, [-0.8, 0.6]);
    for lean in [0.0, 1.0, 10.0, 34.999, 35.0] {
        let o = Orientation::leaning(normal, lean, 200.0);
        let up = o.turn([0.0, 1.0, 0.0]);
        assert!(close(angle_between(up, [0.0, 1.0, 0.0]), lean), "{up:?}");
        // Straight downhill, in the vertical plane through the normal.
        let (s, c) = deg_to_rad(lean).psin_cos();
        assert!(close3(up, [-0.8 * s, c, 0.6 * s]), "{lean}: {up:?}");
        // A lean of the slope itself puts the up axis on the normal, from any yaw.
        for yaw in [0.0, 200.0, 271.7] {
            let o = Orientation::leaning(normal, 35.0, yaw);
            assert!(close3(o.turn([0.0, 1.0, 0.0]), normal), "{yaw}");
        }
    }
    // Past horizontal a lean is stopped at 90 degrees; a negative one is no lean.
    let o = Orientation::leaning(normal, 120.0, 200.0);
    let up = o.turn([0.0, 1.0, 0.0]);
    assert!(
        close(up[1], 0.0) && close(up[0], -0.8) && close(up[2], 0.6),
        "{up:?}"
    );
    assert_eq!(
        Orientation::leaning(normal, -30.0, 200.0),
        Orientation::yaw(200.0)
    );
    // No lean at all keeps the yaw to the bit, whatever the ground.
    assert_eq!(
        Orientation::leaning(normal, 0.0, -0.0),
        Orientation::yaw(-0.0)
    );
    assert_eq!(
        Orientation::leaning(normal, -0.0, 123.45),
        Orientation::yaw(123.45)
    );
    // Flat ground has no downhill to lean to: upright, the yaw kept.
    for flat in [[0.0, 1.0, 0.0], [-0.0, 2.5, 0.0], [0.0, 1e-9, 0.0]] {
        assert_eq!(
            Orientation::leaning(flat, 30.0, 77.0),
            Orientation::yaw(77.0)
        );
    }
    // The length of the normal does not matter, only its downhill.
    let o = Orientation::leaning(
        [normal[0] * 40.0, normal[1] * 40.0, normal[2] * 40.0],
        12.0,
        0.0,
    );
    let same = Orientation::leaning(plane_normal(35.0, [-0.8, 0.6]), 12.0, 0.0);
    assert!(close3(o.turn([0.0, 1.0, 0.0]), same.turn([0.0, 1.0, 0.0])));
}

#[test]
fn leaning_reads_back_as_angles_that_turn_the_same_way() {
    for (slope, downhill, lean, yaw) in [
        (20.0, [1.0, 0.0], 20.0, 0.0),
        (20.0, [1.0, 0.0], 20.0, 45.0),
        (20.0, [1.0, 0.0], 20.0, 90.0),
        (33.0, [0.6, 0.8], 12.5, 137.25),
        (80.0, [-1.0, 0.0], 80.0, 271.7),
        (45.0, [0.0, -1.0], 90.0, 10.0),
    ] {
        let o = Orientation::leaning(plane_normal(slope, downhill), lean, yaw);
        assert!(o.is_finite(), "{o:?}");
        assert!(o.pitch_deg >= -90.0 && o.pitch_deg <= 90.0, "{o:?}");
        assert!(o.roll_deg > -180.0 && o.roll_deg <= 180.0, "{o:?}");
        assert!(wrap_deg(o.yaw_deg) == o.yaw_deg, "{o:?}");
        assert!(
            o.pitch_deg.abs() <= lean + 1e-9 && o.roll_deg.abs() <= lean + 1e-9,
            "{o:?}"
        );
        let back = Orientation::of_quaternion(o.quaternion());
        for v in [[0.7, -1.3, 2.9], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]] {
            assert!(close3(o.turn(v), back.turn(v)), "{o:?} -> {back:?}");
        }
        // The yaw is a turn about the copy's own up: relative to the leaning copy without a
        // yaw there is a yaw only.
        let bare = Orientation::leaning(plane_normal(slope, downhill), lean, 0.0);
        let relative = o.relative_to(bare);
        assert!(
            close(relative.pitch_deg, 0.0) && close(relative.roll_deg, 0.0),
            "{relative:?}"
        );
        assert!(close(relative.yaw_deg, wrap_deg(yaw)), "{relative:?} {yaw}");
        // The same inputs give the same angles, to the bit.
        assert_eq!(
            Orientation::leaning(plane_normal(slope, downhill), lean, yaw),
            o
        );
    }
}

#[test]
fn leaning_on_hostile_numbers_is_upright_and_never_panics() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for normal in [[bad, 1.0, 0.0], [0.0, bad, 0.0], [bad, bad, bad]] {
            let o = Orientation::leaning(normal, 30.0, 15.0);
            assert_eq!(o, Orientation::yaw(15.0), "{normal:?}");
            assert!(Orientation::leaning(normal, bad, 15.0).is_upright());
        }
        assert_eq!(
            Orientation::leaning([0.0, 1.0, 0.0], bad, 15.0),
            Orientation::yaw(15.0)
        );
        // A yaw that is not a number gives angles that are not numbers: nothing panics.
        let o = Orientation::leaning([0.3, 0.9, 0.0], 20.0, bad);
        assert!(!o.is_finite());
    }
    // A zero or a downward normal has no downhill that means anything: upright.
    assert_eq!(
        Orientation::leaning([0.0, 0.0, 0.0], 30.0, 1.0),
        Orientation::yaw(1.0)
    );
    assert_eq!(
        Orientation::leaning([0.0, -1.0, 0.0], 30.0, 1.0),
        Orientation::yaw(1.0)
    );
    // Subnormal downhill components still lean the right way (no division by zero).
    let tiny = Orientation::leaning([f64::from_bits(1), 1.0, 0.0], 30.0, 1.0);
    let up = tiny.turn([0.0, 1.0, 0.0]);
    assert!(up.iter().all(|v| v.is_finite()) && close(angle_between(up, [0.0, 1.0, 0.0]), 30.0));
    assert!(close3(up, plane_normal(30.0, [1.0, 0.0])), "{up:?}");
}

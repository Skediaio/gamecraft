//! The grip of a band: what the track of a tracked vehicle gives the ground at each of its
//! road wheels (`docs/design/vehicle-dynamics.md`, *Tracks*).
//!
//! A band is not a tyre. A pneumatic tyre's sideways force builds over a relaxation length
//! of decimetres, the carcass winding up, which is right for a car and wrong for a track:
//! two bands four metres long would then yield more than a degree under half the turning
//! moment they resist, where an excavator swinging its arm does not visibly pivot at all. A
//! band meets the ground with grousers or rubber pads over its whole length, and what it
//! gives follows the terramechanics: the shear under it rises with the displacement along a
//! curve of Janosi and Hanamoto, `tau = tau_max (1 - e^(-j / K))`, until the soil or the
//! ground shears at full friction (Wong, *Theory of Ground Vehicles*, 2008, chapters 1, 2
//! and 6; Bekker). So a band's law is its own, and simpler:
//!
//! - **Coulomb friction on the load.** The most a station gives in any direction is
//!   `peak_friction` times its load, scaled by the surface and the rain as a tyre's is.
//! - **A shear displacement.** Each station keeps how far its band has slid over the
//!   ground since it last rolled onto fresh ground, in both directions, in metres. In
//!   adhesion the force is the friction times [`BandGrip::share`] of that displacement,
//!   along against it: the band is a spring of shear that gives its whole grip at
//!   [`ADHESION_SHEAR`] shear displacements (95 percent of the curve there). The
//!   displacement is wound by the sliding velocity and renews as the band rolls, over
//!   `relaxation_length_m`: rolling at a steady slip `kappa` a station stores `kappa` times
//!   that length, which is Wong's thrust-slip law of a band, `mu N J(kappa L / K_soil)`
//!   with the soil's shear deformation parameter `K_soil = shear_m L / relaxation_length_m`.
//! - **Sliding.** Past the adhesion the band slides: its force is the whole friction
//!   against the way the station slides, blended smoothly between one adhesion
//!   displacement and twice it, so a band that is sliding turns its force about at once
//!   when the slide reverses, where a spring would first have to unwind.
//! - **Combined slip.** The two directions share one displacement, so a station that is
//!   driven hard has no grip left sideways: that is why a tracked vehicle turns more
//!   easily once it moves.
//!
//! At a standstill the stored displacement is a spring of millimetres on firm ground, which
//! is what holds a parked vehicle on a slope and an undercarriage under a swing.

use crate::vehicle_dynamics::{
    ContactSlip, SLIP_VELOCITY_STILL_MPS, TyreForce, adhesion_weight, shear_share,
};

/// How many shear displacements a station may deflect while it adheres: the shear curve
/// gives 95 percent of its grip there. From twice it the band slides.
pub const ADHESION_SHEAR: f64 = 20.0;

/// How much harder a band's shear is damped by the way it slides than a tyre's slip is
/// ([`crate::vehicle_dynamics::GripModel::slip_damping`]): in adhesion a station gives a
/// viscous share of its force with the sliding velocity, twenty times a tyre's, never over
/// its friction. A belt over its road wheels and grousers in the ground lose more to a
/// sliding velocity than a rolling carcass winds off, and with it the shear settles in a
/// few ticks where a tyre's rings for a quarter of a second. Twenty is measured, not
/// derived: with it a braked tracked vehicle walks down a 20 degree slope at 7 mm/s where
/// the same box on tyres walks four times faster (`tests/it/tracks.rs`), and the pivot of
/// two counter-driven bands comes on smoothly.
pub const BAND_SLIP_DAMPING_SHARE: f64 = 20.0;

/// A band's grip, resolved ([`crate::vehicle_dynamics::VehicleModel::resolve`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandGrip {
    /// Its peak friction on the ground as a share of its load, on a surface that leaves it
    /// all of it.
    pub peak_friction: f64,
    /// How far it slides over the ground before its grip is whole, metres: the shear
    /// displacement `K` of the terramechanics, taken at 95 percent of the curve.
    pub shear_m: f64,
    /// How far it rolls before its shear follows a new slip, metres.
    pub relaxation_length_m: f64,
}

impl BandGrip {
    /// The same band on a surface that leaves it `share` of its grip (1: as it is): only
    /// its friction scales, so the displacement it builds over is the same. A share that is
    /// not a positive number is taken as 1.
    pub fn on_surface(self, share: f64) -> BandGrip {
        let share = if share.is_finite() && share > 0.0 {
            share
        } else {
            1.0
        };
        BandGrip {
            peak_friction: self.peak_friction * share,
            ..self
        }
    }

    /// The share of its grip a band gives at a shear displacement of `j_m` metres while it
    /// adheres: Janosi and Hanamoto's curve over `j_m / shear_m`, whole at
    /// [`ADHESION_SHEAR`] displacements and never over.
    pub fn share(&self, j_m: f64) -> f64 {
        if !(self.shear_m.is_finite() && self.shear_m > 0.0) {
            return 0.0;
        }
        let whole = shear_share(ADHESION_SHEAR);
        if !(whole.is_finite() && whole > 0.0) {
            return 0.0;
        }
        (shear_share(j_m / self.shear_m) / whole).clamp(0.0, 1.0)
    }

    /// How stiffly the band's shear springs back at no displacement, newtons per metre of
    /// it, under a load of `load_n`: the curve's slope at the origin.
    pub fn stiffness_n_per_m(&self, load_n: f64) -> f64 {
        // `shear_share(x) = 1 - (1 - e^-x) / x`, whose slope at 0 is one half.
        self.peak_friction * load_n * 0.5 / shear_share(ADHESION_SHEAR) / self.shear_m
    }

    /// The shear displacement a station may store while it adheres, metres: twice the
    /// adhesion's, where the slide is whole.
    pub fn store_m(&self) -> f64 {
        2.0 * ADHESION_SHEAR * self.shear_m
    }

    /// What a station of the band gives at a load of `load_n` newtons on a sprocket of
    /// `arm_m` metres radius, with the shear it has stored (`[along, across]`, in metres),
    /// as its contact moves like `slip`: the band's speed over the ground is the sprocket's
    /// turn times `arm_m`.
    ///
    /// How the contact slides over the ground is the band's lower run's velocity in the
    /// band's frame: along the band `forward - rim`, across it `side` (to the vehicle's
    /// right along the axle). In adhesion the force is the friction times the share of the
    /// stored displacement, against it, damped by the sliding velocity as a tyre's is; in a
    /// slide the whole friction against the slide. The readings follow the tyre's: the slip
    /// ratio and tangent of the moment, `asked` the share of the friction the force is,
    /// `kept` 1 while the station adheres and 0 once it slides.
    pub fn force(
        &self,
        load_n: f64,
        arm_m: f64,
        stored_m: [f64; 2],
        slip: &ContactSlip,
    ) -> TyreForce {
        if !(load_n.is_finite() && load_n > 0.0)
            || !(self.peak_friction.is_finite() && self.peak_friction > 0.0)
            || !(self.relaxation_length_m.is_finite() && self.relaxation_length_m > 0.0)
            || !stored_m.iter().all(|j| j.is_finite())
            || ![
                slip.forward_mps,
                slip.side_mps,
                slip.rim_mps,
                slip.speed_mps,
            ]
            .into_iter()
            .all(f64::is_finite)
        {
            return TyreForce::NOTHING;
        }
        let friction = (self.peak_friction * load_n).max(0.0);
        // The stored shear and the slide, each as a vector: along the band and across it
        // along the axle.
        let [j_along, j_across] = stored_m;
        let j_long = (j_along * j_along + j_across * j_across).sqrt();
        let [slide_along, slide_across] = [slip.forward_mps - slip.rim_mps, slip.side_mps];
        let slide_long = (slide_along * slide_along + slide_across * slide_across).sqrt();
        // Adhesion: a spring of shear along the stored displacement, against it, damped by
        // the slide. A station that has stored nothing springs nothing.
        let adhesion_m = ADHESION_SHEAR * self.shear_m;
        let adheres = if self.shear_m.is_finite() && self.shear_m > 0.0 {
            adhesion_weight(j_long, adhesion_m)
        } else {
            0.0
        };
        let damping = BAND_SLIP_DAMPING_SHARE
            * crate::vehicle_dynamics::GripModel::slip_damping(slip.speed_mps);
        let wound = |j_m: f64, slide_mps: f64| -> f64 {
            let spring = if j_long > 0.0 {
                -friction * self.share(j_long) * j_m / j_long
            } else {
                0.0
            };
            spring - damping * slide_mps
        };
        // The slide: the whole friction against the way the station slides; a station that
        // stands, against the way it is deflected; nothing where neither.
        let sliding = |j_m: f64, slide_mps: f64| -> f64 {
            if slide_long > SLIP_VELOCITY_STILL_MPS {
                -friction * slide_mps / slide_long
            } else if j_long > 0.0 {
                -friction * j_m / j_long
            } else {
                0.0
            }
        };
        // The adhesion's force, never over the friction: a station that slides hard while
        // its shear is still short gives its whole grip, as one that slides does. The two
        // are weighed together, so the force is never over the friction either.
        let mut wound_force = [wound(j_along, slide_along), wound(j_across, slide_across)];
        let wound_long = (wound_force[0] * wound_force[0] + wound_force[1] * wound_force[1]).sqrt();
        let clamped = wound_long > friction;
        if clamped {
            let over = friction / wound_long;
            wound_force[0] *= over;
            wound_force[1] *= over;
        }
        let along = adheres * wound_force[0] + (1.0 - adheres) * sliding(j_along, slide_along);
        let across_axle =
            adheres * wound_force[1] + (1.0 - adheres) * sliding(j_across, slide_across);
        let asked = if friction > 0.0 {
            ((along * along + across_axle * across_axle).sqrt() / friction).min(1.0)
        } else {
            0.0
        };
        // The readings of the moment, as a tyre's: the slip ratio is the rim's speed less
        // the contact's over a metre a second at least.
        let floor = slip.speed_mps.max(1.0);
        TyreForce {
            longitudinal_n: along,
            // The tyre's lateral force is positive to the vehicle's left, the axle's opposite.
            lateral_n: -across_axle,
            slip_ratio: (slip.rim_mps - slip.forward_mps) / floor,
            slip_tangent: -slip.side_mps / floor,
            adhesion_longitudinal: adheres,
            adhesion_lateral: adheres,
            asked,
            kept: adheres,
            // The stored shear is wound no further than where the slide is whole.
            store_limit_longitudinal: self.store_m() / self.relaxation_length_m,
            store_limit_lateral: self.store_m() / self.relaxation_length_m,
            // What the lengthways force grows by for each radian per second of the sprocket:
            // the slip damping, in adhesion, and nothing where the friction caps the force.
            spin_damping: if clamped {
                0.0
            } else {
                adheres * damping * arm_m
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    fn band() -> BandGrip {
        BandGrip {
            peak_friction: 0.8,
            shear_m: 0.002,
            relaxation_length_m: 0.3,
        }
    }

    /// A contact that stands still, its band still.
    fn still() -> ContactSlip {
        ContactSlip {
            forward_mps: 0.0,
            side_mps: 0.0,
            rim_mps: 0.0,
            speed_mps: 0.0,
        }
    }

    #[test]
    fn the_share_is_the_shear_curve_whole_at_the_adhesion() {
        // Janosi and Hanamoto's curve over the displacement, so that it is 1 at 20 shear
        // displacements and 0.368 / 0.95 = 0.387 at one; never over 1.
        let grip = band();
        assert!((grip.share(0.0)).abs() < 1.0e-12);
        let at_one = 1.0 - (1.0 - (-1.0f64).pexp()) / 1.0;
        let whole = 1.0 - (1.0 - (-ADHESION_SHEAR).pexp()) / ADHESION_SHEAR;
        assert!((grip.share(0.002) - at_one / whole).abs() < 1.0e-12);
        assert!((grip.share(0.04) - 1.0).abs() < 1.0e-12);
        assert_eq!(grip.share(0.08), 1.0);
        assert_eq!(grip.share(-0.01), 0.0);
        // Half the grip at 1.5 shear displacements: the curve's 0.475.
        let half = 1.5 * 0.002;
        let curve = 1.0 - (1.0 - (-1.5f64).pexp()) / 1.5;
        assert!((grip.share(half) - curve / whole).abs() < 1.0e-12);
        assert!(
            (grip.share(half) - 0.5).abs() < 0.01,
            "{}",
            grip.share(half)
        );
    }

    #[test]
    fn a_station_that_stands_gives_nothing_and_one_deflected_springs_back() {
        // Nothing stored, nothing sliding: nothing. A shear of a millimetre stored along the
        // band pushes back along it with the curve's share of the friction, 29.4 kN x 0.8
        // x 0.288; across, to the vehicle's left for a deflection to its right.
        let grip = band();
        let load = 29_430.0;
        let nothing = grip.force(load, 0.3, [0.0; 2], &still());
        assert!(nothing.longitudinal_n.abs() < 1.0e-9, "{nothing:?}");
        assert!(nothing.lateral_n.abs() < 1.0e-9, "{nothing:?}");
        assert_eq!(nothing.asked, 0.0);
        // It adheres, and damps its sprocket's turn as a tyre damps its wheel's.
        assert_eq!(nothing.kept, 1.0);
        assert!(
            (nothing.spin_damping
                - BAND_SLIP_DAMPING_SHARE
                    * crate::vehicle_dynamics::GripModel::slip_damping(0.0)
                    * 0.3)
                .abs()
                < 1.0e-9
        );
        let along = grip.force(load, 0.3, [0.001, 0.0], &still());
        let expected = -load * 0.8 * grip.share(0.001);
        assert!(
            (along.longitudinal_n - expected).abs() < 1.0e-9,
            "{along:?}"
        );
        assert!(along.lateral_n.abs() < 1.0e-9);
        assert_eq!(along.kept, 1.0);
        assert!((along.asked - grip.share(0.001)).abs() < 1.0e-12);
        let across = grip.force(load, 0.3, [0.0, 0.001], &still());
        assert!(
            (across.lateral_n - expected.abs()).abs() < 1.0e-9,
            "{across:?}"
        );
        assert!(across.longitudinal_n.abs() < 1.0e-9);
    }

    #[test]
    fn a_station_that_slides_gives_its_whole_friction_against_the_slide() {
        // Past twice the adhesion displacement the force is Coulomb's: 23.5 kN against the
        // way the station slides, whatever it has stored, and in both directions at once as
        // the slide shares them. `kept` reads 0.
        let grip = band();
        let load = 29_430.0;
        let friction = 0.8 * load;
        let stored = [0.08, 0.0];
        let slide = ContactSlip {
            forward_mps: -1.0,
            side_mps: 0.0,
            rim_mps: 0.0,
            speed_mps: 1.0,
        };
        let gave = grip.force(load, 0.3, stored, &slide);
        assert!((gave.longitudinal_n - friction).abs() < 1.0e-6, "{gave:?}");
        assert!(gave.lateral_n.abs() < 1.0e-6);
        assert_eq!(gave.kept, 0.0);
        assert_eq!(gave.adhesion_longitudinal, 0.0);
        assert!((gave.asked - 1.0).abs() < 1.0e-12);
        // Sliding the other way, the force turns about at once: the spring does not first
        // unwind.
        let back = ContactSlip {
            forward_mps: 1.0,
            ..slide
        };
        let gave = grip.force(load, 0.3, stored, &back);
        assert!((gave.longitudinal_n + friction).abs() < 1.0e-6, "{gave:?}");
        // A slide at 3 along to 4 across: the friction shares as the slide does.
        let diagonal = ContactSlip {
            forward_mps: 3.0,
            side_mps: 4.0,
            rim_mps: 0.0,
            speed_mps: 5.0,
        };
        let gave = grip.force(load, 0.3, stored, &diagonal);
        assert!(
            (gave.longitudinal_n + 0.6 * friction).abs() < 1.0e-6,
            "{gave:?}"
        );
        // To the vehicle's right across, so the force is to its left: positive.
        assert!((gave.lateral_n - 0.8 * friction).abs() < 1.0e-6, "{gave:?}");
        // A station that slides nowhere takes the way it is deflected.
        let gave = grip.force(load, 0.3, [0.0, 0.04], &still());
        assert!((gave.lateral_n - friction).abs() < 1.0e-6, "{gave:?}");
    }

    #[test]
    fn between_adhesion_and_slide_the_two_are_blended() {
        // At one and a half adhesion displacements the two weigh half each: the adhesion's
        // half, which its damping takes to the whole friction here (the slide is fast for
        // so light a load and the shear still short), and the slide's half against the
        // slide: the friction, whole.
        let grip = band();
        let load = 1000.0;
        let friction = 800.0;
        let stored = [-1.5 * ADHESION_SHEAR * grip.shear_m, 0.0];
        let slide = ContactSlip {
            forward_mps: -0.5,
            side_mps: 0.0,
            rim_mps: 0.0,
            speed_mps: 0.5,
        };
        let gave = grip.force(load, 0.3, stored, &slide);
        assert!((gave.longitudinal_n - friction).abs() < 1.0e-9, "{gave:?}");
        assert!((gave.kept - 0.5).abs() < 1.0e-12);
    }

    #[test]
    fn a_driven_station_pushes_forward_and_one_under_the_brakes_holds() {
        // The sprocket turns faster than the ground moves: the band's lower run slides back
        // and its shear, wound backwards, pushes the vehicle forward; under the brakes, with
        // the vehicle still moving, the other way.
        let grip = band();
        let rolling = ContactSlip {
            forward_mps: 5.0,
            side_mps: 0.0,
            rim_mps: 5.0,
            speed_mps: 5.0,
        };
        let gave = grip.force(29_430.0, 0.3, [-0.003, 0.0], &rolling);
        assert!(gave.longitudinal_n > 10_000.0, "{gave:?}");
        let braked = ContactSlip {
            rim_mps: 0.0,
            ..rolling
        };
        let gave = grip.force(29_430.0, 0.3, [0.003, 0.0], &braked);
        assert!(gave.longitudinal_n < -10_000.0, "{gave:?}");
        assert!((gave.slip_ratio + 1.0).abs() < 1.0e-12);
    }

    #[test]
    fn the_adhesion_gives_its_damping_up_to_its_friction_and_no_more() {
        // A station of the test vehicle's load, 29.4 kN, friction 23.5 kN, that slides along
        // its band with nothing wound: slowly, a tenth of a metre a second, the damping
        // asks 20 x 10 kN / 1.1^2 x 0.1, 16.5 kN, under the friction, and gives that; at
        // two tenths it asks 27.8 kN, and gives the friction; at 5 metres a second, the
        // friction still. On a surface with half the grip, half.
        let grip = band();
        let load = 29_430.0;
        let friction = 0.8 * load;
        let sliding = |forward_mps: f64| ContactSlip {
            forward_mps,
            side_mps: 0.0,
            rim_mps: 0.0,
            speed_mps: forward_mps.abs(),
        };
        let slow = grip.force(load, 0.3, [0.0; 2], &sliding(0.1));
        let viscous = BAND_SLIP_DAMPING_SHARE * 10_000.0 / (1.1f64 * 1.1) * 0.1;
        assert!((slow.longitudinal_n + viscous).abs() < 1.0e-6, "{slow:?}");
        assert_eq!(slow.kept, 1.0);
        // The spin's damping: the force per metre a second, over the sprocket's arm.
        assert!(
            (slow.spin_damping - viscous / 0.1 * 0.3).abs() < 1.0e-6,
            "{slow:?}"
        );
        for speed in [0.2, 5.0] {
            let gave = grip.force(load, 0.3, [0.0; 2], &sliding(speed));
            assert!((gave.longitudinal_n + friction).abs() < 1.0e-6, "{gave:?}");
            assert_eq!(gave.spin_damping, 0.0, "{gave:?}");
            assert!((gave.asked - 1.0).abs() < 1.0e-12);
        }
        let half = grip
            .on_surface(0.5)
            .force(load, 0.3, [0.0; 2], &sliding(5.0));
        assert!(
            (half.longitudinal_n + friction / 2.0).abs() < 1.0e-6,
            "{half:?}"
        );
    }

    #[test]
    fn the_surface_scales_the_friction_and_nothing_else() {
        let grip = band().on_surface(0.5);
        assert!((grip.peak_friction - 0.4).abs() < 1.0e-12);
        assert_eq!(grip.shear_m, band().shear_m);
        let load = 1000.0;
        let full = band().force(load, 0.3, [0.003, 0.0], &still());
        let half = grip.force(load, 0.3, [0.003, 0.0], &still());
        assert!((full.longitudinal_n - 2.0 * half.longitudinal_n).abs() < 1.0e-9);
        assert_eq!(grip.on_surface(f64::NAN).peak_friction, 0.4);
    }

    #[test]
    fn the_stiffness_is_the_curve_s_slope_and_the_store_twice_the_adhesion() {
        let grip = band();
        // 0.8 x 1000 x 0.5 / 0.95 / 0.002.
        let expected = 0.8 * 1000.0 * 0.5 / shear_share(ADHESION_SHEAR) / 0.002;
        assert!((grip.stiffness_n_per_m(1000.0) - expected).abs() < 1.0e-6);
        assert_eq!(grip.store_m(), 0.08);
        // The slope of the force at no displacement is the stiffness, to a part in a
        // thousand (a finite difference).
        let tiny = 1.0e-7;
        let at = grip
            .force(1000.0, 0.3, [tiny, 0.0], &still())
            .longitudinal_n;
        assert!((at / tiny + expected).abs() < 1.0e-3 * expected, "{at}");
    }

    #[test]
    fn wong_s_thrust_law_follows_from_a_steady_slip() {
        // Rolling at a steady slip `kappa` a station stores `kappa` times the relaxation
        // length (the wound and the renewed shear balance), so its thrust is the friction
        // times the share of it: the same as `mu N J(kappa L / K_soil)` for
        // `K_soil = shear_m x L / relaxation_length_m`, Wong's law of a band of length L.
        let grip = band();
        let length_m = 4.2;
        let k_soil = grip.shear_m * length_m / grip.relaxation_length_m;
        for kappa in [0.005, 0.02, 0.1] {
            let stored = kappa * grip.relaxation_length_m;
            let by_store = grip.share(stored);
            let wong = shear_share(kappa * length_m / k_soil) / shear_share(ADHESION_SHEAR);
            assert!(
                (by_store - wong).abs() < 1.0e-12,
                "{kappa}: {by_store} {wong}"
            );
        }
        // Half the thrust at one percent of slip, 95 percent at thirteen.
        let half = shear_share(1.5) / shear_share(ADHESION_SHEAR);
        assert!(
            (grip.share(0.01 * grip.relaxation_length_m) - half).abs() < 1.0e-12,
            "{half}"
        );
        assert!(grip.share(0.133 * grip.relaxation_length_m) > 0.99);
        assert!(grip.share(0.012 * grip.relaxation_length_m) < 0.6);
    }

    #[test]
    fn what_is_not_finite_gives_nothing() {
        let grip = band();
        assert_eq!(
            grip.force(f64::NAN, 0.3, [0.0; 2], &still()),
            TyreForce::NOTHING
        );
        assert_eq!(grip.force(0.0, 0.3, [0.0; 2], &still()), TyreForce::NOTHING);
        assert_eq!(
            grip.force(100.0, 0.3, [f64::NAN, 0.0], &still()),
            TyreForce::NOTHING
        );
        let wild = ContactSlip {
            forward_mps: f64::INFINITY,
            ..still()
        };
        assert_eq!(grip.force(100.0, 0.3, [0.0; 2], &wild), TyreForce::NOTHING);
        let none = BandGrip {
            peak_friction: 0.8,
            shear_m: 0.0,
            relaxation_length_m: 0.3,
        };
        // A band that builds no shear is the curve's limit: it slides, Coulomb's law.
        assert_eq!(none.share(1.0), 0.0);
        let slides = none.force(100.0, 0.3, [1.0, 0.0], &still());
        assert_eq!(slides.kept, 0.0);
        assert!((slides.longitudinal_n + 80.0).abs() < 1.0e-9, "{slides:?}");
    }
}

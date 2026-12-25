//! What a machine's own body feels of all that hangs from it when it is pushed for a moment
//! (`docs/design/vehicle-dynamics.md`, *What a push moves*).
//!
//! It is the articulated-body inertia of a tree of rigid bodies (R. Featherstone, *Rigid Body
//! Dynamics Algorithms*, 2008, chapter 7): from the leaves to the root each body's inertia is
//! gathered as the joint above it lets it be felt. Its cost grows with the number of bodies,
//! not with a power of it.
//!
//! Everything is on the world axes about one point near the machine, in plain numbers: this
//! module knows no entity, no library and no tick.

use gamecraft_math::DVec3;
use gamecraft_math::glam::DMat3;

/// The least inertia, kilograms square metres (kilograms along a slide), a joint must feel for
/// it to be let give way: under it there is nothing to divide by.
const LEAST_INERTIA: f64 = 1.0e-12;

/// One way a joint leaves a body to go against its holder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Freedom {
    /// The axis it turns about or slides along, a unit vector on the world axes.
    pub axis: DVec3,
    /// A point of the axis, in the world.
    pub point: DVec3,
    /// Whether it turns (`true`) or slides.
    pub rotary: bool,
}

/// A body of the machine.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// The body it hangs from: its place in the list, before this one's. `None` for the
    /// machine's own body, the first.
    pub holder: Option<usize>,
    /// Its mass, kilograms, with all it carries.
    pub mass: f64,
    /// Its centre of mass, in the world.
    pub centre: DVec3,
    /// Its inertia about its centre of mass, on the world axes.
    pub inertia: DMat3,
    /// How it may move against its holder.
    pub freedoms: Vec<Freedom>,
}

/// A turning and a moving at the common point.
#[derive(Clone, Copy)]
struct Motion {
    turn: DVec3,
    slide: DVec3,
}

/// A moment about the common point and a force.
#[derive(Clone, Copy)]
struct Wrench {
    moment: DVec3,
    force: DVec3,
}

impl Motion {
    fn along(freedom: &Freedom, origin: DVec3) -> Motion {
        if freedom.rotary {
            Motion {
                turn: freedom.axis,
                slide: (freedom.point - origin).cross(freedom.axis),
            }
        } else {
            Motion {
                turn: DVec3::ZERO,
                slide: freedom.axis,
            }
        }
    }

    fn against(self, wrench: Wrench) -> f64 {
        self.turn.dot(wrench.moment) + self.slide.dot(wrench.force)
    }
}

/// The inertia of a piece of the machine about the common point, symmetric: the moment and
/// the force that a motion takes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Inertia {
    turn: DMat3,
    /// The moment a slide takes; its transpose is the force a turn takes.
    both: DMat3,
    slide: DMat3,
}

/// The matrix of `a × `.
fn crossed(a: DVec3) -> DMat3 {
    DMat3::from_cols(a.cross(DVec3::X), a.cross(DVec3::Y), a.cross(DVec3::Z))
}

/// The matrix `a bᵀ`.
fn outer(a: DVec3, b: DVec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}

/// The inverse of a matrix, or `None` for one that has none.
fn inverse(matrix: DMat3) -> Option<DMat3> {
    let inverse = matrix.inverse();
    (matrix.determinant() > 0.0 && inverse.is_finite()).then_some(inverse)
}

impl Inertia {
    fn of(link: &Link, origin: DVec3) -> Inertia {
        let arm = crossed(link.centre - origin);
        Inertia {
            turn: link.inertia - arm * arm * link.mass,
            both: arm * link.mass,
            slide: DMat3::IDENTITY * link.mass,
        }
    }

    fn plus(self, other: Inertia) -> Inertia {
        Inertia {
            turn: self.turn + other.turn,
            both: self.both + other.both,
            slide: self.slide + other.slide,
        }
    }

    fn takes(&self, motion: Motion) -> Wrench {
        Wrench {
            moment: self.turn * motion.turn + self.both * motion.slide,
            force: self.both.transpose() * motion.turn + self.slide * motion.slide,
        }
    }

    /// What is left of it once a free joint that takes `wrench` for its motion, `inertia` in
    /// all, gives way.
    fn yielding(self, wrench: Wrench, inertia: f64) -> Inertia {
        let share = 1.0 / inertia;
        Inertia {
            turn: self.turn - outer(wrench.moment, wrench.moment) * share,
            both: self.both - outer(wrench.moment, wrench.force) * share,
            slide: self.slide - outer(wrench.force, wrench.force) * share,
        }
    }

    /// How a free body of this inertia answers a push; `None` where it has none to answer
    /// with.
    fn answer(&self) -> Option<Answer> {
        let Inertia { turn, both, slide } = *self;
        let light = inverse(slide)?;
        let across = both * light;
        let turn_of_torque = inverse(turn - across * both.transpose())?;
        let turn_of_force = -(turn_of_torque * across);
        let slide_of_force = light - across.transpose() * turn_of_force;
        (turn_of_force.is_finite() && slide_of_force.is_finite()).then_some(Answer {
            turn_of_torque,
            turn_of_force,
            slide_of_force,
        })
    }
}

/// What a machine's own body feels of itself and of all that hangs from it when it is pushed
/// for a moment: its articulated inertia, about a point of the world. A body that a joint
/// leaves a way to go is felt only in the ways the joint holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Felt {
    about: DVec3,
    inertia: Inertia,
    /// How the body answers a push.
    pub answer: Answer,
}

/// How a machine's own body answers a push: the inverse of [`Felt`], about the same point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    /// The angular acceleration a torque gives.
    pub turn_of_torque: DMat3,
    /// The angular acceleration a force through the point gives; its transpose is the
    /// acceleration of the point that a torque gives.
    pub turn_of_force: DMat3,
    /// The acceleration of the point that a force through it gives.
    pub slide_of_force: DMat3,
}

/// What the first of `links`, the machine's own body, feels of the machine about `about`,
/// with every freedom giving way, driven or not: a drive gives no more than its limit, and
/// only as it is told. Every link comes after its holder; one that does not is left out.
/// `None` without links, or where the numbers do not work out.
pub fn felt(links: &[Link], about: DVec3) -> Option<Felt> {
    let mut at: Vec<Inertia> = links.iter().map(|link| Inertia::of(link, about)).collect();
    for (index, link) in links.iter().enumerate().skip(1).rev() {
        let (before, rest) = at.split_at_mut(index);
        let (Some(holder), Some(here)) = (link.holder, rest.first()) else {
            continue;
        };
        let left = link.freedoms.iter().rev().fold(*here, |here, freedom| {
            let motion = Motion::along(freedom, about);
            let takes = here.takes(motion);
            let inertia = motion.against(takes);
            if inertia > LEAST_INERTIA && inertia.is_finite() {
                here.yielding(takes, inertia)
            } else {
                here
            }
        });
        if let Some(holder) = before.get_mut(holder) {
            *holder = holder.plus(left);
        }
    }
    let inertia = *at.first()?;
    Some(Felt {
        about,
        inertia,
        answer: inertia.answer()?,
    })
}

impl Felt {
    /// The mass matrix about the point, its slide first and its turn after.
    pub fn weighs(&self) -> [[f64; 6]; 6] {
        let Inertia { turn, both, slide } = self.inertia;
        let [slide, both, turn] = [slide, both, turn].map(|part| part.to_cols_array_2d());
        let mut weighs = [[0.0; 6]; 6];
        for (i, row) in weighs.iter_mut().enumerate() {
            for (j, slot) in row.iter_mut().enumerate() {
                // `both` is the moment (its row) a slide (its column) takes.
                let (part, column, line) = match (i, j) {
                    (0..3, 0..3) => (&slide, j, i),
                    (0..3, _) => (&both, i, j - 3),
                    (_, 0..3) => (&both, j, i - 3),
                    _ => (&turn, j - 3, i - 3),
                };
                *slot = part
                    .get(column)
                    .and_then(|column| column.get(line))
                    .copied()
                    .unwrap_or(0.0);
            }
        }
        weighs
    }

    /// The mass, kilograms, that a push at `at` along the unit vector `way` moves.
    pub fn mass_at(&self, at: DVec3, way: DVec3) -> Option<f64> {
        let arm = at - self.about;
        let moment = arm.cross(way);
        let answer = &self.answer;
        let turn = answer.turn_of_torque * moment + answer.turn_of_force * way;
        let slide = answer.turn_of_force.transpose() * moment + answer.slide_of_force * way;
        let given = way.dot(slide + turn.cross(arm));
        let mass = 1.0 / given;
        (given > 0.0 && mass.is_finite()).then_some(mass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1.0e-9 * b.abs().max(1.0), "{a} is not {b}");
    }

    /// A house of 6 t whose centre is `off` metres from the ring it turns on, on an
    /// undercarriage of 4 t whose centre is in the ring, each with 3 kg·m2 a kilogram about
    /// the upright: the undercarriage first.
    fn on_a_ring(off: f64, freedoms: Vec<Freedom>) -> [Link; 2] {
        let body = |holder, mass: f64, centre, freedoms| Link {
            holder,
            mass,
            centre,
            inertia: DMat3::from_diagonal(DVec3::new(mass, 3.0 * mass, mass)),
            freedoms,
        };
        let centre = DVec3::new(off, 2.0, 0.0);
        [
            body(None, 4000.0, DVec3::Y, Vec::new()),
            body(Some(0), 6000.0, centre, freedoms),
        ]
    }

    fn ring() -> Vec<Freedom> {
        vec![Freedom {
            axis: DVec3::Y,
            point: DVec3::Y,
            rotary: true,
        }]
    }

    #[test]
    fn what_stops_the_undercarriage_under_a_ring_is_its_own_inertia_not_the_pairs() {
        // 12 t·m2 and not the 30 of both.
        let free = felt(&on_a_ring(0.0, ring()), DVec3::Y).unwrap();
        close(free.answer.turn_of_torque.y_axis.y, 1.0 / 12_000.0);
        // Up and down, in line with both centres, both go.
        close(free.mass_at(DVec3::Y, DVec3::Y).unwrap(), 10_000.0);
        let locked = felt(&on_a_ring(0.0, Vec::new()), DVec3::Y).unwrap();
        close(locked.answer.turn_of_torque.y_axis.y, 1.0 / 30_000.0);
    }

    #[test]
    fn what_a_body_answers_is_what_its_inertia_takes() {
        let near = |got: DVec3, want: DVec3| {
            assert!((got - want).length() < 1.0e-9, "{got} is not {want}");
        };
        let about = DVec3::new(0.7, 1.3, -0.4);
        let felt = felt(&on_a_ring(1.5, ring()), about).unwrap();
        let (turn, slide) = (DVec3::new(0.2, -0.3, 0.1), DVec3::new(1.0, 0.5, -2.0));
        let Wrench { moment, force } = felt.inertia.takes(Motion { turn, slide });
        let answer = felt.answer;
        near(
            answer.turn_of_torque * moment + answer.turn_of_force * force,
            turn,
        );
        near(
            answer.turn_of_force.transpose() * moment + answer.slide_of_force * force,
            slide,
        );
    }

    #[test]
    fn the_mass_matrix_is_what_its_inertia_takes() {
        let felt = felt(&on_a_ring(1.5, ring()), DVec3::new(0.7, 1.3, -0.4)).unwrap();
        let (turn, slide) = (DVec3::new(0.2, -0.3, 0.1), DVec3::new(1.0, 0.5, -2.0));
        let Wrench { moment, force } = felt.inertia.takes(Motion { turn, slide });
        let motion = [slide.to_array(), turn.to_array()].concat();
        let taken = [force.to_array(), moment.to_array()].concat();
        for (row, want) in felt.weighs().iter().zip(taken) {
            close(row.iter().zip(&motion).map(|(a, b)| a * b).sum(), want);
        }
    }

    #[test]
    fn numbers_that_do_not_work_out_are_felt_as_nothing() {
        assert_eq!(felt(&[], DVec3::ZERO), None);
        let mut links = on_a_ring(0.0, ring());
        links[0].mass = 0.0;
        links[1].mass = 0.0;
        assert_eq!(felt(&links, DVec3::ZERO), None);
        links[0].mass = f64::NAN;
        assert_eq!(felt(&links, DVec3::ZERO), None);
    }
}

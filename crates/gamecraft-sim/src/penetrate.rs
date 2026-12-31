//! What a round does at a surface that is made of something
//! ([`gamecraft_world::Material`]): stop in it, go through it, or bounce off it. The rule of
//! `docs/design/ballistics.md`, in four multiplications and two comparisons per layer.
//!
//! - **Through a layer.** A round whose front is `A` (mm2, from the launcher's `diameter_mm`)
//!   meets a layer along a path of `s` metres, the chord the ray cuts through the solid
//!   ([`crate::ray::Cut`]), with the energy `E`. Its specific energy is `e = E * k / A`, with
//!   `k` its `penetrator` for a hard material and 1 for a soft one; the layer's cost is
//!   `R * s`, with `R` the material's `resistance_mpa` (a megapascal is a joule per cubic
//!   millimetre, so this is joules per square millimetre of front). `e < cost`: the round stops
//!   `e / R` metres in, and its flight ends with a `hit`. Else it comes out with
//!   `E' = E * (1 - cost / e)` and the same substep goes on from the exit with the length it
//!   had left: a `penetrate` event says where and how fast.
//! - **Ricochet.** A round that meets a surface at an angle below the material's
//!   `ricochet_deg` (taken between its path and the surface) does not go in. It keeps its speed
//!   along the surface and [`RICOCHET_RESTITUTION`] of its speed into it, turned by a seeded
//!   cone of [`RICOCHET_SCATTER_MRAD`], and its energy follows its speed: a `ricochet` event.
//!   The scatter never turns it back into the surface it just left: the half of the cone that
//!   would point into it is mirrored, so a round does not rattle on one spot. The surface of
//!   water skips a round that meets it under
//!   [`gamecraft_sim::ballistics::WATER_RICOCHET_DEG`] the same way, by [`skip`]: off at twice
//!   the angle it came in at, with its speed, turned by the same cone, and upset like any
//!   bounced round (`crate::combat`).
//! - **Deflection and upset.** A round that goes through a layer is turned by a seeded cone of
//!   `deflect_mrad_per_m * s` (at most [`MAX_DEFLECTION_MRAD`]). The first surface that turns it
//!   also takes its stability: from then on it flies with [`TUMBLED_BC_SHARE`] of its ballistic
//!   coefficient. How many surfaces have turned a round is its `turns`, which numbers its draws
//!   and is part of the state hash.
//! - **The rest.** A round without a `diameter_mm`, a surface that names no material or one the
//!   world does not have, and the ground (which has no far side): the round stops there, as
//!   every round did before materials. A character's body is not a material: a round stops in
//!   it ([`crate::combat`]), unless the character has hit zones, and then
//!   [`zones`](crate::zones) walks it through them (a plate is a layer like any other). A
//!   vehicle with hit zones is met the same way, zone by zone ([`crate::vehicle_damage`]):
//!   its chassis is left out of the solids, and each zone's armour has its own rule, a card
//!   in millimetres at a reference speed.
//!
//! Every draw comes from the world's seed, forked by a label, the round's shooter, its
//! shot number and its number of turns ([`Projectile::draws`]), so a replay gives the same
//! flight on every platform and nobody else's shot changes it. A round goes on from a surface
//! [`SURFACE_SKIN_M`] outside it, and meets at most [`MAX_SURFACES_PER_SUBSTEP`] surfaces in one
//! substep and [`MAX_SURFACES_PER_ROUND`] in its flight: the next stops it, so nothing can loop
//! and a round's casts are bounded whatever a pack makes its layers.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use gamecraft_math::{Portable, Rng, deg_to_rad};
use gamecraft_world::{EntityId, Material};

use crate::combat::{Cast, Field, FlightTests, Projectile, cone_offset, impact};
use crate::events::EventKind;
use crate::ray;
use crate::vehicle_damage::{self, ZoneHit};
use crate::wear::WornPlates;
use crate::zones::{self, Met, Wound};

/// Share of its ballistic coefficient a round keeps after the first surface that turned it: it
/// has lost its stability and tumbles, which multiplies its drag (a tuning value; the usual
/// guess for a tumbling service round is 0.3 to 0.5).
pub const TUMBLED_BC_SHARE: f64 = 0.4;
/// Share of its speed into a surface a ricocheting round keeps (a restitution of 0.1 to 0.3
/// is measured for steel; a stated number, the same for every material).
pub const RICOCHET_RESTITUTION: f64 = 0.2;
/// Radius of the cone a ricocheting round is turned by, milliradians: bounces are erratic.
pub const RICOCHET_SCATTER_MRAD: f64 = 30.0;
/// Most a layer turns a round that goes through it, milliradians (10 degrees), whatever its
/// `deflect_mrad_per_m` and the chord.
pub const MAX_DEFLECTION_MRAD: f64 = 175.0;
/// Most surfaces a round meets in one substep before the next stops it.
pub const MAX_SURFACES_PER_SUBSTEP: usize = 128;
/// Most surfaces a round meets in its whole flight before the next stops it
/// ([`Projectile::turns`]): with the bound per substep it caps the casts one round can cost,
/// whatever a pack makes its layers (a real round crosses a few dozen at most).
pub const MAX_SURFACES_PER_ROUND: u32 = 256;
/// How far outside a surface a round goes on after it came out of it or bounced off it, metres:
/// past the rounding of the exit point, so the solid it left is behind it.
pub const SURFACE_SKIN_M: f64 = 1e-6;
/// The label of the deflection's random stream (forked from the world seed).
pub const LABEL_DEFLECTION: u64 = 0x0DEF_1EC7_0DEF_1EC7;
/// The label of the ricochet's random stream (forked from the world seed).
pub const LABEL_RICOCHET: u64 = 0x21C0_CE77_21C0_CE77;
/// The label of the stream that says whether a round breaks up in a body and where its
/// fragments go (forked from the world seed, by [`Projectile::draws`];
/// [`crate::zones`]).
pub const LABEL_FRAGMENTATION: u64 = 0xF4A6_3E47_F4A6_3E47;
/// The label of the stream that says where the fragments a plate throws off its back face go
/// (forked from the world seed, by [`Projectile::draws`]; [`crate::zones`]).
pub const LABEL_SPALL: u64 = 0x5A41_11AB_5A41_11AB;

/// What a round does in a layer of a material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Passage {
    /// It stops this far into the layer, metres.
    Stops { depth_m: f64 },
    /// It comes out with this energy, joules.
    Exits { energy_out_j: f64 },
}

/// The front of a round of `diameter_mm` millimetres, square millimetres.
pub fn front_mm2(diameter_mm: f64) -> f64 {
    core::f64::consts::FRAC_PI_4 * diameter_mm * diameter_mm
}

/// What a round of front `front_mm2` with `energy_j`, whose `penetrator` it is, does in a
/// layer of `material` along a path of `chord_m` metres ([`Passage`]). Never a NaN: a round
/// without energy stops where it is, and a layer of no length costs nothing.
pub fn passage(
    material: &Material,
    penetrator: f64,
    front_mm2: f64,
    energy_j: f64,
    chord_m: f64,
) -> Passage {
    let k = if material.hard { penetrator } else { 1.0 };
    let e = energy_j * k / front_mm2;
    let cost = material.resistance_mpa * chord_m;
    // (A NaN compares as false to everything: a round whose numbers are not finite stops.)
    if !e.is_finite() || e < cost {
        let depth_m = if e.is_finite() && material.resistance_mpa > 0.0 {
            (e / material.resistance_mpa).clamp(0.0, chord_m.max(0.0))
        } else {
            0.0
        };
        return Passage::Stops { depth_m };
    }
    let keep = if cost > 0.0 { 1.0 - cost / e } else { 1.0 };
    Passage::Exits {
        energy_out_j: (energy_j * keep.clamp(0.0, 1.0)).max(0.0),
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Whether a round along `dir` that meets a surface whose outward normal is `normal` does so
/// at a grazing angle: the angle between its path and the surface is below `ricochet_deg`.
pub fn grazes(dir: [f64; 3], normal: [f64; 3], ricochet_deg: f64) -> bool {
    ricochet_deg > 0.0 && dot(dir, normal).abs() < deg_to_rad(ricochet_deg).psin()
}

/// A round along `dir` bouncing off the surface with outward unit `normal`: the direction it
/// flies on in (a unit vector), and the share of its speed it keeps ([`RICOCHET_RESTITUTION`]
/// of the part into the surface; the part along it whole). A share of 0, with `dir` back,
/// when the bounced direction cannot be measured.
pub fn bounce(dir: [f64; 3], normal: [f64; 3]) -> ([f64; 3], f64) {
    let vn = dot(dir, normal);
    let along = -vn * (1.0 + RICOCHET_RESTITUTION);
    let out = [
        dir[0] + normal[0] * along,
        dir[1] + normal[1] * along,
        dir[2] + normal[2] * along,
    ];
    let share = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    match ray::normalize(out) {
        Some(unit) if share.is_finite() => (unit, share.clamp(0.0, 1.0)),
        _ => (dir, 0.0),
    }
}

/// A round along the unit `dir` that skips off the surface of water, whose outward normal is
/// the unit `normal`: the way it flies on in (a unit vector) and the share of its speed it
/// keeps. Measured in the vertical plane of its way, it comes in at an angle of the surface
/// and leaves at [`crate::ballistics::WATER_RICOCHET_TURN`] times that, and it keeps its
/// speed: what the splash it throws costs is not a number the sources give, and is left out.
/// A share of 0, with `dir` back, for a way that does not come in through the surface or
/// cannot be measured. ([`bounce`] is the ricochet off a hard surface, with its
/// restitution.)
pub fn skip(dir: [f64; 3], normal: [f64; 3]) -> ([f64; 3], f64) {
    let into = -dot(dir, normal);
    // The way it came, taken along the surface: the plane it is turned in.
    let along = [
        dir[0] - normal[0] * dot(dir, normal),
        dir[1] - normal[1] * dot(dir, normal),
        dir[2] - normal[2] * dot(dir, normal),
    ];
    // A round that does not come in, or comes straight in (no way along to turn in), is not
    // one this is for: it keeps its way and nothing of the rule here is measured.
    let Some(along) = ray::normalize(along).filter(|_| into > 0.0 && into < 1.0) else {
        return (dir, 0.0);
    };
    // The angle it came in at, and the angle it leaves at: the same way along the surface,
    // turned up out of it.
    let leaves_at = (into.pasin() * crate::ballistics::WATER_RICOCHET_TURN).min(FRAC_PI_2);
    let (up, on) = leaves_at.psin_cos();
    (
        [
            along[0] * on + normal[0] * up,
            along[1] * on + normal[1] * up,
            along[2] * on + normal[2] * up,
        ],
        1.0,
    )
}

/// Two unit vectors that with the unit `d` span a frame perpendicular to it: `None` for a `d`
/// that is not one. `a` is the axis `d` is least along, so the cross product is well conditioned.
fn frame(d: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
    let [dx, dy, dz] = d;
    let (ax, ay, az) = (dx.abs(), dy.abs(), dz.abs());
    let a = if ax <= ay && ax <= az {
        [1.0, 0.0, 0.0]
    } else if ay <= az {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let u = ray::normalize([
        a[1] * dz - a[2] * dy,
        a[2] * dx - a[0] * dz,
        a[0] * dy - a[1] * dx,
    ])?;
    let v = [
        dy * u[2] - dz * u[1],
        dz * u[0] - dx * u[2],
        dx * u[1] - dy * u[0],
    ];
    Some((u, v))
}

/// The unit direction `dir` turned by a uniform offset in a cone of `radius_mrad` drawn from
/// `rng`: the same disc of a cone the dispersion draws ([`cone_offset`]), on the plane through
/// `dir`'s tip. `dir` itself for a radius that is not above 0 (and then nothing is drawn).
pub(crate) fn turn(rng: &mut Rng, radius_mrad: f64, dir: [f64; 3]) -> [f64; 3] {
    let (du, dv) = cone_offset(rng, radius_mrad);
    if du == 0.0 && dv == 0.0 {
        return dir;
    }
    let Some((u, v)) = frame(dir) else {
        return dir;
    };
    ray::normalize([
        dir[0] + u[0] * du + v[0] * dv,
        dir[1] + u[1] * du + v[1] * dv,
        dir[2] + u[2] * du + v[2] * dv,
    ])
    .unwrap_or(dir)
}

/// `dir` as it is when it points out of the surface with outward unit `normal`; otherwise its
/// mirror image across the surface: a bounced round does not turn back into what it left.
pub(crate) fn away_from(dir: [f64; 3], normal: [f64; 3]) -> [f64; 3] {
    let into = dot(dir, normal);
    if into >= 0.0 {
        return dir;
    }
    let mirrored = [
        dir[0] - 2.0 * into * normal[0],
        dir[1] - 2.0 * into * normal[1],
        dir[2] - 2.0 * into * normal[2],
    ];
    ray::normalize(mirrored).unwrap_or(dir)
}

/// The round is turned by a surface (or went through a body): the first time it loses its
/// stability.
pub(crate) fn upset(p: &mut Projectile) {
    if p.turns == 0 {
        p.ballistic_coefficient *= TUMBLED_BC_SHARE;
    }
    p.turns = p.turns.saturating_add(1);
}

/// Where a round's flight ended: the surface it could not pass.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Struck {
    /// The entity hit, `None` for the terrain.
    pub(crate) target: Option<EntityId>,
    /// The attachment of the entity whose collider was hit, by its path; `None` when the
    /// surface was not an attachment's.
    pub(crate) attachment: Option<Vec<String>>,
    /// Where, world metres.
    pub(crate) point: [f64; 3],
    /// The surface's outward normal there.
    pub(crate) normal: [f64; 3],
    /// The round's speed there, metres per second.
    pub(crate) speed_mps: f64,
    /// Its kinetic energy there, joules.
    pub(crate) energy_j: f64,
    /// The material the surface is made of, as it names it.
    pub(crate) material: Option<String>,
    /// How far the round went into the material before it stopped, metres; `None` when it did
    /// not go in.
    pub(crate) depth_m: Option<f64>,
    /// The zone of a character's body it stopped in; `None` for everything else.
    pub(crate) zone: Option<String>,
    /// The plate it stopped in, by its material; `None` when no plate was met.
    pub(crate) plate: Option<String>,
    /// How worn that plate is after this hit, 0 to 1; `None` unless it stopped in a plate
    /// whose material wears ([`crate::wear`]).
    pub(crate) plate_wear: Option<f64>,
    /// Whether that plate failed and protects no more; `None` as above.
    pub(crate) plate_failed: Option<bool>,
    /// What a body it went into lost; `None` for a surface, the ground and a character without
    /// hit zones (whose damage is the one it always took).
    pub(crate) wound: Option<Wound>,
}

fn speed_of(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Flies one projectile over one substep: from where it is to where the flight model puts it
/// (`end`, with `end_velocity`), meeting what lies on the segment: the surfaces of the solids,
/// the bodies of the characters with hit zones and the zones of the vehicles that have them
/// ([`crate::vehicle_damage`]), the nearest first. `Some` when its flight ends at a surface it
/// could not pass ([`Struck`]), with the `penetrate`, `ricochet` and `vehicle_hit` events of
/// the surfaces it did pass before it in `events`, what those cost the bodies they went
/// through in `wounds` and the zones in `zone_hits`; `None` when it flies on, and then it is
/// at the end of what is left of the segment. With nothing on the segment it is exactly where
/// the flight model puts it, as every round always was. What a plate that wears took off a
/// round is written into `wear` ([`crate::wear`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn segment<'c>(
    field: &Field<'_>,
    cast: &Cast<'c>,
    p: &mut Projectile,
    end: [f64; 3],
    end_velocity: [f64; 3],
    near: &mut Vec<EntityId>,
    tests: &mut FlightTests,
    events: &mut Vec<EventKind>,
    wounds: &mut Vec<Wound>,
    zone_hits: &mut Vec<ZoneHit>,
    wear: &mut BTreeMap<EntityId, WornPlates>,
) -> Option<Struck> {
    let start = p.position;
    let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    // A shot leaves its shooter's own body, a fragment what its burst went off in.
    let skip = match p.burst {
        Some(_) => p.within,
        None => (p.age_s < crate::combat::SELF_HIT_GRACE_S).then_some(p.shooter),
    };
    let Some(mut dir) = ray::normalize(delta) else {
        p.position = end;
        p.velocity = end_velocity;
        return None;
    };
    let mut pos = start;
    let mut remaining = len;
    // The round's speed at the start of the segment and at its end, interpolated along it;
    // after a surface it flies at the speed it came out with.
    let (mut here, mut there) = (speed_of(p.velocity), speed_of(end_velocity));
    let mut met = 0usize;
    // The zones of vehicles it is inside of.
    let mut inside = vehicle_damage::Inside::new();
    loop {
        // The nearest solid, the chassis of a vehicle with zones left out: a round meets its
        // zones instead.
        let solid = impact(field, cast, pos, dir, remaining, skip, near, tests);
        // The nearest face of a zone of a vehicle with zones: one it enters, or one it leaves
        // a hollow zone through.
        let face = vehicle_damage::next(field, pos, dir, remaining, &mut inside, met == 0);
        let face_first = face.as_ref().is_some_and(|face| {
            solid
                .as_ref()
                .is_none_or(|s| face.at_m <= s.found.hit.distance_m)
        });
        // The round's speed at a distance `t` along the segment, interpolated while nothing
        // turned it yet.
        let first = met == 0;
        let speed_at = |t: f64| {
            if first {
                let k = if len > 0.0 {
                    (t / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                here + k * (there - here)
            } else {
                here
            }
        };
        if face_first {
            let Some(face) = face else {
                break;
            };
            met += 1;
            if !face.leaving {
                inside.push((face.vehicle, face.zone));
            }
            let speed = speed_at(face.at_m);
            // Too many faces in one substep, or in this round's flight: the next one stops it,
            // as a wall would.
            if met > MAX_SURFACES_PER_SUBSTEP || p.turns >= MAX_SURFACES_PER_ROUND {
                let energy_j = 0.5 * p.mass_kg * speed * speed;
                return Some(Struck {
                    target: Some(face.vehicle),
                    attachment: None,
                    point: ray::along(pos, dir, face.at_m),
                    normal: face.normal,
                    speed_mps: speed,
                    energy_j,
                    material: None,
                    depth_m: None,
                    zone: None,
                    plate: None,
                    plate_wear: None,
                    plate_failed: None,
                    wound: None,
                });
            }
            // The way out of a zone it is in is no contact: what it struck is outside.
            let at = ray::along(pos, dir, face.at_m);
            let goes_off = !face.leaving && p.bursts_at(at);
            let (vehicle, normal) = (face.vehicle, face.normal);
            match vehicle_damage::meet(field, p, face, pos, dir, speed, events, zone_hits) {
                vehicle_damage::ZoneMet::Ends(struck) => return Some(*struck),
                // It did to the zone what a round does, and it goes no further.
                vehicle_damage::ZoneMet::GoesOn { .. } if goes_off => {
                    return Some(Struck {
                        target: Some(vehicle),
                        attachment: None,
                        point: at,
                        normal,
                        speed_mps: speed,
                        energy_j: 0.5 * p.mass_kg * speed * speed,
                        material: None,
                        depth_m: None,
                        zone: None,
                        plate: None,
                        plate_wear: None,
                        plate_failed: None,
                        wound: None,
                    });
                }
                vehicle_damage::ZoneMet::GoesOn {
                    used,
                    point,
                    dir: on,
                    speed_mps: out,
                } => {
                    pos = point;
                    dir = on;
                    remaining = (remaining - used).max(0.0);
                    here = out;
                    there = out;
                    continue;
                }
            }
        }
        let Some(strike) = solid else {
            break;
        };
        met += 1;
        let t = strike.found.hit.distance_m;
        let hit = strike.found.hit;
        let point = ray::along(pos, dir, t);
        let speed = speed_at(t);
        let energy_j = 0.5 * p.mass_kg * speed * speed;
        let name = strike.material;
        let struck = |depth_m: Option<f64>| Struck {
            target: strike.found.entity,
            attachment: strike.found.attachment.clone(),
            point,
            normal: hit.normal,
            speed_mps: speed,
            energy_j,
            material: name.map(str::to_owned),
            depth_m,
            zone: None,
            plate: None,
            plate_wear: None,
            plate_failed: None,
            wound: None,
        };
        // Too many surfaces in one substep, or in this round's flight: the next one stops it.
        if met > MAX_SURFACES_PER_SUBSTEP || p.turns >= MAX_SURFACES_PER_ROUND {
            return Some(struck(None));
        }
        // A round that bursts does so here, once, and goes no further.
        if p.bursts_at(point) {
            return Some(struck(None));
        }
        let normal = hit.normal;
        // A character with hit zones: the round walks through them ([`zones`]). It stops in
        // one, or leaves the body and the same substep goes on from where it came out.
        if let Some(id) = strike.found.entity
            && let Some(entity) = field.world.entity(id)
            && entity.has_zones()
            && let Some(met_body) = zones::meet(
                field,
                p,
                entity,
                &field.posture(id),
                pos,
                dir,
                speed,
                events,
                wear,
            )
        {
            match met_body {
                Met::Stops(struck) => return Some(struck),
                Met::GoesOn {
                    used,
                    point,
                    dir: on,
                    speed: out,
                    wound,
                } => {
                    wounds.push(wound);
                    pos = point;
                    dir = on;
                    remaining = (remaining - used).max(0.0);
                    here = out;
                    there = out;
                    continue;
                }
            }
        }
        // A round that is not described for materials, or a surface that names none or one the
        // world does not have: it stops here.
        let (Some(name), Some(material), Some(front)) = (
            name,
            name.and_then(|n| field.world.material(n)),
            p.diameter_mm.map(front_mm2),
        ) else {
            return Some(struck(None));
        };
        // (A round that starts inside a solid, at distance 0, has already gone in.)
        if t > 0.0 && grazes(dir, normal, material.ricochet_deg) {
            let (bounced, share) = bounce(dir, normal);
            if share <= 0.0 {
                return Some(struck(None));
            }
            let speed_out = speed * share;
            let energy_out = 0.5 * p.mass_kg * speed_out * speed_out;
            let mut rng = p.draws(field.world.seed, LABEL_RICOCHET);
            let turned = away_from(turn(&mut rng, RICOCHET_SCATTER_MRAD, bounced), normal);
            events.push(EventKind::Ricochet {
                projectile: p.id,
                shooter: p.shooter,
                target: strike.found.entity,
                point,
                normal,
                material: Some(name.to_owned()),
                entry_speed_mps: speed,
                entry_energy_j: energy_j,
                speed_mps: speed_out,
                energy_j: energy_out,
                direction: turned,
            });
            upset(p);
            pos = [
                point[0] + normal[0] * SURFACE_SKIN_M,
                point[1] + normal[1] * SURFACE_SKIN_M,
                point[2] + normal[2] * SURFACE_SKIN_M,
            ];
            remaining = (remaining - t).max(0.0);
            dir = turned;
            here = speed_out;
            there = speed_out;
            continue;
        }
        // The ground, a road's surface: no far side to go through (and so no entity).
        let Some((target, exit)) = strike.found.entity.zip(strike.exit) else {
            return Some(struck(None));
        };
        let chord = exit.distance_m - t;
        match passage(material, p.penetrator, front, energy_j, chord) {
            Passage::Stops { depth_m } => return Some(struck(Some(depth_m))),
            Passage::Exits { energy_out_j } => {
                let speed_out = (2.0 * energy_out_j / p.mass_kg).sqrt();
                let mut rng = p.draws(field.world.seed, LABEL_DEFLECTION);
                let cone = (material.deflect_mrad_per_m * chord).min(MAX_DEFLECTION_MRAD);
                let turned = turn(&mut rng, cone, dir);
                let exit_point = ray::along(pos, dir, exit.distance_m);
                events.push(EventKind::Penetrate {
                    projectile: p.id,
                    shooter: p.shooter,
                    target,
                    point,
                    exit: exit_point,
                    normal,
                    material: Some(name.to_owned()),
                    zone: None,
                    thickness_m: chord,
                    entry_speed_mps: speed,
                    entry_energy_j: energy_j,
                    speed_mps: speed_out,
                    energy_j: energy_out_j,
                });
                upset(p);
                pos = [
                    exit_point[0] + exit.normal[0] * SURFACE_SKIN_M,
                    exit_point[1] + exit.normal[1] * SURFACE_SKIN_M,
                    exit_point[2] + exit.normal[2] * SURFACE_SKIN_M,
                ];
                remaining = (remaining - exit.distance_m).max(0.0);
                dir = turned;
                here = speed_out;
                there = speed_out;
            }
        }
    }
    if met == 0 {
        p.position = end;
        p.velocity = end_velocity;
    } else {
        p.position = if remaining > 0.0 {
            ray::along(pos, dir, remaining)
        } else {
            pos
        };
        p.velocity = [dir[0] * here, dir[1] * here, dir[2] * here];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, within: f64) -> bool {
        (a - b).abs() <= within
    }

    fn material(resistance_mpa: f64, hard: bool, ricochet_deg: f64) -> Material {
        Material {
            spall: None,
            effect: None,
            resistance_mpa,
            hard,
            ricochet_deg,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: None,
        }
    }

    #[test]
    fn the_front_of_a_round() {
        assert!(
            close(front_mm2(5.7), 25.517_595, 1e-5),
            "{}",
            front_mm2(5.7)
        );
        assert!(close(front_mm2(7.92), 49.265, 1e-3));
        assert!(close(front_mm2(12.7), 126.677, 1e-2));
    }

    #[test]
    fn a_round_goes_through_or_stops_by_its_energy_per_front() {
        // An M855 at 100 m: 1335 J over 25.52 mm2.
        let (energy, front) = (1335.0, front_mm2(5.7));
        // 12 mm of drywall: 270 MPa over 0.012 m costs 3.24 J/mm2 of 52.3: 94 % is left.
        let Passage::Exits { energy_out_j } =
            passage(&material(270.0, false, 0.0), 0.6, front, energy, 0.012)
        else {
            panic!("it goes through drywall")
        };
        assert!(close(energy_out_j / energy, 0.938, 0.001), "{energy_out_j}");
        // 200 mm of concrete block, hard: 90 J/mm2 against 52.3 * 0.6 = 31.4: it stops 7 cm in.
        let Passage::Stops { depth_m } =
            passage(&material(450.0, true, 20.0), 0.6, front, energy, 0.2)
        else {
            panic!("it stops in the block")
        };
        assert!(close(depth_m, 0.0698, 0.0005), "{depth_m}");
        // Soft materials take energy only: the penetrator does not count there.
        let soft = passage(&material(100.0, false, 20.0), 0.0, front, energy, 0.6);
        let soft_penetrator = passage(&material(100.0, false, 20.0), 3.0, front, energy, 0.6);
        assert_eq!(soft, soft_penetrator);
        // Sand: of 60 cm it stops 0.52 m in, as the published guesses say.
        let Passage::Stops { depth_m } = soft else {
            panic!("it stops in sand")
        };
        assert!(close(depth_m, 0.523, 0.002), "{depth_m}");
        // 0.8 mm of sheet steel, hard (so the round's 0.6 counts): 4.3 J/mm2 of 31.4: it keeps
        // 86 %.
        let Passage::Exits { energy_out_j } =
            passage(&material(5400.0, true, 20.0), 0.6, front, energy, 0.0008)
        else {
            panic!("it goes through a car door")
        };
        assert!(close(energy_out_j / energy, 0.862, 0.001), "{energy_out_j}");
        // 6 mm of it at the same energy: 32.4 against 31.4: stopped.
        assert!(matches!(
            passage(&material(5400.0, true, 20.0), 0.6, front, energy, 0.006),
            Passage::Stops { .. }
        ));
        // A layer of no length costs nothing; a round of no energy stops where it is.
        assert_eq!(
            passage(&material(450.0, true, 0.0), 1.0, front, energy, 0.0),
            Passage::Exits {
                energy_out_j: energy
            }
        );
        assert_eq!(
            passage(&material(450.0, true, 0.0), 1.0, front, 0.0, 0.2),
            Passage::Stops { depth_m: 0.0 }
        );
        // Hostile numbers give a finite answer.
        for e in [f64::NAN, f64::INFINITY, -1.0] {
            match passage(&material(450.0, true, 0.0), f64::NAN, front, e, 0.2) {
                Passage::Stops { depth_m } => assert!(depth_m.is_finite()),
                Passage::Exits { energy_out_j } => assert!(energy_out_j.is_finite()),
            }
        }
    }

    #[test]
    fn a_grazing_round_bounces_and_a_steep_one_goes_in() {
        // A wall facing +Z, met from the +Z side: the angle between the path and the wall.
        let normal = [0.0, 0.0, 1.0];
        let path = |to_the_wall_deg: f64| {
            let (s, c) = deg_to_rad(to_the_wall_deg).psin_cos();
            [c, 0.0, -s]
        };
        assert!(grazes(path(10.0), normal, 20.0));
        assert!(!grazes(path(30.0), normal, 20.0));
        // A material that bounces nothing, and a round that starts inside (the normal points
        // back along the path, so it meets the surface square on).
        assert!(!grazes(path(10.0), normal, 0.0));
        let d = path(10.0);
        assert!(!grazes(d, [-d[0], -d[1], -d[2]], 89.0));
    }

    #[test]
    fn a_bounce_keeps_its_speed_along_the_surface_and_a_fifth_of_the_rest() {
        let normal = [0.0, 0.0, 1.0];
        // Into the wall at 10 degrees: mostly along it.
        let (s, c) = deg_to_rad(10.0).psin_cos();
        let dir = [c, 0.0, -s];
        let (out, share) = bounce(dir, normal);
        assert!(out[2] > 0.0, "away from the wall: {out:?}");
        assert!(close(
            out[0] * out[0] + out[1] * out[1] + out[2] * out[2],
            1.0,
            1e-12
        ));
        // The velocity along the wall is unchanged, and a fifth of it into the wall comes back.
        assert!(
            close(out[0] * share, dir[0], 1e-12),
            "along the wall unchanged"
        );
        assert!(close(out[2] * share, s * RICOCHET_RESTITUTION, 1e-12));
        let expected = (1.0 - s * s * (1.0 - RICOCHET_RESTITUTION * RICOCHET_RESTITUTION)).sqrt();
        assert!(close(share, expected, 1e-12), "{share}");
        // Straight into the wall, it would come back with a fifth of its speed.
        let (out, share) = bounce([0.0, 0.0, -1.0], normal);
        assert!(close(out[2], 1.0, 1e-12) && close(share, RICOCHET_RESTITUTION, 1e-12));
    }

    #[test]
    fn a_bounced_round_never_turns_back_into_the_surface() {
        let normal = [0.0, 1.0, 0.0];
        let up = [0.5, 0.2, 0.0];
        assert_eq!(away_from(up, normal), up);
        // Down into the ground: mirrored across it, so the round goes up as steeply as it would
        // have gone down, and along as it would have gone.
        let z = (1.0f64 - 0.9 * 0.9 - 0.4 * 0.4).sqrt();
        let mirrored = away_from([0.9, -0.4, z], normal);
        assert!(close(mirrored[1], 0.4, 1e-12), "{mirrored:?}");
        assert!(close(dot(mirrored, mirrored).sqrt(), 1.0, 1e-12));
        assert!(close(mirrored[0], 0.9, 1e-12) && close(mirrored[2], z, 1e-12));
    }

    #[test]
    fn a_turn_stays_a_unit_vector_within_its_cone() {
        let dir = [0.0, -0.6, 0.8];
        let mut rng = Rng::new(7).fork(1);
        assert_eq!(turn(&mut rng, 0.0, dir), dir);
        assert_eq!(turn(&mut rng, -1.0, dir), dir);
        let seed = rng.seed();
        for radius in [1.0, 50.0, 175.0] {
            let mut rng = Rng::new(seed).fork(2);
            for _ in 0..200 {
                let turned = turn(&mut rng, radius, dir);
                let len = dot(turned, turned).sqrt();
                assert!(close(len, 1.0, 1e-12), "{turned:?}");
                // The angle between the two is the radius of the disc drawn, at most (the
                // arctangent of it, in fact).
                let cosine = dot(turned, dir).clamp(-1.0, 1.0);
                let angle = cosine.pacos();
                assert!(angle <= radius * 1e-3, "radius {radius}: angle {angle}");
                assert!(angle > 0.0);
            }
        }
    }
}

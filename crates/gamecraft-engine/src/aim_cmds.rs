//! `query.aim`: the firing solution of a launcher against the air and wind of the current
//! world, found by flying the simulation's own flight model ([`gamecraft_sim::aim`]).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::play_cmds::posture_of;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::aim::{AIM_TOLERANCE_M, Zero, aim_point_at, solve_moving};
use gamecraft_sim::ballistics::{air_at, flight_table};
use gamecraft_sim::combat::muzzle;
use gamecraft_world::{Component, EntityId, Environment, Weapons, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: aim_spec,
        handler: Handler::Query(aim),
    },
    Registration {
        spec: flight_table_spec,
        handler: Handler::Query(query_flight_table),
    },
];

fn flight_table_spec() -> CommandSpec {
    spec(
        "query.flight_table",
        "Flight table",
        "Sample one level shot from a launcher in still standard or world air, using the \
         simulation's flight model. The table stops at the requested range, 60 seconds or \
         100,000 rows, whichever comes first.",
        vec![
            param(
                "launcher",
                T::Any,
                "A launcher component object, or the id or name of an entity with a launcher.",
            )
            .required(),
            param("step_m", T::Number, "Spacing between rows, above 0.")
                .unit("m")
                .default(json!(100)),
            param(
                "max_range_m",
                T::Number,
                "Maximum range, at least step_m and at most 5000.",
            )
            .unit("m")
            .default(json!(1000)),
            param(
                "air",
                T::String,
                "Sea-level standard air or the current world's air at the origin, without wind.",
            )
            .allowed(&["standard", "world"])
            .default(json!("standard")),
        ],
        "{rows: [{range_m, time_s, speed_mps, drop_m}], muzzle_velocity_mps, \
         ballistic_coefficient}",
        json!({"launcher": {"type": "launcher", "muzzle_velocity_mps": 900,
                            "ballistic_coefficient": 150}}),
    )
    .query()
}

fn query_flight_table(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let value = p
        .value("launcher")
        .ok_or_else(|| bad("missing `launcher`, a launcher component or entity"))?;
    let launcher = if value.is_object() {
        match crate::params::component(value, "launcher")? {
            Component::Launcher(launcher) => launcher,
            _ => return Err(bad("`launcher` must be a component of type `launcher`")),
        }
    } else {
        let id = p
            .entity_named("launcher", world)?
            .ok_or_else(|| bad("missing `launcher`, a launcher component or entity"))?;
        let entity = world
            .entity(id)
            .ok_or_else(|| failed(format!("`launcher`: no entity {id}")))?;
        entity.launcher().cloned().ok_or_else(|| {
            bad(format!(
                "`launcher` names entity {id} (\"{}\"), which has no `launcher` component",
                entity.name
            ))
        })?
    };
    // The launcher's own round, at its barrel (`docs/design/ballistics.md`, *The barrel*).
    let speed = launcher.own_muzzle_velocity_mps();
    if !speed.is_finite() || speed <= 0.0 {
        return Err(bad(format!(
            "`launcher`: its own round would leave at {speed} m/s; `launcher.muzzle_velocity_mps` \
             must be above 0 at `launcher.barrel_m`"
        )));
    }
    if !launcher.ballistic_coefficient.is_finite() || launcher.ballistic_coefficient <= 0.0 {
        return Err(bad("`launcher.ballistic_coefficient` must be above 0"));
    }
    let step = p.f64("step_m")?.unwrap_or(100.0);
    if step <= 0.0 {
        return Err(bad("`step_m` must be above 0"));
    }
    let max_range = p.f64("max_range_m")?.unwrap_or(1000.0);
    if max_range < step || max_range > 5000.0 {
        return Err(bad(
            "`max_range_m` must be at least `step_m` and at most 5000",
        ));
    }
    let standard = Environment::default();
    let env = if p.str("air")?.unwrap_or("standard") == "world" {
        &world.environment
    } else {
        &standard
    };
    let mut air = air_at(env, None, [0.0; 3]);
    air.wind_mps = [0.0; 3];
    let rows: Vec<_> = flight_table(speed, launcher.ballistic_coefficient, &air, step, max_range)
        .into_iter()
        .map(|r| {
            json!({
                "range_m": r.range_m,
                "time_s": r.time_s,
                "speed_mps": r.speed_mps,
                "drop_m": r.drop_m,
            })
        })
        .collect();
    Ok(json!({
        "rows": rows,
        "muzzle_velocity_mps": speed,
        "ballistic_coefficient": launcher.ballistic_coefficient,
    }))
}

fn aim_spec() -> CommandSpec {
    spec(
        "query.aim",
        "Aim",
        &format!(
            "The firing solution of the launcher of `from` (or of `launcher`, fired from \
             `from`'s bore: a character's eyes, sight_height_m lower with a sight) at a point or \
             an entity (a character's chest, a shape's middle) in the current world, in its air \
             and wind: the yaw and pitch to give sim.fire or sim.input (the sight line's: with \
             a zero the bore is raised over it by the elevation of the zero, already allowed \
             for). It flies trial shots with the simulation's own flight \
             model and corrects the aim until one passes within {AIM_TOLERANCE_M} m of the \
             target, at most 40 trials; the low, direct solution only (pitch at most 45 \
             degrees). The shot is the one the launcher fires next: the round of its own card, \
             or the round its magazine names next out of the ammunition catalog, each at the \
             launcher's barrel, and `muzzle_velocity_mps` is the speed it leaves at; a round \
             that would leave at nothing is refused, naming the round and the barrel. \
             `reachable` is false when the target is beyond the projectile's flight. A gunner \
             serving a ring mount fires from the mount's muzzle along its bore with the \
             vehicle's velocity added to the round, and the solution is solved with it; the \
             answer then also says the look in the vehicle's own frame, as `bearing_deg` and \
             `elevation_deg`, and the `mount` (design/physics.md, *A ring mount*). \
             Obstacles, the dispersion, the sway of the sight line and the target's motion are \
             not considered: lead a moving target yourself, and ask query.line_of_sight whether \
             the way is clear. While the world plays and a shot of a launcher with `recoil` \
             kicked the shooter's aim, that kick comes off the answer (`recoil`: false leaves \
             it out, for a gun test that measures the kick itself); it holds for a shot now, \
             the kick comes back by itself."
        ),
        vec![
            param("from", T::Entity, "The shooter: its id or name.").required(),
            param(
                "to",
                T::Any,
                "The target: a point [x, y, z] in metres, or an entity (its id or name).",
            )
            .required(),
            param(
                "launcher",
                T::Entity,
                "The entity whose launcher is fired; `from` when left out.",
            ),
            param(
                "recoil",
                T::Boolean,
                "Whether the kick the shooter's aim carries now is taken off the answer \
                 (default true). False: the look that hits when nothing kicked the aim.",
            ),
        ],
        "{yaw_deg, pitch_deg, muzzle_velocity_mps, time_of_flight_s, drop_m, drift_m, \
         reachable, miss_m (null when every trial fell short), from: [x, y, z] (the bore), \
         target: [x, y, z]}",
        json!({"from": "Scout", "to": [0, 1, -60]}),
    )
    .query()
}

/// The target point of `to`: a point [x, y, z] or an entity's aim point (a character's chest
/// where its posture puts it).
fn target(
    session: &Session,
    p: &Params<'_>,
    world: &World,
    from: EntityId,
) -> Result<[f64; 3], CommandError> {
    let Some(to) = p.value("to") else {
        return Err(bad("missing `to`: a point [x, y, z] or an entity"));
    };
    if to.is_array() {
        return p
            .point3("to")?
            .ok_or_else(|| bad("`to` must be a point [x, y, z] in metres, or an entity"));
    }
    if !(to.is_string() || to.is_u64()) {
        return Err(bad(format!(
            "`to` is {}; it must be a point [x, y, z] in metres, or an entity (its id or name)",
            crate::spec::excerpt(&to.to_string())
        )));
    }
    let id = p
        .entity_named("to", world)?
        .ok_or_else(|| bad("missing `to`: a point [x, y, z] or an entity"))?;
    if id == from {
        return Err(bad(format!(
            "`to` is the shooter itself (entity {id}); aim at another entity or a point"
        )));
    }
    let entity = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    // The running world knows a seat: the chest of the one in it is lower while it slumps.
    Ok(session.live().map_or_else(
        || aim_point_at(entity, &posture_of(session, id)),
        |sim| sim.aim_point(entity),
    ))
}

fn aim(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let from_id = p
        .entity_named("from", world)?
        .ok_or_else(|| bad("missing `from`, the shooter (id or name)"))?;
    let from = world
        .entity(from_id)
        .ok_or_else(|| failed(format!("no entity {from_id}")))?;
    // The launcher in `from`'s hands: while the world plays the one the simulation gives the
    // character (the slot in its hands where it carries `weapons`), else the document's: its
    // `launcher`, or the active slot of its `weapons`.
    let carried = session
        .live()
        .and_then(|sim| sim.launcher_of(from_id))
        .or_else(|| {
            from.weapons()
                .map(Weapons::active_launcher)
                .or_else(|| from.launcher())
        });
    let launcher = match p.entity_named("launcher", world)? {
        Some(id) => {
            let holder = world
                .entity(id)
                .ok_or_else(|| failed(format!("no entity {id}")))?;
            holder.launcher().ok_or_else(|| {
                bad(format!(
                    "`launcher` names entity {id} (\"{}\"), which has no `launcher` component",
                    holder.name
                ))
            })?
        }
        None => carried.ok_or_else(|| {
            failed(format!(
                "entity {from_id} (\"{}\") has no `launcher` or `weapons` component; give \
                 `launcher`, an entity that has one, or add one with entity.set_component",
                from.name
            ))
        })?,
    };
    let to = target(session, &p, world, from_id)?;
    // A gunner serving a ring mount fires the mount's launcher from the mount's muzzle along
    // its bore, with the vehicle's velocity added to the round (`design/physics.md`, *A ring
    // mount*): the solution is solved from there, with that.
    let mount = session
        .live()
        .and_then(|sim| sim.mount_at(from_id))
        .and_then(|at| {
            session
                .live()
                .and_then(|sim| sim.mount_world(at.vehicle, at.seat))
                .map(|aim| (at, aim))
        });
    let (muzzle, inherit) = mount.as_ref().map_or_else(
        || {
            (
                muzzle(from, launcher, &posture_of(session, from_id)),
                [0.0; 3],
            )
        },
        |(_, aim)| (aim.muzzle, aim.velocity),
    );
    // The shot is the launcher's next: its own round, or the one its magazine names next,
    // each at its barrel (`docs/design/ballistics.md`, *The barrel*). While the world plays
    // the simulation says which round that is; on the document it is the first of a full
    // magazine (the launcher of another entity fires its next round, from `from`'s bore).
    let card = match session.live() {
        Some(sim)
            if sim
                .launcher_of(from_id)
                .is_some_and(|l| std::ptr::eq(l, launcher)) =>
        {
            sim.next_card(from_id)
        }
        _ => gamecraft_sim::combat::card_at(world, launcher, 0),
    };
    let gun = card.map_or_else(|| launcher.clone(), |card| card.gun(launcher));
    let speed = gun.muzzle_velocity_mps;
    if !(speed.is_finite() && speed > 0.0) {
        // The sentence names the round where the launcher names one.
        let world = session.current_world();
        let named = session
            .live()
            .and_then(|sim| sim.next_round(from_id))
            .or_else(|| gamecraft_world::round_at(launcher, 0))
            .map(str::to_owned);
        let why = named.map_or_else(
            || format!("its own round would leave at {speed} m/s; it must be above 0"),
            |round| gamecraft_sim::combat::slow_round(world, launcher, &round, speed),
        );
        return Err(failed(format!(
            "the next shot of entity {from_id} (\"{}\") cannot leave: {why}",
            from.name
        )));
    }
    let s = solve_moving(world, session.current_heights(), muzzle, &gun, to, inherit);
    // The kick a shot left on the shooter's aim: the next round leaves along the kicked
    // aim, so it comes off the look, unless the caller says to leave it out.
    let (kick_up_deg, kick_side_deg) = match (p.bool("recoil")?, session.live()) {
        (Some(false), _) | (None | Some(true), None) => (0.0, 0.0),
        (_, Some(sim)) => sim
            .kick(from_id)
            .map_or((0.0, 0.0), |kick| (kick.up_deg(), kick.side_deg())),
    };
    // The solution is the bore's; a launcher with a zero raises its bore over the look it is
    // given, so that much comes off the pitch.
    let elevation = match session.live() {
        Some(sim) => sim.zero_elevation_deg(from_id, launcher),
        None => Zero::of(launcher).map_or(0.0, Zero::elevation_deg),
    };
    let yaw_deg = s.yaw_deg - kick_side_deg;
    let pitch_deg = s.pitch_deg - elevation - kick_up_deg;
    let mut answer = json!({
        "yaw_deg": yaw_deg,
        "pitch_deg": pitch_deg,
        "muzzle_velocity_mps": speed,
        "time_of_flight_s": s.time_of_flight_s,
        "drop_m": s.drop_m,
        "drift_m": s.drift_m,
        "reachable": s.reachable,
        "miss_m": s.miss_m,
        "from": muzzle,
        "target": to,
    });
    // For a mount the look is also said in the vehicle's own frame, the bearing and the
    // elevation its ring and cradle turn to (`sim.state` names them so), and the mount.
    if let Some((at, aim)) = mount {
        let own = gamecraft_world::RingMount::angles_towards(
            aim.orientation
                .unturn(gamecraft_sim::combat::aim_direction(yaw_deg, pitch_deg)),
        );
        let seat = session
            .live()
            .and_then(|sim| {
                sim.world()
                    .entity(at.vehicle)?
                    .vehicle()?
                    .seats
                    .get(at.seat)
            })
            .map_or(String::new(), |seat| seat.id.clone());
        let Some(object) = answer.as_object_mut() else {
            return Ok(answer);
        };
        object.insert(
            "bearing_deg".into(),
            json!(own.map_or(Value::Null, |o| json!(o.0))),
        );
        object.insert(
            "elevation_deg".into(),
            json!(own.map_or(Value::Null, |o| json!(o.1))),
        );
        object.insert(
            "mount".into(),
            json!({"vehicle": at.vehicle.0, "seat": seat, "velocity": aim.velocity}),
        );
    }
    Ok(answer)
}

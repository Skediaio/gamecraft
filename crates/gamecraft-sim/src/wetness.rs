//! The wetness of the ground (`docs/design/vehicle-dynamics.md`, *Step 2*: a wet surface
//! that dries).
//!
//! One number for the whole world, [`Environment::wetness`] of the running world: 0 is dry, 1
//! is as wet as the rain can make it, and a tyre's grip reads it
//! ([`gamecraft_world::Surface::wet`]) in place of the rain itself. Every tick it moves in a
//! straight line towards the environment's rain ([`step`]): up by the wetting rate while the
//! rain is heavier than the ground is wet, down by the drying rate while it is lighter, and it
//! stops exactly at the rain. The closed form is linear, so the times are what the rates say:
//! from dry to soaked in `1 / wetting rate` seconds, from soaked to dry in `1 / drying rate`
//! seconds, less the part that is already wet or dry.
//!
//! The rain itself is not state. A world loads as wet as it rains (the document may say
//! otherwise), so a world of steady rain drives as every world did, to the bit. A change of
//! rain while the world plays (a game master's) is followed over the minutes the rates say:
//! the ground keeps the wetness it had ([`carry_over`]), unless the change says otherwise,
//! and not before the first tick: the rain a world is given before it has stepped is the
//! weather it starts in.
//!
//! The wetness is kept only while it differs from the rain ([`apart_from_rain`]): the state
//! hash writes it then and only then, so no world of steady rain hashes differently from before
//! the ground could dry.

use gamecraft_world::Environment;

use crate::DT;

/// The wetness after one step of the ground towards the rain: `wetting` wetter while it is
/// drier than the rain, `drying` drier while it is wetter, and never past it. Numbers that are
/// not finite read as no step and no wetness.
pub(crate) fn towards(now: f64, rain: f64, wetting: f64, drying: f64) -> f64 {
    let rain = if rain.is_finite() {
        rain.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let now = if now.is_finite() {
        now.clamp(0.0, 1.0)
    } else {
        return rain;
    };
    let gain = |by: f64| if by.is_finite() && by > 0.0 { by } else { 0.0 };
    if now < rain {
        (now + gain(wetting)).min(rain)
    } else if now > rain {
        (now - gain(drying)).max(rain)
    } else {
        rain
    }
}

/// Moves the ground's wetness one tick towards the rain of `env`, at the rates the world
/// says: what the end of every tick does, so the physics of the next tick reads it. A ground
/// as wet as it rains is left as it was: nothing is written, and a world that said nothing
/// keeps saying nothing.
pub(crate) fn step(env: &mut Environment) {
    let rain = env.rain;
    let now = env.ground_wetness();
    if now == rain {
        settle(env);
        return;
    }
    let next = towards(now, rain, env.wetting_rate() * DT, env.drying_rate() * DT);
    env.wetness = apart_from_rain_value(next, rain);
}

/// What a change of the running world keeps of the ground: a rain that moved takes the
/// ground from where it stood, not from where the new rain would have it at once (a shower
/// that stops leaves the road wet, and it dries from there). Only where the change says
/// nothing of the wetness: a value is taken as it is, and the new rain's own value (which
/// says nothing once it is settled) dries or soaks the ground at once. Not before the first
/// tick: a rain the world has not stepped with yet is the weather it starts in (a start
/// menu's choice, a scenario's opening), and the ground is as wet as it rains, at once.
pub(crate) fn carry_over(before: &Environment, after: &mut Environment) {
    if after.rain != before.rain && after.wetness.is_none() {
        after.wetness = Some(before.ground_wetness());
    }
}

/// Leaves a wetness that is the rain's own unsaid, as a document need not say it: what a
/// world taken over goes through before anything is derived from it.
pub(crate) fn settle(env: &mut Environment) {
    if let Some(wetness) = env.wetness
        && wetness == env.rain
    {
        env.wetness = None;
    }
}

/// The wetness `wetness` is kept as for a rain of `rain`: `Some` while the ground is not as
/// wet as it rains, `None` while it is.
pub(crate) fn apart_from_rain_value(wetness: f64, rain: f64) -> Option<f64> {
    (wetness != rain).then_some(wetness)
}

/// The wetness of the ground while it differs from the rain: what the state hash writes and
/// `sim.state` lists. `None` where the ground is as wet as it rains and where nothing is said.
pub(crate) fn apart_from_rain(env: &Environment) -> Option<f64> {
    let wetness = env.ground_wetness();
    apart_from_rain_value(wetness, env.rain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's rates, per tick.
    const WETTING: f64 = gamecraft_world::DEFAULT_WETTING_RATE_PER_S * DT;
    const DRYING: f64 = gamecraft_world::DEFAULT_DRYING_RATE_PER_S * DT;

    fn environment(rain: f64) -> Environment {
        Environment {
            rain,
            ..Environment::default()
        }
    }

    /// Where the ground stands after `ticks` more of `env`.
    fn after(env: &mut Environment, ticks: u32) -> f64 {
        for _ in 0..ticks {
            step(env);
        }
        env.ground_wetness()
    }

    /// Steps one at a time until nothing is kept, and says where the ground stands.
    fn settled(env: &mut Environment) -> f64 {
        let mut wetness = env.ground_wetness();
        while env.wetness.is_some() {
            wetness = after(env, 1);
        }
        wetness
    }

    #[test]
    fn the_ground_wets_in_a_straight_line_and_stops_exactly_at_the_rain() {
        // Dry ground (the ground of a world that says so) under full rain: the rate on the
        // first tick, to the bit.
        let mut env = environment(1.0);
        env.wetness = Some(0.0);
        assert_eq!(after(&mut env, 1), WETTING);
        // A sixtieth more every second (a minute from dry to soaked): the closed form
        // `min(rain, wetting x t)`, within a rounding of the sixty additions a second.
        let wet = after(&mut env, 59);
        assert!((wet - 1.0 / 60.0).abs() < 1e-9, "{wet}");
        for second in 2..=59u32 {
            let wet = after(&mut env, 60);
            assert!(
                (wet - f64::from(second) / 60.0).abs() < 1e-9,
                "second {second}: {wet}"
            );
            assert_eq!(env.wetness, Some(wet), "kept while it differs");
        }
        // Soaked within the minute, with the rounding of the additions: the rain itself, to
        // the bit, and from then nothing is kept.
        let wet = after(&mut env, 60);
        assert!(wet > 1.0 - 1e-9, "{wet}");
        assert_eq!(settled(&mut env), 1.0);
        assert_eq!(env.wetness, None);
        // Half rain: the same rise, at half in half the time.
        let mut env = environment(0.5);
        env.wetness = Some(0.0);
        assert_eq!(after(&mut env, 1), WETTING);
        let wet = after(&mut env, 1799);
        assert!((wet - 0.5).abs() < 1e-9, "{wet}");
        assert_eq!(settled(&mut env), 0.5);
        // No rain over dry ground: nothing moves and nothing is written.
        let mut env = environment(0.0);
        env.wetness = Some(0.0);
        assert_eq!(after(&mut env, 600), 0.0);
        assert_eq!(env.wetness, None);
    }

    #[test]
    fn the_ground_dries_in_a_straight_line_and_is_dry_after_ten_minutes() {
        // Soaked ground (a document may say so) under no rain: the rate on the first tick,
        // to the bit.
        let mut env = environment(0.0);
        env.wetness = Some(1.0);
        assert_eq!(after(&mut env, 1), 1.0 - DRYING);
        // A 600th drier every second (ten minutes from soaked to dry): the closed form
        // `max(rain, 1 - drying x t)`, within a rounding of the sixty additions a second.
        let wet = after(&mut env, 59);
        assert!((wet - (1.0 - 1.0 / 600.0)).abs() < 1e-9, "{wet}");
        for second in 2..=599u32 {
            let wet = after(&mut env, 60);
            assert!(
                (wet - (1.0 - f64::from(second) / 600.0)).abs() < 1e-9,
                "second {second}: {wet}"
            );
            assert_eq!(env.wetness, Some(wet), "kept while it differs");
        }
        let wet = after(&mut env, 60);
        assert!(wet < 1e-9, "{wet}");
        assert_eq!(settled(&mut env), 0.0);
        assert_eq!(env.wetness, None);
        // The rain easing, not stopping: the ground dries to the new rain and holds there.
        let mut env = environment(0.2);
        env.wetness = Some(1.0);
        let wet = after(&mut env, 36_000);
        assert!((wet - 0.2).abs() < 1e-9, "{wet}");
        assert_eq!(settled(&mut env), 0.2);
    }

    #[test]
    fn a_world_s_own_rates_are_the_ones_it_moves_by() {
        // Twice the wetting and five times the drying: soaked in half a minute, dry in two
        // minutes, by the same closed forms. The rate on the first tick, to the bit, on a
        // ground of its own; then a whole second per step of the loop.
        let first_tick = |rain: f64, wetness: f64, wetting: Option<f64>, drying: Option<f64>| {
            let mut env = environment(rain);
            env.wetness = Some(wetness);
            env.wetting_rate_per_s = wetting;
            env.drying_rate_per_s = drying;
            after(&mut env, 1)
        };
        assert_eq!(
            first_tick(1.0, 0.0, Some(2.0 / 60.0), None),
            2.0 / 60.0 * DT
        );
        let mut env = environment(1.0);
        env.wetness = Some(0.0);
        env.wetting_rate_per_s = Some(2.0 / 60.0);
        for second in 1..=29u32 {
            let wet = after(&mut env, 60);
            assert!(
                (wet - f64::from(second) * 2.0 / 60.0).abs() < 1e-9,
                "second {second}: {wet}"
            );
        }
        let wet = after(&mut env, 60);
        assert!(wet > 1.0 - 1e-9, "{wet}");
        assert_eq!(settled(&mut env), 1.0);
        // The rain stops; five times the drying: the ground keeps the wetness it had.
        env.rain = 0.0;
        env.drying_rate_per_s = Some(5.0 / 600.0);
        carry_over(&environment(1.0), &mut env);
        assert_eq!(
            first_tick(0.0, 1.0, None, Some(5.0 / 600.0)),
            1.0 - 5.0 / 600.0 * DT
        );
        for second in 1..=119u32 {
            let wet = after(&mut env, 60);
            assert!(
                (wet - (1.0 - f64::from(second) * 5.0 / 600.0)).abs() < 1e-9,
                "second {second}: {wet}"
            );
        }
        let wet = after(&mut env, 60);
        assert!(wet < 1e-9, "{wet}");
        assert_eq!(settled(&mut env), 0.0);
    }

    #[test]
    fn a_document_s_wetness_is_read_and_one_equal_to_the_rain_is_nothing() {
        // A shower that has just begun: the ground is drier than the rain says.
        let mut env = environment(0.8);
        env.wetness = Some(0.1);
        assert_eq!(env.ground_wetness(), 0.1);
        assert_eq!(apart_from_rain(&env), Some(0.1));
        assert_eq!(after(&mut env, 1), 0.1 + WETTING);
        // The rain's own value means nothing.
        let mut env = environment(0.8);
        env.wetness = Some(0.8);
        step(&mut env);
        assert_eq!(env.wetness, None);
        assert_eq!(apart_from_rain(&env), None);
        // Numbers a world built in code may hold: never a NaN is written, never past the
        // range.
        let mut env = environment(f64::NAN);
        env.wetness = Some(f64::NAN);
        step(&mut env);
        assert_eq!(env.ground_wetness(), 0.0);
        assert!(env.wetness.is_none_or(f64::is_finite), "{:?}", env.wetness);
        let mut env = environment(0.5);
        env.wetness = Some(7.0);
        assert_eq!(
            after(&mut env, 1),
            1.0 - DRYING,
            "clamped to soaked, and drying from there"
        );
        assert_eq!(env.wetness, Some(1.0 - DRYING));
    }

    #[test]
    fn the_kept_wetness_is_what_the_hash_writes_and_nothing_else() {
        // Steady rain from the start: nothing is kept at any tick, so no hash moves.
        for rain in [0.0, 0.3, 1.0] {
            let mut env = environment(rain);
            after(&mut env, 1000);
            assert_eq!(apart_from_rain(&env), None, "rain {rain}");
        }
        // Soaked by the rain, which then stops: kept from that tick until the ground is dry.
        let mut env = environment(1.0);
        env.rain = 0.0;
        env.wetness = Some(1.0);
        assert_eq!(apart_from_rain(&env), Some(1.0));
        assert_eq!(settled(&mut env), 0.0);
        assert_eq!(apart_from_rain(&env), None);
    }

    #[test]
    fn a_rain_that_moves_takes_the_ground_from_where_it_stood() {
        // Soaked by steady rain, of which nothing is kept; the rain stops: the ground stays
        // soaked and dries from there.
        let before = environment(1.0);
        let mut ground = environment(0.0);
        carry_over(&before, &mut ground);
        assert_eq!(ground.wetness, Some(1.0));
        assert_eq!(after(&mut ground, 1), 1.0 - DRYING);
        let before = environment(0.0);
        // Dry under no rain; the rain comes on: the ground is still dry, and wets from there.
        let mut ground = environment(1.0);
        carry_over(&before, &mut ground);
        assert_eq!(ground.wetness, Some(0.0));
        assert_eq!(after(&mut ground, 1), WETTING);
        // A change that says the wetness, or the new rain's own value: taken as it is.
        let mut said = environment(0.0);
        said.wetness = Some(0.4);
        carry_over(&environment(1.0), &mut said);
        assert_eq!(said.wetness, Some(0.4));
        let mut soaked = environment(0.0);
        soaked.wetness = Some(0.0);
        carry_over(&environment(1.0), &mut soaked);
        assert_eq!(soaked.wetness, Some(0.0));
        // A rain that did not move changes nothing.
        let mut same = environment(1.0);
        carry_over(&environment(1.0), &mut same);
        assert_eq!(same.wetness, None);
    }

    #[test]
    fn towards_moves_by_a_step_and_never_past_the_rain() {
        assert_eq!(towards(0.0, 1.0, 0.1, 0.01), 0.1);
        assert_eq!(towards(0.95, 1.0, 0.1, 0.01), 1.0);
        assert_eq!(towards(1.0, 0.0, 0.1, 0.01), 0.99);
        assert_eq!(towards(0.005, 0.0, 0.1, 0.01), 0.0);
        assert_eq!(towards(0.4, 0.4, 0.1, 0.01), 0.4);
        // Out of the range, or no number: read as the edge, as dry.
        assert_eq!(towards(7.0, 2.0, 0.1, 0.01), 1.0);
        assert_eq!(towards(-1.0, 0.5, 0.1, 0.01), 0.1);
        assert_eq!(towards(f64::NAN, 0.5, 0.1, 0.01), 0.5);
        assert_eq!(towards(0.0, f64::NAN, 0.1, 0.01), 0.0);
        // A rate that is no step: nothing moves, and it is never the rain's own value.
        assert_eq!(towards(0.3, 0.8, 0.0, 0.0), 0.3);
        assert_eq!(towards(0.3, 0.8, f64::NAN, 0.0), 0.3);
    }
}

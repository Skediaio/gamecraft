//! The clock of the world: `clock.set`, the game master's and the builder's one command for
//! the date, the time of day and the rate the clock runs at (`docs/design/clock.md`).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use crate::world_cmds::{MOON_DOC, clock_json, date_param, probe, sky_json};
use gamecraft_world::Environment;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: clock_set_spec,
    handler: Handler::World(clock_set),
}];

fn clock_set_spec() -> CommandSpec {
    spec(
        "clock.set",
        "Set Clock",
        "Sets the clock of the world: the date, the time of day and the rate it runs at while \
         the world plays; only the fields given change, on the document or, while playing, on \
         the running world (the clock then runs on from the time given: the game master's move). \
         A world with a date has a running clock; one without runs only with a time scale other \
         than 1. The answer has the clock and the sun, the moon and the stars of the moment.",
        vec![
            param(
                "date",
                T::String,
                "The Gregorian date, YYYY-MM-DD (0001-01-01 to 9999-12-31): with one the world \
                 has a clock that runs while it plays. null clears it; the time then stands \
                 still while the world plays, unless time_scale is not 1.",
            ),
            param(
                "time_of_day_h",
                T::Number,
                "Local time, at least 0 and below 24, in the world's time zone \
                 (environment.set).",
            )
            .unit("h"),
            param(
                "time_scale",
                T::Number,
                "Game seconds per real second while the world plays, 0 to 3600: 1 is real time, \
                 60 makes a minute pass in a second, 0 freezes the clock.",
            ),
        ],
        &format!(
            "{{clock: {{date, time_of_day_h, time_scale}}, sun: {{azimuth_deg, elevation_deg}}, \
             moon: {MOON_DOC}, sidereal_deg}}"
        ),
        json!({"date": "2004-11-08", "time_of_day_h": 22}),
    )
}

fn clock_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    if !p.has("date") && !p.is_null("date") && !p.has("time_of_day_h") && !p.has("time_scale") {
        return Err(bad(
            "give at least one of `date`, `time_of_day_h` and `time_scale`",
        ));
    }
    let mut env: Environment = edit.world.environment.clone();
    if let Some(date) = date_param(&p)? {
        env.date = date;
    }
    if let Some(v) = p.f64("time_of_day_h")? {
        env.time_of_day_h = v;
    }
    if let Some(v) = p.f64("time_scale")? {
        env.time_scale = v;
    }
    // The date says the day of the year, also when it was not given now.
    if let Some(date) = env.date {
        env.day_of_year = date.day_of_year();
    }
    // The environment's own check, on an empty world, names the field for what the spec
    // cannot say (the range of the time and of the rate).
    probe(|w| w.environment = env.clone())?;
    edit.world.environment = env;
    let clock = clock_json(&edit.world.environment);
    let Value::Object(mut sky) = sky_json(&edit.world.environment) else {
        return Err(failed("the sky is not an object (a bug)"));
    };
    sky.insert("clock".into(), clock);
    Ok(Value::Object(sky))
}

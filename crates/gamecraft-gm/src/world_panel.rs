//! The world panel: the time of day, the weather, the objectives and the timers of the world
//! being directed, as rows ([`crate::attributes::Row`]) read from one `gm.overview` answer and
//! changed with the commands of the guide: `environment.set`, `objective.set`, `timer.start`
//! and `timer.stop`.

use crate::attributes::{Act, Row};
use crate::orders::round_cm;
use serde_json::{Value, json};

/// How much one step moves the time of day, hours.
pub const TIME_STEP_H: f64 = 0.5;
/// How much one step changes the rain, the mist and the clouds (each 0 to 1).
pub const WEATHER_STEP: f64 = 0.1;
/// How much one step changes the wind, metres a second.
pub const WIND_STEP_MPS: f64 = 2.0;
/// The strongest wind the panel sets, metres a second.
pub const WIND_MAX_MPS: f64 = 40.0;
/// Most objectives, and most timers, the panel lists.
pub const MAX_LISTED: usize = 12;
/// The statuses of an objective, in the order the keys walk them.
pub const STATUSES: [&str; 3] = ["open", "done", "failed"];

fn act(command: &'static str, params: Value) -> Option<Act> {
    Some(Act { command, params })
}

/// A number of the weather as a row with a step less and a step more, kept within `lo` and
/// `hi`; `wrap` walks round instead (the time of day).
fn number_row(
    label: &str,
    said: String,
    key: &str,
    now: f64,
    step: f64,
    (lo, hi): (f64, f64),
    wrap: bool,
) -> Row {
    let to = |next: f64| {
        let next = if wrap {
            let span = hi - lo;
            lo + (next - lo).rem_euclid(span)
        } else {
            next.clamp(lo, hi)
        };
        let next = round_cm(next);
        (next != round_cm(now))
            .then(|| act("environment.set", json!({ key: next })))
            .flatten()
    };
    Row {
        label: label.into(),
        value: said,
        less: to(now - step),
        more: to(now + step),
        act: None,
    }
}

/// The time of day as a clock reads it: `17:30`.
pub fn clock_text(hours: f64) -> String {
    if !hours.is_finite() {
        return "--:--".into();
    }
    let minutes = (hours.rem_euclid(24.0) * 60.0).round() as u64 % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The rows of the world panel from a `gm.overview` answer. An answer without a weather (not
/// one of `gm.overview`) gives no rows.
pub fn rows(overview: &Value) -> Vec<Row> {
    let mut rows = Vec::new();
    let Some(weather) = overview.get("weather").filter(|w| w.is_object()) else {
        return rows;
    };
    let number = |key: &str| weather.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let time = number("time_of_day_h");
    rows.push(number_row(
        "Time of day",
        clock_text(time),
        "time_of_day_h",
        time,
        TIME_STEP_H,
        (0.0, 24.0),
        true,
    ));
    for (label, key) in [
        ("Rain", "rain"),
        ("Mist", "mist"),
        ("Clouds", "cloud_cover"),
    ] {
        let now = number(key);
        rows.push(number_row(
            label,
            format!("{:.0} %", now * 100.0),
            key,
            now,
            WEATHER_STEP,
            (0.0, 1.0),
            false,
        ));
    }
    let wind = number("wind_speed_mps");
    rows.push(number_row(
        "Wind",
        format!("{wind:.0} m/s"),
        "wind_speed_mps",
        wind,
        WIND_STEP_MPS,
        (0.0, WIND_MAX_MPS),
        false,
    ));
    if let Some(sight) = weather.get("visibility_m").and_then(Value::as_f64) {
        rows.push(Row::says("Sight", format!("{sight:.0} m")));
    }
    let list = |key: &str| {
        overview
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .take(MAX_LISTED)
    };
    for objective in list("objectives") {
        let Some(id) = objective.get("id").and_then(Value::as_str) else {
            continue;
        };
        let title = objective.get("title").and_then(Value::as_str).unwrap_or(id);
        let status = objective
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("open");
        let n = STATUSES.len();
        let at = STATUSES.iter().position(|s| *s == status).unwrap_or(0);
        let to = |i: usize| {
            STATUSES
                .get(i % n)
                .and_then(|s| act("objective.set", json!({"id": id, "status": s})))
        };
        rows.push(Row {
            label: format!("Objective `{title}`"),
            value: status.into(),
            less: to(at + n - 1),
            more: to(at + 1),
            act: None,
        });
    }
    for timer in list("timers") {
        let Some(id) = timer.get("id").and_then(Value::as_str) else {
            continue;
        };
        let duration = timer
            .get("duration_s")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let state = timer.get("state").and_then(Value::as_str);
        let left = timer.get("remaining_s").and_then(Value::as_f64);
        let (value, command) = match (state, left) {
            (Some("running"), Some(left)) => {
                (format!("running, {left:.0} s left"), Some("timer.stop"))
            }
            (Some("running"), None) => ("running".to_string(), Some("timer.stop")),
            (Some("elapsed"), _) => (format!("ran out ({duration:.0} s)"), Some("timer.start")),
            (Some(_), _) => (format!("waits ({duration:.0} s)"), Some("timer.start")),
            // Nothing plays: a timer runs only in a running world.
            (None, _) => (format!("{duration:.0} s, starts in play"), None),
        };
        rows.push(Row {
            label: format!("Timer `{id}`"),
            value,
            less: None,
            more: None,
            act: command.and_then(|c| act(c, json!({"id": id}))),
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview() -> Value {
        json!({
            "weather": {"time_of_day_h": 23.75, "rain": 0.0, "mist": 0.25, "cloud_cover": 1.0,
                        "wind_speed_mps": 3.0, "visibility_m": 85.0},
            "objectives": [{"id": "gate", "title": "Cross the gate", "status": "done"}],
            "timers": [
                {"id": "bell", "duration_s": 40.0, "state": "idle", "remaining_s": null},
                {"id": "dawn", "duration_s": 90.0, "state": "running", "remaining_s": 12.4},
            ],
        })
    }

    fn row<'a>(rows: &'a [Row], label: &str) -> &'a Row {
        rows.iter().find(|r| r.label == label).unwrap()
    }

    #[test]
    fn the_weather_rows_step_within_their_range_and_the_time_walks_round() {
        let rows = rows(&overview());
        let time = row(&rows, "Time of day");
        assert_eq!(time.value, "23:45");
        assert_eq!(
            time.more.as_ref().unwrap(),
            &Act {
                command: "environment.set",
                params: json!({"time_of_day_h": 0.25})
            }
        );
        assert_eq!(
            time.less.as_ref().unwrap().params,
            json!({"time_of_day_h": 23.25})
        );
        // Dry already: no less; a step more.
        let rain = row(&rows, "Rain");
        assert_eq!(rain.value, "0 %");
        assert!(rain.less.is_none());
        assert_eq!(rain.more.as_ref().unwrap().params, json!({"rain": 0.1}));
        let clouds = row(&rows, "Clouds");
        assert!(clouds.more.is_none());
        assert_eq!(
            clouds.less.as_ref().unwrap().params,
            json!({"cloud_cover": 0.9})
        );
        assert_eq!(
            row(&rows, "Mist").more.as_ref().unwrap().params,
            json!({"mist": 0.35})
        );
        assert_eq!(
            row(&rows, "Wind").more.as_ref().unwrap().params,
            json!({"wind_speed_mps": 5.0})
        );
        assert_eq!(row(&rows, "Sight").value, "85 m");
    }

    #[test]
    fn objectives_change_status_and_timers_start_and_stop() {
        let rows = rows(&overview());
        let gate = row(&rows, "Objective `Cross the gate`");
        assert_eq!(gate.value, "done");
        assert_eq!(
            gate.more.as_ref().unwrap(),
            &Act {
                command: "objective.set",
                params: json!({"id": "gate", "status": "failed"})
            }
        );
        assert_eq!(
            gate.less.as_ref().unwrap().params,
            json!({"id": "gate", "status": "open"})
        );
        let bell = row(&rows, "Timer `bell`");
        assert_eq!(bell.value, "waits (40 s)");
        assert_eq!(
            bell.act.as_ref().unwrap(),
            &Act {
                command: "timer.start",
                params: json!({"id": "bell"})
            }
        );
        let dawn = row(&rows, "Timer `dawn`");
        assert_eq!(dawn.value, "running, 12 s left");
        assert_eq!(dawn.act.as_ref().unwrap().command, "timer.stop");
        assert_eq!(
            dawn.line(true),
            "> Timer `dawn`: running, 12 s left  [Enter]"
        );
    }

    #[test]
    fn hostile_answers_give_no_rows_and_no_panic() {
        assert!(rows(&Value::Null).is_empty());
        assert!(rows(&json!({"weather": 3})).is_empty());
        let odd = rows(&json!({
            "weather": {"time_of_day_h": "noon", "rain": null},
            "objectives": [3, {"title": "no id"}],
            "timers": {"id": "x"},
        }));
        assert_eq!(odd.len(), 5);
        assert_eq!(clock_text(f64::NAN), "--:--");
        assert_eq!(clock_text(-0.5), "23:30");
        assert_eq!(clock_text(24.0), "00:00");
        // Nothing plays: the timer says so and has no key.
        let edit = rows(&json!({
            "weather": {},
            "timers": [{"id": "bell", "duration_s": 40.0, "state": null}],
        }));
        let bell = edit.iter().find(|r| r.label == "Timer `bell`").unwrap();
        assert_eq!(bell.value, "40 s, starts in play");
        assert!(bell.act.is_none());
    }
}

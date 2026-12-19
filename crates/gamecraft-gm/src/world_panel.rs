//! The world panel: the time of day, the weather, the objectives and the timers of the world
//! being directed, as rows ([`crate::attributes::Row`]) read from one `gm.overview` answer and
//! changed with the commands of the guide: `environment.set`, `objective.set`, `timer.start`
//! and `timer.stop`. Its rows are controls ([`crate::attributes::Control`]): the weather a
//! slider each, the wind a dial with its speed beside it, an objective a segmented control, a
//! timer a button. Every word is a key of the language in use.

use crate::attributes::english;
use crate::attributes::{
    Act, Choice, Control, Number, Row, Said, Setter, button_row, choice_row, number_row,
};
use gamecraft_project::locale::Translate;
use serde_json::{Value, json};

/// How much one step moves the time of day, hours.
pub const TIME_STEP_H: f64 = 0.5;
/// How much one step changes the rain, the mist and the clouds (each 0 to 1).
pub const WEATHER_STEP: f64 = 0.1;
/// How much one step changes the wind, metres a second.
pub const WIND_STEP_MPS: f64 = 2.0;
/// The strongest wind the panel sets, metres a second.
pub const WIND_MAX_MPS: f64 = 40.0;
/// How much one press of an arrow turns the wind, degrees.
pub const WIND_TURN_DEG: f64 = 10.0;
/// Most objectives, and most timers, the panel lists.
pub const MAX_LISTED: usize = 12;
/// The statuses of an objective, in the order the keys walk them.
pub const STATUSES: [&str; 3] = ["open", "done", "failed"];

fn act(command: &'static str, params: Value) -> Option<Act> {
    Act::new(command, params)
}

/// The time of day as a clock reads it: `17:30`.
pub fn clock_text(hours: f64) -> String {
    if !hours.is_finite() {
        return "--:--".into();
    }
    let minutes = (hours.rem_euclid(24.0) * 60.0).round() as u64 % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The rows of the world panel from a `gm.overview` answer, in English (the console's and the
/// page corner's text). An answer without a weather (not one of `gm.overview`) gives no rows.
pub fn rows(overview: &Value) -> Vec<Row> {
    controls(overview, &english())
}

/// The rows of the world panel in the language `texts` gives, each with its control: the
/// time of day, the rain, the mist and the clouds a slider, the wind a dial (its direction)
/// with its speed beside it, the sight said, every objective a segmented control of its
/// statuses, every timer a button that starts or stops it.
pub fn controls(overview: &Value, texts: &dyn Translate) -> Vec<Row> {
    let mut rows = Vec::new();
    let Some(weather) = overview.get("weather").filter(|w| w.is_object()) else {
        return rows;
    };
    let number = |key: &str| weather.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let slider = |now: f64, step: f64, (lo, hi): (f64, f64), wrap, said, key| {
        Number::new(now, lo, hi, step, wrap, said, Setter::Weather(key))
    };
    let time = number("time_of_day_h");
    rows.push(number_row(
        texts.text("gm.row.time", &[]),
        slider(
            time,
            TIME_STEP_H,
            (0.0, 24.0),
            true,
            Said::Clock,
            "time_of_day_h",
        ),
        texts,
    ));
    for (label, key) in [
        ("gm.row.rain", "rain"),
        ("gm.row.mist", "mist"),
        ("gm.row.clouds", "cloud_cover"),
    ] {
        let now = number(key);
        rows.push(number_row(
            texts.text(label, &[]),
            slider(now, WEATHER_STEP, (0.0, 1.0), false, Said::Percent, key),
            texts,
        ));
    }
    // The wind: a dial the pointer turns (the arrows step it by a tenth of a turn), with
    // the speed beside it. The keys turn the dial.
    let turn = slider(
        number("wind_direction_deg"),
        WIND_TURN_DEG,
        (0.0, 360.0),
        true,
        Said::Degrees,
        "wind_direction_deg",
    );
    let speed = Box::new(slider(
        number("wind_speed_mps"),
        WIND_STEP_MPS,
        (0.0, WIND_MAX_MPS),
        false,
        Said::Speed,
        "wind_speed_mps",
    ));
    let value = speed.said(speed.now, texts);
    let less = turn.act(turn.stepped(-1, false));
    let more = turn.act(turn.stepped(1, false));
    rows.push(Row {
        label: texts.text("gm.row.wind", &[]),
        value,
        less,
        more,
        act: None,
        control: Some(Control::Dial { turn, speed }),
        hint: None,
        sides: None,
    });
    if let Some(sight) = weather.get("visibility_m").and_then(Value::as_f64) {
        rows.push(Row::says(
            texts.text("gm.row.sight", &[]),
            texts.text("gm.value.sight", &[("sight", json!(format!("{sight:.0}")))]),
        ));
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
        let label = texts.text("gm.row.objective", &[("title", json!(title))]);
        let choices = STATUSES
            .iter()
            .map(|s| Choice {
                word: texts.text(&format!("gm.status.{s}"), &[]),
                acts: vec![Act {
                    command: "objective.set".into(),
                    params: json!({"id": id, "status": s}),
                }],
            })
            .collect();
        let lit = STATUSES.iter().position(|s| *s == status);
        rows.push(choice_row(label, status.into(), choices, lit));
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
        let seconds = |s: f64| json!(format!("{s:.0}"));
        let label = texts.text("gm.row.timer", &[("id", json!(id))]);
        let (value, command) = match (state, left) {
            (Some("running"), Some(left)) => (
                texts.text("gm.value.timer.running", &[("s", seconds(left))]),
                Some("timer.stop"),
            ),
            (Some("running"), None) => (
                texts.text("gm.value.timer.running_only", &[]),
                Some("timer.stop"),
            ),
            (Some("elapsed"), _) => (
                texts.text("gm.value.timer.elapsed", &[("s", seconds(duration))]),
                Some("timer.start"),
            ),
            (Some(_), _) => (
                texts.text("gm.value.timer.waits", &[("s", seconds(duration))]),
                Some("timer.start"),
            ),
            // Nothing plays: a timer runs only in a running world.
            (None, _) => (
                texts.text("gm.value.timer.edit", &[("s", seconds(duration))]),
                None,
            ),
        };
        rows.push(button_row(
            label,
            value,
            command.and_then(|c| act(c, json!({"id": id}))),
        ));
    }
    rows
}

/// A quick move of a pack's `menus/game-master.json`: a button at the end of the world
/// panel that sends the command its item names (`docs/design/game-master-ui.md`, §4 *Quick
/// moves*).
#[derive(Clone, Debug, PartialEq)]
pub struct QuickMove {
    /// Its words, in the language in use.
    pub label: String,
    /// What a click (or Enter) sends.
    pub act: Act,
}

/// Most quick moves the world panel lists (a menu has at most 96 items in all).
pub const MAX_QUICK_MOVES: usize = 16;

/// The id of the menu a pack gives the game master's quick moves in.
pub const MENU_ID: &str = "game-master";

/// The quick moves of `menu`, a `menu.get` answer for [`MENU_ID`]: one per button of its first
/// screen whose operation is a command, in the file's order. A menu of another shape gives
/// none: the project's open checked the file, and what it says is all there is to read.
pub fn quick_moves(menu: &Value, texts: &dyn Translate) -> Vec<QuickMove> {
    let items = menu
        .get("screens")
        .and_then(Value::as_array)
        .and_then(|screens| screens.first())
        .and_then(|screen| screen.get("columns"))
        .and_then(Value::as_array)
        .map(|columns| {
            columns
                .iter()
                .filter_map(|column| column.get("items").and_then(Value::as_array))
                .flatten()
        })
        .into_iter()
        .flatten();
    items
        .filter(|item| item.get("kind").and_then(Value::as_str) == Some("button"))
        .filter_map(|item| {
            let act = item.get("act")?;
            if act.get("op").and_then(Value::as_str) != Some("command") {
                return None;
            }
            let label = words(item.get("text")?, texts)?;
            let command = act.get("command").and_then(Value::as_str)?;
            let params = act.get("params").cloned().unwrap_or_else(|| json!({}));
            Some(QuickMove {
                label,
                act: Act::new(command, params)?,
            })
        })
        .take(MAX_QUICK_MOVES)
        .collect()
}

/// The words of a menu item's `text`: a key of the language files with its arguments (each a
/// scalar), or the text as written.
fn words(text: &Value, texts: &dyn Translate) -> Option<String> {
    match text {
        Value::String(literal) => Some(literal.clone()),
        Value::Object(map) => {
            let key = map.get("key").and_then(Value::as_str)?;
            let args: Vec<(&str, Value)> = map
                .get("args")
                .and_then(Value::as_object)
                .map(|args| {
                    args.iter()
                        .map(|(name, value)| (name.as_str(), value.clone()))
                        .collect()
                })
                .unwrap_or_default();
            Some(texts.text(key, &args))
        }
        _ => None,
    }
}

/// The rows of the quick moves `moves` under the world panel's own: a button each, its word
/// the move's, a click or Enter sending its command.
pub fn quick_rows(moves: &[QuickMove], texts: &dyn Translate) -> Vec<Row> {
    moves
        .iter()
        .map(|r#move| {
            button_row(
                texts.text("gm.row.quick_move", &[]),
                r#move.label.clone(),
                Some(r#move.act.clone()),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_project::Catalog;

    fn overview() -> Value {
        json!({
            "weather": {"time_of_day_h": 23.75, "rain": 0.0, "mist": 0.25, "cloud_cover": 1.0,
                        "wind_speed_mps": 3.0, "wind_direction_deg": 250.0, "visibility_m": 85.0},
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
                command: "environment.set".into(),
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
                command: "objective.set".into(),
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
                command: "timer.start".into(),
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

    #[test]
    fn the_weather_is_sliders_and_the_wind_a_dial() {
        // Each number of the weather is a slider sending `environment.set`; the wind is a dial
        // for its direction with a slider for its speed beside it.
        let rows = controls(&overview(), &english());
        let Some(Control::Slider(time)) = &row(&rows, "Time of day").control else {
            panic!("the time is a slider");
        };
        assert!(time.wrap);
        assert_eq!(
            time.act(time.stepped(1, false)).unwrap().params,
            json!({"time_of_day_h": 0.25})
        );
        let Some(Control::Slider(rain)) = &row(&rows, "Rain").control else {
            panic!("the rain is a slider");
        };
        assert_eq!(
            (rain.now, rain.hi, rain.step, rain.wrap),
            (0.0, 1.0, 0.1, false)
        );
        assert_eq!(
            rain.act(rain.at_share(1.0)).unwrap().params,
            json!({"rain": 1.0})
        );
        let Some(Control::Dial { turn, speed }) = &row(&rows, "Wind").control else {
            panic!("the wind is a dial: {:?}", row(&rows, "Wind").control);
        };
        assert_eq!(
            (turn.now, turn.hi, turn.step, turn.wrap),
            (250.0, 360.0, 10.0, true)
        );
        // The keys turn it; north of 360 is north again.
        assert_eq!(turn.stepped(1, false), 260.0);
        assert_eq!(
            turn.act(350.0 + 10.0).unwrap().params,
            json!({"wind_direction_deg": 0.0})
        );
        assert_eq!(
            row(&rows, "Wind").more.as_ref().unwrap().params,
            json!({"wind_direction_deg": 260.0})
        );
        assert_eq!(
            row(&rows, "Wind").less.as_ref().unwrap().params,
            json!({"wind_direction_deg": 240.0})
        );
        // The speed beside it: 0 to 40, a step of 2.
        assert_eq!(
            (speed.now, speed.lo, speed.hi, speed.step),
            (3.0, 0.0, 40.0, 2.0)
        );
        assert_eq!(
            speed.act(5.0).unwrap().params,
            json!({"wind_speed_mps": 5.0})
        );
        assert_eq!(speed.share(10.0), 0.25);
        assert_eq!(turn.said(turn.now, &english()), "250°");
        assert_eq!(row(&rows, "Wind").value, "3 m/s");
        assert!(matches!(
            row(&rows, "Sight").control,
            Some(Control::Readout)
        ));
    }

    #[test]
    fn an_objective_is_a_segmented_control_and_a_timer_a_button() {
        let rows = controls(&overview(), &english());
        let Some(Control::Segmented { choices, lit }) =
            &row(&rows, "Objective `Cross the gate`").control
        else {
            panic!("an objective is a segmented control");
        };
        let words: Vec<&str> = choices.iter().map(|c| c.word.as_str()).collect();
        assert_eq!(words, ["open", "done", "failed"]);
        assert_eq!(*lit, Some(1));
        assert_eq!(
            choices[0].acts[0].params,
            json!({"id": "gate", "status": "open"})
        );
        let Some(Control::Button { act: start }) = &row(&rows, "Timer `bell`").control else {
            panic!("a timer is a button");
        };
        assert_eq!(start.command, "timer.start");
        let Some(Control::Button { act: stop }) = &row(&rows, "Timer `dawn`").control else {
            panic!("a running timer is a button");
        };
        assert_eq!(stop.command, "timer.stop");
        // Nothing plays: only said.
        let edit = controls(
            &json!({"weather": {}, "timers": [{"id": "bell", "duration_s": 40.0, "state": null}]}),
            &english(),
        );
        let bell = edit.iter().find(|r| r.label == "Timer `bell`").unwrap();
        assert!(matches!(bell.control, Some(Control::Readout)));
        assert!(bell.act.is_none());
    }

    #[test]
    fn the_words_are_keys_of_the_language() {
        let dutch = (&Catalog::engine(), "nl-BE".to_string());
        let rows = controls(&overview(), &dutch);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Tijdstip",
                "Regen",
                "Mist",
                "Wolken",
                "Wind",
                "Zicht",
                "Doel `Cross the gate`",
                "Timer `bell`",
                "Timer `dawn`"
            ]
        );
        assert_eq!(row(&rows, "Wind").value, "3 m/s");
        let Some(Control::Segmented { choices, .. }) = &row(&rows, "Doel `Cross the gate`").control
        else {
            panic!("een doel");
        };
        let words: Vec<&str> = choices.iter().map(|c| c.word.as_str()).collect();
        assert_eq!(words, ["open", "gedaan", "mislukt"]);
        assert_eq!(row(&rows, "Timer `dawn`").value, "loopt, nog 12 s");
    }

    #[test]
    fn the_quick_moves_are_the_command_buttons_of_the_pack_s_game_master_menu() {
        let english = english();
        let dutch = (&Catalog::engine(), "nl-BE".to_string());
        // A `menu.get` answer: the first screen's buttons whose operation is a command, in
        // the file's order; a button that does something else and other kinds are not moves.
        let button = |id: &str, text: Value, act: Value| json!({"kind": "button", "id": id, "text": text, "act": act});
        let menu = json!({"id": MENU_ID, "screens": [{"id": "game-master", "columns": [
            {"items": [
                button("noon", json!("Noon"), json!({"op": "command", "command": "environment.set", "params": {"time_of_day_h": 12, "rain": 0}})),
                button("back", json!("Back"), json!({"op": "resume"})),
                json!({"kind": "slider", "bus": "music"}),
                button("storm", json!({"key": "gm.row.quick_move"}), json!({"op": "command", "command": "environment.set", "params": {"rain": 0.9}}))
            ]},
            {"items": [button("dawn", json!({"key": "gm.panel.world"}), json!({"op": "command", "command": "clock.set"}))]}
        ]}]});
        let moves = quick_moves(&menu, &english);
        assert_eq!(
            moves,
            [
                QuickMove {
                    label: "Noon".into(),
                    act: Act {
                        command: "environment.set".into(),
                        params: json!({"time_of_day_h": 12, "rain": 0})
                    }
                },
                QuickMove {
                    label: "quick move".into(),
                    act: Act {
                        command: "environment.set".into(),
                        params: json!({"rain": 0.9})
                    }
                },
                QuickMove {
                    label: "world".into(),
                    act: Act {
                        command: "clock.set".into(),
                        params: json!({})
                    }
                },
            ]
        );
        // The words are keys of the language in use.
        let moves_nl = quick_moves(&menu, &dutch);
        assert_eq!(moves_nl[1].label, "snelle zet");
        assert_eq!(moves_nl[2].label, "wereld");
        // The rows: a button each, its label the panel's and its value the move's word; a
        // click or Enter sends the move's command.
        let rows = quick_rows(&moves_nl, &dutch);
        assert_eq!(rows.len(), 3);
        for (r, r#move) in rows.iter().zip(&moves_nl) {
            assert_eq!(r.label, "snelle zet");
            assert_eq!(r.value, r#move.label);
            assert_eq!(r.act.as_ref(), Some(&r#move.act));
            assert!(matches!(
                r.control,
                Some(crate::attributes::Control::Button { .. })
            ));
        }
        // A menu of another shape gives none, whatever is missing: no panic. (What a command
        // names is the project's open's to check: a file that opened says plain, known ids.)
        for wrong in [
            json!({}),
            json!({"screens": []}),
            json!({"screens": [{"columns": "x"}]}),
            json!({"screens": [{"columns": [{"items": [{"kind": "button", "text": "x", "act": {"op": "command"}}]}]}]}),
            json!({"screens": [{"columns": [{"items": [{"kind": "button", "text": {"key": 4}, "act": {"op": "command", "command": "clock.set"}}]}]}]}),
        ] {
            assert!(quick_moves(&wrong, &english).is_empty(), "{wrong}");
        }
        // At most sixteen.
        let many: Vec<Value> = (0..20)
            .map(|i| {
                button(
                    &format!("b{i}"),
                    json!("x"),
                    json!({"op": "command", "command": "clock.set"}),
                )
            })
            .collect();
        let many = json!({"screens": [{"columns": [{"items": many}]}]});
        assert_eq!(quick_moves(&many, &english).len(), MAX_QUICK_MOVES);
        assert_eq!(MENU_ID, "game-master");
    }
}

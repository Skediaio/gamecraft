//! `view.loading` and `view.render {loading}` (`docs/design/hud.md`, *Loading screens*): what
//! a window's loading is, and a picture of a loading screen at a progress the request gives,
//! without loading a world: the preview a game's author takes of its own screen.

use crate::host::LoadingRequest;
use gamecraft_engine::Session;
use gamecraft_project::loading::{Progress, Stage, Tracker};
use serde_json::{Map, Value, json};

/// The fields of `view.render`'s `loading`.
const FIELDS: [&str; 8] = [
    "screen",
    "stage",
    "done",
    "total",
    "fraction",
    "error",
    "title",
    "elapsed_s",
];

/// The stages as an error lists them.
fn stage_names() -> String {
    Stage::ALL
        .iter()
        .map(|s| s.id())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reads `view.render`'s `loading`: `{screen?, stage?, done?, total?, fraction?, error?,
/// title?, elapsed_s?}`. The screen is the project's of that id (else its default); the
/// fraction, when not given, is what a window opening a world would show at that stage. An
/// error names the field and the values allowed.
pub(crate) fn request(session: &Session, value: &Value) -> Result<LoadingRequest, String> {
    let empty = Map::new();
    let map = match value {
        Value::Object(map) => map,
        Value::Bool(true) => &empty,
        other => {
            return Err(format!(
                "`loading` must be an object {{screen, stage, done, total, fraction, error, \
                 title, elapsed_s}} or true, got {other}"
            ));
        }
    };
    if let Some(unknown) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!(
            "`loading.{unknown}` is not a field; the fields are {}",
            FIELDS.join(", ")
        ));
    }
    let text = |name: &str| -> Result<Option<String>, String> {
        match map.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.chars().count() <= 400 => Ok(Some(s.clone())),
            Some(Value::String(_)) => Err(format!(
                "`loading.{name}` is longer than 400 characters; give a shorter text"
            )),
            Some(other) => Err(format!("`loading.{name}` must be text, got {other}")),
        }
    };
    let count = |name: &str| -> Result<u64, String> {
        match map.get(name) {
            None | Some(Value::Null) => Ok(0),
            Some(v) => v.as_u64().filter(|n| *n <= 1_000_000_000).ok_or_else(|| {
                format!("`loading.{name}` must be a whole number from 0 to 1000000000, got {v}")
            }),
        }
    };
    let screen_id = text("screen")?;
    if let Some(id) = &screen_id
        && session.loading_screens().get(id).is_none()
    {
        return Err(format!(
            "`loading.screen`: no loading screen {id:?}; the project has {}",
            session.loading_screens().ids().join(", ")
        ));
    }
    let stage = match text("stage")? {
        None => Stage::Plants,
        Some(id) => Stage::parse(&id).ok_or_else(|| {
            format!(
                "`loading.stage`: {id:?} is not a stage; the stages are {}",
                stage_names()
            )
        })?,
    };
    let done = count("done")?;
    let total = count("total")?;
    if done > total && total > 0 {
        return Err(format!(
            "`loading.done` {done} is more than `loading.total` {total}; give at most {total}"
        ));
    }
    let elapsed_ms = match map.get("elapsed_s") {
        None | Some(Value::Null) => 0.0,
        Some(v) => v
            .as_f64()
            .filter(|s| s.is_finite() && (0.0..=86_400.0).contains(s))
            .map(|s| s * 1000.0)
            .ok_or_else(|| format!("`loading.elapsed_s` must be 0 to 86400 seconds, got {v}"))?,
    };
    let mut tracker = Tracker::new(&[Stage::Files, Stage::Plan, Stage::Plants, Stage::Scene]);
    tracker.report(stage, done, total, elapsed_ms);
    let mut progress: Progress = tracker.progress().clone();
    if let Some(v) = map.get("fraction").filter(|v| !v.is_null()) {
        progress.fraction = v
            .as_f64()
            .filter(|f| f.is_finite() && (0.0..=1.0).contains(f))
            .ok_or_else(|| format!("`loading.fraction` must be 0 to 1, got {v}"))?;
    }
    progress.error = text("error")?;
    // How the screen says it can be left (`loading.leave`): as a join's screen does with
    // `Escape / Pad B`; `null` (left out) for a screen that cannot be left.
    progress.leaving = text("leave")?;
    let title = match text("title")? {
        Some(t) => t,
        None => session.current_world().name.clone(),
    };
    Ok(LoadingRequest {
        screen: session.loading_screen(screen_id.as_deref()),
        progress,
        title,
    })
}

/// What a picture of a loading screen says of it: the screen, the stage, the fraction and
/// how many of its widgets are drawn.
pub(crate) fn info(request: &LoadingRequest, session: &Session) -> Value {
    let texts = session.catalog_texts();
    let drawn = request
        .screen
        .shown(&request.progress, &request.title, &texts)
        .iter()
        .filter(|s| s.drawn)
        .count();
    json!({
        "screen": request.screen.id,
        "stage": request.progress.stage.id(),
        "fraction": request.progress.fraction,
        "error": request.progress.error,
        "drawn": drawn,
    })
}

/// What `view.loading` answers on a host without a window: nothing loads, and the screen a
/// window would show, with the sentences of the files that could not be read.
pub(crate) fn headless(session: &Session) -> Value {
    let catalog = session.loading_screens();
    let mut out = Progress::default().to_json(false);
    if let Value::Object(map) = &mut out {
        map.insert("window".into(), json!(false));
        map.insert("screen".into(), json!(catalog.chosen(None).id));
        map.insert("screens".into(), json!(catalog.ids()));
        map.insert("problems".into(), json!(catalog.problems));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_fields_name_the_field_and_good_ones_make_a_request() {
        let session = Session::new(gamecraft_world::World::new("loading", 1));
        for (value, field) in [
            (json!({"stage": "nap"}), "loading.stage"),
            (json!({"done": -1}), "loading.done"),
            (json!({"done": 5, "total": 2}), "loading.done"),
            (json!({"fraction": 2.0}), "loading.fraction"),
            (json!({"screen": "nope"}), "loading.screen"),
            (json!({"colour": 1}), "loading.colour"),
            (json!({"elapsed_s": "soon"}), "loading.elapsed_s"),
            (json!(3), "`loading`"),
        ] {
            let err = request(&session, &value).err().unwrap_or_default();
            assert!(err.contains(field), "{value}: {err}");
        }
        let r = request(
            &session,
            &json!({"stage": "plants", "done": 212, "total": 560, "title": "Spoilbank"}),
        );
        let Ok(r) = r else {
            panic!("a good request is refused");
        };
        assert_eq!(r.progress.stage, Stage::Plants);
        assert_eq!(r.progress.count().as_deref(), Some("212 / 560"));
        assert!(r.progress.fraction > 0.0 && r.progress.fraction < 1.0);
        let info = info(&r, &session);
        assert_eq!(info["screen"], "default");
        assert!(info["drawn"].as_u64().unwrap_or(0) >= 4, "{info}");
        assert_eq!(headless(&session)["loading"], false);
    }
}

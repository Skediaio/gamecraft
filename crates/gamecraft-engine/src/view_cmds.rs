//! How the world is seen when it is played in a window: `view.set`. The rule itself is the
//! world's ([`gamecraft_world::View`]): the window honours it, a picture is free.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::View;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: view_set_spec,
    handler: Handler::World(view_set),
}];

fn view_set_spec() -> CommandSpec {
    spec(
        "view.set",
        "Set View",
        "Sets how the world is seen when it is played in a window: the view the window starts \
         in, whether the third person may be chosen and whether the first person draws a \
         crosshair; only the fields given change. A world that forbids the third person starts \
         in the first person. A picture (view.render) is taken from anywhere, whatever this says.",
        vec![
            param(
                "start",
                T::String,
                "The view a window starts in, and starts in again when it restarts: \
                 \"first_person\" (the character's eyes) or \"third_person\" (behind and above \
                 it; the default).",
            )
            .allowed(&["first_person", "third_person"]),
            param(
                "third_person",
                T::Boolean,
                "Whether a player may choose the third person (F1, `--view third`); false for a \
                 game seen through its characters' eyes only. Default true.",
            ),
            param(
                "crosshair",
                T::Boolean,
                "Whether the first person draws a crosshair. Default true.",
            ),
        ],
        "{view: {start, third_person, crosshair}}",
        json!({"start": "first_person", "third_person": false}),
    )
}

fn view_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let mut view = edit.world.view;
    if let Some(start) = p.str("start")? {
        view.start = gamecraft_world::ViewMode::from_name(start).ok_or_else(|| {
            bad(format!(
                "`start` must be \"first_person\" or \"third_person\", got {start:?}"
            ))
        })?;
    }
    if let Some(allowed) = p.bool("third_person")? {
        view.third_person = allowed;
    }
    if let Some(drawn) = p.bool("crosshair")? {
        view.crosshair = drawn;
    }
    view.validate().map_err(|e| bad(e.to_string()))?;
    edit.world.view = view;
    Ok(json!({ "view": view_json(&view) }))
}

/// The view as JSON, every field shown (a file leaves out the defaults).
pub(crate) fn view_json(view: &View) -> Value {
    json!({
        "start": view.start.name(),
        "third_person": view.third_person,
        "crosshair": view.crosshair,
    })
}

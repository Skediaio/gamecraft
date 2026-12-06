//! How the world is seen when it is played in a window: `view.set`. The rule itself is the
//! world's ([`gamecraft_world::View`]); its `turn_based` says the game is played in turns
//! (`docs/design/turns.md`). The game
//! master's switch of the rule turns an extension on (`gamecraft-gm`); the commands that mode
//! sends are the existing `gm.*` ones.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::{VIEW_FOV_DEFAULT_DEG, View};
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
         in, whether the third person may be chosen, whether the first person draws a crosshair, \
         how wide the player's camera sees, whether the window has the game master's mode and
         whether the game is played in turns; only the fields given change. A world that forbids the third person starts in the first \
         person. The world camera recipe is managed by camera.set and camera.clear.",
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
            param(
                "fov_y_deg",
                T::Number,
                &format!(
                    "The default vertical field of view for player cameras and perspective \
                     camera recipes, 30 to 120 degrees. Default {VIEW_FOV_DEFAULT_DEG}. A camera \
                     recipe can set its own fov_deg. The player's `--fov` or `?fov=` takes \
                     priority in perspective first- and third-person window views. Pictures \
                     with explicit camera numbers use the field of view they are given."
                ),
            )
            .unit("degrees"),
            param(
                "game_master",
                T::Boolean,
                "Whether the window has the game master's mode (gamecraft-gm): a bound key then \
                 switches between playing and directing the running world with a free camera, \
                 the mouse selecting and ordering, and the gm.* commands (docs/guide/ \
                 game-master.md). Default false: a world that says nothing about it has no game \
                 master in its window. A window built without the extension ignores the switch.",
            ),
            param(
                "hud_profiles",
                T::Array,
                "The ids of the HUD profiles a window may choose among (`hud.list` shows the \
                 ones the packs give; `builtin` is the engine's own); an empty list allows \
                 them all. A server that forces realism lists one. The choice itself is the \
                 window's (`hud.set`), outside the document and the hash.",
            ),
            param(
                "turn_based",
                T::Boolean,
                "Whether the game is played in turns (docs/design/turns.md). While playing, \
                 the simulation then advances a tick only for an input record that changed (a \
                 move) and never by the clock: a window steps when the player's input changes, \
                 sim.step gives one tick at the most and only for a changed record, and the last \
                 turns are kept for sim.undo. Default false: the simulation steps 60 ticks a \
                 second. A mod may turn it on with `view.set {turn_based: true}`, in a \
                 `world.json` as here.",
            ),
        ],
        "{view: {start, third_person, crosshair, game_master, hud_profiles?, fov_y_deg?, camera?, \
turn_based?}}",
        json!({"start": "first_person", "third_person": false, "fov_y_deg": 75}),
    )
}

fn view_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let mut view = edit.world.view.clone();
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
    if let Some(degrees) = p.f64("fov_y_deg")? {
        view.fov_y_deg = degrees;
    }
    if let Some(on) = p.bool("game_master")? {
        view.game_master = on;
    }
    if let Some(on) = p.bool("turn_based")? {
        view.turn_based = on;
    }
    if let Some(value) = p.value("hud_profiles") {
        let patch = json!({ "hud_profiles": value });
        view.hud_profiles = View::read(&patch)
            .map_err(|why| bad(format!("`hud_profiles`: {why}")))?
            .hud_profiles;
    }
    view.validate().map_err(|e| bad(e.to_string()))?;
    let said = view_json(&view);
    edit.world.view = view;
    Ok(json!({ "view": said }))
}

/// The view as JSON, every field shown (a file leaves out the defaults).
pub(crate) fn view_json(view: &View) -> Value {
    let mut out = json!({
        "start": view.start.name(),
        "third_person": view.third_person,
        "crosshair": view.crosshair,
        "game_master": view.game_master,
    });
    // Only when narrowed: a world that says nothing keeps the answer it always had.
    if !view.hud_profiles.is_empty()
        && let Some(map) = out.as_object_mut()
    {
        map.insert("hud_profiles".into(), json!(view.hud_profiles));
    }
    // The field of view too: shown only where a world sets it.
    if !view.fov_is_default()
        && let Some(map) = out.as_object_mut()
    {
        map.insert("fov_y_deg".into(), json!(view.fov_y_deg));
    }
    if let Some(camera) = &view.camera
        && let Some(map) = out.as_object_mut()
    {
        map.insert("camera".into(), json!(camera));
    }
    // Turn-based play too: said only where a world asks for it.
    if view.turn_based
        && let Some(map) = out.as_object_mut()
    {
        map.insert("turn_based".into(), json!(true));
    }
    out
}

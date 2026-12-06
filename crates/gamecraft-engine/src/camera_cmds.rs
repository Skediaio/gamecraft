//! Commands for the world-level camera recipe.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::{CameraTarget, WorldCamera};
use serde_json::{Value, json};

pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: camera_set_spec,
        handler: Handler::World(camera_set),
    },
    Registration {
        spec: camera_get_spec,
        handler: Handler::Query(camera_get),
    },
    Registration {
        spec: camera_clear_spec,
        handler: Handler::World(camera_clear),
    },
];

const RESULT: &str = "{camera: object|null}";

fn camera_set_spec() -> CommandSpec {
    spec(
        "camera.set",
        "Set Camera",
        "Replaces the camera recipe for the document or running world. Omitted fields take their defaults.",
        vec![
            param("mode", T::String, "How to position the camera. Default third_person.")
                .allowed(&["first_person", "third_person", "fixed", "follow", "top_down"])
                .default(json!("third_person")),
            param("projection", T::String, "How to project world space onto the screen. Default perspective.")
                .allowed(&["perspective", "orthographic"])
                .default(json!("perspective")),
            param("fov_deg", T::Number, "Perspective vertical field of view, 5 to 150 degrees. Defaults to view.fov_y_deg (70 when unset).")
                .unit("deg"),
            param("height_m", T::Number, "Orthographic vertical span, 0.001 to 1,000,000 metres. Default 20.")
                .unit("m"),
            param("near_m", T::Number, "Near clipping distance, 0.001 to 1000 metres. Default 0.1.")
                .unit("m").default(json!(0.1)),
            param("far_m", T::Number, "Far clipping distance, at least 0.001 metres beyond near and at most 1,000,000 metres. Default 10,000.")
                .unit("m").default(json!(10000.0)),
            param("position", T::Point3, "Fixed eye position. Default [0, 5, 10]. All point and offset components are in metres, within ±1,000,000.")
                .unit("m"),
            param("look_at", T::Point3, "Fixed point of interest, at least 0.001 metres from position. Omit to use yaw, pitch and roll.")
                .unit("m"),
            param("yaw_deg", T::Number, "Fixed heading, -180 to 180 degrees. Default 0.")
                .unit("deg"),
            param("pitch_deg", T::Number, "Fixed tilt, -90 to 90 degrees, positive upward. Default 0.")
                .unit("deg"),
            param("roll_deg", T::Number, "Fixed rotation about the viewing direction, -180 to 180 degrees. Default 0.")
                .unit("deg"),
            param("target", T::Entity, "Entity id or name. Required for follow and top_down, stored as its stable id."),
            param("offset", T::Point3, "Offset from the target. Default [0, 0, 6] for follow and [0, 0, 0] for top_down.")
                .unit("m"),
            param("follow_height_m", T::Number, "Height added to the offset, 0.001 to 1,000,000 metres. Default 4 for follow and 20 for top_down.")
                .unit("m"),
            param("turn_with_entity", T::Boolean, "Rotate the offset and top-down heading with the entity. Default false."),
            param("look", T::String, "How much look input (the mouse's motion, the stick's look axes) turns. `free`: the view of a player camera, the character's facing and its aim's tilt; `yaw`: the character's heading only, or the head's while free look is held, the aim's tilt untouched; `none`: nothing, and the window leaves the pointer free. Default free for first_person and third_person, none for fixed, follow and top_down.")
                .allowed(&["free", "yaw", "none"]),
        ],
        RESULT,
        json!({"mode": "fixed", "position": [0, 5, 10], "look_at": [0, 0, 0]}),
    )
}

fn camera_get_spec() -> CommandSpec {
    spec(
        "camera.get",
        "Get Camera",
        "Returns the camera recipe from the document or running world, or null when absent.",
        vec![],
        RESULT,
        json!({}),
    )
    .query()
}

fn camera_clear_spec() -> CommandSpec {
    spec(
        "camera.clear",
        "Clear Camera",
        "Clears the world camera recipe and restores the usual player camera and framing.",
        vec![],
        RESULT,
        json!({}),
    )
}

fn camera_set(edit: &mut Edit<'_>, params: Params<'_>) -> Result<Value, CommandError> {
    let given = Value::Object(params.map_of().cloned().unwrap_or_default());
    let mut camera = WorldCamera::read(&given).map_err(bad)?;
    if let Some(id) = params
        .entity_named("target", &edit.world)
        .map_err(|why| bad(format!("camera.target: {why}")))?
    {
        camera.target = Some(CameraTarget::Id(id));
    }
    let result = json!({"camera": camera});
    edit.world.view.camera = Some(camera);
    Ok(result)
}

fn camera_get(session: &Session, _: Params<'_>) -> Result<Value, CommandError> {
    Ok(json!({"camera": session.current_world().view.camera}))
}

fn camera_clear(edit: &mut Edit<'_>, _: Params<'_>) -> Result<Value, CommandError> {
    edit.world.view.camera = None;
    Ok(json!({"camera": null}))
}

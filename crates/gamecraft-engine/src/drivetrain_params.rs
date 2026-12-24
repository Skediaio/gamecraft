//! The `drivetrain`, `brakes`, `steering` and `tracks` blocks of `vehicle.add` and
//! `vehicle.set` as parameters (`docs/design/vehicle-dynamics.md`, *Step 3* and *Tracks*):
//! read from the command's JSON object the way
//! the file format reads a document, so a block is written the same in both. A field that is
//! not the block's is refused with the nearest, a value of the wrong shape naming its field
//! all the way down, and a number out of its range by the document's check, which names the
//! field the same way.

use crate::error::{CommandError, bad};
use crate::spec::nearest;
use crate::vehicle_cmds::kind;
use gamecraft_world::{Brakes, Drivetrain, Steering, Tracks};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The `drivetrain` parameter of the vehicle commands.
pub(crate) const DRIVETRAIN_PARAM_DOC: &str = "The drivetrain, when the engine is a torque \
    curve over a clutch, a gearbox and differentials instead of a force (design/\
    vehicle-dynamics.md, Step 3): {engine: {torque_curve: [{rpm, torque_nm}], idle_rpm?, \
    limiter_rpm?, inertia_kg_m2?, braking_nm?}, clutch: {torque_nm?}, gearbox: {ratios?, \
    reverse?, final_drive?, mode?, shift_up_rpm?, shift_down_rpm?, shift_time_s?}, axles?: \
    [{wheels, differential?}], transfer?}. `{}` is a small car's: an engine whose curve \
    gives 130 N·m at 3000 rpm and 92 at its limiter of 6500 rpm, from an idle of 800, a \
    flywheel of 0.2 kg·m² and 40 N·m of engine braking; a clutch of 300 N·m; five gears \
    (3.5, 2.0, 1.4, 1.0, 0.8) and a final drive of 3.9, shifting by itself at 85 and 25 \
    percent of the way from the idle to the limiter, in 0.25 s; and the wheels with `drive` \
    true, those at the same place along the vehicle on one axle, each with an open \
    differential. Its fields: `torque_curve` 1 to 32 points of `rpm` 100 to 20000 and \
    `torque_nm` 0 to 10000, rising with the speed; `idle_rpm` and `limiter_rpm` within the \
    curve; `inertia_kg_m2` 0.01 to 20; `braking_nm` 0 to 5000. The clutch's `torque_nm` 1 \
    to 1e5: what it holds before it slips. The gearbox's `ratios` 1 to 16 of 0.1 to 15, \
    lowest first; `reverse` the first gear's; `final_drive` 0.1 to 15; `mode` automatic or \
    manual (then `gear_up` and `gear_down` shift, once a press); `shift_up_rpm` and \
    `shift_down_rpm` between the idle and the limiter, the one above the other; \
    `shift_time_s` 0.05 to 2. An axle's `wheels` are the places of one or two driven wheels \
    in `wheels`, such as [2, 3]; its `differential` is {kind?, bias_ratio?, lockable?}: \
    `kind` open, locked or limited_slip, `bias_ratio` 1 to 20 (2) of a limited-slip one, \
    `lockable` true lets `diff_lock` lock it while driving. `transfer` is the differential \
    between the axles, when there are two or more, the same shape without `lockable`. \
    Throttle is then a share of the curve and the brakes a torque (`brakes`). null takes \
    the block away. A field that is not the block's is refused with the nearest; a number \
    out of its range by the document's check, by name.";

/// The `brakes` parameter of the vehicle commands.
pub(crate) const BRAKES_PARAM_DOC: &str = "The brakes as a torque on each wheel \
    (design/vehicle-dynamics.md, Step 3): {torque_nm?, bias?, front_wheels?, \
    handbrake_wheels?, handbrake_torque_nm?, parking_brake?}. `torque_nm` 1 to 1e5, the brake torque of a \
    front wheel at full `brake` (left out, 900: a small car stops in 0.7 g). `bias` 0.1 to \
    0.9, the front's share of the whole (left out, 0.65; 0.5 splits evenly, as \
    `brake_force_n` does, which locks the rear first under a stop): the other wheels share \
    the rest. `front_wheels` are the places of the front wheels in `wheels`, such as [0, 1] \
    (left out: the wheels that steer; a bias other than 0.5 needs one or the other). \
    `handbrake_wheels` are the \
    places of the wheels the handbrake holds (left out, the wheels furthest back), and \
    `handbrake_torque_nm` 0 \
    to 1e5 what it holds each with at full `handbrake` (left out, twice the brake's \
    `torque_nm`). `parking_brake` (left out, true) says whether the vehicle has one: it comes \
    on when the last driver gets out and holds the vehicle where it was left until a driver \
    gives throttle or works the handbrake (design/vehicle-dynamics.md, *The parking brake*); \
    false for a trailer, and nothing comes on by itself. null takes the block away: the brake \
    is `brake_force_n` again.";

/// The `steering` parameter of the vehicle commands.
pub(crate) const STEERING_PARAM_DOC: &str = "The steering of the vehicle \
    (design/physics.md, *Vehicles*; design/vehicle-dynamics.md, *Step 8*): {rate_dps, \
    half_rate_mps?, inertia_kg_m2?, damping_nm_s?}. While an angle is asked, the wheels move \
    towards it at `rate_dps` (required) 1 to 720, degrees of road wheel per second at a \
    standstill: 50 takes a 25-degree lock from the centre to full lock in half a second. The \
    rate falls with the forward speed, over 1 + (speed / half_rate_mps)^2: half at \
    `half_rate_mps` (0.5 to 100, left out 10 m/s) and a fifth at twice it. Once `steer` asks \
    nothing, the steering is let go: the self-aligning moment of \
    its tyres (each wheel's `pneumatic_trail_m` times its sideways force, read as \
    `aligning_torque_nm`) turns it back towards straight as the vehicle rolls, against the \
    steering's `inertia_kg_m2` (0.05 to 1000, left out 4.29: two of the default wheels) and \
    its `damping_nm_s` (0 to 1e5 newton-metre-seconds, left out 200, about critical): it comes \
    back at the moment over the damping, 0.4 rad/s for 80 newton-metres, and stays where it is \
    at a standstill. Left out or null, the wheels take the asked angle at once and keep it. A \
    vehicle needs a wheel that steers to have it; a field that is not the block's is refused \
    with the nearest, and a number out of its range by the document's check, by name; a \
    steering too light for its tyres at its `wheel_substeps` is refused with the least inertia.";

/// The `tracks` parameter of the vehicle commands.
pub(crate) const TRACKS_PARAM_DOC: &str = "The tracks of a tracked vehicle \
    (design/vehicle-dynamics.md, *Tracks*): {left: {wheels, length_m?, width_m?, \
    sprocket_radius_m?, peak_friction?, shear_m?, relaxation_length_m?}, right: {the \
    same}}. Each side's `wheels` are the places of its road wheels in `wheels`, such as [0, \
    1, 2, 3, 4]: required, each on that band only and without a tyre of its own; a road \
    wheel steers for no one, and each band is one locked axle for a `drivetrain` block. \
    `length_m` 0.2 to 20 (left out, 4) and `width_m` 0.05 to 2 (0.4) give the pressure it \
    puts on the ground: the vehicle's weight over `2 x length x width`. `sprocket_radius_m` \
    0.02 to 2 (0.25): the band's speed over the ground is the sprocket's turn times it, and \
    the drivetrain and the brakes act on the sprocket. `peak_friction` 0.01 to 5 (0.8), \
    which the surface under it scales as a tyre's; `shear_m` 0.0001 to 0.05 (0.002): how \
    far the band slides over the ground before its grip is whole; `relaxation_length_m` 0.01 \
    to 5 (0.3): how far it rolls before its shear follows a new slip. The steering is skid \
    steering: `steer` takes the inner band's share of the engine's force to `1 - 2 x |steer|` \
    of the outer's, so at half a steer the inner band is undriven and from there driven \
    backwards, until at a full steer the two bands counter-drive and the vehicle pivots about \
    its centre; with a `drivetrain` block the steering holds the inner band with the brakes \
    instead. null takes the block away. A field that is not the block's is refused with the \
    nearest; a wheel on two bands, a wheel with a tyre, a number out of its range and a band \
    too soft for the `wheel_substeps` by the document's check, by name.";

/// The `drivetrain` block the parameter's value gives.
pub(crate) fn drivetrain_of(value: &Value) -> Result<Drivetrain, CommandError> {
    block(
        value,
        "drivetrain",
        "{engine: {torque_curve: [{rpm, torque_nm}], idle_rpm?}, \
         clutch: {torque_nm?}, gearbox: {ratios?, mode?}, axles?: [{wheels, \
         differential?}], transfer?}",
    )
}

/// The `tracks` block the parameter's value gives.
pub(crate) fn tracks_of(value: &Value) -> Result<Tracks, CommandError> {
    block(
        value,
        "tracks",
        "{left: {wheels, length_m?, width_m?, sprocket_radius_m?, peak_friction?, shear_m?, \
         relaxation_length_m?}, right: {the same}}",
    )
}

/// The `brakes` block the parameter's value gives.
pub(crate) fn brakes_of(value: &Value) -> Result<Brakes, CommandError> {
    block(
        value,
        "brakes",
        "{torque_nm?, bias?, front_wheels?, handbrake_wheels?, handbrake_torque_nm?, \
         parking_brake?}",
    )
}

/// The `steering` block the parameter's value gives.
pub(crate) fn steering_of(value: &Value) -> Result<Steering, CommandError> {
    block(
        value,
        "steering",
        "{rate_dps, half_rate_mps?, inertia_kg_m2?, damping_nm_s?}",
    )
}

/// The block `value` gives, read as a document reads it. `name` is the parameter, `notation`
/// how the documentation writes the block.
pub(crate) fn block<T: DeserializeOwned>(
    value: &Value,
    name: &str,
    notation: &str,
) -> Result<T, CommandError> {
    let Some(_) = value.as_object() else {
        return Err(bad(format!(
            "`{name}` must be an object {notation}, or null to take the block away; got {}",
            kind(value)
        )));
    };
    match serde_json::from_value::<T>(value.clone()) {
        Ok(parsed) => Ok(parsed),
        Err(e) => Err(bad(sentence::<T>(value, name, &e.to_string()))),
    }
}

/// The sentence for a block that did not read: the field that is wrong, all the way down,
/// and what it should be.
fn sentence<T: DeserializeOwned>(block: &Value, name: &str, error: &str) -> String {
    let at = culprit::<T>(block, name, error);
    if let Some((field, expected)) = unknown_field(error) {
        let parent = at.rsplit_once('.').map_or(name, |(parent, _)| parent);
        let hint = match nearest(field, expected.iter().copied()) {
            Some(near) if near != field => format!("; the nearest is \"{near}\""),
            _ => String::new(),
        };
        return format!(
            "`{at}` is not a field of `{parent}`: it has {}{hint}",
            expected.join(", ")
        );
    }
    if let Some(field) = error
        .strip_prefix("missing field `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        let what = match (
            at.rsplit('.').next().unwrap_or(&at).split('[').next(),
            field,
        ) {
            (Some("axles"), "wheels") => {
                "the places of its one or two driven wheels in the vehicle's `wheels`, such \
                 as [2, 3]"
            }
            (Some("left") | Some("right"), "wheels") => {
                "the places of its road wheels in the vehicle's `wheels`, such as [0, 1, 2, \
                 3, 4]"
            }
            (Some("engine"), "loops") => {
                "1 to 16 loops, each recorded at one engine speed, such as [{\"rpm\": 800, \
                 \"off_load\": \"assets/sounds/veh/800_off.wav\"}]"
            }
            _ => "a value",
        };
        return format!("`{at}` is missing `{field}`: {what}");
    }
    // A value of the wrong shape: what serde expected, in words, and what was given.
    let expected = error
        .split_once("expected ")
        .map_or("another value", |(_, expected)| expected.trim());
    let noun = match expected {
        "f64" => "a number".to_owned(),
        "u64" | "usize" => "a whole number from 0".to_owned(),
        "a boolean" => "true or false".to_owned(),
        "a sequence" => "an array".to_owned(),
        other if other.starts_with("struct ") => "an object".to_owned(),
        other => match other.strip_prefix("variant ") {
            Some(variants) => format!("one of {variants}"),
            None => other.to_owned(),
        },
    };
    let given = at_block(block, &at).map_or("nothing", kind);
    format!("`{at}` must be {noun}, got {given}")
}

/// Of serde's "unknown field `x`, expected one of `a`, `b`": the field and those it should
/// be among.
fn unknown_field(error: &str) -> Option<(&str, Vec<&str>)> {
    let rest = error.strip_prefix("unknown field `")?;
    let (field, rest) = rest.split_once("`, ")?;
    let list = rest.strip_prefix("expected one of ")?;
    Some((
        field,
        list.split(", ")
            .map(|one| one.trim_start_matches("or ").trim_matches('`'))
            .collect(),
    ))
}

/// The paths of the members of `node` that could be wrong, at `path` in the block, in the
/// order the block reads (its keys sorted), each compound member after its own: an empty
/// object, say, is a wrong member too.
fn members(node: &Value, path: &str, out: &mut Vec<String>) {
    match node {
        Value::Object(object) => {
            for (key, value) in object {
                members(value, &format!("{path}.{key}"), out);
            }
        }
        Value::Array(list) => {
            for (index, value) in list.iter().enumerate() {
                members(value, &format!("{path}[{index}]"), out);
            }
        }
        _ => {}
    }
    out.push(path.to_owned());
}

/// The paths of the objects of `node`, at `path` in the block, the shallowest first.
fn objects(node: &Value, path: &str, out: &mut Vec<String>) {
    if let Value::Object(object) = node {
        out.push(path.to_owned());
        for (key, value) in object {
            objects(value, &format!("{path}.{key}"), out);
        }
    } else if let Some(list) = node.as_array() {
        for (index, value) in list.iter().enumerate() {
            objects(value, &format!("{path}[{index}]"), out);
        }
    }
}

/// A step of a member's path: a field of an object, or the place in an array.
enum Step {
    Key(String),
    Index(usize),
}

impl Step {
    fn go_mut<'a>(&self, node: &'a mut Value) -> Option<&'a mut Value> {
        match self {
            Self::Key(key) => node.get_mut(key),
            Self::Index(index) => node.get_mut(*index),
        }
    }
}

/// The steps of a member's path such as `drivetrain.axles[0].wheels[1]`.
fn steps(path: &str) -> Option<Vec<Step>> {
    let mut out = Vec::new();
    for step in path.split('.').skip(1) {
        let mut parts = step.split('[');
        out.push(Step::Key(parts.next()?.to_owned()));
        for index in parts {
            out.push(Step::Index(index.strip_suffix(']')?.parse::<usize>().ok()?));
        }
    }
    Some(out)
}

/// The value of `block` at `path`.
fn at_block<'a>(block: &'a Value, path: &str) -> Option<&'a Value> {
    let mut at = block;
    for step in steps(path)? {
        at = match &step {
            Step::Key(key) => at.get(key),
            Step::Index(index) => at.get(*index),
        }?;
    }
    Some(at)
}

/// The block with the member at `path` taken out, or, when `field` names one, with that
/// field of the object at `path` given as `null`; `None` when there is no such member.
fn pruned(block: &Value, path: &str, field: Option<&str>) -> Option<Value> {
    let steps = steps(path)?;
    let mut node = block.clone();
    let mut at = &mut node;
    if let Some(field) = field {
        for step in steps {
            at = step.go_mut(at)?;
        }
        at.as_object_mut()?.insert(field.to_owned(), Value::Null);
        return Some(node);
    }
    let (last, parents) = steps.split_last()?;
    for step in parents {
        at = step.go_mut(at)?;
    }
    match last {
        Step::Key(key) => {
            at.as_object_mut()?.remove(key);
        }
        Step::Index(index) => {
            let list = at.as_array_mut()?;
            if list.get(*index).is_some() {
                list.remove(*index);
            }
        }
    }
    Some(node)
}

/// The block with the member at `path` given as `value`; `None` when there is no such member.
fn replaced(block: &Value, path: &str, value: Value) -> Option<Value> {
    let steps = steps(path)?;
    let mut node = block.clone();
    let mut at = &mut node;
    for step in steps {
        at = step.go_mut(at)?;
    }
    *at = value;
    Some(node)
}

/// The shapes a wrong member is tried in: one of each JSON kind, to find which member the
/// block reads once it is something else.
fn shapes() -> [Value; 5] {
    [
        Value::Bool(false),
        Value::from(0),
        Value::from(""),
        Value::Array(Vec::new()),
        Value::Object(Map::new()),
    ]
}

/// The member that keeps `block` from reading, as its path: serde's error says what is
/// wrong, never where. A field the block lacks is placed at the object that asks for it. A
/// member is to blame when the block reads without it, or with it in another shape, or when
/// without it the complaint is another one (a member that is needed, taken out, has the
/// block miss it instead, which says nothing against it): the first such, in the order the
/// block reads. With none to blame the block itself is named.
fn culprit<T: DeserializeOwned>(block: &Value, name: &str, error: &str) -> String {
    let said = |with: &Value| {
        serde_json::from_value::<T>(with.clone())
            .map_or_else(|e| e.to_string(), |_: T| String::new())
    };
    let mut found = Vec::new();
    objects(block, name, &mut found);
    if let Some(field) = error
        .strip_prefix("missing field `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return found
            .into_iter()
            .find(|path| pruned(block, path, Some(field)).is_some_and(|p| said(&p) != error))
            .unwrap_or_else(|| name.to_owned());
    }
    if let Some(key) = error
        .strip_prefix("unknown field `")
        .and_then(|rest| rest.split_once("`, ").map(|(key, _)| key))
    {
        return found
            .into_iter()
            .find_map(|path| {
                let at = format!("{path}.{key}");
                pruned(block, &at, None)
                    .is_some_and(|without| said(&without) != error)
                    .then_some(at)
            })
            .unwrap_or_else(|| name.to_owned());
    }
    let mut found = Vec::new();
    members(block, name, &mut found);
    let shapes = shapes();
    found
        .into_iter()
        .find(|path| {
            shapes.iter().any(|shape| {
                replaced(block, path, shape.clone()).is_some_and(|with| said(&with).is_empty())
            }) || pruned(block, path, None).is_some_and(|without| {
                let says = said(&without);
                // A member that is needed and taken out has the block miss it (a field, or
                // the length of a fixed array): that says nothing against it.
                says != error
                    && !says.starts_with("missing field")
                    && !says.starts_with("invalid length")
            })
        })
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::DifferentialKind;

    fn refused(value: Value) -> String {
        drivetrain_of(&value)
            .expect_err("the block is refused")
            .message()
            .to_owned()
    }

    #[test]
    fn a_block_reads_as_a_document_does_and_null_is_not_a_block() {
        let drivetrain = drivetrain_of(&serde_json::json!({
            "engine": {"idle_rpm": 900.0},
            "gearbox": {"mode": "manual"},
            "axles": [{"wheels": [2, 3], "differential": {"kind": "limited_slip", "bias_ratio": 2.5, "lockable": true}}],
            "transfer": {"kind": "locked"}
        }))
        .unwrap();
        assert_eq!(drivetrain.engine.idle_rpm, Some(900.0));
        assert_eq!(
            drivetrain.gearbox.mode,
            gamecraft_world::GearboxMode::Manual
        );
        let axles = drivetrain.axles.unwrap();
        assert_eq!(axles[0].wheels, vec![2, 3]);
        assert_eq!(axles[0].differential.kind, DifferentialKind::LimitedSlip);
        assert!(axles[0].differential.lockable);
        assert_eq!(drivetrain.transfer.unwrap().kind, DifferentialKind::Locked);
        assert_eq!(
            drivetrain_of(&serde_json::json!({})).unwrap(),
            Drivetrain::default()
        );
        let brakes = brakes_of(&serde_json::json!({"bias": 0.7, "front_wheels": [0, 1]})).unwrap();
        assert_eq!(brakes.bias, Some(0.7));
        assert_eq!(brakes.front_wheels, vec![0, 1]);
        for e in [
            drivetrain_of(&Value::Null)
                .expect_err("null is not a block")
                .message()
                .to_owned(),
            brakes_of(&Value::Null)
                .expect_err("null is not a block")
                .message()
                .to_owned(),
        ] {
            assert!(
                e.contains("must be an object")
                    && e.contains("or null to take the block away; got null"),
                "{e}"
            );
        }
        for (e, name) in [
            (
                drivetrain_of(&serde_json::json!([1]))
                    .expect_err("an array")
                    .message()
                    .to_owned(),
                "drivetrain",
            ),
            (
                brakes_of(&serde_json::json!("x"))
                    .expect_err("a string")
                    .message()
                    .to_owned(),
                "brakes",
            ),
        ] {
            assert!(
                e.contains(&format!("`{name}` must be an object")) && e.contains("got"),
                "{e}"
            );
        }
    }

    #[test]
    fn a_field_that_is_not_the_blocks_is_refused_with_the_nearest_all_the_way_down() {
        let e = refused(serde_json::json!({"engine": {"idle_rpmms": 900.0}}));
        assert!(
            e.contains("`drivetrain.engine.idle_rpmms` is not a field of `drivetrain.engine`")
                && e.contains("torque_curve, idle_rpm, limiter_rpm, inertia_kg_m2, braking_nm")
                && e.contains("the nearest is \"idle_rpm\""),
            "{e}"
        );
        let e = refused(serde_json::json!({"gearbox": {"modes": "manual"}}));
        assert!(
            e.contains("`drivetrain.gearbox.modes`") && e.contains("the nearest is \"mode\""),
            "{e}"
        );
        let e = refused(
            serde_json::json!({"axles": [{"wheels": [2, 3], "differential": {"lock": true}}]}),
        );
        assert!(
            e.contains("`drivetrain.axles[0].differential.lock`")
                && e.contains("kind, bias_ratio, lockable")
                && e.contains("the nearest is \"lockable\""),
            "{e}"
        );
        let e = refused(serde_json::json!({"transfr": {}}));
        assert!(
            e.contains("`drivetrain.transfr`") && e.contains("the nearest is \"transfer\""),
            "{e}"
        );
        let e = brakes_of(&serde_json::json!({"front_wheels": [0, 1], "byas": 0.6}))
            .expect_err("refused")
            .message()
            .to_owned();
        assert!(
            e.contains("`brakes.byas`") && e.contains("the nearest is \"bias\""),
            "{e}"
        );
        // Without a near one, the fields are still named.
        let e = refused(serde_json::json!({"engine": {"x": 1}}));
        assert!(
            e.contains("`drivetrain.engine.x` is not a field") && !e.contains("nearest"),
            "{e}"
        );
    }

    #[test]
    fn a_value_of_the_wrong_shape_names_its_field_and_what_it_should_be() {
        for (value, path, must) in [
            (
                serde_json::json!({"engine": {"idle_rpm": "nine hundred"}}),
                "drivetrain.engine.idle_rpm",
                "must be a number, got a string",
            ),
            (
                serde_json::json!({"engine": {"torque_curve": [{"rpm": 800, "torque_nm": 105}, {"rpm": 2000, "torque_nm": "x"}]}}),
                "drivetrain.engine.torque_curve[1].torque_nm",
                "must be a number, got a string",
            ),
            (
                serde_json::json!({"engine": {"idle_rpm": [800]}}),
                "drivetrain.engine.idle_rpm",
                "must be a number, got an array",
            ),
            (
                serde_json::json!({"gearbox": {"ratios": [3.5, 2.0, "one"]}}),
                "drivetrain.gearbox.ratios[2]",
                "must be a number, got a string",
            ),
            (
                serde_json::json!({"gearbox": {"ratios": 3.5}}),
                "drivetrain.gearbox.ratios",
                "must be an array, got a number",
            ),
            (
                serde_json::json!({"gearbox": {"mode": "auto"}}),
                "drivetrain.gearbox.mode",
                "must be `automatic` or `manual`, got a string",
            ),
            (
                serde_json::json!({"axles": [{"wheels": [2, -3]}]}),
                "drivetrain.axles[0].wheels[1]",
                "must be a whole number from 0, got a number",
            ),
            (
                serde_json::json!({"axles": [{"wheels": ["two", 3]}]}),
                "drivetrain.axles[0].wheels[0]",
                "must be a whole number from 0, got a string",
            ),
            (
                serde_json::json!({"axles": [{"wheels": [2, 3], "differential": {"lockable": 1}}]}),
                "drivetrain.axles[0].differential.lockable",
                "must be true or false, got a number",
            ),
            (
                serde_json::json!({"axles": [{"wheels": [2, 3], "differential": {"kind": "limited_slipp"}}], "transfer": "open"}),
                "drivetrain.axles[0].differential.kind",
                "must be one of `open`, `locked`, `limited_slip`, got a string",
            ),
            (
                serde_json::json!({"clutch": 300}),
                "drivetrain.clutch",
                "must be an object, got a number",
            ),
        ] {
            let e = refused(value);
            assert!(e.contains(&format!("`{path}` {must}")), "{path}: {e}");
        }
        let e = brakes_of(&serde_json::json!({"bias": "0.6"}))
            .expect_err("refused")
            .message()
            .to_owned();
        assert!(
            e.contains("`brakes.bias` must be a number, got a string"),
            "{e}"
        );
    }

    #[test]
    fn a_member_left_out_is_named_with_what_it_takes() {
        let e = refused(serde_json::json!({"axles": [{}]}));
        assert!(
            e.contains(
                "`drivetrain.axles[0]` is missing `wheels`: the places of its one or \
                        two driven wheels in the vehicle's `wheels`, such as [2, 3]"
            ),
            "{e}"
        );
        // Two wrong: the first of them, in the order the block reads (its keys sorted).
        let e = refused(
            serde_json::json!({"axles": [{"wheels": [2, 3]}, {"wheels": [2, "x"]}], "engine": {"idle_rpm": "y"}}),
        );
        assert!(
            e.contains(
                "`drivetrain.axles[1].wheels[1]` must be a whole number from 0, got a string"
            ),
            "{e}"
        );
        // A member that is needed, taken out, is not blamed for its neighbour.
        let e = refused(
            serde_json::json!({"engine": {"torque_curve": [{"rpm": 800, "torque_nm": "x"}]}}),
        );
        assert!(
            e.contains(
                "`drivetrain.engine.torque_curve[0].torque_nm` must be a number, got a string"
            ),
            "{e}"
        );
    }

    #[test]
    fn the_path_walks_arrays_and_objects() {
        let block =
            serde_json::json!({"axles": [{"wheels": [2, 3], "differential": {"kind": "open"}}]});
        assert_eq!(
            at_block(&block, "drivetrain.axles[0].wheels[1]"),
            Some(&serde_json::json!(3))
        );
        assert_eq!(
            at_block(&block, "drivetrain.axles[0].differential.kind"),
            Some(&serde_json::json!("open"))
        );
        assert_eq!(at_block(&block, "drivetrain.axles[1].wheels"), None);
        assert_eq!(at_block(&block, "drivetrain"), Some(&block));
        let mut found = Vec::new();
        members(&block, "drivetrain", &mut found);
        assert_eq!(
            found,
            [
                "drivetrain.axles[0].differential.kind",
                "drivetrain.axles[0].differential",
                "drivetrain.axles[0].wheels[0]",
                "drivetrain.axles[0].wheels[1]",
                "drivetrain.axles[0].wheels",
                "drivetrain.axles[0]",
                "drivetrain.axles",
                "drivetrain"
            ]
        );
        let mut found = Vec::new();
        objects(&block, "drivetrain", &mut found);
        assert_eq!(
            found,
            [
                "drivetrain",
                "drivetrain.axles[0]",
                "drivetrain.axles[0].differential"
            ]
        );
        assert_eq!(
            replaced(&block, "drivetrain.axles[0].wheels[1]", Value::from(4)),
            Some(
                serde_json::json!({"axles": [{"wheels": [2, 4], "differential": {"kind": "open"}}]})
            )
        );
        assert_eq!(
            replaced(&block, "drivetrain.axles[3].wheels[1]", Value::Null),
            None
        );
        assert_eq!(
            pruned(&block, "drivetrain.axles[0].wheels[0]", None),
            Some(serde_json::json!({"axles": [{"wheels": [3], "differential": {"kind": "open"}}]}))
        );
        assert_eq!(
            pruned(&block, "drivetrain.axles[0]", Some("torque")),
            Some(
                serde_json::json!({"axles": [{"wheels": [2, 3], "differential": {"kind": "open"}, "torque": null}]})
            )
        );
    }
}

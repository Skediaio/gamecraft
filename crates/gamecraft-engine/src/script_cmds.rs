//! Commands that edit and inspect the active world's event scripts.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, param, spec};
use gamecraft_world::Script;
use gamecraft_world::limits::MAX_EXPR_CHARS;
use serde_json::{Value, json};

pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
];

fn id_param() -> crate::spec::ParamSpec {
    param("id", T::String, "The script's unique id.").required()
}

fn script_id<'a>(p: &Params<'a>) -> Result<&'a str, CommandError> {
    p.str("id")?.ok_or_else(|| bad("missing `id` (string)"))
}

fn add_spec() -> CommandSpec {
    spec(
        "script.add",
        "Add Script",
        "Adds a stateless rule to the active world. It runs on its event and queues commands \
         with emit(command, params).",
        vec![
            id_param(),
            param(
                "when",
                T::Object,
                "A trigger event, or {event: \"tick\", period_ticks: a positive integer}.",
            )
            .required(),
            param(
                "source",
                T::String,
                &format!("Rhai statements, at most {MAX_EXPR_CHARS} characters."),
            )
            .required(),
        ],
        "{id, when, source}",
        json!({
            "id": "count",
            "when": {"event": "tick", "period_ticks": 1},
            "source": "emit(\"var.set\", #{name: \"count\", add: 1});"
        }),
    )
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = script_id(&p)?;
    let when = p
        .value("when")
        .ok_or_else(|| bad("missing `when` (object)"))?;
    let when = serde_json::from_value(when.clone()).map_err(|why| {
        bad(format!(
            "`when` of script `{}`: {why}; give a trigger event or a tick event with \
             positive integer `period_ticks`",
            excerpt(id)
        ))
    })?;
    let source = p
        .str("source")?
        .ok_or_else(|| bad("missing `source` (string)"))?;
    if edit.world.scripts.iter().any(|script| script.id == id) {
        return Err(bad(format!(
            "`id`: script `{}` already exists",
            excerpt(id)
        )));
    }
    crate::expr::check_script(source)
        .map_err(|why| bad(format!("`source` of script `{}`: {why}", excerpt(id))))?;
    let script = Script {
        id: id.to_string(),
        when,
        source: source.to_string(),
    };
    crate::scenario_cmds::probe(|world| world.scripts.push(script.clone()))?;
    let answer = serde_json::to_value(&script).map_err(failed)?;
    edit.world.scripts.push(script);
    Ok(answer)
}

fn remove_spec() -> CommandSpec {
    spec(
        "script.remove",
        "Remove Script",
        "Removes the script with this id from the active world.",
        vec![id_param()],
        "{id, when, source}",
        json!({"id": "count"}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = script_id(&p)?;
    let script = edit
        .world
        .scripts
        .iter()
        .find(|script| script.id == id)
        .ok_or_else(|| bad(format!("`id`: no script named `{}`", excerpt(id))))?;
    let answer = serde_json::to_value(script).map_err(failed)?;
    edit.world.scripts.retain(|script| script.id != id);
    Ok(answer)
}

fn list_spec() -> CommandSpec {
    spec(
        "script.list",
        "List Scripts",
        "Lists the active world's scripts in id order.",
        vec![],
        "{scripts: [{id, when, source}]}",
        json!({}),
    )
    .query()
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let mut scripts: Vec<&Script> = session.current_world().scripts.iter().collect();
    scripts.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(json!({"scripts": scripts}))
}

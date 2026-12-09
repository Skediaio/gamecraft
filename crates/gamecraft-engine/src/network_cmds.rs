//! How a shared world treats its players, as a command (`docs/design/networking.md`,
//! *Joining late, dropping, coming back*): `network.set` writes the world's `network` rules,
//! what becomes of a dropped player's characters (`absent`) and how long its seat waits
//! (`absent_keep_s`). A network server follows the rules of the world it serves, so a game
//! master changes them while the world is played (AGENTS.md rule 6); one the world says
//! nothing to keeps its own configuration.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::{ABSENT_KEEP_MAX_S, ABSENT_RULES, Network};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: set_spec,
    handler: Handler::World(set),
}];

fn set_spec() -> CommandSpec {
    spec(
        "network.set",
        "Set Network Rules",
        "Sets the world's network rules, the fields given: what becomes of the characters of \
         a player whose client dropped (`absent`: `neutral` stands them where they stood, \
         `hold` keeps their last input, `release` hands them to their behaviour, `remove` \
         takes them out of the world) and how long the player's seat waits for it to come \
         back with its token (`absent_keep_s`). A network server follows the rules of the \
         world it serves from the next tick; a rule the world leaves out is the server's own \
         (neutral, and five minutes, unless it was started otherwise). `clear: true` takes \
         the rules away. While playing it acts on the running world at once.",
        vec![
            param(
                "absent",
                T::String,
                "What becomes of a dropped player's characters.",
            )
            .allowed(&ABSENT_RULES),
            param(
                "absent_keep_s",
                T::Number,
                "How long a dropped player's seat waits for it, seconds: a sixtieth (one tick) \
                 to 36000 (ten hours).",
            )
            .unit("s"),
            param(
                "clear",
                T::Boolean,
                "true takes the world's network rules away first, so the server's own hold \
                 for what is not given.",
            )
            .default(json!(false)),
        ],
        "{network: {absent, absent_keep_s} | null}",
        json!({"absent": "remove", "absent_keep_s": 120}),
    )
}

/// The rules as the answers show them; `null` for a world that has none.
pub(crate) fn network_json(network: Option<&Network>) -> Value {
    match network {
        Some(network) => json!({
            "absent": network.absent,
            "absent_keep_s": network.absent_keep_s,
        }),
        None => Value::Null,
    }
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let absent = p.str("absent")?;
    let keep = p.f64("absent_keep_s")?;
    let clear = p.bool("clear")?.unwrap_or(false);
    let mut network = if clear {
        Network::default()
    } else {
        edit.world.network.clone().unwrap_or_default()
    };
    if let Some(absent) = absent {
        network.absent = Some(absent.to_string());
    }
    if let Some(keep) = keep {
        if !(keep.is_finite() && keep > 0.0 && keep <= ABSENT_KEEP_MAX_S) {
            return Err(bad(format!(
                "`absent_keep_s` is {keep}; give seconds above 0 and at most \
                 {ABSENT_KEEP_MAX_S} (ten hours)"
            )));
        }
        network.absent_keep_s = Some(keep);
    }
    network.validate().map_err(|e| bad(e.to_string()))?;
    edit.world.network = (!network.is_empty()).then_some(network);
    Ok(json!({ "network": network_json(edit.world.network.as_ref()) }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use crate::Session;
    use serde_json::json;

    #[test]
    fn network_set_writes_the_rules_and_names_a_bad_parameter() {
        let mut session = Session::new(crate::example_world());
        let set = session
            .run(
                "network.set",
                &json!({"absent": "remove", "absent_keep_s": 120}),
            )
            .unwrap();
        assert_eq!(
            set["network"],
            json!({"absent": "remove", "absent_keep_s": 120.0})
        );
        let network = session.document().network.clone().unwrap();
        assert_eq!(network.absent.as_deref(), Some("remove"));
        // One field changes; the other stays.
        session
            .run("network.set", &json!({"absent": "hold"}))
            .unwrap();
        let network = session.document().network.clone().unwrap();
        assert_eq!(network.absent_keep_s, Some(120.0));
        // The text keeps the rules, and a world without writes none.
        let text = session.document().to_json().unwrap();
        assert!(text.contains("\"network\""), "{text}");
        let back = gamecraft_world::World::from_json(&text).unwrap();
        assert_eq!(back.network, session.document().network);
        for (params, word) in [
            (json!({"absent": "vanish"}), "absent"),
            (json!({"absent_keep_s": 0}), "absent_keep_s"),
            (json!({"absent_keep_s": 1e9}), "absent_keep_s"),
            (json!({"absent": 3}), "absent"),
        ] {
            let error = session.run("network.set", &params).unwrap_err().to_string();
            assert!(error.contains(word), "{params}: {error}");
        }
        session.run("network.set", &json!({"clear": true})).unwrap();
        assert!(session.document().network.is_none());
        let text = session.document().to_json().unwrap();
        assert!(!text.contains("\"network\""));
        // An undo brings the rules back.
        session.undo().unwrap();
        assert!(session.document().network.is_some());
    }
}

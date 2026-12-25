//! `gm.characters`: the rows `gm.overview` lists of its characters, for the characters named
//! and nothing else of the overview. What a screen that follows a few characters asks: its
//! cost is in proportion to the characters asked for, not to those of the world, unless the
//! lists of who each sees are asked for (`docs/guide/game-master.md`).

use crate::error::{CommandError, bad};
use crate::gm_cmds::{character_json, round_cm};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, param, spec};
use gamecraft_sim::Sim;
use gamecraft_world::EntityId;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: characters_spec,
    handler: Handler::Query(characters),
}];

/// Most ids one ask names.
pub const MAX_CHARACTERS_ASKED: usize = 256;

fn characters_spec() -> CommandSpec {
    spec(
        "gm.characters",
        "Game Master Characters",
        &format!(
            "The rows `gm.overview` lists of its characters, for the characters named and \
             nothing else of the overview: for a screen that follows a few of them. Without \
             `sees` a row costs nothing in proportion to the world; with it every row asks the \
             simulation's perception of every other character, as `gm.overview` does. An id \
             that is no character (removed meanwhile, or not one) has no row and is not \
             refused: the answer does not say which ids it left out, so it tells a seat \
             nothing of what it may not know. At most {MAX_CHARACTERS_ASKED} ids; an id named twice is answered once."
        ),
        vec![
            param(
                "ids",
                T::Array,
                "The characters' entity ids, 1 to 256 of them.",
            )
            .required(),
            param(
                "sees",
                T::Boolean,
                "Whether each row lists the characters it sees (`sees`, as in `gm.overview`).",
            )
            .default(json!(false)),
        ],
        "{playing, tick (null while editing), characters: [the rows of gm.overview's \
         `characters`, in id order, without `sees` unless asked]}",
        json!({"ids": [1, 2]}),
    )
    .query()
}

fn characters(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let Some(list) = p.value("ids").and_then(Value::as_array) else {
        return Err(bad(
            "`ids` must be a list of entity ids, as [12, 15]: the characters to answer for",
        ));
    };
    if list.is_empty() || list.len() > MAX_CHARACTERS_ASKED {
        return Err(bad(format!(
            "`ids` names {} ids; it takes 1 to {MAX_CHARACTERS_ASKED}",
            list.len()
        )));
    }
    let mut ids = BTreeSet::new();
    for value in list {
        let Some(id) = value.as_u64() else {
            return Err(bad(format!(
                "`ids` holds {}; each is an entity id, a whole number of 0 or more",
                excerpt(&value.to_string())
            )));
        };
        ids.insert(id);
    }
    let sees = p.bool("sees")?.unwrap_or(false);
    let world = session.current_world();
    let sim = session.live();
    let mut rows = Vec::new();
    for id in ids {
        if let Some(e) = world
            .entity(EntityId(id))
            .filter(|e| e.character().is_some())
        {
            rows.push(character_json(session, sim, e, sees));
        }
    }
    let mut out = Map::new();
    out.insert("playing".into(), json!(sim.is_some()));
    out.insert("tick".into(), json!(sim.map(Sim::tick)));
    out.insert("characters".into(), Value::Array(rows));
    Ok(round_cm(Value::Object(out)))
}

#[cfg(test)]
mod tests {
    use crate::session::Session;
    use gamecraft_world::World;
    use serde_json::{Value, json};

    fn ok(s: &mut Session, c: &str, p: Value) -> Value {
        s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
    }

    /// Three characters on a field by day, 4 m apart, and a crate.
    fn squad() -> (Session, Vec<u64>, u64) {
        let mut s = Session::new(World::new("squad", 3));
        ok(
            &mut s,
            "terrain.set",
            json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
        );
        ok(
            &mut s,
            "environment.set",
            json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
        );
        let mut ids = Vec::new();
        for i in 0..3 {
            let added = ok(
                &mut s,
                "entity.add",
                json!({
                    "name": format!("Scout {i}"),
                    "position": [f64::from(i) * 4.0, 0.0, 0.0],
                    "components": [
                        {"type": "character"},
                        {"type": "health", "max": 100.0, "current": 100.0},
                        {"type": "behaviour", "team": "blue"},
                    ],
                }),
            );
            ids.push(added["id"].as_u64().unwrap());
        }
        let crate_id = ok(
            &mut s,
            "entity.add",
            json!({"name": "Crate", "position": [0.0, 0.0, 9.0], "components": [{"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0]}]}),
        )["id"]
            .as_u64()
            .unwrap();
        (s, ids, crate_id)
    }

    #[test]
    fn the_rows_are_gm_overview_s_for_the_characters_named_and_sees_only_when_asked() {
        let (mut s, ids, crate_id) = squad();
        ok(&mut s, "sim.start", json!({}));
        ok(&mut s, "sim.step", json!({"ticks": 2}));
        let overview = ok(&mut s, "gm.overview", json!({}));
        let of = |id: u64| -> Value {
            overview["characters"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == json!(id))
                .unwrap()
                .clone()
        };
        // Two of the three, the crate and an id nobody has; one named twice.
        let asked = json!({"ids": [ids[2], ids[0], crate_id, 999_999, ids[0]], "sees": true});
        let before = gamecraft_sim::sees_asked();
        let answer = ok(&mut s, "gm.characters", asked);
        assert_eq!(answer["playing"], json!(true));
        assert_eq!(answer["tick"], overview["tick"]);
        assert_eq!(answer["characters"], json!([of(ids[0]), of(ids[2])]));
        assert!(
            answer.get("missing").is_none(),
            "what was left out is not said"
        );
        assert_eq!(
            gamecraft_sim::sees_asked() - before,
            4,
            "with `sees`: every other character for each row"
        );
        // Without `sees` the rows are the same less that list, and perception is not asked.
        let before = gamecraft_sim::sees_asked();
        let answer = ok(&mut s, "gm.characters", json!({"ids": [ids[0], ids[2]]}));
        assert_eq!(gamecraft_sim::sees_asked(), before);
        let mut plain = [of(ids[0]), of(ids[2])];
        for row in &mut plain {
            assert!(row.as_object_mut().unwrap().remove("sees").is_some());
        }
        assert_eq!(answer["characters"], json!(plain));
        // While editing it answers of the document.
        ok(&mut s, "sim.stop", json!({}));
        let answer = ok(&mut s, "gm.characters", json!({"ids": [ids[1]]}));
        assert_eq!(answer["playing"], json!(false));
        assert_eq!(answer["tick"], Value::Null);
        assert_eq!(answer["characters"][0]["id"], json!(ids[1]));
    }

    #[test]
    fn bad_ids_are_refused_by_name() {
        let (mut s, ids, _) = squad();
        for (params, says) in [
            (json!({}), "ids"),
            (json!({"ids": 7}), "ids"),
            (json!({"ids": []}), "`ids` names 0 ids"),
            (json!({"ids": [ids[0], "Scout 1"]}), "ids"),
            (json!({"ids": [-1]}), "ids"),
            (
                json!({"ids": (0..257).collect::<Vec<u64>>()}),
                "`ids` names 257 ids",
            ),
            (json!({"ids": [ids[0]], "sees": "yes"}), "sees"),
        ] {
            let error = s.run("gm.characters", &params).unwrap_err().to_string();
            assert!(error.contains(says), "{params}: {error}");
        }
    }
}

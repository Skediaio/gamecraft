//! The messages of the reliable channel, as JSON (`docs/design/networking.md`, *What
//! travels*).
//!
//! They are rare and must arrive, so they are written for a person and an agent to read, not
//! for size:
//!
//! - a client's **request**, `{"request": {"id", "method", "params"}}`: a command of the
//!   control protocol for the server's session, answered by a **reply**,
//!   `{"reply": {"id", "ok", "result" | "error"}}`;
//! - an **edit of the document**, `{"doc": {"journal", "command", "next_entity_id",
//!   "entities", "environment", "scenario"}}`: what one journaled command, or the ticks since
//!   the last edit, changed of what every client holds (the entities that do not move, the
//!   environment, and the scenario's variables and objectives, whole when one changed), as
//!   records (`[id, entity]`, or `[id, null]` for one that is gone);
//! - the **records** of moving entities, `{"records": [[id, entity | null], ...]}`: the
//!   document record of an entity that moves travels to a client with its first replica and
//!   leaves with it, without its pose, which the replicas carry.

use std::collections::BTreeMap;

use gamecraft_world::{Entity, EntityId, Environment, Objective, VarValue};
use serde_json::{Map, Value, json};

use crate::NetError;

/// What one command, or the ticks since the last edit, changed of the document every client
/// holds.
#[derive(Clone, Debug, PartialEq)]
pub struct DocEdit {
    /// How many entries the server's journal had after the change: the order of the edits.
    pub journal: u64,
    /// The command that made the change, `None` for what the ticks changed.
    pub command: Option<String>,
    /// The world's next entity id after the change, so a client can take an entity of that
    /// id.
    pub next_entity_id: u64,
    /// The entities that do not move and changed, in id order: the record, or `None` when the
    /// entity is gone.
    pub entities: Vec<(EntityId, Option<Entity>)>,
    /// The environment, when it changed.
    pub environment: Option<Environment>,
    /// The scenario's variables and objectives, whole, when one of them changed: what a
    /// player's interface reads (a score, a round's end).
    pub scenario: Option<ScenarioState>,
}

/// The state of a scenario every client holds: its variables and its objectives
/// (`docs/design/scenarios.md`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScenarioState {
    /// The variables, by name.
    pub vars: BTreeMap<String, VarValue>,
    /// The objectives, in the document's order.
    pub objectives: Vec<Objective>,
}

impl ScenarioState {
    /// The scenario state of `world`.
    pub fn of(world: &gamecraft_world::World) -> ScenarioState {
        ScenarioState {
            vars: world.vars.clone(),
            objectives: world.objectives.clone(),
        }
    }

    /// Whether `world` holds this state.
    pub fn held_by(&self, world: &gamecraft_world::World) -> bool {
        world.vars == self.vars && world.objectives == self.objectives
    }

    fn to_json(&self) -> Result<Value, NetError> {
        let vars: Map<String, Value> = self
            .vars
            .iter()
            .map(|(name, value)| (name.clone(), value.to_json()))
            .collect();
        let objectives = serde_json::to_value(&self.objectives)
            .map_err(|e| malformed(format!("the objectives cannot be written: {e}")))?;
        Ok(json!({"vars": vars, "objectives": objectives}))
    }

    fn from_json(value: Value) -> Result<ScenarioState, NetError> {
        let Value::Object(mut body) = value else {
            return Err(malformed("an edit's `scenario` is not an object"));
        };
        let vars = match take(&mut body, "vars") {
            Value::Object(vars) => vars
                .into_iter()
                .map(|(name, value)| {
                    VarValue::from_json(&value)
                        .map(|value| (name.clone(), value))
                        .map_err(|e| malformed(format!("the variable `{name}`: {e}")))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?,
            _ => return Err(malformed("a scenario's `vars` is not an object")),
        };
        let objectives = serde_json::from_value(take(&mut body, "objectives"))
            .map_err(|e| malformed(format!("the objectives cannot be read: {e}")))?;
        Ok(ScenarioState { vars, objectives })
    }
}

/// A message of the reliable channel.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A command of a client for the server's session.
    Request {
        /// The client's number for it, echoed by the reply.
        id: u64,
        /// The command id.
        method: String,
        /// Its parameters.
        params: Value,
    },
    /// The answer to a request.
    Reply {
        /// The request's number.
        id: u64,
        /// The command's result, or the sentence of its error.
        result: Result<Value, String>,
    },
    /// An edit of the document every client holds.
    Document(Box<DocEdit>),
    /// Records of moving entities: the record without its pose, or `None` when the entity
    /// left the client.
    Records(Vec<(EntityId, Option<Entity>)>),
}

/// A malformed message's error.
fn malformed(detail: impl Into<String>) -> NetError {
    NetError::Malformed {
        what: "reliable message",
        detail: detail.into(),
    }
}

/// `[[id, entity | null], ...]`.
fn records_json(records: &[(EntityId, Option<Entity>)]) -> Result<Value, NetError> {
    let mut out = Vec::with_capacity(records.len());
    for (id, entity) in records {
        let body = match entity {
            Some(entity) => serde_json::to_value(entity)
                .map_err(|e| malformed(format!("entity {id} cannot be written: {e}")))?,
            None => Value::Null,
        };
        out.push(json!([id.0, body]));
    }
    Ok(Value::Array(out))
}

/// Reads `[[id, entity | null], ...]`.
fn read_records(value: Value) -> Result<Vec<(EntityId, Option<Entity>)>, NetError> {
    let Value::Array(items) = value else {
        return Err(malformed("the records are not a list"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Value::Array(pair) = item else {
            return Err(malformed("a record is not a pair [id, entity]"));
        };
        let mut pair = pair.into_iter();
        let (Some(id), Some(body), None) = (pair.next(), pair.next(), pair.next()) else {
            return Err(malformed("a record is not a pair [id, entity]"));
        };
        let id = id
            .as_u64()
            .map(EntityId)
            .ok_or_else(|| malformed("a record's id is not a whole number"))?;
        let entity = match body {
            Value::Null => None,
            body => {
                let entity: Entity = serde_json::from_value(body)
                    .map_err(|e| malformed(format!("entity {id} cannot be read: {e}")))?;
                if entity.id != id {
                    return Err(malformed(format!(
                        "the record of entity {id} holds entity {}",
                        entity.id
                    )));
                }
                Some(entity)
            }
        };
        out.push((id, entity));
    }
    Ok(out)
}

/// Takes the field `key` out of `map`.
fn take(map: &mut Map<String, Value>, key: &str) -> Value {
    map.remove(key).unwrap_or(Value::Null)
}

/// Reads a whole number field.
fn number(map: &mut Map<String, Value>, key: &str) -> Result<u64, NetError> {
    take(map, key)
        .as_u64()
        .ok_or_else(|| malformed(format!("`{key}` is not a whole number")))
}

impl Message {
    /// The message as bytes.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        let value = match self {
            Message::Request { id, method, params } => {
                json!({"request": {"id": id, "method": method, "params": params}})
            }
            Message::Reply { id, result } => match result {
                Ok(result) => json!({"reply": {"id": id, "ok": true, "result": result}}),
                Err(error) => json!({"reply": {"id": id, "ok": false, "error": error}}),
            },
            Message::Document(edit) => {
                let mut doc = Map::new();
                doc.insert("journal".into(), json!(edit.journal));
                doc.insert("command".into(), json!(edit.command));
                doc.insert("next_entity_id".into(), json!(edit.next_entity_id));
                doc.insert("entities".into(), records_json(&edit.entities)?);
                if let Some(environment) = &edit.environment {
                    doc.insert(
                        "environment".into(),
                        serde_json::to_value(environment).map_err(|e| {
                            malformed(format!("the environment cannot be written: {e}"))
                        })?,
                    );
                }
                if let Some(scenario) = &edit.scenario {
                    doc.insert("scenario".into(), scenario.to_json()?);
                }
                json!({ "doc": Value::Object(doc) })
            }
            Message::Records(records) => json!({ "records": records_json(records)? }),
        };
        serde_json::to_vec(&value).map_err(|e| malformed(format!("cannot be written: {e}")))
    }

    /// Reads a message. Any bytes whatever give a message or an error.
    pub fn decode(bytes: &[u8]) -> Result<Message, NetError> {
        let value: Value =
            serde_json::from_slice(bytes).map_err(|e| malformed(format!("it is not JSON: {e}")))?;
        let Value::Object(outer) = value else {
            return Err(malformed("it is not an object"));
        };
        let mut outer = outer.into_iter();
        let (Some((kind, body)), None) = (outer.next(), outer.next()) else {
            return Err(malformed(
                "it has not exactly one field: request, reply, doc or records",
            ));
        };
        if kind == "records" {
            return Ok(Message::Records(read_records(body)?));
        }
        let Value::Object(mut body) = body else {
            return Err(malformed(format!("`{kind}` is not an object")));
        };
        match kind.as_str() {
            "request" => {
                let id = number(&mut body, "id")?;
                let method = match take(&mut body, "method") {
                    Value::String(method) => method,
                    _ => return Err(malformed("a request's `method` is not text")),
                };
                Ok(Message::Request {
                    id,
                    method,
                    params: take(&mut body, "params"),
                })
            }
            "reply" => {
                let id = number(&mut body, "id")?;
                let result = match take(&mut body, "ok") {
                    Value::Bool(true) => Ok(take(&mut body, "result")),
                    Value::Bool(false) => match take(&mut body, "error") {
                        Value::String(error) => Err(error),
                        _ => return Err(malformed("a failed reply's `error` is not text")),
                    },
                    _ => return Err(malformed("a reply's `ok` is not true or false")),
                };
                Ok(Message::Reply { id, result })
            }
            "doc" => {
                let journal = number(&mut body, "journal")?;
                let command = match take(&mut body, "command") {
                    Value::Null => None,
                    Value::String(command) => Some(command),
                    _ => return Err(malformed("an edit's `command` is not text")),
                };
                let next_entity_id = number(&mut body, "next_entity_id")?;
                let entities = read_records(take(&mut body, "entities"))?;
                let environment =
                    match take(&mut body, "environment") {
                        Value::Null => None,
                        value => Some(serde_json::from_value(value).map_err(|e| {
                            malformed(format!("the environment cannot be read: {e}"))
                        })?),
                    };
                let scenario = match take(&mut body, "scenario") {
                    Value::Null => None,
                    value => Some(ScenarioState::from_json(value)?),
                };
                Ok(Message::Document(Box::new(DocEdit {
                    journal,
                    command,
                    next_entity_id,
                    entities,
                    environment,
                    scenario,
                })))
            }
            other => Err(malformed(format!(
                "`{other}` is no message; request, reply, doc and records are"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{EntityDraft, World};

    fn entity() -> Entity {
        let mut world = World::new("m", 1);
        let id = world
            .add_entity(EntityDraft {
                name: "crate".to_string(),
                position: [1.5, 0.0, -3.25],
                ..EntityDraft::default()
            })
            .unwrap();
        world.entity(id).unwrap().clone()
    }

    #[test]
    fn every_message_comes_back_as_it_went() {
        let environment = Environment {
            time_of_day_h: 17.25,
            ..Environment::default()
        };
        let messages = [
            Message::Request {
                id: 4,
                method: "entity.add".to_string(),
                params: json!({"name": "a", "position": [1, 2, 3]}),
            },
            Message::Reply {
                id: 4,
                result: Ok(json!({"id": 12})),
            },
            Message::Reply {
                id: 5,
                result: Err("entity.add: bad parameters".to_string()),
            },
            Message::Document(Box::new(DocEdit {
                journal: 3,
                command: Some("entity.add".to_string()),
                next_entity_id: 13,
                entities: vec![(EntityId(1), Some(entity())), (EntityId(9), None)],
                environment: Some(environment),
                scenario: Some(ScenarioState {
                    vars: BTreeMap::from([
                        ("passes".to_string(), VarValue::Number(1.0)),
                        ("carrier".to_string(), VarValue::Text("3".to_string())),
                        ("lit".to_string(), VarValue::Bool(true)),
                    ]),
                    objectives: serde_json::from_value(json!([
                        {"id": "hearth", "title": "Light the hearth", "status": "done"}
                    ]))
                    .unwrap(),
                }),
            })),
            Message::Records(vec![(EntityId(1), Some(entity()))]),
        ];
        for message in messages {
            assert_eq!(
                Message::decode(&message.encode().unwrap()).unwrap(),
                message
            );
        }
    }

    #[test]
    fn malformed_messages_are_errors_never_panics() {
        for text in [
            "",
            "[]",
            "{}",
            r#"{"a": 1, "b": 2}"#,
            r#"{"request": 1}"#,
            r#"{"request": {"id": -1, "method": "x"}}"#,
            r#"{"reply": {"id": 1, "ok": 3}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [[1]]}}"#,
            r#"{"records": [[1, {"id": 2}]]}"#,
            r#"{"records": [["x", null]]}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": 3}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": {"vars": []}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": {"vars": {"a": null}, "objectives": []}}}"#,
            r#"{"doc": {"journal": 1, "next_entity_id": 1, "entities": [], "scenario": {"vars": {}, "objectives": [{"id": 1}]}}}"#,
            r#"{"nothing": {}}"#,
        ] {
            assert!(Message::decode(text.as_bytes()).is_err(), "{text}");
        }
    }
}

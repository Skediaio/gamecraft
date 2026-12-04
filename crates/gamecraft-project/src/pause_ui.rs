//! The pause menu's data (`docs/design/ui.md`): what the menu shows, worked out without
//! pixels, and the operations a person makes on it ([`PauseOp`]), the commands `ui.open`,
//! `ui.state` and `ui.act` on its screen.
//!
//! The menu is the window's (the session's, as a host holds it): whether it is open is not in
//! the world, the state hash or the journal. Its layout and drawing are the renderer's
//! (`gamecraft_render::pause`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The screen's name: `ui.open`'s `screen`.
pub const SCREEN: &str = "pause";

/// A HUD profile the menu lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileRow {
    /// The profile's id.
    pub id: String,
    /// Its name as a person reads it.
    pub name: String,
    /// The pack it comes from; `None` for the engine's own.
    pub pack: Option<String>,
}

/// An action of the controls list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionRow {
    /// The action's id (`jump`, `fire`).
    pub id: String,
    /// Its label.
    pub label: String,
    /// Its group.
    pub group: String,
    /// What is bound to it, as a person reads it (`W`, `Ctrl+WheelUp`, `MouseLeft`), each
    /// once; empty for an action nothing is bound to.
    pub keys: Vec<String>,
}

/// What the pause menu shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PauseView {
    /// `"pause"`.
    pub screen: String,
    /// The HUD profiles the world allows, with the one in use among them.
    pub profiles: Vec<ProfileRow>,
    /// The profile in use.
    pub current: String,
    /// The profile a pack makes the default.
    pub default: Option<String>,
    /// Every action of the controls, by group and name.
    pub actions: Vec<ActionRow>,
    /// The action whose key is being pressed, while a rebind is under way.
    pub rebinding: Option<String>,
    /// Why the last change was refused, until one goes through.
    pub refusal: Option<String>,
    /// How far the controls list is scrolled down, in rows.
    pub scroll: u32,
}

/// What a person asks of the open pause menu: `ui.act`'s `op` on its screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PauseOp {
    /// Close the menu.
    Resume,
    /// Choose a HUD profile: `hud.set`.
    Hud {
        /// The profile's id.
        profile: String,
    },
    /// Rebind an action: with a `key`, `input.bind` at once; without one, the menu waits for
    /// the next key pressed, which is bound the same way.
    Rebind {
        /// The action's id.
        action: String,
        /// The input to bind (`KeyG`, `MouseLeft`), when given.
        key: Option<String>,
    },
    /// Call the rebind off.
    CancelRebind,
    /// Move the controls list `by` rows down (negative: up); nothing is sent.
    Scroll {
        /// The rows to move the list down by.
        by: i64,
    },
    /// Leave the game: the window closes.
    Quit,
}

impl PauseOp {
    /// The ops, as `ui.act` names them.
    pub const OPS: [&'static str; 6] =
        ["resume", "hud", "rebind", "cancel_rebind", "scroll", "quit"];

    /// The operation as the parameters of `ui.act` (what [`PauseOp::from_params`] reads).
    pub fn to_value(&self) -> Value {
        match self {
            PauseOp::Resume => serde_json::json!({"op": "resume"}),
            PauseOp::Hud { profile } => serde_json::json!({"op": "hud", "profile": profile}),
            PauseOp::Rebind { action, key } => {
                serde_json::json!({"op": "rebind", "action": action, "key": key})
            }
            PauseOp::CancelRebind => serde_json::json!({"op": "cancel_rebind"}),
            PauseOp::Scroll { by } => serde_json::json!({"op": "scroll", "by": by}),
            PauseOp::Quit => serde_json::json!({"op": "quit"}),
        }
    }

    /// Reads an operation of `ui.act` on the pause screen: `{op, profile?, action?, key?, by?}`;
    /// errors name the field.
    pub fn from_params(map: &Map<String, Value>) -> Result<PauseOp, String> {
        let op = map
            .get("op")
            .and_then(Value::as_str)
            .ok_or("`op` is missing; on the pause screen it is resume, hud, rebind, cancel_rebind, scroll or quit")?;
        let text = |key: &str| -> Result<String, String> {
            map.get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| format!("`{key}` is needed for the op {op:?}"))
        };
        match op {
            "resume" => Ok(PauseOp::Resume),
            "hud" => Ok(PauseOp::Hud {
                profile: text("profile")?,
            }),
            "rebind" => {
                let key = match map.get("key") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(key)) if !key.trim().is_empty() => Some(key.clone()),
                    Some(_) => {
                        return Err(
                            "`key` must be an input's name, as input.bind takes it".to_string()
                        );
                    }
                };
                Ok(PauseOp::Rebind {
                    action: text("action")?,
                    key,
                })
            }
            "cancel_rebind" => Ok(PauseOp::CancelRebind),
            "scroll" => {
                let by = map
                    .get("by")
                    .and_then(Value::as_i64)
                    .ok_or("`by` (the rows to scroll down by, a whole number; negative to scroll up) is needed for scroll")?;
                Ok(PauseOp::Scroll { by })
            }
            "quit" => Ok(PauseOp::Quit),
            other => Err(format!(
                "`op` is {:?}; on the pause screen it is {}",
                other.chars().take(40).collect::<String>(),
                Self::OPS.join(", ")
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    #[test]
    fn every_op_reads_its_fields_and_a_bad_one_names_it() {
        let read = |v: Value| PauseOp::from_params(v.as_object().unwrap());
        assert_eq!(read(json!({"op": "resume"})), Ok(PauseOp::Resume));
        assert_eq!(read(json!({"op": "quit"})), Ok(PauseOp::Quit));
        assert_eq!(
            read(json!({"op": "hud", "profile": "builtin"})),
            Ok(PauseOp::Hud {
                profile: "builtin".into()
            })
        );
        assert_eq!(
            read(json!({"op": "rebind", "action": "fire", "key": "KeyG"})),
            Ok(PauseOp::Rebind {
                action: "fire".into(),
                key: Some("KeyG".into())
            })
        );
        assert_eq!(
            read(json!({"op": "rebind", "action": "fire", "key": null})),
            Ok(PauseOp::Rebind {
                action: "fire".into(),
                key: None
            })
        );
        assert_eq!(
            read(json!({"op": "scroll", "by": -3})),
            Ok(PauseOp::Scroll { by: -3 })
        );
        for (params, field) in [
            (json!({}), "op"),
            (json!({"op": "nope"}), "op"),
            (json!({"op": "hud"}), "profile"),
            (json!({"op": "rebind"}), "action"),
            (json!({"op": "rebind", "action": "fire", "key": 3}), "key"),
            (json!({"op": "scroll"}), "by"),
        ] {
            let error = read(params).unwrap_err();
            assert!(error.contains(&format!("`{field}`")), "{error}");
        }
    }
}

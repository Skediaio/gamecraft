//! A host that only asks a server (`gamecraft_automation::Remote`): what a window that joined
//! a session with `net.join` is, and what `gamecraft-cli mcp --net` is. The world's commands
//! go to the server as requests and none runs here (AGENTS.md rule 6: one authority); the
//! player's own and the host's own still run here. The stub stands in for the server and
//! writes down what it was asked.

use crate::common;
use common::*;
use gamecraft_automation::{Host, Remote};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

/// The server, as a stub: it is asked, it numbers, and it runs nothing here.
struct Asks(Rc<RefCell<Vec<(String, Value)>>>);

impl Remote for Asks {
    /// The world's and the play commands, as the window decides it: by the command's right.
    fn forwards(&self, command: &str) -> bool {
        !matches!(
            command,
            "hud.set" | "ui.open" | "ui.close" | "ui.act" | "music.play"
        )
    }

    fn request(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        if command == "sim.start" {
            return Err("sim.start: this seat is no game master; ask the host".to_string());
        }
        let mut asked = self.0.borrow_mut();
        asked.push((command.to_string(), params.clone()));
        Ok(json!({"sent": true, "request": asked.len() - 1}))
    }
}

/// A `batch` request on `h`: its result (the reply's own shape is the protocol's tests').
fn batch(h: &mut Host, params: Value) -> Value {
    let reply = ask(h, json!({"id": 1, "method": "batch", "params": params}));
    assert_eq!(reply.get("ok"), Some(&Value::Bool(true)), "{reply}");
    reply.get("result").cloned().unwrap_or(Value::Null)
}

#[test]
fn a_host_that_only_asks_a_server_sends_the_world_s_commands_and_runs_its_own() {
    let mut h = empty_host();
    let asked = Rc::new(RefCell::new(Vec::new()));
    h.set_remote(Some(Box::new(Asks(asked.clone()))));
    let before = h.session().document().clone();
    let entities = before.entity_count();

    let sent = ok(
        &mut h,
        "entity.add",
        json!({"name": "Crate", "position": [1, 0, 1]}),
    );
    assert_eq!(sent, json!({"sent": true, "request": 0}));
    // Not here: the world is the server's to change, and the answer comes back later.
    assert_eq!(h.session().document(), &before);
    assert!(h.session().document().find("Crate").is_err());
    assert!(!h.is_dirty());
    // Bad parameters are refused here, at once: no round trip for a typo.
    let error = err(&mut h, "entity.add", json!({"position": "here"}));
    assert!(
        error.contains("entity.add") && error.contains("position"),
        "{error}"
    );
    assert_eq!(asked.borrow().len(), 1);
    // The server's own refusal is the answer.
    let error = err(&mut h, "sim.start", json!({}));
    assert!(
        error.contains("sim.start") && error.contains("game master"),
        "{error}"
    );
    assert_eq!(asked.borrow().len(), 1);

    // The player's own and the host's own run here: the HUD, the menus, and a host command
    // that refuses as it always did.
    let error = err(&mut h, "hud.set", json!({"profile": "nope"}));
    assert!(
        error.contains("hud.set") && error.contains("profile"),
        "{error}"
    );
    let error = err(&mut h, "net.state", json!({}));
    assert!(error.contains("no network session"), "{error}");
    let error = err(&mut h, "file.save", json!({"path": "x.gamecraft"}));
    assert!(error.contains("file.save"), "{error}");
    assert_eq!(
        asked.borrow().len(),
        1,
        "nothing of the host's own was sent"
    );
    // A query too goes to the server: what this host holds is what it was sent.
    assert_eq!(
        ok(&mut h, "world.inspect", json!({"entities": false}))["sent"],
        true
    );
    assert_eq!(asked.borrow().len(), 2);

    // A batch sends each step of the world's and runs its own; a step reports what came back.
    let r = batch(
        &mut h,
        json!({"steps": [
            {"command": "entity.add", "params": {"name": "Lamp", "position": [2, 0, 2]}},
            {"command": "entity.get", "params": {"id": "Lamp"}},
        ]}),
    );
    assert_eq!(
        (r["completed"].clone(), r["failed"].clone()),
        (json!(2), json!(0))
    );
    assert_eq!(
        r["results"][0]["result"],
        json!({"sent": true, "request": 2})
    );
    assert_eq!(
        asked
            .borrow()
            .iter()
            .map(|(command, _)| command.as_str())
            .collect::<Vec<_>>(),
        ["entity.add", "world.inspect", "entity.add", "entity.get"]
    );
    assert_eq!(h.session().document().entity_count(), entities);

    // An atomic batch with a step for the server is refused before any ran: what runs on
    // another host cannot be taken back from here.
    let r = batch(
        &mut h,
        json!({"atomic": true, "steps": [
            {"command": "entity.add", "params": {"name": "Lamp", "position": [2, 0, 2]}},
        ]}),
    );
    assert_eq!(r["rolledBack"], true);
    assert_eq!(r["completed"], 0);
    assert!(
        r["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("atomic")
    );
    assert_eq!(asked.borrow().len(), 4);

    // Without a server to ask, every command runs here again.
    h.set_remote(None);
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Crate", "position": [1, 0, 1]}),
    );
    assert!(h.session().document().find("Crate").is_ok());
    assert_eq!(asked.borrow().len(), 4);
}

#[test]
fn the_history_is_this_session_s_own_and_is_never_sent_to_the_server() {
    let mut h = empty_host();
    let asked = Rc::new(RefCell::new(Vec::new()));
    h.set_remote(Some(Box::new(Asks(asked.clone()))));
    // `edit.undo` and `edit.redo` are the engine's commands since 2026-12-11, no longer host
    // commands a remote never saw: the stub forwards everything but the player's own, so
    // without the host's own rule the server would be asked to step through a history it
    // does not hold. Here there is nothing to undo, and that is this session's answer.
    let error = err(&mut h, "edit.undo", json!({}));
    assert!(
        error.starts_with("edit.undo: ") && error.contains("nothing to undo"),
        "{error}"
    );
    let error = err(&mut h, "edit.redo", json!({"steps": 1}));
    assert!(error.contains("nothing to redo"), "{error}");
    assert!(
        asked.borrow().is_empty(),
        "the history went to the server: {:?}",
        asked.borrow()
    );
    assert!(!h.forwards("edit.undo") && !h.forwards("edit.redo"));
    // The world's commands still go.
    assert!(h.forwards("entity.add"));
}

//! What a mount changes about its weapon, through the commands
//! (`docs/design/attachments.md`, *What an attachment changes about its weapon*):
//! `attachment.add` and `attachment.set` take `recoil_scale`, `sway_scale` and `aim_zoom`, the
//! answers about a mount say what it declares and the file keeps it; a bad value names its
//! parameter and changes nothing; `entity.get` and `sim.state` say of a weapon what its mounts
//! leave of it, combined; and while the world plays a shot kicks by the factor, from the next
//! shot on, and a mount taken off is let go at once.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Component, Launcher, Model, Recoil, Socket};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A kick of exactly 2 mrad up and at most 0.6 mrad sideways, back over 0.25 s.
const RECOIL: Recoil = Recoil {
    up_min_mrad: 2.0,
    up_max_mrad: 2.0,
    side_mrad: 0.6,
    recovery_s: 0.25,
};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The example world with its mount tree, where Scout carries a soldier's model with a
/// measured `rifle` socket and a launcher whose shots kick exactly 2 mrad: not playing.
fn session() -> Session {
    let mut world = common::mounts::world();
    let scout = world.find("Scout").unwrap();
    let scout_entity = world.entity_mut(scout).unwrap();
    scout_entity.set_component(Component::Model(Model::of("models/soldier.glb")));
    scout_entity.set_component(Component::Launcher(Launcher {
        recoil: Some(Box::new(RECOIL)),
        ..Launcher::default()
    }));
    let mut sockets = world.all_model_sockets().clone();
    sockets.insert(
        "models/soldier.glb".to_string(),
        BTreeMap::from([(
            "rifle".to_string(),
            Socket {
                position: [0.2, 1.3, 0.1],
                rotation: [0.0, 0.0, 0.0, 1.0],
                hides: Vec::new(),
                joint: None,
                local: Default::default(),
                covers: Vec::new(),
            },
        )]),
    );
    // The optic the tree of the example holds, measured too, so a test can mount one.
    sockets.insert("models/optic.glb".to_string(), BTreeMap::new());
    world.set_model_sockets(sockets);
    Session::new(world)
}

/// Mounts on Scout's `rifle` socket a launcher that leaves 70 % of the recoil and half the
/// sway, with a sight on its `rail_top` that magnifies 2 times and, on the sight's `top`
/// socket, an optic that magnifies 4: the zoom of the tree is 8.
fn mount_all(s: &mut Session) -> Value {
    let r = run(
        s,
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/launcher.glb", "recoil_scale": 0.7, "sway_scale": 0.5}),
    );
    let r2 = run(
        s,
        "attachment.add",
        json!({"entity": "Scout", "path": ["rifle"], "socket": "rail_top", "asset": "models/sight.glb", "aim_zoom": 2}),
    );
    let r3 = run(
        s,
        "attachment.add",
        json!({"entity": "Scout", "path": ["rifle", "rail_top"], "socket": "top", "asset": "models/optic.glb", "aim_zoom": 4}),
    );
    assert_eq!(r["recoil_scale"], json!(0.7), "{r}");
    assert_eq!(r2["aim_zoom"], json!(2.0), "{r2}");
    assert_eq!(r3["aim_zoom"], json!(4.0), "{r3}");
    r
}

/// What `sim.state` says of Scout.
fn scout_state(s: &mut Session) -> Value {
    let r = run(s, "sim.state", json!({}));
    r["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Scout")
        .unwrap()
        .clone()
}

#[test]
fn a_mount_declares_what_it_leaves_of_its_weapon_and_every_answer_says_it() {
    let mut s = session();
    // Declared: the answer of add says it, each field only when it is set.
    let r = run(
        &mut s,
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/launcher.glb", "recoil_scale": 0.7, "sway_scale": 0.5}),
    );
    assert_eq!(r["recoil_scale"], json!(0.7), "{r}");
    assert_eq!(r["sway_scale"], json!(0.5), "{r}");
    assert!(r.get("aim_zoom").is_none(), "{r}");
    // A mount that declares nothing says nothing about it.
    let r = run(
        &mut s,
        "attachment.add",
        json!({"entity": "Scout", "path": ["rifle"], "socket": "rail_left", "asset": "models/torch.glb"}),
    );
    for key in ["recoil_scale", "sway_scale", "aim_zoom"] {
        assert!(r.get(key).is_none(), "{key} in {r}");
    }
    // The list says of each mount what it declares.
    let list = run(&mut s, "attachment.list", json!({"entity": "Scout"}));
    let rifle = &list["entities"][0]["attachments"][0];
    assert_eq!(rifle["recoil_scale"], json!(0.7), "{rifle}");
    assert_eq!(rifle["sway_scale"], json!(0.5), "{rifle}");
    assert!(rifle.get("aim_zoom").is_none(), "{rifle}");
    let torch = &rifle["attachments"][0];
    for key in ["recoil_scale", "sway_scale", "aim_zoom"] {
        assert!(torch.get(key).is_none(), "{key} in {torch}");
    }
    // The file keeps what is declared and nothing else.
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"recoil_scale\": 0.7"), "{text}");
    assert!(text.contains("\"sway_scale\": 0.5"), "{text}");
    assert!(!text.contains("aim_zoom"), "{text}");
    // Swapped for the same model: the zoom comes, the sway is taken off with null, and the
    // recoil is left as it was.
    let r = run(
        &mut s,
        "attachment.set",
        json!({"entity": "Scout", "path": ["rifle"], "asset": "models/launcher.glb", "aim_zoom": 4, "sway_scale": null}),
    );
    assert_eq!(r["recoil_scale"], json!(0.7), "{r}");
    assert!(r.get("sway_scale").is_none(), "{r}");
    assert_eq!(r["aim_zoom"], json!(4.0), "{r}");
    let scout = s.document().find("Scout").unwrap();
    let model = s.document().entity(scout).unwrap().model().unwrap();
    let rifle = model.attachments.first().unwrap();
    assert_eq!(
        (rifle.recoil_scale, rifle.sway_scale, rifle.aim_zoom),
        (Some(0.7), None, Some(4.0))
    );
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"aim_zoom\": 4.0"), "{text}");
    assert!(!text.contains("sway_scale"), "{text}");
    // What is not a factor names its parameter and changes nothing: outside the range, or not
    // a number at all.
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/torch.glb", "recoil_scale": 0}),
        &["recoil_scale", "0.1 to 10"],
    );
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/torch.glb", "sway_scale": 11}),
        &["sway_scale"],
    );
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/torch.glb", "aim_zoom": 60}),
        &["aim_zoom", "1 to 50"],
    );
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Scout", "path": ["rifle"], "asset": "models/launcher.glb", "aim_zoom": "four"}),
        &["aim_zoom", "must be a number"],
    );
}

#[test]
fn entity_get_and_sim_state_say_what_a_weapon_s_mounts_leave_of_it_combined() {
    // Not playing: a weapon says what the mounts on its model declare, combined; a mount
    // that declares nothing, and a character, say nothing.
    let mut s = session();
    let r = run(&mut s, "entity.get", json!({"id": "Rifle"}));
    assert!(r.get("attachment_factors").is_none(), "{r}");
    run(
        &mut s,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/torch.glb", "recoil_scale": 0.8}),
    );
    let r = run(&mut s, "entity.get", json!({"id": "Rifle"}));
    assert_eq!(
        r["attachment_factors"],
        json!({"recoil_scale": 0.8, "sway_scale": 1.0, "aim_zoom": 1.0})
    );
    let r = run(&mut s, "entity.get", json!({"id": "Scout"}));
    assert!(r.get("attachment_factors").is_none(), "{r}");

    // Playing: the tree on Scout's rifle, 70 % of the kick, half the sway, 8 times the aim;
    // the same answer from entity.get and from sim.state.
    let mut s = session();
    mount_all(&mut s);
    run(&mut s, "sim.start", json!({}));
    let combined = json!({"recoil_scale": 0.7, "sway_scale": 0.5, "aim_zoom": 8.0});
    let r = run(&mut s, "entity.get", json!({"id": "Scout"}));
    assert_eq!(r["attachment_factors"], combined, "{r}");
    let state = scout_state(&mut s);
    assert_eq!(state["attachment_factors"], combined, "{state}");
    // The kick of a command shot: 70 % of the launcher's 2 mrad, up and sideways, exactly.
    run(&mut s, "sim.fire", json!({"entity": "Scout"}));
    let sighted = scout_state(&mut s);
    assert_eq!(sighted["kick_mrad"][0], json!(2.0 * 0.7), "{sighted}");
    // The same shot of the bare weapon: the whole kick and the same sideways draw.
    let mut bare = session();
    run(&mut bare, "sim.start", json!({}));
    run(&mut bare, "sim.fire", json!({"entity": "Scout"}));
    let plain = scout_state(&mut bare);
    assert!(plain.get("attachment_factors").is_none(), "{plain}");
    assert_eq!(plain["kick_mrad"][0], json!(2.0), "{plain}");
    let side = plain["kick_mrad"][1].as_f64().unwrap();
    assert_eq!(sighted["kick_mrad"][1].as_f64().unwrap(), side * 0.7);
    // Aimed, on the sights, the optic is taken off: from now on the tree magnifies 2, not 8,
    // and the launcher keeps its own factors.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": true}),
    );
    run(
        &mut s,
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle", "rail_top", "top"]}),
    );
    let state = scout_state(&mut s);
    assert_eq!(
        state["attachment_factors"],
        json!({"recoil_scale": 0.7, "sway_scale": 0.5, "aim_zoom": 2.0}),
        "{state}"
    );
    run(
        &mut s,
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle", "rail_top"]}),
    );
    assert_eq!(
        scout_state(&mut s)["attachment_factors"],
        json!({"recoil_scale": 0.7, "sway_scale": 0.5, "aim_zoom": 1.0})
    );
    // The launcher's own factors taken off with null: nothing is left to say, the first kick
    // has come back, and a shot kicks the whole 2 mrad again.
    run(
        &mut s,
        "attachment.set",
        json!({"entity": "Scout", "path": ["rifle"], "asset": "models/launcher.glb", "recoil_scale": null, "sway_scale": null}),
    );
    run(&mut s, "sim.step", json!({"ticks": 15}));
    let state = scout_state(&mut s);
    assert!(state.get("attachment_factors").is_none(), "{state}");
    assert!(state.get("kick_mrad").is_none(), "{state}");
    let r = run(&mut s, "entity.get", json!({"id": "Scout"}));
    assert!(r.get("attachment_factors").is_none(), "{r}");
    run(&mut s, "sim.fire", json!({"entity": "Scout"}));
    assert_eq!(scout_state(&mut s)["kick_mrad"][0], json!(2.0));
}

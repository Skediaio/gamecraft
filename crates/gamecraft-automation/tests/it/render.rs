//! `view.render`: the request a renderer is handed, the answer, and the errors.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::*;
use gamecraft_automation::{CameraRequest, Host, base64};
use gamecraft_engine::{LooseState, PartState};
use gamecraft_world::{EntityId, LocalFrame, ModelBounds, NodeBounds, NodePart, Socket};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn without_pictures_a_renderer_is_needed() {
    let mut h = host();
    let error = err(&mut h, "view.render", json!({}));
    assert!(error.starts_with("view.render: "), "{error}");
    assert!(error.contains("renderer is needed"), "{error}");
}

#[test]
fn the_default_frames_the_whole_world() {
    let (mut h, seen) = host_with_pictures(host());
    let r = ok(&mut h, "view.render", json!({}));
    assert_eq!(r["mime"], "image/png");
    assert_eq!(r["base64"], base64(PNG_1X1));
    assert_eq!(
        (r["width"].clone(), r["height"].clone()),
        (json!(960), json!(540))
    );
    assert_eq!(r["renderer"], "fake");
    let seen = seen.borrow();
    let s = seen.last().unwrap();
    assert_eq!(s.request.camera, CameraRequest::Framing);
    assert_eq!((s.request.width, s.request.height), (960, 540));
    assert_eq!(s.request.time_s, 0.0);
    assert!(s.has_heights);
    assert_eq!(s.view_revision, h.session().view_revision());
    assert_eq!(&s.world, h.session().document());
}

#[test]
fn the_camera_variants() {
    let (mut h, seen) = host_with_pictures(host());
    ok(
        &mut h,
        "view.render",
        json!({"width": 64, "height": 32, "camera": {"position": [0, 20, 30], "target": [0, 0, 0]}}),
    );
    assert_eq!(
        seen.borrow().last().unwrap().request.camera,
        CameraRequest::LookAt {
            position: [0.0, 20.0, 30.0],
            target: [0.0, 0.0, 0.0],
            fov_y_deg: 60.0
        }
    );
    ok(
        &mut h,
        "view.render",
        json!({"camera": {"position": [1, 2, 3], "target": [4, 5, 6], "fov_y_deg": 45}}),
    );
    assert!(matches!(
        seen.borrow().last().unwrap().request.camera,
        CameraRequest::LookAt { fov_y_deg, .. } if fov_y_deg == 45.0
    ));
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": "scout"}}),
    );
    assert_eq!(
        seen.borrow().last().unwrap().request.camera,
        CameraRequest::ThirdPerson {
            entity: EntityId(3),
            distance_m: 6.0
        }
    );
    // From behind, the character's body is drawn: nobody is left out.
    assert_eq!(seen.borrow().last().unwrap().request.hidden, None);
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": 3, "view": "first_person"}}),
    );
    assert_eq!(
        seen.borrow().last().unwrap().request.camera,
        CameraRequest::FirstPerson {
            entity: EntityId(3),
            eye: None
        }
    );
    // In its eyes, its own body would fill the view from inside: it is left out, as the
    // window leaves it out.
    assert_eq!(
        seen.borrow().last().unwrap().request.hidden,
        Some(EntityId(3))
    );
    assert_eq!(
        gamecraft_automation::hidden_body(Some(EntityId(3)), true),
        Some(EntityId(3))
    );
    assert_eq!(
        gamecraft_automation::hidden_body(Some(EntityId(3)), false),
        None
    );
    assert_eq!(gamecraft_automation::hidden_body(None, true), None);
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": "Crate", "view": "third_person", "distance_m": 12.5}, "time_s": 4}),
    );
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(
        last.camera,
        CameraRequest::ThirdPerson {
            entity: EntityId(1),
            distance_m: 12.5
        }
    );
    assert_eq!(last.time_s, 4.0);
    assert_eq!(last.hidden, None);
    // A picture that follows nobody leaves nobody out, whatever came before.
    ok(&mut h, "view.render", json!({}));
    assert_eq!(seen.borrow().last().unwrap().request.hidden, None);
}

/// Through a character's eyes, what it holds is aimed when its stored input holds `aiming`:
/// the request the renderer is handed says so, and only in the first person.
#[test]
fn a_first_person_picture_is_aimed_when_the_character_aims() {
    let (mut h, seen) = host_with_pictures(host());
    let eyes = json!({"follow": {"entity": 3, "view": "first_person"}});
    let behind = json!({"follow": {"entity": 3, "view": "third_person"}});
    ok(&mut h, "view.render", eyes.clone());
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.hidden, Some(EntityId(3)));
    assert!(!last.aiming, "nobody aims yet");
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.input", json!({"entity": 3, "aiming": true}));
    ok(&mut h, "view.render", eyes.clone());
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.hidden, Some(EntityId(3)));
    assert!(last.aiming);
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": 3, "view": "first_person", "focus": 0.5}}),
    );
    assert_eq!(seen.borrow().last().unwrap().request.focus, 0.5);
    for follow in [
        json!({"entity": 3, "view": "first_person", "focus": 1.1}),
        json!({"entity": 3, "view": "third_person", "focus": 1}),
    ] {
        assert!(err(&mut h, "view.render", json!({"follow": follow})).contains("focus"));
    }
    // From behind, nobody's weapon is held: the picture is not an aimed one, whatever the
    // input.
    ok(&mut h, "view.render", behind);
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.hidden, None);
    assert!(!last.aiming);
    ok(&mut h, "sim.input", json!({"entity": 3, "aiming": false}));
    ok(&mut h, "view.render", eyes);
    assert!(!seen.borrow().last().unwrap().request.aiming);
}

/// Through the eyes of a body that lies, what it carries rests at the height of its sight, as
/// the window holds it (`docs/design/held-weapon.md`, *Lying*): the request the renderer is
/// handed says how far the body lies, the simulation's own share of its posture
/// (`gamecraft_sim::Posture::lying`), and only in the first person of a running world. Until
/// 2026-12-08 only the window worked the share out, so a still of a lying character drew its
/// weapon 20 cm under the eye, under the ground (found by the weapon-stance work, PR #13).
#[test]
fn a_first_person_picture_is_handed_how_far_the_followed_body_lies() {
    let (mut h, seen) = host_with_pictures(host());
    let eyes = json!({"follow": {"entity": 3, "view": "first_person"}});
    let behind = json!({"follow": {"entity": 3, "view": "third_person"}});
    // Not played: the body is the document's, standing.
    ok(&mut h, "view.render", eyes.clone());
    assert_eq!(seen.borrow().last().unwrap().request.lying, 0.0);
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "view.render", eyes.clone());
    assert_eq!(seen.borrow().last().unwrap().request.lying, 0.0, "standing");
    // Down to the ground: on the way, by share; prone, 1, as the window's own frame has it.
    ok(&mut h, "sim.input", json!({"entity": 3, "stance": "prone"}));
    ok(&mut h, "sim.step", json!({"ticks": 60}));
    ok(&mut h, "view.render", eyes.clone());
    let going_down = seen.borrow().last().unwrap().request.lying;
    assert!(
        going_down > 0.0 && going_down < 1.0,
        "on the way down, by share: {going_down}"
    );
    ok(&mut h, "sim.step", json!({"ticks": 90}));
    ok(&mut h, "view.render", eyes.clone());
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.lying, 1.0, "prone, up on the elbows");
    // The same share the window works out for its own frame, from the posture the picture
    // poses the body by.
    let posture = *h.session().live().unwrap().posture(EntityId(3)).unwrap();
    assert_eq!(last.lying, posture.lying());
    let body = last
        .bodies
        .iter()
        .find(|(id, _)| *id == EntityId(3))
        .map(|(_, body)| body.upright)
        .unwrap();
    assert_eq!(body, posture.upright);
    assert!((body - 0.2).abs() < 1e-9, "{body}");
    // From behind the body nothing is held in the first person, however far it lies.
    ok(&mut h, "view.render", behind);
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.lying, 0.0, "the third person holds nothing");
    assert!(
        last.bodies.iter().any(|(id, _)| *id == EntityId(3)),
        "the body is still posed lying: {:?}",
        last.bodies
    );
    // The crouch carries the weapon as standing does.
    ok(
        &mut h,
        "sim.input",
        json!({"entity": 3, "stance": "crouch"}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 120}));
    ok(&mut h, "view.render", eyes);
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.lying, 0.0, "crouched: {:?}", last.bodies);
    // Stopped, the document stands.
    ok(&mut h, "sim.input", json!({"entity": 3, "stance": "prone"}));
    ok(&mut h, "sim.step", json!({"ticks": 150}));
    ok(&mut h, "sim.stop", json!({}));
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": 3, "view": "first_person"}}),
    );
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.lying, 0.0, "nothing plays: the document stands");
    assert!(last.bodies.is_empty());
}

#[test]
fn a_picture_receives_the_live_weapon_switch_and_its_progress() {
    let (mut h, seen) = host_with_pictures(host());
    let added = ok(
        &mut h,
        "entity.add",
        json!({"name": "Carrier", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "weapons", "slots": [
                {"name": "rifle", "launcher": {}},
                {"name": "sidearm", "launcher": {}, "switch_s": 0.8}
            ]}
        ]}),
    );
    let id = EntityId(added["id"].as_u64().unwrap());
    let eyes = json!({"follow": {"entity": "Carrier", "view": "first_person"}});
    ok(&mut h, "view.render", eyes.clone());
    assert!(seen.borrow().last().unwrap().request.hands.is_empty());
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Carrier", "weapon": "next"}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 13}));
    ok(&mut h, "view.render", eyes.clone());
    let hands = seen.borrow().last().unwrap().request.hands[&id];
    assert_eq!(hands.active, 1);
    let (from, to, progress) = hands.switching.unwrap();
    assert_eq!((from, to), (0, 1));
    assert!((0.2..0.3).contains(&progress), "{progress}");
    ok(&mut h, "sim.step", json!({"ticks": 48}));
    ok(&mut h, "view.render", eyes);
    let hands = seen.borrow().last().unwrap().request.hands[&id];
    assert_eq!(hands.active, 1);
    assert_eq!(hands.switching, None);
}

#[test]
fn a_picture_receives_the_part_states_of_the_visible_half_of_a_switch() {
    let (mut h, seen) = host_with_pictures(host());
    let added = ok(
        &mut h,
        "entity.add",
        json!({"name": "Carrier", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "weapons", "slots": [
                {"name": "first", "launcher": {"parts": {
                    "cover": {"node": "first_cover", "states": {"closed": null, "open": "first_open"}}
                }}},
                {"name": "second", "switch_s": 0.8, "launcher": {"parts": {
                    "cover": {"node": "second_cover", "states": {"closed": null, "open": "second_open"}}
                }}}
            ]}
        ]}),
    );
    let id = EntityId(added["id"].as_u64().unwrap());
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "launcher.part",
        json!({"entity": "Carrier", "part": "cover", "state": "open"}),
    );
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Carrier", "weapon": "next"}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 13}));
    ok(&mut h, "view.render", json!({}));
    assert_eq!(
        seen.borrow().last().unwrap().request.parts.held,
        vec![(id, vec![part("first_cover", Some("first_open"))])]
    );
    ok(&mut h, "sim.step", json!({"ticks": 24}));
    ok(&mut h, "view.render", json!({}));
    assert_eq!(
        seen.borrow().last().unwrap().request.parts.held,
        vec![(id, vec![part("second_cover", None)])]
    );
}

/// A camera of the world takes the picture: the request the renderer is handed names the
/// entity, whichever way it was given, and nobody is left out.
#[test]
fn a_camera_of_the_world_takes_the_picture() {
    let (mut h, seen) = host_with_pictures(host());
    // The camera is an entity like any other, with a component.
    let added = ok(
        &mut h,
        "entity.add",
        json!({"name": "Gate cam", "position": [10, 4, -2], "rotation_y_deg": 30.0,
               "components": [{"type": "camera", "fov_y_deg": 50, "pitch_deg": -15}]}),
    );
    let id = added["id"].as_u64().expect("the new entity's id");
    // The world's cameras are found with the other entities, by their component.
    let found = ok(&mut h, "entity.find", json!({"component": "camera"}));
    assert_eq!(found["total"], json!(1));
    assert_eq!(found["entities"][0]["name"], json!("Gate cam"));
    assert_eq!(found["entities"][0]["components"], json!(["camera"]));
    // By name and by id: the renderer is handed the entity, and nobody is left out.
    for entity in [json!("Gate cam"), json!(id), json!("GATE CAM")] {
        ok(&mut h, "view.render", json!({"camera": {"entity": entity}}));
        let seen = seen.borrow();
        let last = seen.last().unwrap();
        assert_eq!(
            last.request.camera,
            CameraRequest::Stored {
                entity: EntityId(id)
            },
            "{entity}"
        );
        assert_eq!(last.request.hidden, None);
        assert_eq!(&last.world, h.session().document());
    }
    // While the world is drawn from the camera, the camera itself is only data: the
    // document does not change.
    let document = h.session().document().to_json().unwrap();
    ok(
        &mut h,
        "view.render",
        json!({"camera": {"entity": "Gate cam"}}),
    );
    assert_eq!(h.session().document().to_json().unwrap(), document);
    // "The gate cam, 2 m higher" is a plain edit of the entity, read by the next picture.
    ok(
        &mut h,
        "entity.set",
        json!({"id": id, "position": [10, 6, -2]}),
    );
    let e = h.session().document().entity(EntityId(id)).unwrap();
    assert_eq!(
        (e.position, e.camera().unwrap().fov_y_deg),
        ([10.0, 6.0, -2.0], 50.0)
    );
    // A camera given by numbers still works, and says nothing about entities.
    ok(
        &mut h,
        "view.render",
        json!({"camera": {"position": [1, 2, 3], "target": [4, 5, 6], "fov_y_deg": 45}}),
    );
    assert!(matches!(
        seen.borrow().last().unwrap().request.camera,
        CameraRequest::LookAt { .. }
    ));
    // What is refused, and why, before anything is drawn.
    let drew = seen.borrow().len();
    for (params, says) in [
        // An entity without the component.
        (
            json!({"camera": {"entity": "Crate"}}),
            "has no camera component",
        ),
        (json!({"camera": {"entity": 99}}), "no entity has the id 99"),
        (json!({"camera": {"entity": "Nobody"}}), "Nobody"),
        // Both spellings in one object.
        (
            json!({"camera": {"entity": "Gate cam", "position": [0, 1, 0]}}),
            "give `entity` alone",
        ),
        (
            json!({"camera": {"entity": "Gate cam", "fov_y_deg": 60}}),
            "give `entity` alone",
        ),
        // Neither a camera nor a followed entity.
        (
            json!({"camera": {"entity": "Gate cam"}, "follow": {"entity": "scout"}}),
            "not both",
        ),
    ] {
        let error = err(&mut h, "view.render", params.clone());
        assert!(error.starts_with("view.render: "), "{params}: {error}");
        assert!(error.contains(says), "{params}: {error}");
    }
    assert_eq!(
        seen.borrow().len(),
        drew,
        "nothing was drawn for a refused request"
    );
}

#[test]
fn bad_requests_are_refused_before_drawing() {
    let (mut h, seen) = host_with_pictures(host());
    for (params, says) in [
        (json!({"width": 0}), "`width`"),
        (json!({"width": 5000}), "`width`"),
        (json!({"height": -3}), "`height`"),
        (json!({"height": 1.5}), "`height`"),
        (json!({"camera": {"position": [0, 1, 0]}}), "target"),
        (
            json!({"camera": {"position": [0, 1, 0], "target": [0, 1, 0]}}),
            "target",
        ),
        (
            json!({"camera": {"position": [0, 1, 0], "target": [0, 0, 0], "fov_y_deg": 0}}),
            "fov_y_deg",
        ),
        (
            json!({"camera": {"position": [0, 1], "target": [0, 0, 0]}}),
            "position",
        ),
        (
            json!({"camera": {"position": [0, 1, 0], "target": [0, 0, 0], "zoom": 2}}),
            "zoom",
        ),
        (
            json!({"camera": {"position": [0, 9, 9], "target": [0, 0, 0]}, "follow": {"entity": 3}}),
            "not both",
        ),
        (json!({"follow": {"entity": "Nobody"}}), "Nobody"),
        (json!({"follow": {"entity": 99}}), "99"),
        (json!({"follow": {}}), "entity"),
        (json!({"follow": {"entity": 3, "view": "top"}}), "view"),
        (
            json!({"follow": {"entity": 3, "distance_m": 0}}),
            "distance_m",
        ),
        (
            json!({"follow": {"entity": 3, "view": "first_person", "distance_m": 4}}),
            "distance_m",
        ),
        (json!({"time_s": -1}), "time_s"),
        (json!({"camera": 5}), "camera"),
        (json!({"zoom": 2}), "zoom"),
    ] {
        let error = err(&mut h, "view.render", params.clone());
        assert!(error.starts_with("view.render: "), "{params}: {error}");
        assert!(error.contains(says), "{params}: {error}");
    }
    assert!(seen.borrow().is_empty());
}

#[test]
fn while_playing_the_running_world_is_drawn() {
    let (mut h, seen) = host_with_pictures(host());
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 30}));
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Dropped", "at": [2, 2]}),
    );
    let r = ok(&mut h, "view.render", json!({}));
    assert_eq!(r["entities"], 4);
    let seen = seen.borrow();
    let s = seen.last().unwrap();
    assert_eq!(s.world.entity_count(), 4);
    assert_eq!(h.session().document().entity_count(), 3);
    assert_eq!(&s.world, h.session().current_world());
    assert_eq!(s.request.time_s, 0.5);
    assert_eq!(s.view_revision, h.session().view_revision());
}

#[test]
fn a_picture_can_be_written_to_a_file() {
    let dir = TempDir::new("render");
    let (mut h, _) = host_with_pictures(host_in(&dir));
    let r = ok(
        &mut h,
        "view.render",
        json!({"path": "shot.png", "width": 32, "height": 16}),
    );
    assert!(r["path"].as_str().unwrap().ends_with("shot.png"));
    assert_eq!(r["bytes"], PNG_1X1.len());
    assert_eq!(
        (r["width"].clone(), r["height"].clone()),
        (json!(32), json!(16))
    );
    assert!(r.get("base64").is_none());
    assert_eq!(std::fs::read(dir.join("shot.png")).unwrap(), PNG_1X1);
    // A picture is drawn again at will: it may replace one.
    ok(&mut h, "view.render", json!({"path": "shot.png"}));
    let error = err(&mut h, "view.render", json!({"path": "shot.jpg"}));
    assert!(error.contains(".png"), "{error}");
    let error = err(&mut h, "view.render", json!({"path": "../shot.png"}));
    assert!(error.contains("`..`"), "{error}");

    let (mut rootless, _) = host_with_pictures(host());
    let error = err(&mut rootless, "view.render", json!({"path": "shot.png"}));
    assert!(error.contains("--automation-write-root"), "{error}");
}

#[test]
fn a_failing_renderer_is_an_error() {
    struct Broken;
    impl gamecraft_automation::Pictures for Broken {
        fn render(
            &mut self,
            _: &gamecraft_world::World,
            _: Option<&gamecraft_world::HeightField>,
            _: u64,
            _: &gamecraft_automation::RenderRequest,
        ) -> Result<gamecraft_automation::Rendered, String> {
            Err("the adapter was lost".into())
        }
    }
    let mut h = host().with_pictures(Box::new(Broken));
    let error = err(&mut h, "view.render", json!({}));
    assert_eq!(error, "view.render: the adapter was lost");
}

#[test]
fn a_picture_takes_a_shadow_filter_of_its_own() {
    use gamecraft_automation::PictureShadowFilter;
    let (mut h, seen) = host_with_pictures(host());
    // None: the preset's picture.
    ok(&mut h, "view.render", json!({}));
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!((last.shadow_filter, last.shadow_radius_m), (None, None));
    // PCSS, with its default penumbra; and the 16-tap disk over a radius given.
    ok(&mut h, "view.render", json!({"shadow_filter": "pcss"}));
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.shadow_filter, Some(PictureShadowFilter::Pcss));
    assert_eq!(last.shadow_radius_m, None);
    ok(
        &mut h,
        "view.render",
        json!({"shadow_filter": "pcf16", "shadow_radius_m": 0.2}),
    );
    let last = seen.borrow().last().unwrap().request.clone();
    assert_eq!(last.shadow_filter, Some(PictureShadowFilter::Pcf16));
    assert_eq!(last.shadow_radius_m, Some(0.2));
    ok(&mut h, "view.render", json!({"shadow_filter": "hard"}));
    assert_eq!(
        seen.borrow().last().unwrap().request.shadow_filter,
        Some(PictureShadowFilter::Hard)
    );
    // Refusals that name the parameter and the way out; nothing is drawn.
    let drawn = seen.borrow().len();
    for (params, says) in [
        (json!({"shadow_filter": "soft"}), "pcf"),
        (json!({"shadow_filter": "PCSS"}), "pcss"),
        (json!({"shadow_radius_m": 0.2}), "pcf16"),
        (
            json!({"shadow_filter": "pcf9", "shadow_radius_m": 0.2}),
            "pcss",
        ),
        (
            json!({"shadow_filter": "pcss", "shadow_radius_m": 1.5}),
            "0 to 1",
        ),
        (
            json!({"shadow_filter": "pcss", "shadow_radius_m": -1.0}),
            "0 to 1",
        ),
        (json!({"shadow_filter": 4}), "shadow_filter"),
    ] {
        let e = err(&mut h, "view.render", params.clone());
        assert!(e.contains(says), "{params}: {e}");
    }
    assert_eq!(
        seen.borrow().len(),
        drawn,
        "a refused request draws nothing"
    );
}

#[test]
fn a_picture_takes_an_exposure_of_its_own() {
    let (mut h, seen) = host_with_pictures(host());
    // Left out: the world's exposure, as the window shows it.
    ok(&mut h, "view.render", json!({}));
    assert_eq!(seen.borrow().last().unwrap().request.exposure, None);
    // Stops on top of the automatic exposure: one stop darker, and the limits.
    for stops in [-1.0, 0.5, -8.0, 8.0] {
        ok(&mut h, "view.render", json!({"exposure": stops}));
        assert_eq!(seen.borrow().last().unwrap().request.exposure, Some(stops));
    }
    // Refusals that name the parameter and the way out; nothing is drawn.
    let drawn = seen.borrow().len();
    for (params, says) in [
        (json!({"exposure": 9}), "-8 to 8"),
        (json!({"exposure": -8.5}), "-8 to 8"),
        (json!({"exposure": "dark"}), "`exposure` must be number"),
    ] {
        let e = err(&mut h, "view.render", params.clone());
        assert!(e.contains(says), "{params}: {e}");
    }
    assert_eq!(
        seen.borrow().len(),
        drawn,
        "a refused request draws nothing"
    );
}

#[test]
fn a_playing_character_is_seen_from_where_its_posture_puts_its_eyes() {
    let (mut h, seen) = host_with_pictures(host());
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "scout", "stance": "prone", "head_yaw_deg": 50}),
    );
    ok(&mut h, "sim.step", json!({"seconds": 2}));
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": "scout", "view": "first_person"}}),
    );
    let last = seen.borrow().last().unwrap().request.clone();
    let CameraRequest::FirstPerson {
        entity,
        eye: Some(eye),
    } = last.camera
    else {
        panic!("a first-person camera with an eye: {:?}", last.camera)
    };
    assert_eq!(entity, EntityId(3));
    let live = h.session().live().unwrap();
    let scout = live.world().entity(entity).unwrap();
    assert_eq!(eye.position, live.eye(entity).unwrap());
    // Prone up on the elbows: the eye 0.33 m over the feet, 1.2 m ahead of them.
    assert!((eye.position[1] - scout.position[1] - 0.33).abs() < 1e-9);
    assert!(
        (eye.position[2] - (scout.position[2] - 1.2)).abs() < 1e-9,
        "{eye:?}"
    );
    // The head turns 50 degrees left of the facing (prone, it may turn 60).
    assert_eq!(eye.looking_deg, scout.rotation_y_deg + 50.0);
}

/// A rifleman with the example weapon's parts on a flat range, its model measured by the
/// host: the muzzle, the port and the well, the case and the magazine.
fn range() -> Host {
    let mut h = empty_host();
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "model", "asset": "models/rifle.glb"},
            {"type": "launcher", "rate_s": 0.1, "magazine": 2, "reload_s": 1, "dispersion_mrad": 0,
             "parts": {
                "cover": {"node": "port_cover", "states": {"closed": null, "open": "cover_open"}},
                "bolt": {"node": "bolt_carrier", "states": {"home": null, "back": "bolt_back"}},
                "selector": {"node": "selector", "at_start": "semi",
                             "states": {"semi": null, "auto": "selector_auto"}}},
             "ejects": {"node": "case", "socket": "eject_port", "speed_mps": 3, "spin_rps": 4,
                        "mass_kg": 0.01, "life_s": 10},
             "drops": {"node": "magazine", "mass_kg": 0.2, "life_s": 30}}]}),
    );
    let s = h.session_mut();
    s.set_model_bounds(
        [(
            "models/rifle.glb".to_string(),
            ModelBounds {
                min: [-0.05, -0.1, -0.8],
                max: [0.05, 0.2, 0.05],
            },
        )]
        .into(),
    );
    s.set_model_nodes(
        [(
            "models/rifle.glb".to_string(),
            [
                (
                    "case".to_string(),
                    NodePart {
                        position: [0.02, 0.155, -0.10],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        bounds: Some(NodeBounds {
                            min: [0.015, 0.135, -0.12],
                            max: [0.025, 0.175, -0.08],
                        }),
                    },
                ),
                (
                    "magazine".to_string(),
                    NodePart {
                        position: [0.0, 0.1, -0.08],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        bounds: Some(NodeBounds {
                            min: [-0.015, 0.0, -0.11],
                            max: [0.015, 0.2, -0.05],
                        }),
                    },
                ),
            ]
            .into(),
        )]
        .into(),
    );
    let socket = |position: [f64; 3]| Socket {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        joint: None,
        local: LocalFrame::IDENTITY,
        hides: Vec::new(),
        covers: Vec::new(),
    };
    s.set_model_sockets(
        [(
            "models/rifle.glb".to_string(),
            [
                ("muzzle".to_string(), socket([0.0, 0.13, -0.75])),
                ("eject_port".to_string(), socket([0.02, 0.155, -0.10])),
                ("magazine_well".to_string(), socket([0.0, 0.1, -0.08])),
            ]
            .into(),
        )]
        .into(),
    );
    h
}

fn part(node: &str, clip: Option<&str>) -> PartState {
    PartState {
        node: node.into(),
        clip: clip.map(str::to_string),
    }
}

/// A picture takes what the simulation has of the launchers' separable parts
/// (`docs/design/clips.md`): the parts held by state with the clip whose last pose they hold,
/// the loose parts where their bodies lie, and the nodes of the weapon's model that are out.
#[test]
fn a_picture_takes_the_parts_the_simulation_holds_and_throws() {
    let (mut h, seen) = host_with_pictures(range());
    let id = EntityId(1);
    // Nothing plays: nothing to draw.
    ok(&mut h, "view.render", json!({}));
    assert_eq!(
        seen.borrow().last().unwrap().request.parts,
        Default::default()
    );
    ok(&mut h, "sim.start", json!({}));
    // Two shots empty the magazine: the cover is held open, the bolt held back, a case came
    // out of each shot and the magazine dropped; the weapon's case and magazine are out.
    ok(&mut h, "sim.fire", json!({"entity": "Rifleman"}));
    ok(&mut h, "sim.step", json!({"ticks": 7}));
    ok(&mut h, "sim.fire", json!({"entity": "Rifleman"}));
    ok(&mut h, "view.render", json!({}));
    let request = seen.borrow().last().unwrap().request.clone();
    assert_eq!(
        request.parts.held,
        vec![(
            id,
            vec![
                part("port_cover", Some("cover_open")),
                part("bolt_carrier", Some("bolt_back")),
                part("selector", None),
            ]
        )],
        "{:?}",
        request.parts.held
    );
    let nodes: Vec<&str> = request
        .parts
        .loose
        .iter()
        .map(|p| p.node.as_str())
        .collect();
    assert_eq!(
        nodes,
        ["case", "case", "magazine"],
        "{:?}",
        request.parts.loose
    );
    assert_eq!(
        request.parts.out,
        vec![(id, vec!["case".to_string(), "magazine".to_string()])]
    );
    // Where the simulation has them, exactly.
    let live = h.session().live().unwrap();
    let loose: Vec<LooseState> = live
        .loose_parts()
        .iter()
        .map(|p| LooseState {
            asset: p.asset.clone(),
            node: p.node.clone(),
            position: p.pose.position,
            rotation: p.pose.rotation,
            id: p.id,
            entity: p.entity,
            // How long it has flown, as the engine counts it (`flight_s`): the steps since the
            // one it was thrown in, as seconds.
            age_s: live.tick().saturating_add(1).saturating_sub(p.born_tick) as f64
                * gamecraft_sim::DT,
            socket: p.outlet.socket.clone(),
            outlet: p.outlet.pose.position,
            outlet_rotation: p.outlet.pose.rotation,
        })
        .collect();
    assert_eq!(request.parts.loose, loose);
    let near = |a: [f64; 3], b: [f64; 3]| {
        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6 && (a[2] - b[2]).abs() < 1e-6
    };
    // The first shot was eight ticks ago (seven stepped, and this one), the second and the
    // drop this tick: the parts are that old, and came out of the port and the well as the
    // simulation had them on the body.
    assert_eq!(request.parts.loose[0].id, 1);
    assert_eq!(request.parts.loose[0].entity, id);
    assert!((request.parts.loose[0].age_s - 8.0 * gamecraft_sim::DT).abs() < 1e-9);
    assert!((request.parts.loose[1].age_s - gamecraft_sim::DT).abs() < 1e-12);
    assert!((request.parts.loose[2].age_s - gamecraft_sim::DT).abs() < 1e-12);
    assert_eq!(request.parts.loose[0].socket, "eject_port");
    assert_eq!(request.parts.loose[2].socket, "magazine_well");
    let outlet = request.parts.loose[1].outlet;
    assert!(
        near(outlet, [0.02, 0.155, -0.10]),
        "the port on the body: {outlet:?}"
    );
    assert_eq!(request.parts.loose[0].asset, "models/rifle.glb");
    // Before anything moved: the second case is at the port and the magazine at the well,
    // where a picture draws the rifle: on the entity's frame, the model's origin at the
    // entity (the port 15.5 cm above it, 2 cm to the right and 10 cm behind; the well 5.5 cm
    // lower).
    let (second, magazine) = (
        request.parts.loose[1].position,
        request.parts.loose[2].position,
    );
    assert!(near(second, [0.02, 0.155, -0.10]), "{second:?}");
    assert!(near(magazine, [0.0, 0.10, -0.08]), "{magazine:?}");
    // The reload ends: the new magazine is in (only the cases are out), the bolt is still
    // held back until it is charged.
    ok(&mut h, "sim.step", json!({"ticks": 60}));
    ok(&mut h, "view.render", json!({}));
    let request = seen.borrow().last().unwrap().request.clone();
    assert_eq!(request.parts.out, vec![(id, vec!["case".to_string()])]);
    assert!(
        request.parts.held[0]
            .1
            .contains(&part("bolt_carrier", Some("bolt_back")))
    );
    ok(&mut h, "launcher.charge", json!({"entity": "Rifleman"}));
    ok(&mut h, "view.render", json!({}));
    let request = seen.borrow().last().unwrap().request.clone();
    assert!(
        request.parts.held[0]
            .1
            .contains(&part("bolt_carrier", None))
    );
    // Ten seconds on the cases are gone: the weapon is whole again.
    ok(&mut h, "sim.step", json!({"seconds": 11}));
    ok(&mut h, "view.render", json!({}));
    let request = seen.borrow().last().unwrap().request.clone();
    let nodes: Vec<&str> = request
        .parts
        .loose
        .iter()
        .map(|p| p.node.as_str())
        .collect();
    assert_eq!(nodes, ["magazine"]);
    assert!(request.parts.out.is_empty(), "{:?}", request.parts.out);
}

#[test]
fn a_picture_of_a_world_after_a_shot_is_handed_the_marks_and_the_tick_they_age_at() {
    use gamecraft_world::{Material, Terrain, TerrainSource, World};
    let mut world = World::new("Range", 11);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world.materials.insert(
        "drywall".into(),
        Material {
            effect: None,
            resistance_mpa: 270.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 300.0,
            density_kg_m3: None,
            wear: None,
        },
    );
    let (mut h, seen) =
        host_with_pictures(Host::new(world, gamecraft_automation::Access::default()));
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -10.006], "components": [
            {"type": "shape", "kind": "box", "size": [4.0, 3.0, 0.012]},
            {"type": "material", "material": "drywall"}]}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "diameter_mm": 5.7, "penetrator": 0.6}]}),
    );
    // Not playing: no marks.
    ok(&mut h, "view.render", json!({}));
    assert!(seen.borrow().last().unwrap().request.marks.is_empty());
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.fire", json!({"entity": "Gun"}));
    ok(&mut h, "sim.step", json!({"ticks": 30}));
    ok(&mut h, "view.render", json!({}));
    let request = seen.borrow().last().unwrap().request.clone();
    assert_eq!(request.marks.len(), 2, "an entry and an exit: {request:?}");
    assert!(!request.marks[0].exit && request.marks[1].exit);
    assert_eq!(request.tick, 30);
    let age = request.marks[0].age_s(request.tick);
    assert!(
        age > 0.4 && age < 0.5,
        "{age}: the round arrived within the first tick or two"
    );
    // The marks go with the simulation.
    ok(&mut h, "sim.stop", json!({}));
    ok(&mut h, "view.render", json!({}));
    assert!(seen.borrow().last().unwrap().request.marks.is_empty());
}

/// A picture is handed the shots of the last second (`docs/design/animation.md`, *The
/// shot*): what `sim.step` told of the launchers, as the window takes the same shots from the
/// engine, so a picture taken within the flash's frames shows the flash, the kick and the
/// clip's pose, as the window does at that clock. Until 2026-12-08 only the window handed
/// shots to a renderer (M3 item 13), and a still right after a shot showed none of it.
#[test]
fn a_picture_is_handed_the_shots_of_the_last_second_as_the_window_takes_them() {
    use gamecraft_engine::{SHOTS_KEPT_S, ShotCycle, ShotKind};
    use gamecraft_world::{FireMode, Terrain, TerrainSource, World};
    let mut world = World::new("Range", 11);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let (mut h, seen) =
        host_with_pictures(Host::new(world, gamecraft_automation::Access::default()));
    let launcher = json!({"type": "launcher", "dispersion_mrad": 0, "magazine": 30,
        "reload_s": 2.4});
    let mut gun = launcher.clone();
    gun["rate_s"] = json!(0.1);
    let mut single = launcher.clone();
    single["rate_s"] = json!(0.3);
    single["magazine"] = json!(1);
    let single_cycle = ShotCycle {
        rate_s: 0.3,
        reload_s: 2.4,
    };
    let mut lever = launcher.clone();
    lever["rate_s"] = json!(0.2);
    lever["fire_modes"] = json!(["semi", "auto"]);
    lever["parts"] = json!({"selector": {"node": "selector", "at_start": "semi",
        "states": {"semi": null, "auto": "selector_auto"}}});
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [gun]}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Lever", "position": [5, 0, 0], "components": [
            {"type": "character"}, lever]}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Single", "position": [-5, 0, 0], "components": [
            {"type": "character"}, single]}),
    );
    let request = |seen: &Rc<RefCell<Vec<Seen>>>| seen.borrow().last().unwrap().request.clone();
    let shots = |seen: &Rc<RefCell<Vec<Seen>>>| request(seen).shots;
    let cycle = ShotCycle {
        rate_s: 0.1,
        reload_s: 2.4,
    };
    // Not playing, and before the first shot: nothing.
    ok(&mut h, "view.render", json!({}));
    assert!(shots(&seen).is_empty());
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "view.render", json!({}));
    assert!(shots(&seen).is_empty(), "before the first shot");
    // `sim.fire` fires now, at the tick the world stands on, and the next `sim.step` reports
    // it in `shots`. A picture between the two shows it all the same: the simulation holds
    // it. The engine's note is the window's: what the window plays is what the picture shows,
    // with the launcher's numbers as it stood when it fired.
    ok(&mut h, "sim.fire", json!({"entity": "Gun"}));
    ok(&mut h, "view.render", json!({}));
    let fired = shots(&seen);
    assert_eq!(fired.len(), 1, "{fired:?}");
    let shot = &fired[0];
    assert_eq!(shot.entity, EntityId(named(&mut h, "Gun")));
    assert_eq!(shot.kind, ShotKind::Fire);
    assert_eq!((shot.tick, shot.at_s), (0, 0.0));
    assert_eq!(shot.cycle, Some(cycle));
    assert!(
        shot.point[1] > 1.0 && shot.point[1] < 2.0,
        "the muzzle above the gun: {:?}",
        shot.point
    );
    assert_eq!(request(&seen).time_s, 0.0);
    assert_eq!(
        h.session_mut().take_shots(),
        fired,
        "the window takes the same shots from the engine"
    );
    assert!(h.session_mut().take_shots().is_empty(), "each once");
    // One tick on: the step reports the shot, the same one, kept once, and the window is not
    // told it again; the picture's clock is a frame in, where the flash shows.
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    ok(&mut h, "view.render", json!({}));
    assert_eq!(
        request(&seen).shots,
        fired,
        "told again by the step: kept once"
    );
    assert!((request(&seen).time_s - 1.0 / 60.0).abs() < 1e-12);
    assert!(
        h.session_mut().take_shots().is_empty(),
        "the window was told it once"
    );
    // Half a second in the picture is still handed the shot; from [`SHOTS_KEPT_S`] on none
    // is: the window's own window. The ring keeps the shot, and the picture's clock says what
    // shows: a picture asked at an earlier clock shows what showed then.
    ok(&mut h, "sim.step", json!({"ticks": 15}));
    ok(&mut h, "view.render", json!({"time_s": 0.5}));
    assert_eq!(shots(&seen), fired, "half a second in: still handed");
    ok(
        &mut h,
        "view.render",
        json!({"time_s": shot.at_s + SHOTS_KEPT_S}),
    );
    assert!(shots(&seen).is_empty(), "a second after the shot: nothing");
    ok(&mut h, "view.render", json!({"time_s": 0.25}));
    assert_eq!(shots(&seen), fired, "at the clock of a quarter second in");
    // A second after the shot the simulation's own ring forgot it too.
    ok(&mut h, "sim.step", json!({"seconds": 1}));
    ok(&mut h, "view.render", json!({}));
    assert!(shots(&seen).is_empty(), "a second after the shot");
    // A change of fire mode is the lever's clip with its mode, as authored (its cycle is the
    // launcher's, as the window reads it), told once however many pictures follow.
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Lever", "fire_mode": true}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    ok(&mut h, "view.render", json!({}));
    let change = shots(&seen);
    assert_eq!(change.len(), 1, "{change:?}");
    assert_eq!(change[0].entity, EntityId(named(&mut h, "Lever")));
    assert_eq!(change[0].kind, ShotKind::Selector(FireMode::Auto));
    assert_eq!(
        change[0].cycle,
        Some(ShotCycle {
            rate_s: 0.2,
            reload_s: 2.4
        })
    );
    ok(&mut h, "view.render", json!({}));
    assert_eq!(shots(&seen), change, "the same clock, the same shots");
    assert_eq!(
        h.session_mut().take_shots(),
        change,
        "the window takes the change once, the same"
    );
    // A shot of an entity removed since is handed over as it was, with the numbers of its
    // launcher: the renderer draws what it still can and leaves the rest (a clip of a model
    // that is gone); a picture never fails on it.
    let lever = named(&mut h, "Lever");
    ok(&mut h, "sim.fire", json!({"entity": "Gun"}));
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    ok(&mut h, "entity.remove", json!({"id": lever}));
    ok(&mut h, "view.render", json!({}));
    let last = shots(&seen);
    assert_eq!(
        last.len(),
        2,
        "the change and the shot, oldest first: {last:?}"
    );
    assert_eq!(
        last[0].entity,
        EntityId(lever),
        "the removed one, as it was told"
    );
    assert_eq!(last[0].cycle.map(|c| c.rate_s), Some(0.2));
    assert_eq!(last[1].entity, EntityId(named(&mut h, "Gun")));
    assert_eq!(last[1].kind, ShotKind::Fire);
    assert_eq!(
        last[1].cycle,
        Some(cycle),
        "as its launcher stood when it fired"
    );
    // Stopped, the document shows none; a new start keeps nothing of the shots before.
    ok(&mut h, "sim.stop", json!({}));
    ok(&mut h, "view.render", json!({}));
    assert!(shots(&seen).is_empty(), "nothing plays");
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "view.render", json!({}));
    assert!(shots(&seen).is_empty(), "after a start");
    // A trigger held through a launcher of one round: the shot, then a pull on the empty
    // magazine, each a shot of its own kind with the same numbers of the launcher and the
    // same muzzle; told once in twenty ticks, and the window is told both.
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Single", "fire": true}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 20}));
    ok(&mut h, "view.render", json!({}));
    let single = named(&mut h, "Single");
    let pulls = shots(&seen);
    assert_eq!(pulls.len(), 2, "{pulls:?}");
    assert_eq!(
        (pulls[0].kind, pulls[1].kind),
        (ShotKind::Fire, ShotKind::Dry)
    );
    assert!(
        pulls.iter().all(|s| s.entity == EntityId(single)),
        "{pulls:?}"
    );
    assert!(pulls[1].tick > pulls[0].tick, "{pulls:?}");
    assert_eq!(
        pulls.iter().map(|s| s.cycle).collect::<Vec<_>>(),
        vec![Some(single_cycle); 2]
    );
    assert!(
        pulls.iter().all(|s| s.point == pulls[0].point),
        "the muzzle, both times: {:?}",
        pulls
    );
    assert_eq!(h.session_mut().take_shots(), pulls, "the window too");
}

#[test]
fn configured_picture_cameras_override_the_world_without_editing_it() {
    let (mut h, seen) = host_with_pictures(host());
    let saved = json!({"mode": "fixed", "position": [1, 8, 3], "look_at": [0, 0, 0]});
    let other = json!({"mode": "top_down", "target": "scout", "projection": "orthographic"});
    let configured = ok(&mut h, "camera.set", saved)["camera"].clone();
    ok(&mut h, "view.render", json!({}));
    let default = seen.borrow().last().unwrap().request.camera.clone();
    ok(&mut h, "view.render", json!({"camera": other}));
    let override_camera = seen.borrow().last().unwrap().request.camera.clone();
    assert_ne!(default, override_camera);
    assert_eq!(override_camera.followed(), Some((EntityId(3), false)));
    assert_eq!(ok(&mut h, "camera.get", json!({}))["camera"], configured);
    assert!(
        err(
            &mut h,
            "view.render",
            json!({"camera": {
                "mode": "fixed", "projection": "orthographic", "height_m": 0
            }})
        )
        .contains("height_m")
    );
}

/// The world of the engine's `vehicle_hud` test helper in a host without file access: a car
/// with a passenger's, a driver's and a bench seat and a drivetrain, and `Scout` (the player),
/// `Driver` and `Passenger` beside it.
fn car_host() -> Host {
    let mut h = empty_host();
    for (command, params) in common::vehicle_hud::steps() {
        ok(&mut h, command, params);
    }
    h
}

/// The id of the entity called `name`.
fn named(h: &mut Host, name: &str) -> u64 {
    ok(h, "entity.get", json!({"id": name}))["id"]
        .as_u64()
        .unwrap()
}

/// A picture of the car with the built-in HUD, from `camera` (merged into `view.render`'s
/// parameters): the answer's `hud`, whose character's HUD the renderer was handed, and each
/// widget by binding.
fn picture_of_the_car(
    h: &mut Host,
    seen: &Rc<RefCell<Vec<Seen>>>,
    camera: serde_json::Value,
) -> (
    serde_json::Value,
    Option<EntityId>,
    Vec<gamecraft_project::hud::Shown>,
) {
    let mut params = camera;
    params["hud"] = json!("builtin");
    let answer = ok(h, "view.render", params);
    let seen = seen.borrow();
    let request = &seen.last().expect("a picture was drawn").request;
    let hud = request.hud.as_ref().expect("the picture has a HUD");
    (
        answer["hud"].clone(),
        hud.shown.who,
        hud.shown.shown.clone(),
    )
}

/// What the widget bound to `bind` shows in a HUD the renderer was handed.
fn dashboard_widget<'a>(
    widgets: &'a [gamecraft_project::hud::Shown],
    bind: &str,
) -> &'a gamecraft_project::hud::Shown {
    widgets
        .iter()
        .find(|w| w.bind.as_deref() == Some(bind))
        .unwrap_or_else(|| panic!("no widget bound to {bind}"))
}

/// A picture whose camera follows a vehicle draws the HUD of the character seated in it
/// (2026-12-08): with a driver at the wheel the driver's dashboard, the speed and the gear as
/// `vehicle.inspect` reads the car, behind the car and on a world camera that follows it; with
/// nobody in the car the player's on foot, without the dashboard; with no character left,
/// nobody's, and no error in any case.
#[test]
fn a_picture_that_follows_a_vehicle_draws_the_hud_of_the_character_seated_in_it() {
    let (mut h, seen) = host_with_pictures(car_host());
    let car = named(&mut h, "Car");
    let (scout, driver) = (named(&mut h, "Scout"), named(&mut h, "Driver"));
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    );
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0, "steer": 0.0, "brake": 0.0}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 120}));
    let read = ok(&mut h, "vehicle.inspect", json!({"entity": "Car"}));
    let speed = read["speed_mps"].as_f64().unwrap();
    assert!(speed > 1.0, "the car gathers way: {read}");
    let gear = format!("Gear {}", read["drivetrain"]["gear"]);
    for camera in [
        json!({"follow": {"entity": "Car"}}),
        json!({"camera": {"mode": "follow", "target": "Car"}}),
        json!({"camera": {"mode": "top_down", "target": "Car"}}),
    ] {
        let (hud, who, widgets) = picture_of_the_car(&mut h, &seen, camera.clone());
        assert_eq!(
            seen.borrow().last().unwrap().request.camera.followed(),
            Some((EntityId(car), false)),
            "{camera}"
        );
        assert_eq!(hud["profile"], json!("builtin"), "{camera}");
        assert_eq!(hud["for"], json!(driver), "{camera}");
        assert!(hud["drawn"].as_u64().unwrap() >= 2, "{hud}");
        assert_eq!(who, Some(EntityId(driver)), "{camera}");
        assert_eq!(
            dashboard_widget(&widgets, "weapon.magazine.rounds").value,
            json!(12)
        );
        assert_eq!(
            dashboard_widget(&widgets, "vehicle.speed_kmh").value,
            json!(speed * 3.6)
        );
        assert!(dashboard_widget(&widgets, "vehicle.speed_kmh").drawn);
        assert_eq!(
            dashboard_widget(&widgets, "vehicle.speed_kmh").text,
            Some(format!("{:.0} km/h", speed * 3.6))
        );
        assert_eq!(
            dashboard_widget(&widgets, "vehicle.gear").value,
            read["drivetrain"]["gear"]
        );
        assert_eq!(
            dashboard_widget(&widgets, "vehicle.gear").text,
            Some(gear.clone())
        );
    }
    // The driver gets out: the car is empty, and the HUD over the picture that follows it is
    // the player's, on foot: no dashboard, and no error.
    ok(&mut h, "vehicle.exit", json!({"entity": "Driver"}));
    let (hud, who, widgets) =
        picture_of_the_car(&mut h, &seen, json!({"follow": {"entity": "Car"}}));
    assert_eq!(hud["for"], json!(scout));
    assert_eq!(who, Some(EntityId(scout)));
    assert_eq!(
        dashboard_widget(&widgets, "weapon.magazine.rounds").value,
        json!(6)
    );
    for bind in ["vehicle.speed_kmh", "vehicle.gear"] {
        let widget = dashboard_widget(&widgets, bind);
        assert!(
            widget.value.is_null() && !widget.drawn,
            "{bind}: drawn over an empty car"
        );
    }
    // A vehicle without seats, in a world without a character: nobody's HUD, and no error.
    ok(&mut h, "vehicle.set", json!({"entity": "Car", "seats": []}));
    for name in ["Scout", "Passenger", "Driver"] {
        ok(&mut h, "entity.remove", json!({"id": name}));
    }
    let (hud, who, widgets) =
        picture_of_the_car(&mut h, &seen, json!({"follow": {"entity": "Car"}}));
    assert_eq!(hud["for"], serde_json::Value::Null);
    assert_eq!(who, None);
    assert!(widgets.iter().all(|w| !w.drawn), "{widgets:?}");
}

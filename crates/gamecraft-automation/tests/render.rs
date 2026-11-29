//! `view.render`: the request a renderer is handed, the answer, and the errors.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use gamecraft_automation::{CameraRequest, base64};
use gamecraft_world::EntityId;
use serde_json::json;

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

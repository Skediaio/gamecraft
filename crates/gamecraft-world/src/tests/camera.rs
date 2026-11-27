//! The camera component: its fields and defaults, the checks of the component, the file
//! format with and without cameras, and an old world's text and hash.

use crate::cooked::source_hash;
use crate::limits::{
    CAMERA_EXPOSURE_STOPS_MAX, CAMERA_FOV_MAX_DEG, CAMERA_FOV_MIN_DEG, CAMERA_PITCH_MAX_DEG,
};
use crate::{Component, EntityDraft, World};

use super::EXAMPLE_PRETTY;

/// The source hash of the example document, pinned before the camera component existed
/// (FNV-1a over `gamecraft-source`, the length and the bytes of the text). A world without
/// cameras must keep it.
const EXAMPLE_SOURCE_HASH: u64 = 0x7311_edd3_a91e_7cc5;

fn component(camera: crate::Camera) -> Component {
    Component::Camera(camera)
}

#[test]
fn a_camera_is_read_and_written_like_every_component() {
    assert_eq!(component(crate::Camera::default()).kind(), "camera");
    assert!(Component::KINDS.contains(&"camera"));
    // The component alone, with its defaults left out.
    let json = serde_json::to_string(&component(crate::Camera::default())).unwrap();
    assert_eq!(json, r#"{"type":"camera"}"#);
    let full: Component = serde_json::from_str(
        r#"{"type":"camera","fov_y_deg":45.0,"pitch_deg":-12.5,"exposure":0.5}"#,
    )
    .unwrap();
    assert_eq!(
        full,
        component(crate::Camera {
            fov_y_deg: 45.0,
            pitch_deg: -12.5,
            exposure: Some(0.5),
        })
    );
    assert_eq!(
        serde_json::to_string(&full).unwrap(),
        r#"{"type":"camera","fov_y_deg":45.0,"pitch_deg":-12.5,"exposure":0.5}"#
    );
    // The default written out in full, or with its field of view given as 60, prints the same.
    let full_default: Component =
        serde_json::from_str(r#"{"type":"camera","fov_y_deg":60,"pitch_deg":0}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&full_default).unwrap(),
        r#"{"type":"camera"}"#
    );
    // A level camera without exposure writes only what it was given.
    let wide: Component = serde_json::from_str(r#"{"type":"camera","fov_y_deg":90}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&wide).unwrap(),
        r#"{"type":"camera","fov_y_deg":90.0}"#
    );
    // Unknown fields are refused, and so is a field of the wrong type.
    for bad in [
        r#"{"type":"camera","fov":60}"#,
        r#"{"type":"camera","target":[0,0,0]}"#,
    ] {
        let e = serde_json::from_str::<Component>(bad).unwrap_err();
        assert!(e.to_string().contains("unknown field"), "{bad}: {e}");
    }
    let e =
        serde_json::from_str::<Component>(r#"{"type":"camera","exposure":"bright"}"#).unwrap_err();
    assert!(e.to_string().contains("invalid type"), "{e}");
}

fn invalid(camera: crate::Camera) -> String {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Cam".into(),
        position: [4.0, 1.5, -2.0],
        rotation_y_deg: 90.0,
        components: vec![component(camera)],
        ..EntityDraft::default()
    })
    .unwrap_err()
    .to_string()
}

#[test]
fn bad_values_name_the_field_and_the_range() {
    let e = invalid(crate::Camera {
        fov_y_deg: 4.0,
        ..crate::Camera::default()
    });
    assert!(
        e.contains("camera.fov_y_deg") && e.contains("4") && e.contains("5"),
        "{e}"
    );
    let e = invalid(crate::Camera {
        fov_y_deg: CAMERA_FOV_MAX_DEG + 1.0,
        ..crate::Camera::default()
    });
    assert!(e.contains("camera.fov_y_deg"), "{e}");
    let e = invalid(crate::Camera {
        fov_y_deg: f64::NAN,
        ..crate::Camera::default()
    });
    assert!(e.contains("camera.fov_y_deg"), "{e}");
    let e = invalid(crate::Camera {
        pitch_deg: CAMERA_PITCH_MAX_DEG + 0.5,
        ..crate::Camera::default()
    });
    assert!(e.contains("camera.pitch_deg"), "{e}");
    let e = invalid(crate::Camera {
        pitch_deg: f64::INFINITY,
        ..crate::Camera::default()
    });
    assert!(e.contains("camera.pitch_deg"), "{e}");
    let e = invalid(crate::Camera {
        exposure: Some(CAMERA_EXPOSURE_STOPS_MAX + 0.5),
        ..crate::Camera::default()
    });
    assert!(e.contains("camera.exposure"), "{e}");
    // Every edge value is accepted.
    for fov in [CAMERA_FOV_MIN_DEG, 60.0, CAMERA_FOV_MAX_DEG] {
        for pitch in [-CAMERA_PITCH_MAX_DEG, 0.0, CAMERA_PITCH_MAX_DEG] {
            for exposure in [
                None,
                Some(-CAMERA_EXPOSURE_STOPS_MAX),
                Some(CAMERA_EXPOSURE_STOPS_MAX),
            ] {
                let mut w = World::new("w", 1);
                w.add_entity(EntityDraft {
                    name: "Cam".into(),
                    components: vec![component(crate::Camera {
                        fov_y_deg: fov,
                        pitch_deg: pitch,
                        exposure,
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
            }
        }
    }
}

#[test]
fn a_camera_round_trips_through_the_file_and_belongs_to_its_entity() {
    let mut w = World::from_json(EXAMPLE_PRETTY).unwrap();
    let id = w
        .add_entity(EntityDraft {
            name: "Gate cam".into(),
            position: [12.0, 6.0, -8.0],
            rotation_y_deg: 215.0,
            components: vec![component(crate::Camera {
                fov_y_deg: 50.0,
                pitch_deg: -20.0,
                exposure: Some(-0.5),
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains(r#""type": "camera""#) && text.contains("\"fov_y_deg\": 50.0"),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let e = back.entity(id).unwrap();
    assert_eq!(
        (e.position, e.rotation_y_deg, e.camera().unwrap().pitch_deg),
        ([12.0, 6.0, -8.0], 215.0, -20.0)
    );
    // "The gate cam, 2 m higher" is a plain edit of the entity's position.
    let mut higher = w.clone();
    higher.entity_mut(id).unwrap().position[1] += 2.0;
    assert_ne!(higher.to_json().unwrap(), text);
    assert_eq!(higher.entity(id).unwrap().position, [12.0, 8.0, -8.0]);
    // The camera is replaced in place, never doubled.
    let e = w.entity_mut(id).unwrap();
    e.set_component(component(crate::Camera::default()));
    assert_eq!(e.components.len(), 1);
    assert_eq!(e.camera().unwrap().fov_y_deg, 60.0);
    assert!(matches!(
        e.remove_component("camera"),
        Some(Component::Camera(_))
    ));
    assert!(e.camera().is_none());
    // At most one camera per entity.
    let mut twice = World::new("w", 1);
    let e = twice
        .add_entity(EntityDraft {
            name: "Twice".into(),
            components: vec![component(crate::Camera::default()); 2],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(e.contains("camera"), "{e}");
}

/// A document without cameras prints back exactly as before and keeps its source hash: old
/// worlds keep their text (and so their state hashes).
#[test]
fn an_old_world_keeps_its_file_text_and_its_hash() {
    let w = World::from_json(EXAMPLE_PRETTY).unwrap();
    let text = w.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY);
    assert!(!text.contains("camera"));
    assert_eq!(source_hash(text.as_bytes()), EXAMPLE_SOURCE_HASH);
    // A camera component taken off an entity again leaves no trace in its text.
    let mut with = w.clone();
    let id = with.entities().next().unwrap().id;
    with.entity_mut(id)
        .unwrap()
        .set_component(component(crate::Camera::default()));
    assert!(with.to_json().unwrap().contains(r#""type": "camera""#));
    with.entity_mut(id).unwrap().remove_component("camera");
    let after = with.to_json().unwrap();
    assert_eq!(after, text);
    assert_eq!(source_hash(after.as_bytes()), EXAMPLE_SOURCE_HASH);
}

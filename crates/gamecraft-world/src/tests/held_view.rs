//! A held view (`held_view`): the file format round trips and leaves a world without one as
//! it was, and what is broken is refused naming the field. On an item as on an attachment
//! (`item.held_view`, request 230): the same checks under the item's own name.

use crate::attachments::Attachment;
use crate::held_view::{
    BitmapFont, DEFAULT_RAISE_S, DEFAULT_SETTLE_S, DEFAULT_TEXT_FORMAT, HeldView, Readout,
    ReadoutValue, TurnsWith,
};
use crate::{Component, EntityDraft, Item, Model, World};
use serde_json::json;

/// A world holding one entity, `Rifle`, whose model carries `attachments`.
fn world_with(attachments: Vec<Attachment>) -> World {
    let mut world = World::new("w", 1);
    world
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            components: vec![Component::Model(Model {
                attachments,
                ..Model::of("models/base.glb")
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// The error of a world that holds `attachment`, as text: the error of adding the entity when
/// that is refused (the world checks an entity as it is added), else of validating it.
fn refused(attachment: Attachment) -> String {
    let mut world = World::new("w", 1);
    let draft = EntityDraft {
        name: "Rifle".into(),
        components: vec![Component::Model(Model {
            attachments: vec![attachment],
            ..Model::of("models/base.glb")
        })],
        ..EntityDraft::default()
    };
    match world.add_entity(draft) {
        Err(e) => e.to_string(),
        Ok(_) => world.validate().unwrap_err().to_string(),
    }
}

/// `attachment` with a held view read from `value` (an error of the reader, an unknown key
/// or a wrong type, is the reader's: [`unreadable`]).
fn with(value: serde_json::Value) -> Attachment {
    let view: HeldView = serde_json::from_value(value).unwrap();
    Attachment {
        held_view: Some(view),
        ..Attachment::new("hands", "models/binoculars.glb")
    }
}

/// What the reader says of `value`, which it must refuse.
fn unreadable(value: serde_json::Value) -> String {
    serde_json::from_value::<HeldView>(value)
        .unwrap_err()
        .to_string()
}

/// A document's text without the whitespace outside its strings: the file indents a nested
/// object over several lines, and a line of it is what is compared.
fn compact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for c in text.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}

const BINOCULARS: &str = r#""held_view": {"fov_deg": 8.0, "overlay": "ui/binocular_reticle.png",
   "raise_s": 0.35}"#;
const COMPASS: &str = r#""held_view": {"zoom": 1, "needle": {"image": "ui/compass_card.png",
   "centre": [0.5, 0.5], "radius": 0.4, "turns_with": "heading"},
   "readouts": [{"value": "heading_deg", "at": [0.5, 0.82], "format": "000"}],
   "font": {"image": "ui/digits.png", "chars": "0123456789-", "height": 0.04}}"#;
/// How the file writes each of them, in a stable order and without a default (a zoom of 1 is
/// the number 1.0; raise_s 0.35, settle_s 0.6, format "000" and height 0.04 are defaults).
const BINOCULARS_WRITTEN: &str =
    r#""held_view":{"fov_deg":8.0,"overlay":"ui/binocular_reticle.png"}"#;
const COMPASS_WRITTEN: &str = r#""held_view":{"zoom":1.0,"needle":{"image":"ui/compass_card.png",
   "centre":[0.5,0.5],"radius":0.4,"turns_with":"heading"},"readouts":[{"value":"heading_deg",
   "at":[0.5,0.82]}],"font":{"image":"ui/digits.png","chars":"0123456789-"}}"#;

#[test]
fn a_held_view_round_trips_through_the_file() {
    for (text, written) in [(BINOCULARS, BINOCULARS_WRITTEN), (COMPASS, COMPASS_WRITTEN)] {
        let object = serde_json::from_str::<serde_json::Value>(&format!("{{{text}}}")).unwrap();
        let world = world_with(vec![with(object["held_view"].clone())]);
        world.validate().unwrap();
        let document = world.to_json().unwrap();
        // Written as it was given, the keys in their stable order.
        assert!(
            compact(&document).contains(&compact(written)),
            "{text}\n----\n{document}"
        );
        let back = World::from_json(&document).unwrap();
        assert_eq!(back, world, "read again, the same world");
        // Reading it the second time gives the same text.
        assert_eq!(back.to_json().unwrap(), document);
        let view = back
            .entity(crate::EntityId(1))
            .unwrap()
            .model()
            .unwrap()
            .attachments
            .first()
            .unwrap()
            .held_view
            .clone()
            .unwrap();
        if text == BINOCULARS {
            assert_eq!(view.fov_deg, Some(8.0));
            assert_eq!(view.zoom, None);
            assert_eq!(view.overlay.as_deref(), Some("ui/binocular_reticle.png"));
            assert!((view.raise_s - 0.35).abs() < 1e-12);
            assert!(view.needle.is_none() && view.readouts.is_empty() && view.font.is_none());
            assert_eq!(view.field_of_view_deg(70.0), 8.0);
            assert_eq!(
                view.images().collect::<Vec<_>>(),
                ["ui/binocular_reticle.png"]
            );
        } else {
            assert_eq!(view.fov_deg, None);
            assert_eq!(view.zoom, Some(1.0));
            assert_eq!(view.field_of_view_deg(70.0), 70.0);
            let needle = view.needle.clone().unwrap();
            assert_eq!(needle.image, "ui/compass_card.png");
            assert_eq!(needle.centre, [0.5, 0.5]);
            assert_eq!(needle.radius, 0.4);
            assert_eq!(needle.turns_with, TurnsWith::Heading);
            assert!((needle.settle_s - DEFAULT_SETTLE_S).abs() < 1e-12);
            assert_eq!(
                view.readouts,
                vec![Readout {
                    value: ReadoutValue::HeadingDeg,
                    at: [0.5, 0.82],
                    format: "000".to_string(),
                }]
            );
            assert_eq!(
                view.font,
                Some(BitmapFont {
                    image: "ui/digits.png".to_string(),
                    chars: "0123456789-".to_string(),
                    height: 0.04,
                })
            );
            assert_eq!(
                view.images().collect::<Vec<_>>(),
                ["ui/compass_card.png", "ui/digits.png"]
            );
        }
        // A zoom is a factor on the view's own field: 70 degrees through a 7x optic is 10.
        let optic = with(json!({"zoom": 7.0}));
        assert_eq!(
            optic.held_view.as_ref().unwrap().field_of_view_deg(70.0),
            10.0
        );
    }
}

#[test]
fn a_world_without_a_held_view_keeps_its_text_and_its_hash() {
    let plain = world_with(vec![Attachment::new("hands", "models/binoculars.glb")]);
    let text = plain.to_json().unwrap();
    assert!(!text.contains("held_view"), "{text}");
    // Defaults are not written: a view with every default left out writes the keys it needs.
    let minimal = world_with(vec![with(
        json!({"fov_deg": 8.0, "raise_s": DEFAULT_RAISE_S}),
    )]);
    let text = compact(&minimal.to_json().unwrap());
    assert!(text.contains(r#""held_view":{"fov_deg":8.0}"#), "{text}");
    let readouts = world_with(vec![with(
        json!({"fov_deg": 8.0, "readouts": [{"value": "position_x", "at": [0.1, 0.9]}],
               "font": {"image": "ui/digits.png", "chars": "0123456789-"}}),
    )]);
    let text = compact(&readouts.to_json().unwrap());
    assert!(
        text.contains(r#"{"value":"position_x","at":[0.1,0.9]}"#)
            && text.contains(r#""font":{"image":"ui/digits.png","chars":"0123456789-"}"#),
        "the readout's default format and the font's default height are not written: {text}"
    );
    let view = &text[text.find("held_view").unwrap()..];
    assert!(
        !view.contains("format") && !view.contains("height"),
        "{view}"
    );
    assert_eq!(DEFAULT_TEXT_FORMAT, "000");
    assert!(
        !text.contains("height"),
        "the font's default height is not written: {text}"
    );
}

#[test]
fn font_accepts_space_and_degree_but_not_controls() {
    let view = |chars| {
        with(json!({"zoom": 1, "font": {
            "image": "ui/digits.png", "chars": chars
        }}))
    };
    world_with(vec![view("0123456789 °mil")])
        .validate()
        .unwrap();
    for chars in ["01\t", "01\n"] {
        let error = refused(view(chars));
        assert!(error.contains("font.chars"), "{error}");
    }
}

#[test]
fn a_broken_held_view_is_refused_by_name() {
    // An unknown key at either level: the reader refuses it, naming it and the ones it knows.
    let e = unreadable(json!({"fov_deg": 8.0, "overlay_alpha": 0.5}));
    assert!(
        e.contains("unknown field `overlay_alpha`") && e.contains("`overlay`"),
        "{e}"
    );
    let e = unreadable(json!({"fov_deg": 8.0, "needle": {"image": "ui/card.png", "spin": 1}}));
    assert!(
        e.contains("unknown field `spin`") && e.contains("`image`"),
        "{e}"
    );
    // The field of view: neither, both, out of range.
    let e = refused(with(json!({"overlay": "ui/x.png"})));
    assert!(
        e.contains("model.attachments[0].held_view.fov_deg")
            && e.contains("missing")
            && e.contains("`zoom`"),
        "{e}"
    );
    let e = refused(with(json!({"fov_deg": 8.0, "zoom": 7.0})));
    assert!(
        e.contains("model.attachments[0].held_view.zoom")
            && e.contains("7")
            && e.contains("exactly one"),
        "{e}"
    );
    for (bad, name) in [
        (json!({"fov_deg": 0.0}), "fov_deg"),
        (json!({"fov_deg": 181.0}), "fov_deg"),
        (json!({"zoom": 0.0}), "zoom"),
        (json!({"zoom": 51.0}), "zoom"),
    ] {
        let e = refused(with(bad.clone()));
        assert!(
            e.contains(&format!("model.attachments[0].held_view.{name}")),
            "{bad}: {e}"
        );
    }
    // The rest, each naming its field.
    let e = refused(with(json!({"fov_deg": 8.0, "overlay": "ui/x.bmp"})));
    assert!(e.contains("held_view.overlay") && e.contains(".png"), "{e}");
    let e = refused(with(json!({"fov_deg": 8.0, "raise_s": 0.0})));
    assert!(
        e.contains("held_view.raise_s") && e.contains("seconds"),
        "{e}"
    );
    let e = refused(with(json!({"fov_deg": 8.0, "raise_s": 6.0})));
    assert!(e.contains("held_view.raise_s"), "{e}");
    let e = refused(with(
        json!({"fov_deg": 8.0, "needle": {"image": "ui/card.png",
        "centre": [0.5, 1.5], "radius": 0.4, "turns_with": "heading"}}),
    ));
    assert!(e.contains("held_view.needle.centre[1]"), "{e}");
    let e = refused(with(
        json!({"fov_deg": 8.0, "needle": {"image": "ui/card.png",
        "centre": [0.5, 0.5], "radius": 0.6, "turns_with": "heading"}}),
    ));
    assert!(
        e.contains("held_view.needle.radius") && e.contains("0.5"),
        "{e}"
    );
    let e = refused(with(
        json!({"fov_deg": 8.0, "needle": {"image": "ui/card.png",
        "centre": [0.5, 0.5], "radius": 0.4, "turns_with": "heading", "settle_s": 0.0}}),
    ));
    assert!(e.contains("held_view.needle.settle_s"), "{e}");
    // The image of a needle in the texture store is no image of its own.
    let e = refused(with(
        json!({"fov_deg": 8.0, "needle": {"image": "textures/abc.png",
        "centre": [0.5, 0.5], "radius": 0.4, "turns_with": "heading"}}),
    ));
    assert!(
        e.contains("held_view.needle.image") && e.contains("texture store"),
        "{e}"
    );
    // Readouts: without a font, too many, a place off the frame, a format that is not one.
    let font = json!({"image": "ui/d.png", "chars": "0123456789"});
    let e = refused(with(
        json!({"fov_deg": 8.0, "readouts": [{"value": "heading_deg",
        "at": [0.5, 0.8]}]}),
    ));
    assert!(
        e.contains("held_view.font") && e.contains("readouts"),
        "{e}"
    );
    let e = refused(with(
        json!({"fov_deg": 8.0, "readouts": [{"value": "heading_deg",
        "at": [1.5, 0.8]}], "font": font}),
    ));
    assert!(e.contains("held_view.readouts[0].at[0]"), "{e}");
    for (format, said) in [
        ("###", "`0`"),
        ("000000000", "8"),
        ("000.0000", "3"),
        ("0.0.0", "`0`"),
    ] {
        let e = refused(with(
            json!({"fov_deg": 8.0, "readouts": [{"value": "heading_deg",
            "at": [0.5, 0.8], "format": format}], "font": font}),
        ));
        assert!(
            e.contains("held_view.readouts[0].format") && e.contains(said),
            "{format}: {e}"
        );
    }
    let too_many: Vec<serde_json::Value> = (0..17)
        .map(|i| json!({"value": "heading_deg", "at": [0.1 + i as f64 * 0.05, 0.8]}))
        .collect();
    let e = refused(with(
        json!({"fov_deg": 8.0, "readouts": too_many, "font": font}),
    ));
    assert!(e.contains("held_view.readouts") && e.contains("16"), "{e}");
    // A font: a character twice, none, a height off the range, an image in the texture store.
    for (bad, said) in [
        (
            json!({"image": "ui/d.png", "chars": "01234567890"}),
            "distinct",
        ),
        (json!({"image": "ui/d.png", "chars": ""}), "at least one"),
        (
            json!({"image": "ui/d.png", "chars": "0123456789", "height": 0.0}),
            "held_view.font.height",
        ),
        (
            json!({"image": "textures/abc.png", "chars": "0123456789"}),
            "held_view.font.image",
        ),
    ] {
        let e = refused(with(
            json!({"fov_deg": 8.0, "readouts": [{"value": "heading_deg",
            "at": [0.5, 0.8]}], "font": bad}),
        ));
        assert!(e.contains(said), "{bad}: {e}");
    }
    // A needle's turn that is not known is refused by the reader, naming the ones that are.
    let e = serde_json::from_value::<HeldView>(json!({"fov_deg": 8.0, "needle": {"image":
        "ui/card.png", "centre": [0.5, 0.5], "radius": 0.4, "turns_with": "camera"}}))
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("unknown variant `camera`") && e.contains("heading"),
        "{e}"
    );
    // A readout's value that is not known: the engine has no grid reference yet.
    let e = serde_json::from_value::<HeldView>(json!({"fov_deg": 8.0, "readouts": [
        {"value": "grid", "at": [0.5, 0.8]}]}))
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("unknown variant `grid`") && e.contains("`heading_deg`"),
        "{e}"
    );
    // A number where a number is due.
    let e = serde_json::from_value::<HeldView>(json!({"fov_deg": "wide"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("expected f64"), "{e}");
    // Sound ones pass.
    world_with(vec![with(json!({"fov_deg": 8.0, "readouts": [
        {"value": "heading_mils", "at": [0.5, 0.8], "format": "0000"},
        {"value": "position_x", "at": [0.2, 0.9], "format": "0000"},
        {"value": "position_z", "at": [0.8, 0.9], "format": "0000.0"}],
        "font": {"image": "ui/d.png", "chars": "0123456789-", "height": 0.03}}))])
    .validate()
    .unwrap();
}

/// A world holding one entity, `Kit`, an item with a model and the view `view` (`None`:
/// none); the error of the world when it is refused.
fn item_with(view: Option<serde_json::Value>) -> Result<World, String> {
    let mut world = World::new("w", 1);
    let mut item: Item = serde_json::from_value(json!({"mass_kg": 0.7})).unwrap();
    item.held_view = view.map(|v| serde_json::from_value(v).unwrap());
    world
        .add_entity(EntityDraft {
            name: "Kit".into(),
            components: vec![
                Component::Item(item),
                Component::Model(Model::of("models/binoculars.glb")),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| e.to_string())?;
    world.validate().map_err(|e| e.to_string())?;
    Ok(world)
}

/// An item's view of its own (`item.held_view`): the same data as an attachment's, written
/// only when set (an item without one is written as before the field existed), and refused
/// under the item's name, with the attachment's words.
#[test]
fn an_item_declares_a_view_of_its_own_as_an_attachment_does() {
    let object = serde_json::from_str::<serde_json::Value>(&format!("{{{COMPASS}}}")).unwrap();
    let world = item_with(Some(object["held_view"].clone())).unwrap();
    let document = world.to_json().unwrap();
    assert!(
        compact(&document).contains(&compact(COMPASS_WRITTEN)),
        "{document}"
    );
    let back = World::from_json(&document).unwrap();
    assert_eq!(back, world, "read again, the same world");
    let view = back
        .entity(back.find("Kit").unwrap())
        .unwrap()
        .item()
        .unwrap()
        .held_view
        .clone()
        .unwrap();
    assert_eq!(view.zoom, Some(1.0));
    assert_eq!(view.needle.unwrap().image, "ui/compass_card.png");
    assert!(
        !compact(&item_with(None).unwrap().to_json().unwrap()).contains("held_view"),
        "an item without one writes none"
    );
    for (bad, said) in [
        (json!({"fov_deg": 8.0, "zoom": 2.0}), "item.held_view.zoom"),
        (json!({"overlay": "ui/x.png"}), "item.held_view.fov_deg"),
        (json!({"zoom": 0.5}), "item.held_view.zoom"),
        (
            json!({"zoom": 1, "needle": {"image": "ui/card.png", "centre": [0.5, 0.5],
                "radius": 0.6, "turns_with": "heading"}}),
            "item.held_view.needle.radius",
        ),
        (
            json!({"zoom": 1, "readouts": [{"value": "heading_deg", "at": [0.5, 0.8]}]}),
            "item.held_view.font",
        ),
    ] {
        let error = item_with(Some(bad.clone())).unwrap_err();
        assert!(error.contains(said), "{bad}: {error}");
    }
}

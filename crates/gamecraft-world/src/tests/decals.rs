//! Decals: the checks of the component (each field refused, naming it), the file format with
//! the defaults left out, and a world whose text does not change without one.

use crate::limits::{DECAL_NORMAL_MIN, DECAL_REPEATS_MAX, DECAL_SIZE_MAX_M, DECAL_SIZE_MIN_M};
use crate::{Component, Decal, DecalBlend, EntityDraft, World};
use serde_json::json;

fn with(decal: Decal) -> Result<World, crate::WorldError> {
    let mut world = World::new("w", 1);
    world.add_entity(EntityDraft {
        name: "Stain".into(),
        components: vec![Component::Decal(decal)],
        ..EntityDraft::default()
    })?;
    Ok(world)
}

/// The error of a world with `decal`; it names `field`.
fn refused(decal: Decal, field: &str, part: &str) {
    let e = with(decal)
        .err()
        .unwrap_or_else(|| panic!("{field} was accepted"))
        .to_string();
    assert!(e.starts_with("entity 1: "), "names the entity: {e}");
    assert!(e.contains(&format!(": {field} is")), "{field}: {e}");
    assert!(e.contains(part), "{field}: {e}");
}

#[test]
fn every_field_of_a_decal_is_checked_and_named() {
    let ok = Decal::new("decals/dirt.png", [2.0, 1.0]);
    assert!(with(ok.clone()).is_ok());
    // A wall decal with every field set.
    assert!(
        with(Decal {
            image: "decals/0123456789abcdef.jpg".into(),
            size_m: [0.5, 0.8],
            offset: [0.0, 1.5, 0.1],
            normal: [0.0, 0.0, 2.0],
            rotation_deg: 90.0,
            tint: [0.5, 0.5, 0.5],
            opacity: 0.5,
            blend: DecalBlend::Cutout,
            repeat_m: None,
        })
        .is_ok()
    );
    // A stain repeating its image along a wall's foot: every field set, tiled two and a half
    // times along its width and once up.
    assert!(
        with(
            Decal::new("decals/dirt.png", [30.0, 0.6])
                .at([0.0, 0.3, 0.5])
                .facing([0.0, 0.0, 1.0])
                .tiled([12.0, 0.6])
        )
        .is_ok()
    );

    let mut d = ok.clone();
    d.image = "decals/dirt.bmp".into();
    refused(d, "decal.image", ".png, .jpg or");
    let mut d = ok.clone();
    d.image = "../etc/passwd.png".into();
    refused(d, "decal.image", "without `..`");
    let mut d = ok.clone();
    d.image = String::new();
    refused(d, "decal.image", "1 to 200");
    let mut d = ok.clone();
    d.image = "wände.png".into();
    refused(d, "decal.image", "ASCII");
    // The pack's texture store holds the images models share: not a decal's.
    let mut d = ok.clone();
    d.image = "textures/0123456789abcdef.png".into();
    refused(d, "decal.image", "texture store (textures/)");

    let mut d = ok.clone();
    d.size_m[0] = 0.0;
    refused(
        d,
        "decal.size_m[0]",
        &format!("from {DECAL_SIZE_MIN_M} to {DECAL_SIZE_MAX_M} metres"),
    );
    let mut d = ok.clone();
    d.size_m[1] = -1.0;
    refused(d, "decal.size_m[1]", &format!("{DECAL_SIZE_MIN_M}"));
    let mut d = ok.clone();
    d.size_m[1] = DECAL_SIZE_MAX_M * 10.0;
    refused(d, "decal.size_m[1]", &format!("to {DECAL_SIZE_MAX_M}"));
    let mut d = ok.clone();
    d.size_m[0] = f64::NAN;
    refused(d, "decal.size_m[0]", "finite");

    // The repeat of a tiled decal: a size in metres, as `size_m`, and not so small that the
    // image repeats more times than the GPU's texture coordinates tell apart.
    let mut d = ok.clone();
    d.repeat_m = Some([0.0, 1.0]);
    refused(
        d,
        "decal.repeat_m[0]",
        &format!("from {DECAL_SIZE_MIN_M} to {DECAL_SIZE_MAX_M} metres"),
    );
    let mut d = ok.clone();
    d.repeat_m = Some([1.0, 1e9]);
    refused(d, "decal.repeat_m[1]", &format!("to {DECAL_SIZE_MAX_M}"));
    let mut d = ok.clone();
    d.repeat_m = Some([f64::NAN, 1.0]);
    refused(d, "decal.repeat_m[0]", "finite");
    let mut d = ok.clone();
    d.repeat_m = Some([f64::INFINITY, 1.0]);
    refused(d, "decal.repeat_m[0]", "finite");
    // A 2 m quad tiled every 0.01 m repeats 200 times: allowed (under 4096); a 60 m quad
    // tiled every 0.01 m repeats 6000 times: refused, naming the least repeat that passes
    // (60 / 4096 = 0.0146 m) and the axis.
    let mut d = ok.clone();
    d.repeat_m = Some([0.01, 1.0]);
    assert!(with(d.clone()).is_ok(), "200 repeats along 2 m");
    let mut long = Decal::new("decals/dirt.png", [60.0, 1.0]);
    long.repeat_m = Some([0.01, 1.0]);
    refused(
        long,
        "decal.repeat_m[0]",
        &format!("more than {DECAL_REPEATS_MAX}"),
    );
    let mut long = Decal::new("decals/dirt.png", [1.0, 60.0]);
    long.repeat_m = Some([1.0, 0.01]);
    refused(long, "decal.repeat_m[1]", "0.0146 metres");
    // A repeat larger than the quad shows a part of the image: allowed.
    let mut d = ok.clone();
    d.repeat_m = Some([50.0, 50.0]);
    assert!(with(d.clone()).is_ok(), "a crop of the image");
    // The repeat count is size over tile, once without a tile.
    let mut d = ok.clone();
    d.repeat_m = Some([0.8, 0.5]);
    let repeats = d.repeats();
    assert!((repeats[0] - 2.5).abs() < 1e-12 && (repeats[1] - 2.0).abs() < 1e-12);
    assert_eq!(ok.repeats(), [1.0, 1.0]);
    assert_eq!(d.repeats(), [2.5, 2.0]);

    let mut d = ok.clone();
    d.offset[2] = 2e6;
    refused(d, "decal.offset[2]", "from -1000000 to 1000000 metres");
    let mut d = ok.clone();
    d.offset[1] = f64::INFINITY;
    refused(d, "decal.offset[1]", "finite");

    let mut d = ok.clone();
    d.normal = [0.0, 0.0, 0.0];
    refused(d, "decal.normal", "point out of the surface");
    let mut d = ok.clone();
    d.normal = [1e-9, 0.0, 0.0];
    refused(d, "decal.normal", &format!("{DECAL_NORMAL_MIN}"));
    let mut d = ok.clone();
    d.normal = [0.0, f64::NAN, 0.0];
    refused(d, "decal.normal[1]", "finite");
    // A normal of any length above the minimum is taken: it is normalised when drawn.
    let mut d = ok.clone();
    d.normal = [0.0, 0.0, 40.0];
    assert!(with(d).is_ok());

    let mut d = ok.clone();
    d.rotation_deg = f64::NAN;
    refused(d, "decal.rotation_deg", "it must be a finite number");
    let mut d = ok.clone();
    d.rotation_deg = 1e300;
    assert!(with(d).is_ok(), "any finite turn");

    let mut d = ok.clone();
    d.tint[1] = 1.5;
    refused(d, "decal.tint[1]", "from 0 to 1 (linear RGB)");
    let mut d = ok.clone();
    d.tint[2] = -0.1;
    refused(d, "decal.tint[2]", "from 0 to 1 (linear RGB)");

    let mut d = ok.clone();
    d.opacity = 1.01;
    refused(d, "decal.opacity", "from 0 to 1");
    let mut d = ok.clone();
    d.opacity = -0.5;
    refused(d, "decal.opacity", "from 0 to 1");
    let mut d = ok.clone();
    d.opacity = 0.0;
    assert!(
        with(d).is_ok(),
        "an invisible decal is allowed: it is faded out"
    );
}

#[test]
fn a_decal_is_written_with_its_defaults_left_out_and_reads_back() {
    let json = serde_json::to_string(&Component::Decal(Decal::new("decals/dirt.png", [2.0, 1.0])))
        .unwrap();
    assert_eq!(
        json,
        r#"{"type":"decal","image":"decals/dirt.png","size_m":[2.0,1.0]}"#
    );
    let all = Decal {
        image: "decals/0123456789abcdef.jpg".into(),
        size_m: [0.5, 0.8],
        offset: [0.0, 1.5, 0.1],
        normal: [0.0, 0.0, 1.0],
        rotation_deg: 90.0,
        tint: [0.5, 0.25, 1.0],
        opacity: 0.5,
        blend: DecalBlend::Cutout,
        repeat_m: None,
    };
    let json = serde_json::to_string(&Component::Decal(all.clone())).unwrap();
    assert_eq!(
        json,
        r#"{"type":"decal","image":"decals/0123456789abcdef.jpg","size_m":[0.5,0.8],"offset":[0.0,1.5,0.1],"normal":[0.0,0.0,1.0],"rotation_deg":90.0,"tint":[0.5,0.25,1.0],"opacity":0.5,"blend":"cutout"}"#
    );
    let parsed: Component = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, Component::Decal(all));
    // A tiled stain along a wall's foot: the repeat is written last, and reads back.
    let mut stain = Decal::new("decals/dirt.png", [30.0, 0.6])
        .at([0.0, 0.3, 0.5])
        .facing([0.0, 0.0, 1.0]);
    stain.blend = DecalBlend::Cutout;
    stain.repeat_m = Some([12.0, 0.6]);
    let json = serde_json::to_string(&Component::Decal(stain.clone())).unwrap();
    assert_eq!(
        json,
        r#"{"type":"decal","image":"decals/dirt.png","size_m":[30.0,0.6],"offset":[0.0,0.3,0.5],"normal":[0.0,0.0,1.0],"blend":"cutout","repeat_m":[12.0,0.6]}"#
    );
    let parsed: Component = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, Component::Decal(stain));
    // `repeat_m: null` is the default too: read as not set, and not written back.
    let parsed: Component = serde_json::from_str(
        r#"{"type":"decal","image":"decals/a.png","size_m":[1,1],"repeat_m":null}"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        Component::Decal(Decal::new("decals/a.png", [1.0, 1.0]))
    );
    assert!(
        !serde_json::to_string(&parsed).unwrap().contains("repeat_m"),
        "a world without a repeat keeps its text"
    );
    // Left out, the fields take their defaults; an unknown field or blend is refused.
    let parsed: Component =
        serde_json::from_str(r#"{"type":"decal","image":"decals/a.png","size_m":[1,1]}"#).unwrap();
    assert_eq!(
        parsed,
        Component::Decal(Decal::new("decals/a.png", [1.0, 1.0]))
    );
    assert_eq!(DecalBlend::default(), DecalBlend::Alpha);
    assert_eq!(DecalBlend::Cutout.name(), "cutout");
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"decal","image":"decals/a.png","size_m":[1,1],"blend":"opaque"}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"decal","image":"decals/a.png","size_m":[1,1],"projection":"surface"}"#
        )
        .is_err()
    );
    // The image is required.
    assert!(serde_json::from_str::<Component>(r#"{"type":"decal","size_m":[1,1]}"#).is_err());
    // -0 is not the default 0: it is written, and reads back the same.
    let mut d = Decal::new("decals/a.png", [1.0, 1.0]);
    d.rotation_deg = -0.0;
    let json = serde_json::to_string(&Component::Decal(d.clone())).unwrap();
    assert!(json.contains(r#""rotation_deg":-0.0"#), "{json}");
    let parsed: Component = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, Component::Decal(d));
}

#[test]
fn an_image_path_names_a_png_or_a_jpeg_of_the_pack() {
    assert!(crate::is_image_path("decals/dirt.png"));
    assert!(crate::is_image_path("textures/0123456789abcdef.jpg"));
    assert!(
        !crate::is_image_path("a/b/c.JPEG"),
        "the extensions are lowercase"
    );
    assert!(!crate::is_image_path("decals/dirt.bmp"));
    assert!(!crate::is_image_path("decals/dirt.png.exe"));
    assert!(!crate::is_image_path("models/../decals/dirt.png"));
    assert!(!crate::is_image_path("/decals/dirt.png"));
    assert!(!crate::is_image_path("decals/"));
    assert!(crate::is_model_path("models/crate.glb") && !crate::is_image_path("models/crate.glb"));
    assert_eq!(crate::TEXTURE_STORE_DIR, "textures");
}

#[test]
fn a_decal_is_one_component_of_its_entity() {
    let mut world = World::new("w", 3);
    let id = world
        .add_entity(EntityDraft {
            name: "Stain".into(),
            position: [1.0, 0.0, 2.0],
            components: vec![Component::Decal(Decal::new("decals/dirt.png", [2.0, 1.0]))],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = world.to_json().unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        doc["entities"][0]["components"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        doc["entities"][0]["components"][0],
        json!({"type": "decal", "image": "decals/dirt.png", "size_m": [2.0, 1.0]})
    );
    // The defaults are left out of the file.
    assert_eq!(text.matches("\"type\"").count(), 1, "{text}");
    // Through the file and back.
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert_eq!(
        back.entity(id).unwrap().decal(),
        Some(&Decal::new("decals/dirt.png", [2.0, 1.0]))
    );
    // Replaced in place by its type, changed in place, removed by its type.
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Decal(Decal::new("decals/oil.jpg", [1.0, 1.0])));
    assert_eq!(world.entity(id).unwrap().components.len(), 1);
    world.entity_mut(id).unwrap().decal_mut().unwrap().opacity = 0.25;
    assert_eq!(world.entity(id).unwrap().decal().unwrap().opacity, 0.25);
    assert_eq!(
        world
            .entity_mut(id)
            .unwrap()
            .remove_component("decal")
            .map(|c| c.kind()),
        Some("decal")
    );
    let text = world.to_json().unwrap();
    assert!(!text.contains("decal"), "{text}");
    assert!(text.contains("Stain"), "the entity itself stays");
    // Two decals on one entity are refused, as two of any type.
    let mut two = World::new("two", 1);
    let e = two
        .add_entity(EntityDraft {
            name: "Twice".into(),
            components: vec![
                Component::Decal(Decal::new("decals/a.png", [1.0, 1.0])),
                Component::Decal(Decal::new("decals/b.png", [1.0, 1.0])),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(e.contains("more than one `decal`"), "{e}");
}

//! The soil layer (`docs/design/soil.md`): what the document keeps of ground that was moved,
//! how it is checked, how much a take takes and a put sets down, and how the ground follows
//! from it.

use crate::error::Ctx;
use crate::limits::{SOIL_LOOSE_DEPTH_M, SOIL_LOOSE_FADE_M};
use crate::soil::{
    Amount, Compacted, Footprint, LooseSoil, Soil, SoilEntry, SoilLayer, SoilSample, compact_soil,
    loose_share,
};
use crate::{Component, EntityDraft, EntityId, MassNotes, SoftGround, SoftGroundEntry, SoilLoad};
use crate::{Terrain, TerrainLayer, TerrainSource, World, WorldError, limits};
use gamecraft_math::Portable;

fn layer(name: &str, color: [f64; 3]) -> TerrainLayer {
    TerrainLayer {
        name: name.to_owned(),
        color,
        roughness: 0.9,
        material: None,
        made_of: None,
    }
}

/// A flat world of 64 m at 2 m cells with three painted layers.
fn field_world() -> World {
    let mut world = World::new("field", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![
            layer("grass", [0.1, 0.3, 0.05]),
            layer("dirt", [0.3, 0.2, 0.1]),
            layer("sand", [0.8, 0.7, 0.5]),
        ]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world
}

fn disc(x: f64, z: f64, radius_m: f64) -> Footprint {
    Footprint::Disc {
        center: [x, z],
        radius_m,
        falloff: 0.0,
    }
}

fn invalid(error: &WorldError, field: &str) -> bool {
    matches!(error, WorldError::Invalid { field: f, .. } if f.contains(field))
}

#[test]
fn the_engine_knows_six_soils_and_a_world_s_entry_replaces_its_fields() {
    let mut world = field_world();
    assert_eq!(Soil::NAMES.len(), 6);
    assert_eq!(Soil::named("sand"), Some(Soil::SAND));
    assert_eq!(Soil::named("snad"), None);
    assert_eq!(world.soil("sand"), Some(Soil::SAND));
    assert_eq!(world.soil("snad"), None);
    // The soil of a painted layer: the one whose `layer` it is; earth where none names it.
    assert_eq!(world.soil_of_layer("sand"), Some("sand"));
    assert_eq!(world.soil_of_layer("grass"), None);
    assert_eq!(world.soil_wearing("sand"), Some("sand"));
    // A world's entry replaces the engine's field by field.
    let entry = SoilEntry {
        repose_deg: Some(40.0),
        layer: Some("grass".to_owned()),
        ..SoilEntry::default()
    };
    world.soils.insert("topsoil".to_owned(), entry);
    assert_eq!(
        world.soil("topsoil"),
        Some(Soil {
            density_kg_m3: Soil::TOPSOIL.density_kg_m3,
            repose_deg: 40.0,
            cut_resistance_mpa: Soil::TOPSOIL.cut_resistance_mpa,
            soft: Soil::TOPSOIL.soft,
            packed_volume_share: Soil::TOPSOIL.packed_volume_share,
        })
    );
    assert_eq!(world.soil_of_layer("grass"), Some("topsoil"));
    assert_eq!(
        world.soil_wearing("topsoil"),
        Some("grass"),
        "the entry gives the layer the soil wears"
    );
    assert_eq!(world.soil_wearing("sand"), Some("sand"));
    // An entry of a name the engine does not know says its three numbers.
    let quarry = SoilEntry {
        repose_deg: Some(30.0),
        ..SoilEntry::default()
    };
    world.soils.insert("ballast".to_owned(), quarry);
    let error = world.validate().unwrap_err();
    assert!(invalid(&error, "soils.ballast.density_kg_m3"), "{error}");
    world.soils.get_mut("ballast").unwrap().density_kg_m3 = Some(1800.0);
    world.soils.get_mut("ballast").unwrap().cut_resistance_mpa = Some(6.0);
    assert!(world.validate().is_ok());
    assert_eq!(world.soil("ballast").unwrap().repose_deg, 30.0);
    // Ranges and a layer the terrain does not have.
    world.soils.get_mut("ballast").unwrap().layer = Some("basalt".to_owned());
    let error = world.validate().unwrap_err();
    assert!(invalid(&error, "soils.ballast.layer"), "{error}");
    world.soils.get_mut("ballast").unwrap().layer = None;
    world.soils.get_mut("ballast").unwrap().repose_deg = Some(120.0);
    let error = world.validate().unwrap_err();
    assert!(invalid(&error, "soils.ballast.repose_deg"), "{error}");
    // A name that is not one.
    world
        .soils
        .insert("wet sand!".to_owned(), SoilEntry::of(Soil::SAND));
    let error = world.validate().unwrap_err();
    assert!(invalid(&error, "soils"), "{error}");
}

#[test]
fn a_layer_reads_and_writes_its_samples_in_order_and_a_world_without_one_writes_none() {
    let plain = World::from_json(
        r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
            "terrain": {"size_m": 16, "cell_m": 1, "source": {"kind": "flat"}}}"#,
    )
    .unwrap();
    assert!(plain.soil.is_none());
    assert!(!plain.to_json().unwrap().contains("soil"));
    let text = r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
        "terrain": {"size_m": 16, "cell_m": 1, "source": {"kind": "flat"}},
        "soils": {"gravel": {"density_kg_m3": 1700, "repose_deg": 45, "cut_resistance_mpa": 5}},
        "soil": {"samples": [
            {"at": [0, 0], "cut_m": 1.5},
            {"at": [1, 0], "cut_m": 1.25, "fill_m": 0.25, "soil": "gravel"}
        ]}}"#;
    let world = World::from_json(text).unwrap();
    let soil = world.soil.as_ref().unwrap();
    assert_eq!(soil.len(), 2);
    assert_eq!(soil.cut_at(0, 0), 1.5);
    assert_eq!(soil.fill_at(1, 0), 0.25);
    assert_eq!(soil.cut_at(5, 5), 0.0);
    assert_eq!(soil.get([1, 0]).unwrap().soil.as_deref(), Some("gravel"));
    let read: serde_json::Value = serde_json::from_str(&world.to_json().unwrap()).unwrap();
    assert_eq!(
        read["soil"],
        serde_json::json!({"samples": [
            {"at": [0, 0], "cut_m": 1.5},
            {"at": [1, 0], "cut_m": 1.25, "fill_m": 0.25, "soil": "gravel"}
        ]})
    );
    assert_eq!(World::from_json(&world.to_json().unwrap()).unwrap(), world);
    let with = |samples: &str, soils: &str| {
        World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
                "terrain": {{"size_m": 16, "cell_m": 1, "source": {{"kind": "flat"}}}},
                "soils": {{{soils}}},
                "soil": {{"samples": [{samples}]}}}}"#
        ))
    };
    // Out of order, twice, out of the terrain, empty, and a soil nobody knows.
    let error = with(
        r#"{"at": [1, 0], "cut_m": 1}, {"at": [0, 0], "cut_m": 1}"#,
        "",
    )
    .unwrap_err();
    assert!(invalid(&error, "soil.samples[1].at"), "{error}");
    let error = with(
        r#"{"at": [0, 0], "cut_m": 1}, {"at": [0, 0], "fill_m": 1}"#,
        "",
    )
    .unwrap_err();
    assert!(invalid(&error, "soil.samples[1].at"), "{error}");
    let error = with(r#"{"at": [0, 17], "cut_m": 1}"#, "").unwrap_err();
    assert!(invalid(&error, "soil.samples[0].at"), "{error}");
    let error = with(r#"{"at": [0, 0]}"#, "").unwrap_err();
    assert!(invalid(&error, "soil.samples[0]"), "{error}");
    let error = with(r#"{"at": [0, 0], "cut_m": -1}"#, "").unwrap_err();
    assert!(invalid(&error, "soil.samples[0].cut_m"), "{error}");
    let error = with(r#"{"at": [0, 0], "fill_m": 1000}"#, "").unwrap_err();
    assert!(invalid(&error, "soil.samples[0].fill_m"), "{error}");
    let error = with(r#"{"at": [0, 0], "soil": "sand"}"#, "").unwrap_err();
    assert!(invalid(&error, "soil.samples[0].soil"), "{error}");
    let error = with(r#"{"at": [0, 0], "fill_m": 1, "soil": "snad"}"#, "").unwrap_err();
    assert!(invalid(&error, "soil.samples[0].soil"), "{error}");
    // An empty layer is a layer.
    assert_eq!(
        with("", "").unwrap().soil.as_ref().map(SoilLayer::len),
        Some(0)
    );
    // Without a terrain there is no ground to move.
    let error = World::from_json(
        r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
            "soil": {"samples": []}}"#,
    )
    .unwrap_err();
    assert!(invalid(&error, "soil"), "{error}");
}

#[test]
fn a_layer_keeps_its_samples_in_the_order_of_the_height_field_and_drops_what_is_empty() {
    let mut soil = SoilLayer::default();
    soil.put(SoilSample::new([4, 2], 0.0, 0.5, Some("sand")));
    soil.put(SoilSample::new([1, 2], 1.0, 0.0, None));
    soil.put(SoilSample::new([1, 0], 0.25, 0.0, None));
    let ats: Vec<[u32; 2]> = soil.samples.iter().map(|s| s.at).collect();
    assert_eq!(ats, [[1, 0], [1, 2], [4, 2]], "by column, then row");
    // Replacing a sample keeps its place; one with nothing left goes.
    soil.put(SoilSample::new([1, 2], 2.0, 0.0, None));
    assert_eq!(soil.cut_at(1, 2), 2.0);
    soil.put(SoilSample::new([1, 2], 0.0, 0.0, None));
    assert_eq!(soil.len(), 2);
    assert_eq!(soil.get([1, 2]), None);
    // The copy of a world shares the list until one of them changes it.
    let mut world = field_world();
    world.soil = Some(soil.clone());
    let mut copy = world.clone();
    copy.soil
        .as_mut()
        .unwrap()
        .put(SoilSample::new([7, 7], 0.0, 1.0, Some("clay")));
    assert_eq!(world.soil.as_ref().unwrap().len(), 2);
    assert_eq!(copy.soil.as_ref().unwrap().len(), 3);
}

#[test]
fn a_take_of_a_depth_cuts_every_sample_of_the_shape_and_reports_what_it_took() {
    let mut world = field_world();
    // Grass is topsoil where the world says so; dirt is earth's.
    let mut topsoil = SoilEntry::of(Soil::TOPSOIL);
    topsoil.layer = Some("grass".to_owned());
    world.soils.insert("topsoil".to_owned(), topsoil);
    world.soil = Some(SoilLayer::default());
    // The ground as it stands, whose painted layers say what soil the firm ground is.
    let firm = world.build_ground().unwrap().unwrap();
    // 2 m cells from (-32, -32): the samples within 6 m of the origin are the 29 of the
    // 7 x 7 of -6..6 that fall inside the disc (the corners do not), each owning 4 m2.
    let taken = world
        .soil_take(&disc(0.0, 0.0, 6.0), Amount::Depth(1.0), Some(&firm.field))
        .unwrap();
    assert_eq!(taken.samples, 29);
    assert!(
        (taken.volume_m3 - 116.0).abs() < 1e-9,
        "{}",
        taken.volume_m3
    );
    assert_eq!(taken.soil, "topsoil");
    assert_eq!(taken.by_soil.len(), 1);
    assert_eq!(taken.by_soil[0].0, "topsoil");
    assert!(
        (taken.mass_kg - 116.0 * 1200.0).abs() < 1e-6,
        "{}",
        taken.mass_kg
    );
    let soil = world.soil.as_ref().unwrap();
    assert_eq!(soil.len(), 29);
    assert_eq!(soil.cut_at(16, 16), 1.0, "the origin is sample [16, 16]");
    assert_eq!(soil.cut_at(19, 16), 1.0, "(6, 0) is in");
    assert_eq!(soil.cut_at(19, 19), 0.0, "(6, 6) is outside the disc");
    assert_eq!(
        soil.get([0, 0]),
        None,
        "the corner (-32, -32) is outside the disc"
    );
    assert!((world.soil_volumes().unwrap().0 - 116.0).abs() < 1e-9);
    assert_eq!(world.soil_volumes().unwrap().1, 0.0);
    // A volume says the depth.
    let mut world = field_world();
    world.soil = Some(SoilLayer::default());
    let taken = world
        .soil_take(&disc(0.0, 0.0, 6.0), Amount::Volume(58.0), None)
        .unwrap();
    assert!((taken.volume_m3 - 58.0).abs() < 1e-9);
    assert!((world.soil.as_ref().unwrap().cut_at(16, 16) - 0.5).abs() < 1e-12);
    assert_eq!(
        taken.soil, "earth",
        "without a soil for the layer, the ground is earth"
    );
}

#[test]
fn a_take_gives_the_loose_soil_first_then_cuts_and_is_refused_where_the_ground_has_no_more() {
    let mut world = field_world();
    world.soil = Some(SoilLayer::default());
    let put = world.soil_put(&disc(10.0, 0.0, 2.0), 16.0, "sand").unwrap();
    assert_eq!(put.samples, 5, "the samples within 2 m of (10, 0)");
    assert!((put.volume_m3 - 16.0).abs() < 1e-9);
    let soil = world.soil.as_ref().unwrap();
    assert!(
        (soil.fill_at(21, 16) - 16.0 / 20.0).abs() < 1e-12,
        "(10, 0) is sample [21, 16]"
    );
    // Taking the heap back: all sand, the firm ground untouched.
    let taken = world
        .soil_take(&disc(10.0, 0.0, 2.0), Amount::Depth(0.5), None)
        .unwrap();
    assert_eq!(taken.soil, "sand");
    assert!((taken.volume_m3 - 10.0).abs() < 1e-9, "{}", taken.volume_m3);
    let soil = world.soil.as_ref().unwrap();
    assert_eq!(soil.cut_at(21, 16), 0.0);
    assert!((soil.fill_at(21, 16) - 0.3).abs() < 1e-12);
    // Deeper than the heap: sand first, then the grass layer's earth.
    let taken = world
        .soil_take(&disc(10.0, 0.0, 2.0), Amount::Depth(1.0), None)
        .unwrap();
    assert!((taken.volume_m3 - 20.0).abs() < 1e-9);
    assert_eq!(taken.by_soil.len(), 2);
    assert_eq!(taken.soil, "earth");
    let soil = world.soil.as_ref().unwrap();
    assert_eq!(soil.fill_at(21, 16), 0.0);
    assert!((soil.cut_at(21, 16) - 0.7).abs() < 1e-12);
    assert_eq!(soil.get([21, 16]).unwrap().soil, None);
    // More than the ground holds: the cap on a cut is 50 m.
    let error = world
        .soil_take(&disc(10.0, 0.0, 2.0), Amount::Volume(1.0e6), None)
        .unwrap_err();
    assert!(invalid(&error, "volume_m3"), "{error}");
    assert!(error.to_string().contains("50"), "{error}");
    let error = world
        .soil_take(&disc(10.0, 0.0, 2.0), Amount::Depth(100.0), None)
        .unwrap_err();
    assert!(invalid(&error, "depth_m"), "{error}");
    // A shape that holds no sample of the terrain.
    let error = world
        .soil_take(&disc(100.0, 0.0, 1.0), Amount::Depth(1.0), None)
        .unwrap_err();
    assert!(invalid(&error, "at"), "{error}");
    let error = world
        .soil_take(&disc(0.0, 0.0, 0.01), Amount::Depth(1.0), None)
        .unwrap_err();
    assert!(invalid(&error, "radius_m"), "{error}");
}

#[test]
fn a_put_spreads_its_volume_over_its_shape_and_is_refused_where_the_heap_would_be_too_high() {
    let mut world = field_world();
    world.soil = Some(SoilLayer::default());
    // A box of 8 x 4 m at (0, 0): the samples within are -4..=4 x -2..=2, 5 x 3 of them.
    let footprint = Footprint::Box {
        center: [0.0, 0.0],
        size_m: [8.0, 4.0],
        rotation_deg: 0.0,
        falloff: 0.0,
    };
    let put = world.soil_put(&footprint, 120.0, "gravel").unwrap();
    assert_eq!(put.samples, 15);
    assert!((put.apex_m - 2.0).abs() < 1e-12, "{}", put.apex_m);
    assert!((put.mass_kg - 120.0 * 1700.0).abs() < 1e-6);
    let soil = world.soil.as_ref().unwrap();
    assert!((soil.fill_at(16, 16) - 2.0).abs() < 1e-12);
    assert!((world.soil_volumes().unwrap().1 - 120.0).abs() < 1e-9);
    // Turned by 90 degrees the same box covers 3 x 5 samples.
    let turned = Footprint::Box {
        center: [0.0, 0.0],
        size_m: [8.0, 4.0],
        rotation_deg: 90.0,
        falloff: 0.0,
    };
    let mut other = field_world();
    other.soil = Some(SoilLayer::default());
    let put = other.soil_put(&turned, 60.0, "sand").unwrap();
    assert_eq!(put.samples, 15);
    assert!(
        other.soil.as_ref().unwrap().fill_at(16, 18) > 0.0,
        "north is the long side now"
    );
    assert_eq!(other.soil.as_ref().unwrap().fill_at(18, 16), 0.0);
    // A heap over the cap, a soil that is not, a volume that is not.
    let error = world.soil_put(&footprint, 1.0e6, "gravel").unwrap_err();
    assert!(invalid(&error, "volume_m3"), "{error}");
    let error = world.soil_put(&footprint, 10.0, "snad").unwrap_err();
    assert!(invalid(&error, "soil"), "{error}");
    let error = world.soil_put(&footprint, -1.0, "sand").unwrap_err();
    assert!(invalid(&error, "volume_m3"), "{error}");
    let error = world
        .soil_put(&disc(f64::NAN, 0.0, 2.0), 10.0, "sand")
        .unwrap_err();
    assert!(invalid(&error, "at"), "{error}");
}

#[test]
fn the_layer_says_which_tiles_changed_and_where() {
    let mut before = field_world();
    before.soil = Some(SoilLayer::default());
    before
        .soil_put(&disc(-20.0, -20.0, 2.0), 4.0, "sand")
        .unwrap();
    let mut after = before.clone();
    after.soil_put(&disc(20.0, 20.0, 2.0), 4.0, "sand").unwrap();
    let grid = after.terrain.as_ref().unwrap().grid().unwrap();
    let tiles = after
        .soil
        .as_ref()
        .unwrap()
        .changed_tiles(before.soil.as_ref().unwrap(), &grid);
    assert_eq!(
        tiles.len(),
        1,
        "a 64 m terrain of 2 m cells is one tile, and both heaps are in it"
    );
    let area = after
        .soil
        .as_ref()
        .unwrap()
        .changed_area(before.soil.as_ref().unwrap(), &grid)
        .unwrap();
    let [x0, z0, x1, z1] = area;
    // Only the heap that came differs: its five samples round (20, 20), a cell larger on
    // every side.
    assert!(
        x0 <= 16.0 && x1 >= 24.0 && z0 <= 16.0 && z1 >= 24.0,
        "{area:?}"
    );
    assert!(x0 >= 15.9 && x1 <= 24.1, "{area:?}");
    assert!(z0 >= 15.9 && z1 <= 24.1, "{area:?}");
    // The same layer: nothing changed.
    assert_eq!(
        after
            .soil
            .as_ref()
            .unwrap()
            .changed_area(after.soil.as_ref().unwrap(), &grid),
        None
    );
    // A sample that went is a change too.
    let mut gone = after.clone();
    gone.soil
        .as_mut()
        .unwrap()
        .put(SoilSample::new([26, 26], 0.0, 0.0, None));
    assert!(
        gone.soil
            .as_ref()
            .unwrap()
            .changed_area(after.soil.as_ref().unwrap(), &grid)
            .is_some()
    );
}

#[test]
fn the_ground_is_the_firm_ground_plus_the_fill_minus_the_cut_and_wears_the_soil_s_layer() {
    let plain = field_world();
    let firm = plain.build_ground().unwrap().unwrap();
    assert!(
        firm.firm.is_none(),
        "no soil: the ground is the firm ground"
    );
    let mut world = plain.clone();
    world.soil = Some(SoilLayer::default());
    world.soil_put(&disc(0.0, 0.0, 4.0), 100.0, "sand").unwrap();
    world
        .soil_take(&disc(20.0, 0.0, 4.0), Amount::Depth(2.0), None)
        .unwrap();
    assert!(world.validate().is_ok());
    let ground = world.build_ground().unwrap().unwrap();
    let field = &ground.field;
    let loose = ground.firm.as_ref().expect("the firm ground is kept");
    assert_eq!(loose.height_at(0.0, 0.0), Some(0.0));
    let heap = field.height_at(0.0, 0.0).unwrap();
    assert!(
        (heap - 100.0 / 52.0).abs() < 1e-5,
        "100 m3 over the 13 samples within 4 m: {heap}"
    );
    assert!(field.height_at(20.0, 0.0).unwrap() < -1.99, "the trench");
    assert_eq!(field.height_at(30.0, 30.0), Some(0.0));
    // The heap wears the sand layer; the trench wears the layer of the soil cut there (earth
    // names no layer here, so the grass stays).
    let sand = world.terrain.as_ref().unwrap().layer_index("sand").unwrap();
    assert_eq!(field.top_layer_at(0.0, 0.0), Some(sand));
    assert_eq!(field.top_layer_at(20.0, 0.0), Some(0), "grass");
    // The same ground from a rebuild of the whole world.
    let again = world.build_ground().unwrap().unwrap();
    assert_eq!(again.field, *field);
    // A world where earth wears the dirt layer paints the trench with it.
    let mut dirt = plain.clone();
    let mut earth = SoilEntry::of(Soil::EARTH);
    earth.layer = Some("dirt".to_owned());
    dirt.soils.insert("earth".to_owned(), earth);
    dirt.soil = world.soil.clone();
    let ground = dirt.build_ground().unwrap().unwrap();
    let earths = dirt.terrain.as_ref().unwrap().layer_index("dirt").unwrap();
    assert_eq!(ground.field.top_layer_at(20.0, 0.0), Some(earths));
}

#[test]
fn a_soil_change_rebuilds_the_ground_in_the_tiles_of_the_changed_samples_only() {
    let before = field_world();
    let first = before.build_ground().unwrap().unwrap();
    assert_eq!(first.tiles.len(), first.tiles_total);
    let mut after = before.clone();
    after.soil = Some(SoilLayer::default());
    after.soil_put(&disc(0.0, 0.0, 2.0), 16.0, "sand").unwrap();
    let rebuilt = after.rebuild_ground(&before, &first).unwrap().unwrap();
    assert_eq!(
        rebuilt.tiles.len(),
        1,
        "one tile holds both heaps on this small terrain"
    );
    let whole = after.build_ground().unwrap().unwrap();
    assert_eq!(rebuilt.field, whole.field);
    assert_eq!(
        rebuilt.firm.as_ref().map(|f| (**f).clone()),
        whole.firm.as_ref().map(|f| (**f).clone())
    );
    // A bigger terrain: only the tile of the change.
    let mut wide = field_world();
    let terrain = wide.terrain.as_mut().unwrap();
    terrain.size_m = 512.0;
    terrain.cell_m = 2.0;
    let first = wide.build_ground().unwrap().unwrap();
    assert_eq!(
        first.tiles_total, 4,
        "257 samples are two tiles of 129 a side"
    );
    let mut after = wide.clone();
    after.soil = Some(SoilLayer::default());
    after
        .soil_put(&disc(100.0, -100.0, 2.0), 16.0, "sand")
        .unwrap();
    let rebuilt = after.rebuild_ground(&wide, &first).unwrap().unwrap();
    assert_eq!(rebuilt.tiles.len(), 1, "{:?}", rebuilt.tiles);
    assert_eq!(rebuilt.tiles[0], [1, 0], "(100, -100) is sample [178, 78]");
    let whole = after.build_ground().unwrap().unwrap();
    assert_eq!(rebuilt.field, whole.field);
    assert!(!after.same_ground(&wide));
    assert!(after.same_ground(&after.clone()));
    assert!(wide.same_ground(&wide.clone()));
}

#[test]
fn a_change_past_the_cap_is_refused_and_names_it() {
    let mut world = field_world();
    world.terrain = Some(Terrain::new(
        4096.0,
        2.0,
        TerrainSource::Flat { height_m: 0.0 },
    ));
    world.soil = Some(SoilLayer::default());
    let error = world
        .soil_take(&disc(0.0, 0.0, 2000.0), Amount::Depth(1.0), None)
        .unwrap_err();
    assert!(invalid(&error, "radius_m"), "{error}");
    assert!(
        error
            .to_string()
            .contains(&limits::SOIL_SAMPLES_MAX.to_string()),
        "{error}"
    );
    // Within the cap it is taken.
    let taken = world
        .soil_take(&disc(0.0, 0.0, 100.0), Amount::Depth(1.0), None)
        .unwrap();
    assert!(
        taken.samples > 7_800 && taken.samples < 8_500,
        "{}",
        taken.samples
    );
}

fn loaded(world: &mut World, name: &str, load: SoilLoad) -> EntityId {
    try_loaded(world, name, load).unwrap()
}

fn try_loaded(world: &mut World, name: &str, load: SoilLoad) -> Result<EntityId, WorldError> {
    world.add_entity(EntityDraft {
        name: name.into(),
        components: vec![Component::Load(load)],
        ..EntityDraft::default()
    })
}

#[test]
fn a_load_is_a_component_that_weighs_what_it_says_or_what_its_soil_makes_it() {
    let mut world = field_world();
    let id = loaded(&mut world, "wagon", SoilLoad::new(2.5, "sand", None));
    assert_eq!(
        world.carried_mass_kg(id, &mut MassNotes::default()),
        2.5 * 1600.0
    );
    let heavy = loaded(
        &mut world,
        "barrow",
        SoilLoad::new(0.5, "earth", Some(900.0)),
    );
    assert_eq!(
        world.carried_mass_kg(heavy, &mut MassNotes::default()),
        900.0
    );
    let text = world.to_json().unwrap();
    assert!(text.contains("\"type\": \"load\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(
        back.entity(id).unwrap().load(),
        Some(&SoilLoad::new(2.5, "sand", None))
    );
    // The fields are checked as the entity is added, and the soil must be known.
    let mut bad = field_world();
    let error = try_loaded(&mut bad, "a", SoilLoad::new(0.0, "sand", None)).unwrap_err();
    assert!(invalid(&error, "load.volume_m3"), "{error}");
    let mut bad = field_world();
    try_loaded(&mut bad, "a", SoilLoad::new(1.0, "snad", None)).unwrap();
    // The soil is the world's: checked with the world, as a material is.
    let error = bad.validate().unwrap_err();
    assert!(invalid(&error, "components.load.soil"), "{error}");
    assert!(error.to_string().contains("sand"), "{error}");
    let mut bad = field_world();
    let error = try_loaded(&mut bad, "a", SoilLoad::new(1.0, "wet sand!", None)).unwrap_err();
    assert!(invalid(&error, "load.soil"), "{error}");
    // A world's soil is known.
    let mut own = field_world();
    own.soils.insert(
        "ballast".to_owned(),
        SoilEntry {
            density_kg_m3: Some(1800.0),
            repose_deg: Some(30.0),
            cut_resistance_mpa: Some(6.0),
            ..SoilEntry::default()
        },
    );
    let id = loaded(&mut own, "hopper", SoilLoad::new(1.0, "ballast", None));
    assert!(own.validate().is_ok());
    assert_eq!(own.carried_mass_kg(id, &mut MassNotes::default()), 1800.0);
}

/// The loose soil under a point (`World::loose_soil_at`): a world of 16 m at 1 m cells with
/// sand lying in a wedge (a metre deep on the row of `z` = 0, half a metre on the next, clay
/// on two samples beside) and a cut elsewhere.
fn wedge_world() -> World {
    let mut world = World::from_json(
        r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
            "terrain": {"size_m": 16, "cell_m": 1, "source": {"kind": "flat"}}}"#,
    )
    .unwrap();
    let mut layer = SoilLayer::new();
    for col in 4..=6 {
        layer.put(SoilSample::new([col, 8], 0.0, 1.0, Some("sand")));
    }
    layer.put(SoilSample::new([4, 9], 0.0, 0.5, Some("clay")));
    layer.put(SoilSample::new([5, 9], 0.0, 0.5, Some("clay")));
    layer.put(SoilSample::new([12, 12], 2.0, 0.0, None));
    world.soil = Some(layer);
    world
}

#[test]
fn each_engine_soil_says_how_soft_it_is_loose_and_an_entry_changes_it_field_by_field() {
    // Wong's rows (`vehicle-dynamics-research.md`, 4.4), as loose soil.
    let row = |n: f64, k_c: f64, k_phi: f64, c: f64, phi: f64| SoftGround {
        n,
        k_c_pa: k_c,
        k_phi_pa: k_phi,
        cohesion_pa: c,
        friction_angle_deg: phi,
        ..SoftGround::MUD
    };
    assert_eq!(Soil::EARTH.soft, SoftGround::MUD);
    assert_eq!(Soil::TOPSOIL.soft, SoftGround::PLOUGHED_FIELD);
    assert_eq!(Soil::SAND.soft, SoftGround::SAND);
    assert_eq!(Soil::GRAVEL.soft, row(1.1, 0.0, 21.0e6, 0.0, 45.0));
    assert_eq!(Soil::CLAY.soft, row(0.5, 13.19e3, 692.15e3, 4.14e3, 13.0));
    assert_eq!(
        Soil::SNOW.soft,
        SoftGround {
            recovery_mps: 0.001,
            ..row(1.6, 4.37e3, 196.72e3, 1.03e3, 19.7)
        }
    );
    // Every row is in range.
    for name in Soil::NAMES {
        assert!(
            Soil::named(name)
                .unwrap()
                .soft
                .validate(Ctx::WORLD, name)
                .is_ok()
        );
    }
    // Bekker's relation for a flat tyre at 220 kPa, z = (p / k)^(1 / n): the soils rank as
    // the table says, gravel the firmest heap and fresh snow the softest (past the tyre's
    // radius); a heap of fresh snow is far softer than the packed snow of a road.
    let sank = |ground: SoftGround| (220.0e3 / ground.modulus_pa(0.205)).ppowf(1.0 / ground.n);
    let ranks = [
        (Soil::GRAVEL, 0.02),
        (Soil::TOPSOIL, 0.05),
        (Soil::EARTH, 0.08),
        (Soil::CLAY, 0.12),
        (Soil::SAND, 0.25),
        (Soil::SNOW, f64::INFINITY),
    ];
    for pair in ranks.windows(2) {
        assert!(
            sank(pair[0].0.soft) < sank(pair[1].0.soft),
            "{:?} {} vs {:?} {}",
            pair[0].0,
            sank(pair[0].0.soft),
            pair[1].0,
            sank(pair[1].0.soft)
        );
    }
    for (soil, bound) in ranks {
        assert!(sank(soil.soft) < bound, "{soil:?}: {}", sank(soil.soft));
    }
    assert!(
        sank(Soil::SNOW.soft) > 2.0 * sank(SoftGround::SNOW),
        "fresh snow {} vs a snow road {}",
        sank(Soil::SNOW.soft),
        sank(SoftGround::SNOW)
    );
    // A world's entry changes the fields it gives and leaves the others.
    let mut world = field_world();
    world.soils.insert(
        "sand".to_owned(),
        SoilEntry {
            soft: SoftGroundEntry {
                n: Some(1.0),
                k_phi_pa: Some(3.0e6),
                ..SoftGroundEntry::default()
            },
            ..SoilEntry::default()
        },
    );
    assert_eq!(
        world.soil("sand").unwrap().soft,
        SoftGround {
            n: 1.0,
            k_phi_pa: 3.0e6,
            ..SoftGround::SAND
        }
    );
    // A soil the engine does not know is as soft loose as earth unless it says otherwise.
    let mut ballast = SoilEntry {
        density_kg_m3: Some(1800.0),
        repose_deg: Some(30.0),
        cut_resistance_mpa: Some(6.0),
        ..SoilEntry::default()
    };
    world.soils.insert("ballast".to_owned(), ballast.clone());
    assert!(world.validate().is_ok());
    assert_eq!(world.soil("ballast").unwrap().soft, Soil::EARTH.soft);
    ballast.soft.friction_angle_deg = Some(50.0);
    world.soils.insert("ballast".to_owned(), ballast);
    assert_eq!(world.soil("ballast").unwrap().soft.friction_angle_deg, 50.0);
    assert_eq!(world.soil("ballast").unwrap().soft.n, Soil::EARTH.soft.n);
}

#[test]
fn a_document_without_a_soil_s_softness_round_trips_unchanged_and_one_with_it_too() {
    let old = r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
        "terrain": {"size_m": 16, "cell_m": 1, "source": {"kind": "flat"}},
        "soils": {"gravel": {"density_kg_m3": 1700, "repose_deg": 45, "cut_resistance_mpa": 5},
                  "topsoil": {"repose_deg": 40}},
        "soil": {"samples": [{"at": [0, 0], "cut_m": 1.5},
            {"at": [1, 0], "cut_m": 0.25, "fill_m": 2.5, "soil": "gravel"}]}}"#;
    let world = World::from_json(old).unwrap();
    let text = world.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    let read: serde_json::Value = serde_json::from_str(&text).unwrap();
    // Nothing was added: the old document reads with the defaults and writes as it did.
    assert_eq!(
        read["soils"],
        serde_json::json!({"gravel": {"density_kg_m3": 1700.0, "repose_deg": 45.0, "cut_resistance_mpa": 5.0},
                           "topsoil": {"repose_deg": 40.0}}),
        "{text}"
    );
    assert!(!text.contains("soft"), "{text}");
    // The gravel of the heap is the engine's own loose gravel.
    assert_eq!(world.soil("gravel").unwrap().soft, Soil::GRAVEL.soft);
    // A block that says something is written as it was given, read back the same, and an
    // empty one is not written.
    let with = r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
        "terrain": {"size_m": 16, "cell_m": 1, "source": {"kind": "flat"}},
        "soils": {"sand": {"repose_deg": 33, "soft": {"n": 1.0, "k_phi_pa": 3e6}},
                  "clay": {"soft": {}}}}"#;
    let world = World::from_json(with).unwrap();
    assert!(world.validate().is_ok());
    assert_eq!(
        world.soil("sand").unwrap().soft,
        SoftGround {
            n: 1.0,
            k_phi_pa: 3.0e6,
            ..SoftGround::SAND
        }
    );
    assert_eq!(world.soil("clay").unwrap().soft, Soil::CLAY.soft);
    let text = world.to_json().unwrap();
    let read: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        read["soils"],
        serde_json::json!({"sand": {"repose_deg": 33.0, "soft": {"n": 1.0, "k_phi_pa": 3.0e6}},
                           "clay": {}}),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), world);
}

#[test]
fn a_softness_out_of_range_or_not_a_number_is_refused_naming_its_field() {
    let with = |block: &str| {
        World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
                "terrain": {{"size_m": 16, "cell_m": 1, "source": {{"kind": "flat"}}}},
                "soils": {{"sand": {{"soft": {block}}}}}}}"#
        ))
    };
    for (block, field) in [
        (r#"{"n": 0.0}"#, "soils.sand.soft.n"),
        (r#"{"n": 3.5}"#, "soils.sand.soft.n"),
        (r#"{"k_c_pa": -1.0}"#, "soils.sand.soft.k_c_pa"),
        (r#"{"k_phi_pa": 0.5}"#, "soils.sand.soft.k_phi_pa"),
        (r#"{"cohesion_pa": -5.0}"#, "soils.sand.soft.cohesion_pa"),
        (
            r#"{"friction_angle_deg": 85.0}"#,
            "soils.sand.soft.friction_angle_deg",
        ),
        (
            r#"{"slip_sinkage_m": 0.6}"#,
            "soils.sand.soft.slip_sinkage_m",
        ),
        (r#"{"recovery_mps": 0.02}"#, "soils.sand.soft.recovery_mps"),
    ] {
        let error = with(block).unwrap_err();
        assert!(invalid(&error, field), "{field}: {error}");
    }
    let error = with(r#"{"kc": 1.0}"#).unwrap_err();
    assert!(error.to_string().contains("kc"), "{error}");
    let error = with(r#"{"n": "one"}"#).unwrap_err();
    assert!(error.to_string().contains("n"), "{error}");
    // Not a number, set in code: the world is refused as it is validated, naming the field.
    let mut world = field_world();
    let mut sand = SoilEntry::default();
    sand.soft.n = Some(f64::NAN);
    world.soils.insert("sand".to_owned(), sand);
    let error = world.validate().unwrap_err();
    assert!(invalid(&error, "soils.sand.soft.n"), "{error}");
    world.soils.get_mut("sand").unwrap().soft.n = Some(0.7);
    world.soils.get_mut("sand").unwrap().soft.k_phi_pa = Some(f64::INFINITY);
    let error = world.validate().unwrap_err();
    assert!(invalid(&error, "soils.sand.soft.k_phi_pa"), "{error}");
    // A surface's own block is checked by the same rule, and its sentences are as they were.
    let error = World::from_json(
        r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
            "surfaces": {"mud": {"soft": {"n": 4.0}}}}"#,
    )
    .unwrap_err();
    assert!(invalid(&error, "surfaces.mud.soft.n"), "{error}");
    assert!(error.to_string().contains("from 0.05 to 3"), "{error}");
}

#[test]
fn the_loose_soil_under_a_point_follows_the_ground_s_triangle_and_names_its_main_soil() {
    let world = wedge_world();
    assert!(world.validate().is_ok());
    let ground = world.build_ground().unwrap().unwrap();
    let field = &ground.field;
    let [mx, mz] = field.min();
    let at = |x: f64, z: f64| world.loose_soil_at(field, mx + x, mz + z);
    // On a sample: its own loose soil.
    assert_eq!(
        at(5.0, 8.0),
        Some(LooseSoil {
            soil: "sand",
            depth_m: 1.0,
            loose_m: 1.0
        })
    );
    assert_eq!(
        at(4.0, 9.0),
        Some(LooseSoil {
            soil: "clay",
            depth_m: 0.5,
            loose_m: 0.5
        })
    );
    assert_eq!(
        at(5.0, 9.0),
        Some(LooseSoil {
            soil: "clay",
            depth_m: 0.5,
            loose_m: 0.5
        })
    );
    // A cut holds no loose soil, and ground where nothing lies holds none.
    assert_eq!(at(12.0, 12.0), None, "a cut is firm");
    assert_eq!(at(0.0, 0.0), None);
    assert_eq!(at(7.0, 8.0), None);
    assert_eq!(at(5.5, 6.5), None, "off the wedge");
    // In the lower triangle of the cell (5, 8), between (5, 8), (5, 9) and (6, 9): the shares
    // are the ground's height's own ((1 - fv), (fv - fu), fu with fu = 0.2, fv = 0.6), so the
    // sand and the clay under the point count by what each holds there.
    let found = at(5.2, 8.6).unwrap();
    assert!((found.depth_m - 0.6).abs() < 1e-12, "{found:?}");
    assert_eq!(found.soil, "sand", "0.4 m3 of sand against 0.2 of clay");
    // Mostly clay: the sample holding the most of it.
    let found = at(5.1, 8.9).unwrap();
    assert!((found.depth_m - 0.5).abs() < 1e-12, "{found:?}");
    assert_eq!(found.soil, "clay");
    // As much of one as of the other: the first of the triangle's order.
    let found = at(5.25, 8.75).unwrap();
    assert!((found.depth_m - 0.5).abs() < 1e-12, "{found:?}");
    assert_eq!(found.soil, "sand", "the first of equal ones");
    // In the upper triangle of the same cell, between (5, 8), (6, 8) and (6, 9).
    let found = at(5.6, 8.2).unwrap();
    // (1 - fu) * 1 + (fu - fv) * 1 + fv * 0 with fu = 0.6, fv = 0.2: 0.8.
    assert!((found.depth_m - 0.8).abs() < 1e-12, "{found:?}");
    assert_eq!(found.soil, "sand");
    // The point's loose soil is what the ground says it stands on: the ground there is higher
    // than the firm ground by the same depth.
    let rise = field.height_at(mx + 5.6, mz + 8.2).unwrap();
    assert!((rise - found.depth_m).abs() < 1e-5, "{rise}");
    // Outside the terrain, or not a number: nothing.
    assert_eq!(world.loose_soil_at(field, 100.0, 100.0), None);
    assert_eq!(world.loose_soil_at(field, f64::NAN, 8.0), None);
    // A world without a layer.
    let plain = field_world();
    let ground = plain.build_ground().unwrap().unwrap();
    assert_eq!(plain.loose_soil_at(&ground.field, 0.0, 0.0), None);
}

#[test]
fn the_share_of_loose_soil_eases_from_a_rut_s_depth_to_a_truck_s_rut() {
    assert_eq!(loose_share(0.0), 0.0);
    assert_eq!(loose_share(-1.0), 0.0);
    assert_eq!(loose_share(f64::NAN), 0.0);
    assert_eq!(loose_share(SOIL_LOOSE_FADE_M), 0.0);
    assert_eq!(loose_share(SOIL_LOOSE_DEPTH_M), 1.0);
    assert_eq!(loose_share(5.0), 1.0);
    assert_eq!(loose_share(f64::INFINITY), 0.0, "not a depth");
    let mid = loose_share(0.5 * (SOIL_LOOSE_FADE_M + SOIL_LOOSE_DEPTH_M));
    assert!((mid - 0.5).abs() < 1e-12, "{mid}");
    // Eased: flat at both ends, steepest in the middle, and never steeper than one and a
    // half times the share per depth of the band.
    let band = SOIL_LOOSE_DEPTH_M - SOIL_LOOSE_FADE_M;
    let mut steepest: f64 = 0.0;
    let mut before: f64 = 0.0;
    for i in 1..=1000 {
        let depth = SOIL_LOOSE_FADE_M + band * i as f64 / 1000.0;
        let share = loose_share(depth);
        let slope = (share - before) / (band / 1000.0);
        steepest = steepest.max(slope);
        before = share;
    }
    assert!(steepest <= 1.5 / band + 1e-6, "{steepest}");
    assert!(loose_share(SOIL_LOOSE_FADE_M + 0.01 * band) < 0.001);
}

/// A wheel's rut packs the loose soil it goes through (`compact_soil`,
/// `docs/design/soil.md`, *Compaction by wheels*): the sample lies lower, its compacted part
/// takes the share of its volume it kept, and its mass is what it was.
#[test]
fn a_rut_packs_the_loose_soil_it_goes_through_and_the_sample_lies_lower_with_the_same_mass() {
    let share = limits::SOIL_PACKED_VOLUME_SHARE;
    let after = compact_soil(0.13, 1.0, 0.0, 0.0, share);
    assert!((after.fill_m - 0.974).abs() < 1e-12, "{after:?}");
    assert!((after.packed_m - share * 0.13).abs() < 1e-12, "{after:?}");
    assert_eq!(after.covered_m, 0.0);
    // The mass: the loose soil left at its density, the compacted part as the loose soil it
    // was (its thickness over the share it kept).
    let mass = |fill: f64, packed: f64| 1600.0 * (fill - packed) + 1600.0 * packed / share;
    assert!((mass(after.fill_m, after.packed_m) - mass(1.0, 0.0)).abs() < 1e-9);
    // A second rut as deep as the first, from the lower ground: only what lies under the
    // compacted part is packed, and the bed reaches to the bottom of the last rut.
    let second = compact_soil(0.13, after.fill_m, after.packed_m, after.covered_m, share);
    assert!(
        (second.packed_m - share * 0.156).abs() < 1e-12,
        "{second:?}"
    );
    assert!((second.fill_m - 0.9688).abs() < 1e-12, "{second:?}");
    assert!((second.fill_m - second.packed_m - (after.fill_m - 0.13)).abs() < 1e-12);
    assert!((mass(second.fill_m, second.packed_m) - mass(1.0, 0.0)).abs() < 1e-9);
    // The third packs a fifth of what the second did.
    let third = compact_soil(0.13, second.fill_m, second.packed_m, 0.0, share);
    let step = |a: f64, b: f64| (b - a) / share;
    assert!((step(after.packed_m, second.packed_m) - 0.026).abs() < 1e-12);
    assert!((step(second.packed_m, third.packed_m) - 0.0052).abs() < 1e-12);
    // A rut that reaches no further than what was packed changes nothing.
    let same = compact_soil(0.05, second.fill_m, second.packed_m, 0.0, share);
    assert_eq!(
        same,
        Compacted {
            fill_m: second.fill_m,
            packed_m: second.packed_m,
            covered_m: 0.0
        }
    );
    // A rut through the whole layer packs it all, and nothing below the ground.
    let all = compact_soil(5.0, 0.2, 0.0, 0.0, share);
    assert!(
        (all.fill_m - share * 0.2).abs() < 1e-12 && all.packed_m > 0.0,
        "{all:?}"
    );
    // Hostile numbers: the sample as it was.
    let was = Compacted {
        fill_m: 1.0,
        packed_m: 0.1,
        covered_m: 0.05,
    };
    for reach in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
        assert_eq!(
            compact_soil(reach, 1.0, 0.1, 0.05, share),
            was,
            "reach {reach}"
        );
    }
    assert_eq!(
        compact_soil(0.2, f64::NAN, 0.1, 0.05, share),
        Compacted {
            fill_m: 0.0,
            packed_m: 0.0,
            covered_m: 0.0
        }
    );
}

/// Soil tipped over a compacted track is packed first, the bed under it after
/// (`World::soil_put` keeps the compacted part under what comes).
#[test]
fn soil_tipped_over_a_compacted_track_is_packed_first_and_the_bed_under_it_after() {
    let share = limits::SOIL_PACKED_VOLUME_SHARE;
    let mut world = wedge_world();
    // The track at (5, 8): a metre of sand a rut packed 13 cm into.
    let settled = world
        .soil
        .as_mut()
        .unwrap()
        .compact([5, 8], 0.13, share)
        .unwrap();
    assert!((settled - 0.026).abs() < 1e-12, "{settled}");
    // Ten centimetres of earth tipped over it: loose, over the compacted sand.
    let put = world.soil_put(&disc(-3.0, 0.0, 0.4), 0.1, "earth").unwrap();
    assert_eq!(put.samples, 1);
    let sample = world.soil.as_ref().unwrap().get([5, 8]).unwrap().clone();
    assert!((sample.fill_m - 1.074).abs() < 1e-12, "{sample:?}");
    assert!((sample.covered_m - 0.1).abs() < 1e-12, "{sample:?}");
    assert!((sample.packed_m - share * 0.13).abs() < 1e-12, "{sample:?}");
    // A rut 4 cm into it packs 4 cm of the cover and none of the bed.
    let after = sample.after_rut(0.04, share);
    assert!((after.covered_m - 0.06).abs() < 1e-12, "{after:?}");
    assert!((after.packed_m - share * 0.17).abs() < 1e-12, "{after:?}");
    assert!(
        (after.fill_m - (sample.fill_m - 0.2 * 0.04)).abs() < 1e-12,
        "{after:?}"
    );
    // Deeper than the cover and the bed: the cover, then the bed's loose soil under it, 3.6 cm.
    let deep = sample.after_rut(0.24, share);
    assert_eq!(deep.covered_m, 0.0);
    assert!((deep.packed_m - share * 0.266).abs() < 1e-12, "{deep:?}");
    assert!(
        (deep.fill_m - (sample.fill_m - 0.2 * 0.136)).abs() < 1e-12,
        "{deep:?}"
    );
    // What a wheel finds: the loose soil left is less than what lies there in all.
    let ground = world.build_ground().unwrap().unwrap();
    let found = world.loose_soil_at(&ground.field, -3.0, 0.0).unwrap();
    assert_eq!(
        found.soil, "sand",
        "the sand is still the most of the sample"
    );
    assert!((found.depth_m - sample.fill_m).abs() < 1e-12);
    assert!((found.loose_m - (sample.fill_m - sample.packed_m)).abs() < 1e-12);
    // With a rut not yet written counted as written.
    let under = world
        .loose_soil_under(&ground.field, -3.0, 0.0, &|_| 0.24)
        .unwrap();
    assert!((under.depth_m - sample.fill_m).abs() < 1e-12);
    assert!(
        (under.loose_m - (deep.fill_m - deep.packed_m)).abs() < 1e-12,
        "{under:?}"
    );
}

/// A take through a compacted track takes the compacted mass (`World::soil_take`).
#[test]
fn a_take_through_compacted_soil_takes_the_compacted_mass() {
    let share = limits::SOIL_PACKED_VOLUME_SHARE;
    let mut world = wedge_world();
    world
        .soil
        .as_mut()
        .unwrap()
        .compact([5, 8], 0.13, share)
        .unwrap();
    let before = world.soil.as_ref().unwrap().get([5, 8]).unwrap().clone();
    assert!((before.fill_m - 0.974).abs() < 1e-12);
    // Half a metre off the top at that one sample (a disc of 0.4 m round it): the compacted
    // part, 10.4 cm as it lies, and 39.6 cm of loose sand under it.
    let taken = world
        .soil_take(&disc(-3.0, 0.0, 0.4), Amount::Depth(0.5), None)
        .unwrap();
    assert_eq!(taken.samples, 1);
    assert!((taken.volume_m3 - 0.5).abs() < 1e-9, "{}", taken.volume_m3);
    let loose = Soil::SAND.mass_kg(0.396);
    let packed = Soil::SAND.mass_kg(0.104 / limits::SOIL_PACKED_VOLUME_SHARE);
    assert!(
        (taken.mass_kg - loose - packed).abs() < 1e-6,
        "{}",
        taken.mass_kg
    );
    assert!(taken.mass_kg > Soil::SAND.mass_kg(0.5) + 40.0);
    let left = world.soil.as_ref().unwrap().get([5, 8]).unwrap();
    assert!((left.fill_m - 0.474).abs() < 1e-12 && left.packed_m == 0.0 && left.covered_m == 0.0);
    assert_eq!(left.soil.as_deref(), Some("sand"));
    // The same take out of ground no wheel went over weighs less.
    let plain = world
        .soil_take(&disc(-3.0, 0.0, 0.4), Amount::Depth(0.3), None)
        .unwrap();
    assert!(
        (plain.mass_kg - Soil::SAND.mass_kg(0.3)).abs() < 1e-6,
        "{}",
        plain.mass_kg
    );
}

/// The compacted part is in the document: written only where there is one, read back as it
/// was, and checked against the loose soil it is part of.
#[test]
fn the_compacted_part_is_written_only_where_there_is_one_and_is_checked() {
    let share = limits::SOIL_PACKED_VOLUME_SHARE;
    let mut world = wedge_world();
    let plain = world.to_json().unwrap();
    assert!(!plain.contains("packed_m") && !plain.contains("covered_m"));
    world
        .soil
        .as_mut()
        .unwrap()
        .compact([5, 8], 0.13, share)
        .unwrap();
    let text = world.to_json().unwrap();
    assert!(text.contains("\"packed_m\": 0.104"), "{text}");
    assert!(!text.contains("covered_m"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert!((back.soil_volumes().unwrap().2 - 0.104).abs() < 1e-12);
    assert_eq!(back.soil_volumes().unwrap().0, 2.0);
    // ThickER than the loose soil, or a cover over nothing: refused, naming the field.
    let too_thick = text.replace("\"packed_m\": 0.104", "\"packed_m\": 1.5");
    let error = World::from_json(&too_thick).unwrap_err();
    assert!(invalid(&error, "packed_m"), "{error}");
    let covered = text.replace(
        "\"packed_m\": 0.104",
        "\"packed_m\": 0.104, \"covered_m\": 0.5",
    );
    assert!(World::from_json(&covered).is_ok());
    let covered = text.replace(
        "\"packed_m\": 0.104",
        "\"packed_m\": 0.104, \"covered_m\": 0.9",
    );
    let error = World::from_json(&covered).unwrap_err();
    assert!(invalid(&error, "covered_m"), "{error}");
    let bare = text.replace("\"packed_m\": 0.104", "\"packed_m\": 0, \"covered_m\": 0.2");
    let error = World::from_json(&bare).unwrap_err();
    assert!(invalid(&error, "covered_m"), "{error}");
    let negative = text.replace("\"packed_m\": 0.104", "\"packed_m\": -0.1");
    let error = World::from_json(&negative).unwrap_err();
    assert!(invalid(&error, "packed_m"), "{error}");
}

/// A soil says how much of its volume it keeps where a wheel packed it
/// (`Soil::packed_volume_share`, `docs/design/soil.md`, *Compaction by wheels*): one that
/// keeps 0.6 settles three times as far under a pass as one that keeps 0.9 and leaves a
/// thinner bed, so the pass after it packs four times as much of what is left; the mass is
/// what it was on every pass, and the passes converge for both on a bed as thick as the rut.
#[test]
fn a_soil_that_keeps_less_of_its_volume_settles_more_and_packs_more_per_pass() {
    let (low, high, rut) = (0.6, 0.9, 0.13);
    let first = |share| compact_soil(rut, 1.0, 0.0, 0.0, share);
    let (a, b) = (first(low), first(high));
    // The same rut into as much loose soil: what each keeps is its bed, the rest the
    // settlement.
    assert!((a.fill_m - 0.948).abs() < 1e-12, "{a:?}");
    assert!((b.fill_m - 0.987).abs() < 1e-12, "{b:?}");
    assert!((a.packed_m - 0.078).abs() < 1e-12, "{a:?}");
    assert!((b.packed_m - 0.117).abs() < 1e-12, "{b:?}");
    // The second pass, a rut as deep as the first below the lower ground: only what lies
    // under the bed, 5.2 cm of loose soil against 1.3.
    let second = |share, after: Compacted| {
        compact_soil(rut, after.fill_m, after.packed_m, after.covered_m, share)
    };
    let (a2, b2) = (second(low, a), second(high, b));
    let packed = |was: &Compacted, now: &Compacted, share| (now.packed_m - was.packed_m) / share;
    assert!((packed(&a, &a2, low) - 0.052).abs() < 1e-12, "{a2:?}");
    assert!((packed(&b, &b2, high) - 0.013).abs() < 1e-12, "{b2:?}");
    // The mass is what it was: what lies loose at the density, the bed as the loose soil it
    // was.
    let mass = |c: &Compacted, share| 1600.0 * (c.fill_m - c.packed_m + c.packed_m / share);
    for (c, share) in [(&a, low), (&b, high), (&a2, low), (&b2, high)] {
        assert!((mass(c, share) - 1600.0).abs() < 1e-9, "{c:?}");
    }
    // The soil that keeps less lies lower and has the thinner bed: more is left to pack.
    assert!(
        a2.fill_m < b2.fill_m && a2.packed_m < b2.packed_m,
        "{a2:?} {b2:?}"
    );
    // Both converge on a bed as thick as the rut, and never past it: the ground stays above
    // the firm ground.
    let mut c = a2;
    for _ in 0..20 {
        c = compact_soil(rut, c.fill_m, c.packed_m, 0.0, low);
    }
    assert!((c.packed_m - rut).abs() < 1e-7 && c.fill_m > 0.9, "{c:?}");
    let mut d = b2;
    for _ in 0..60 {
        d = compact_soil(rut, d.fill_m, d.packed_m, 0.0, high);
    }
    assert!((d.packed_m - rut).abs() < 1e-7 && d.fill_m > 0.9, "{d:?}");
    // A share out of range is the engine's own: nothing divides by nothing.
    let engine = first(limits::SOIL_PACKED_VOLUME_SHARE);
    for share in [f64::NAN, 0.0, -1.0, 0.5, 1.5, f64::INFINITY] {
        assert_eq!(
            compact_soil(rut, 1.0, 0.0, 0.0, share),
            engine,
            "share {share}"
        );
    }
}

/// A soil of the document says how much of its volume it keeps where a wheel packed it
/// (`soils.<name>.packed_volume_share`, `soil.define`): the engine's soils keep the engine's
/// share, an entry says its own and is written only where it is said, and one out of bounds
/// is refused naming the field and what to use. The layer's compaction, what a wheel finds
/// and the take's mass all read the sample's soil's share.
#[test]
fn a_soil_says_how_much_of_its_volume_it_keeps_and_the_document_checks_it() {
    let engine = limits::SOIL_PACKED_VOLUME_SHARE;
    for name in Soil::NAMES {
        assert_eq!(Soil::named(name).unwrap().packed_volume_share, engine);
    }
    let mut world = wedge_world();
    assert_eq!(world.packed_volume_share("sand"), engine);
    assert_eq!(
        world.packed_volume_share("snad"),
        Soil::EARTH.packed_volume_share
    );
    // An entry says it for its soil alone.
    world.soils.insert(
        "sand".to_owned(),
        SoilEntry {
            packed_volume_share: Some(0.6),
            falls: None,
            dust: None,
            ..SoilEntry::default()
        },
    );
    assert!(world.validate().is_ok());
    assert_eq!(world.soil("sand").unwrap().packed_volume_share, 0.6);
    assert_eq!(world.packed_volume_share("sand"), 0.6);
    assert_eq!(world.packed_volume_share("clay"), engine);
    // The file keeps what was said and only that, and reads it back as it was.
    let text = world.to_json().unwrap();
    assert!(text.contains("\"packed_volume_share\": 0.6"), "{text}");
    assert_eq!(text.matches("packed_volume_share").count(), 1, "{text}");
    assert_eq!(World::from_json(&text).unwrap(), world);
    assert_eq!(SoilEntry::of(Soil::SAND).packed_volume_share, Some(engine));
    // The bounds: 1 keeps everything, and the least above half is taken.
    for good in [1.0, 0.5001] {
        world.soils.get_mut("sand").unwrap().packed_volume_share = Some(good);
        assert!(world.validate().is_ok(), "{good}");
    }
    // Out of bounds: refused, naming the field and what to use instead.
    for (share, needle) in [
        (0.5, "above 0.5"),
        (0.3, "0.8"),
        (1.5, "use 1"),
        (-1.0, "above 0.5"),
    ] {
        world.soils.get_mut("sand").unwrap().packed_volume_share = Some(share);
        let error = world.validate().unwrap_err();
        assert!(invalid(&error, "soils.sand.packed_volume_share"), "{error}");
        assert!(error.to_string().contains(needle), "{share}: {error}");
    }
    world.soils.get_mut("sand").unwrap().packed_volume_share = Some(0.6);
    // The layer compacts over its soil's share: the sand at (5, 8), a rut 13 cm deep, lies
    // 5.2 cm lower with a bed 7.8 cm thick.
    let keeps = world.packed_volume_share("sand");
    let settled = world
        .soil
        .as_mut()
        .unwrap()
        .compact([5, 8], 0.13, keeps)
        .unwrap();
    assert!((settled - 0.052).abs() < 1e-12, "{settled}");
    let sample = world.soil.as_ref().unwrap().get([5, 8]).unwrap();
    assert!((sample.compacted_m(keeps) - 0.13).abs() < 1e-12);
    assert!((sample.settlement_m(keeps) - 0.052).abs() < 1e-12);
    assert!((world.soil_volumes().unwrap().2 - 0.078).abs() < 1e-12);
    // What a wheel finds, a rut of 13 cm not yet written counted as written: 5.2 cm more of
    // loose soil packed, 3.1 cm of it kept, so 81.8 cm lies loose.
    let ground = world.build_ground().unwrap().unwrap();
    let under = world
        .loose_soil_under(&ground.field, -3.0, 0.0, &|_| 0.13)
        .unwrap();
    assert!((under.loose_m - 0.818).abs() < 1e-12, "{under:?}");
    // A take through it: the compacted part weighs what it weighed as loose soil, over the
    // share it kept.
    let taken = world
        .soil_take(&disc(-3.0, 0.0, 0.4), Amount::Depth(0.5), None)
        .unwrap();
    let loose = Soil::SAND.mass_kg(0.5 - 0.078);
    let packed = Soil::SAND.mass_kg(0.078 / 0.6);
    assert!(
        (taken.mass_kg - loose - packed).abs() < 1e-6,
        "{}",
        taken.mass_kg
    );
}

/// A put over a compacted part adds the same depth to the loose soil and to what lies over
/// the part; summed, the second came out a last bit deeper than the first less the part, and
/// the world refused every command after (Spoilbank's dumper on its own loose gravel,
/// 2026-12-21). The sample keeps its parts within its loose soil.
#[test]
fn a_compacted_sample_keeps_its_parts_within_its_loose_soil_past_a_rounding() {
    let packed = 0.033_333_333_333_333_34;
    let added = 0.044_444_444_444_444_446;
    let fill = packed + added;
    assert!(added > fill - packed, "the rounding this test is about");
    let sample = SoilSample::compacted([3, 4], 0.0, fill, Some("earth"), packed, added);
    assert_eq!(sample.fill_m, fill);
    assert_eq!(sample.packed_m, packed);
    assert!(
        sample.covered_m <= sample.fill_m - sample.packed_m,
        "{sample:?}"
    );
    assert!(sample.covered_m > 0.044, "{sample:?}");
    let outgrown = SoilSample::compacted([3, 4], 0.0, 0.5, Some("earth"), 0.75, 0.25);
    assert_eq!((outgrown.packed_m, outgrown.covered_m), (0.5, 0.0));
    let mut world = field_world();
    let mut layer = SoilLayer::default();
    layer.put(sample);
    world.soil = Some(layer);
    world.validate().unwrap();
}

//! The soil layer (`docs/design/soil.md`): what the document keeps of ground that was moved,
//! how it is checked, how much a take takes and a put sets down, and how the ground follows
//! from it.

use crate::soil::{Amount, Footprint, Soil, SoilEntry, SoilLayer, SoilSample};
use crate::{Component, EntityDraft, EntityId, MassNotes, SoilLoad};
use crate::{Terrain, TerrainLayer, TerrainSource, World, WorldError, limits};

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

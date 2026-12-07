use crate::limits::ROAD_FLATTEN_WORK_MAX;
use crate::sculpt::{Grid, PaintRule};
use crate::terrain::rect_samples;
use crate::tiles::tile_rect;
use crate::{
    Component, EntityDraft, EntityId, GridHeights, Ground, HeightField, Road, RoadEnds,
    RoadFlatten, Scale, Terrain, TerrainEdit, TerrainLayer, TerrainSource, World, WorldError,
};
use serde_json::json;

/// The tangent of 20 degrees.
const TAN_20: f64 = 0.363_970_234_266_202_34;
/// `flatten` with a shoulder of 4 m and no cap.
const LEVEL: RoadFlatten = RoadFlatten {
    shoulder_m: 4.0,
    max_cut_m: None,
};

/// A terrain of `size` metres at `cell` metre cells: a plane rising towards +z at 20 degrees
/// (`height = z * tan(20 degrees)`), with two layers and a rule that paints rock on ground
/// steeper than 10 degrees.
fn slope(size: f64, cell: f64) -> Terrain {
    let h = size / 2.0 * TAN_20;
    let mut terrain = Terrain::new(
        size,
        cell,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(vec![-h, -h, h, h]),
        },
    );
    terrain.layers = vec![
        TerrainLayer {
            made_of: None,
            name: "grass".into(),
            color: [0.1, 0.4, 0.1],
            roughness: 0.9,
            material: None,
        },
        TerrainLayer {
            made_of: None,
            name: "rock".into(),
            color: [0.4, 0.4, 0.4],
            roughness: 0.8,
            material: None,
        },
    ]
    .into();
    terrain.paint_rules = vec![PaintRule {
        layer: "rock".into(),
        slope_min_deg: Some(10.0),
        ..PaintRule::default()
    }]
    .into();
    terrain
}

fn add_road(
    world: &mut World,
    name: &str,
    points: Vec<[f64; 2]>,
    flatten: RoadFlatten,
) -> EntityId {
    let mut road = Road::new(points);
    road.width_m = 6.0;
    road.flatten = Some(flatten);
    world
        .add_entity(EntityDraft {
            name: name.into(),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A world of the slope with two roads across it: `level` along x at z = 0 (no cap) and
/// `climb` along z at x = 300 (capped at half a metre).
fn roads(size: f64, cell: f64) -> (World, EntityId, EntityId) {
    let mut world = World::new("slope", 1);
    world.terrain = Some(slope(size, cell));
    let half = size / 4.0;
    let level = add_road(&mut world, "level", vec![[-half, 0.0], [half, 0.0]], LEVEL);
    let climb = add_road(
        &mut world,
        "climb",
        vec![[300.0, -half], [300.0, half]],
        RoadFlatten {
            shoulder_m: 8.0,
            max_cut_m: Some(0.5),
        },
    );
    world.validate().unwrap();
    (world, level, climb)
}

fn ground(world: &World) -> Ground {
    world.build_ground().unwrap().unwrap()
}

fn road_mut(world: &mut World, id: EntityId) -> &mut Road {
    world.entity_mut(id).unwrap().road_mut().unwrap()
}

/// `a` and `b` within a millimetre (heights are kept as `f32`: at a hundred metres that is
/// its own rounding).
fn close(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 1e-3, "{what}: {a} against {b}");
}

/// How many tiles hold a sample whose height differs between `a` and `b`.
fn changed_tiles(a: &HeightField, b: &HeightField) -> usize {
    let grid = Grid {
        cols: a.cols(),
        rows: a.rows(),
        cell: a.cell_m(),
        min: a.min(),
    };
    let mut n = 0;
    for z in 0..a.tile_count()[1] {
        for x in 0..a.tile_count()[0] {
            let rect = tile_rect(&grid, [x, z]);
            n += usize::from(rect_samples(rect).any(|(c, r)| a.sample(c, r) != b.sample(c, r)));
        }
    }
    n
}

#[test]
fn a_flattening_road_levels_the_ground_across_its_width_and_leaves_the_rest() {
    let (world, _level, climb) = roads(256.0, 1.0);
    // The climb road lies at x = 300, beyond this terrain.
    world.entity(climb).unwrap();
    let g = ground(&world);
    let field = &g.field;
    let natural = world.terrain.as_ref().unwrap().build().unwrap();
    assert_eq!(g.natural.as_deref(), Some(&natural));
    assert_eq!(g.tiles.len(), g.tiles_total);
    for x in [-62.0, -60.5, -10.0, 0.0, 33.3, 62.0] {
        let centre = field.height_at(x, 0.0).unwrap();
        close(centre, 0.0, "the centre line's height");
        for z in [-3.0, -2.5, -1.0, 0.0, 1.0, 2.5, 3.0] {
            let h = field.height_at(x, z).unwrap();
            assert!(
                (h - centre).abs() < 1e-9,
                "({x}, {z}): {h} against {centre}"
            );
        }
        // Half way into the shoulder the ground is half way back to the slope.
        let h = field.height_at(x, 5.0).unwrap();
        close(h, 0.5 * 5.0 * TAN_20, "the shoulder");
        close(
            field.height_at(x, -5.0).unwrap(),
            -0.5 * 5.0 * TAN_20,
            "the shoulder",
        );
    }
    // The ends are round: the half disc beyond the last point is level too, at the height of
    // the centre line's end.
    close(field.height_at(66.0, 0.0).unwrap(), 0.0, "the round end");
    // Beyond the shoulder not one bit moved.
    let (cell, [_, z0]) = (field.cell_m(), field.min());
    for row in 0..field.rows() {
        let z = z0 + row as f64 * cell;
        if z.abs() < 7.0 {
            continue;
        }
        for col in 0..field.cols() {
            assert_eq!(
                field.sample(col, row),
                natural.sample(col, row),
                "({col}, {row})"
            );
        }
    }
    // What it did is counted.
    assert_eq!(g.levelled.roads, 1, "{:?}", g.levelled);
    assert!(g.levelled.changed > 200, "{:?}", g.levelled);
    assert!(g.levelled.samples >= g.levelled.changed, "{:?}", g.levelled);
    // The levelled bed is grass by the slope rule; the slope beside it is rock, as it was.
    let bed = field.weight_at(0.0, 0.0).unwrap();
    assert!(bed[0] > 200 && bed[1] < 50, "{bed:?}");
    let beside = field.weight_at(0.0, 40.0).unwrap();
    assert!(beside[1] > 200 && beside[0] < 50, "{beside:?}");
    assert_eq!(natural.weight_at(0.0, 0.0).unwrap(), beside);
}

#[test]
fn a_zone_is_the_footprint_and_shoulder_and_is_levelled_whole() {
    // 256 m at 1 m: tiles of 128 m, with their one inner border along z = 0.
    let mut world = World::new("edge", 1);
    world.terrain = Some(slope(256.0, 1.0));
    // A road along x at z = -5, 6 m wide, with a shoulder of 8 m: its zone runs from z = -16
    // to 6, over the tile border at z = 0, which the box of its centre line does not reach.
    let id = add_road(
        &mut world,
        "edge",
        vec![[-100.0, -5.0], [100.0, -5.0]],
        RoadFlatten {
            shoulder_m: 8.0,
            max_cut_m: None,
        },
    );
    world.validate().unwrap();
    assert_eq!(
        world.entity(id).unwrap().flattener().unwrap().zone(),
        ([-111.0, -16.0], [111.0, 6.0])
    );
    let g = ground(&world);
    let field = &g.field;
    let natural = world.terrain.as_ref().unwrap().build().unwrap();
    let at = |z: f64| field.height_at(0.0, z).unwrap();
    let slope_at = |z: f64| natural.height_at(0.0, z).unwrap();
    let bed = -5.0 * TAN_20;
    // Inside the footprint, on both sides of the tile border, the bed is level.
    for z in [-7.5, -5.0, -2.0] {
        close(at(z), bed, "the bed");
    }
    // Half way into the shoulder (z = 2, 4 m beyond the edge) the ground is half way back to
    // the slope: in the tile the centre line does not meet, where it stayed the slope before.
    close(
        at(2.0),
        (slope_at(2.0) + bed) / 2.0,
        "the shoulder beyond the border",
    );
    // At the end of the shoulder and beyond it, the slope itself, to the bit.
    for z in [6.0, 8.0, 20.0] {
        assert_eq!(at(z), slope_at(z), "z = {z}");
    }
}

#[test]
fn the_zones_a_change_moves_are_the_ones_the_ground_computes_again() {
    // 1024 m at 2 m: 16 tiles of 256 m.
    let (mut world, level, climb) = roads(1024.0, 2.0);
    let level_zone = ([-263.0, -7.0], [263.0, 7.0]);
    let climb_zone = ([289.0, -267.0], [311.0, 267.0]);
    let zones = |before: &World, now: &World| {
        let changes = now.changes_since(before).unwrap();
        now.flattening_zones_changed(before, &changes.touched())
            .collect::<Vec<_>>()
    };
    // Nothing changed, a colour, an entity that is no road, a road without `flatten`: no zone.
    let before = world.clone();
    assert!(zones(&before, &world).is_empty());
    road_mut(&mut world, level).color = [0.3, 0.3, 0.3];
    assert!(zones(&before, &world).is_empty());
    world
        .add_entity(EntityDraft {
            name: "Lamp".into(),
            ..EntityDraft::default()
        })
        .unwrap();
    let before = world.clone();
    add_road(
        &mut world,
        "plain",
        vec![[-50.0, 400.0], [50.0, 400.0]],
        LEVEL,
    );
    let plain = world.find("plain").unwrap();
    road_mut(&mut world, plain).flatten = None;
    assert!(zones(&before, &world).is_empty());
    // A road that stops flattening: its zone as it was.
    let before = world.clone();
    road_mut(&mut world, level).flatten = None;
    assert_eq!(zones(&before, &world), vec![level_zone]);
    // One that starts, wider: its zone as it is.
    let before = world.clone();
    road_mut(&mut world, level).flatten = Some(RoadFlatten {
        shoulder_m: 20.0,
        max_cut_m: None,
    });
    assert_eq!(
        zones(&before, &world),
        vec![([-279.0, -23.0], [279.0, 23.0])]
    );
    // One that moved: both, the old zone first.
    let before = world.clone();
    road_mut(&mut world, climb).width_m = 10.0;
    assert_eq!(
        zones(&before, &world),
        vec![climb_zone, ([287.0, -269.0], [313.0, 269.0])]
    );
    // Both roads in one change: in id order, level first.
    let before = world.clone();
    road_mut(&mut world, level).flatten = None;
    road_mut(&mut world, climb).flatten = None;
    assert_eq!(
        zones(&before, &world),
        vec![
            ([-279.0, -23.0], [279.0, 23.0]),
            ([287.0, -269.0], [313.0, 269.0])
        ]
    );
    // The zones over a place on the terrain: the roads whose zone meets it, whole.
    road_mut(&mut world, level).flatten = Some(LEVEL);
    road_mut(&mut world, climb).flatten = Some(RoadFlatten {
        shoulder_m: 8.0,
        max_cut_m: Some(0.5),
    });
    assert_eq!(
        world
            .flattening_zones_over([-10.0, 400.0, 10.0, 420.0])
            .collect::<Vec<_>>(),
        Vec::<([f64; 2], [f64; 2])>::new()
    );
    assert_eq!(
        world
            .flattening_zones_over([-270.0, -5.0, -250.0, 5.0])
            .collect::<Vec<_>>(),
        vec![level_zone]
    );
    // The rim of a zone, shoulder only, counts; just outside it does not.
    assert_eq!(
        world
            .flattening_zones_over([100.0, 6.0, 110.0, 20.0])
            .collect::<Vec<_>>(),
        vec![level_zone]
    );
    assert!(
        world
            .flattening_zones_over([100.0, 7.5, 110.0, 20.0])
            .next()
            .is_none()
    );
}
#[test]
fn a_flat_end_cuts_the_levelled_ground_square() {
    let (mut world, level, climb) = roads(256.0, 1.0);
    road_mut(&mut world, level).ends = RoadEnds::Flat;
    let field = &ground(&world).field;
    // 2 m beyond the end edge and 2 m to the side: only the shoulder reaches it.
    close(
        field.height_at(66.0, 2.0).unwrap(),
        0.5 * 2.0 * TAN_20,
        "beyond a flat end",
    );
    let _ = climb;
}

#[test]
fn max_cut_m_leaves_a_slope_where_the_cap_is_reached() {
    let mut world = World::new("capped", 1);
    world.terrain = Some(slope(256.0, 1.0));
    add_road(
        &mut world,
        "capped",
        vec![[-120.0, 0.0], [120.0, 0.0]],
        RoadFlatten {
            shoulder_m: 4.0,
            max_cut_m: Some(0.5),
        },
    );
    world.validate().unwrap();
    let g = ground(&world);
    let field = &g.field;
    let natural = g.natural.as_deref().unwrap();
    assert_eq!(*natural, world.terrain.as_ref().unwrap().build().unwrap());
    let (mut capped, mut most) = (0, 0.0f64);
    for row in 0..field.rows() {
        for col in 0..field.cols() {
            let (h, n) = (
                f64::from(field.sample(col, row).unwrap()),
                f64::from(natural.sample(col, row).unwrap()),
            );
            let moved = (h - n).abs();
            assert!(moved <= 0.5 + 1e-5, "({col}, {row}) moved {moved}");
            most = most.max(moved);
            if moved > 0.499 {
                capped += 1;
            }
        }
    }
    assert!((most - 0.5).abs() < 1e-5, "{most}");
    assert!(capped > 300, "{capped} samples at the cap");
    // The centre line is the road's height; the uphill edge keeps what the cap left of the
    // slope, the downhill edge the same the other way.
    close(field.height_at(0.0, 0.0).unwrap(), 0.0, "the centre line");
    close(
        field.height_at(0.0, 3.0).unwrap(),
        3.0 * TAN_20 - 0.5,
        "the uphill edge",
    );
    close(
        field.height_at(0.0, -3.0).unwrap(),
        -(3.0 * TAN_20 - 0.5),
        "the downhill edge",
    );
    // Half way into the shoulder the weight is a half: the capped move is taken half way.
    let h = field.height_at(0.0, 5.0).unwrap();
    close(h, 5.0 * TAN_20 - 0.5 * 0.5, "the shoulder under the cap");
}

#[test]
fn at_a_junction_the_higher_tier_road_is_applied_last() {
    let (mut world, level, climb) = roads(512.0, 1.0);
    // The climb road crosses the level one at the origin; both level without a cap.
    road_mut(&mut world, climb).points = vec![[0.0, -240.0], [0.0, 240.0]];
    road_mut(&mut world, climb).flatten = Some(LEVEL);
    for (a, b, under_climb) in [(0, 1, true), (1, 0, false)] {
        road_mut(&mut world, level).tier = a;
        road_mut(&mut world, climb).tier = b;
        let field = &ground(&world).field;
        let h = field.height_at(0.0, 2.0).unwrap();
        if under_climb {
            close(h, 2.0 * TAN_20, "the climbing road lies on top");
        } else {
            close(h, 0.0, "the level road lies on top");
        }
        close(
            field.height_at(10.0, 2.0).unwrap(),
            0.0,
            "under the level road alone",
        );
    }
    // The level road on top: its shoulder blends from what the climb road made.
    let field = &ground(&world).field;
    close(
        field.height_at(0.0, 5.0).unwrap(),
        0.5 * 5.0 * TAN_20,
        "the shoulder of the road on top",
    );
    // On a tie of tiers the later road (the higher id) is applied last.
    road_mut(&mut world, level).tier = 1;
    road_mut(&mut world, climb).tier = 1;
    let field = &ground(&world).field;
    close(
        field.height_at(0.0, 2.0).unwrap(),
        2.0 * TAN_20,
        "the later road lies on top",
    );
}

#[test]
fn a_turned_and_scaled_road_is_levelled_where_it_lies() {
    let mut world = World::new("turned", 1);
    world.terrain = Some(slope(256.0, 1.0));
    let mut road = Road::new(vec![[0.0, 0.0], [100.0, 0.0]]);
    road.width_m = 4.0;
    road.flatten = Some(RoadFlatten {
        shoulder_m: 2.0,
        max_cut_m: None,
    });
    // Turned a quarter turn and twice as large: the centre line runs from (-60, -60) towards
    // -z, 200 m long and 8 m wide, up the slope: across it the ground is level at the height
    // of the centre line.
    let id = world
        .add_entity(EntityDraft {
            name: "turned".into(),
            position: [-60.0, 0.0, -60.0],
            rotation_y_deg: 90.0,
            scale: Scale::uniform(2.0),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    let field = ground(&world).field;
    let on = field.height_at(-60.0, -100.0).unwrap();
    close(
        on,
        -100.0 * TAN_20,
        "the centre line's height along the slope",
    );
    close(
        field.height_at(-56.5, -100.0).unwrap(),
        on,
        "across the road",
    );
    close(
        field.height_at(-63.5, -100.0).unwrap(),
        on,
        "across the road",
    );
    // Where the road would lie unturned nothing moved: the terrain's own value.
    let natural = world.terrain.as_ref().unwrap().build().unwrap();
    let col = |x: f64| ((x + 128.0) / 1.0).round() as usize;
    let row = |z: f64| ((z + 128.0) / 1.0).round() as usize;
    for (x, z) in [(40.0, 0.0), (100.0, -60.0), (-60.0, -40.0)] {
        assert_eq!(
            field.sample(col(x), row(z)),
            natural.sample(col(x), row(z)),
            "({x}, {z})"
        );
    }
    // Along x instead (no turn): a level bed across the slope, from -100 to 100.
    world.place_entity(id, [-100.0, 0.0, -60.0], 0.0).unwrap();
    let field = ground(&world).field;
    close(
        field.height_at(-20.0, -58.0).unwrap(),
        -60.0 * TAN_20,
        "on the road",
    );
    close(
        field.height_at(60.0, -60.0).unwrap(),
        -60.0 * TAN_20,
        "on the road",
    );
    // The round end is 4 m wide: 3 m beyond the last point the ground is still the road's.
    close(
        field.height_at(103.0, -60.0).unwrap(),
        -60.0 * TAN_20,
        "the round end",
    );
    // Far enough beyond it and aside, the slope is its own again.
    let col = ((106.0f64 + 128.0) / 1.0).round() as usize;
    let row = ((-58.0f64 + 128.0) / 1.0).round() as usize;
    assert_eq!(
        field.sample(col, row),
        world
            .terrain
            .as_ref()
            .unwrap()
            .build()
            .unwrap()
            .sample(col, row),
        "beyond the end"
    );
}

#[test]
fn every_rebuild_is_the_bits_of_a_whole_build_and_touches_what_changed() {
    // 1024 m at 2 m: 16 tiles of 256 m, so a local change rebuilds a few.
    let (mut world, level, climb) = roads(1024.0, 2.0);
    let mut before_ground = ground(&world);
    assert_eq!(before_ground.tiles_total, 16);
    type Change<'a> = (&'a str, usize, Box<dyn Fn(&mut World)>);
    let changes: Vec<Change<'_>> = vec![
        // Away from every road: the tile of the brush.
        (
            "a raise away from the roads",
            1,
            Box::new(|w| {
                w.terrain.as_mut().unwrap().edits.push(TerrainEdit::Raise {
                    center: [100.0, -400.0],
                    radius_m: 10.0,
                    strength_m: 3.0,
                    falloff: 0.5,
                });
            }),
        ),
        // Under the level road: its whole zone follows (its profile reads the ground along
        // its whole length), 8 tiles of 256 m.
        (
            "a lower under the level road",
            8,
            Box::new(|w| {
                w.terrain.as_mut().unwrap().edits.push(TerrainEdit::Lower {
                    center: [-300.0, 0.0],
                    radius_m: 8.0,
                    strength_m: 2.0,
                    falloff: 0.5,
                });
            }),
        ),
        // A new road: its zone, four tiles.
        (
            "a side road",
            4,
            Box::new(|w| {
                add_road(
                    w,
                    "side",
                    vec![[250.0, -100.0], [250.0, 100.0]],
                    RoadFlatten {
                        shoulder_m: 3.0,
                        max_cut_m: Some(2.0),
                    },
                );
            }),
        ),
        // A wider shoulder: still inside the same four tiles.
        (
            "a wider shoulder",
            4,
            Box::new(|w| {
                let id = w.find("side").unwrap();
                w.entity_mut(id).unwrap().road_mut().unwrap().flatten = Some(RoadFlatten {
                    shoulder_m: 20.0,
                    max_cut_m: None,
                });
            }),
        ),
        (
            "the level road moves",
            16,
            Box::new(move |w| {
                w.entity_mut(level).unwrap().road_mut().unwrap().points =
                    vec![[-500.0, 100.0], [-100.0, -50.0], [500.0, 30.0]];
            }),
        ),
        (
            "the level road stops flattening",
            16,
            Box::new(move |w| {
                w.entity_mut(level).unwrap().road_mut().unwrap().flatten = None;
            }),
        ),
        (
            "the side road goes",
            4,
            Box::new(|w| {
                let id = w.find("side").unwrap();
                w.remove_entity(id);
            }),
        ),
        // A paint rule: weights only, over everything; no height moves.
        (
            "a paint rule",
            0,
            Box::new(|w| {
                w.terrain.as_mut().unwrap().paint_rules.push(PaintRule {
                    layer: "grass".into(),
                    height_max_m: Some(100.0),
                    ..PaintRule::default()
                });
            }),
        ),
        (
            "the climb road's entity moves",
            16,
            Box::new(move |w| w.place_entity(climb, [300.0, 0.0, 0.0], 0.0).unwrap()),
        ),
        (
            "the terrain loses its layers",
            0,
            Box::new(|w| {
                let t = w.terrain.as_mut().unwrap();
                t.layers = Vec::new().into();
                t.paint_rules = Vec::new().into();
            }),
        ),
    ];
    let mut exact = 0;
    for (name, at_most, change) in changes {
        let before = world.clone();
        change(&mut world);
        world.validate().unwrap();
        let rebuilt = world
            .rebuild_ground(&before, &before_ground)
            .unwrap()
            .unwrap();
        let moved = changed_tiles(&before_ground.field, &rebuilt.field);
        assert!(
            moved <= at_most,
            "{name}: {moved} tiles hold a height that moved"
        );
        assert!(
            rebuilt.tiles.len() <= 16,
            "{name}: {} tiles",
            rebuilt.tiles.len()
        );
        assert_eq!(rebuilt.tiles_total, 16);
        let whole = ground(&world);
        assert_eq!(
            rebuilt.field, whole.field,
            "{name}: a rebuild is not the whole build"
        );
        assert_eq!(
            rebuilt.natural, whole.natural,
            "{name}: the terrain's own field"
        );
        exact += 1;
        before_ground = whole;
    }
    assert_eq!(exact, 10);
    // Another grid: everything again, and still the whole build's bits.
    let before = world.clone();
    world.terrain.as_mut().unwrap().cell_m = 4.0;
    world.validate().unwrap();
    let rebuilt = world
        .rebuild_ground(&before, &before_ground)
        .unwrap()
        .unwrap();
    let whole = ground(&world);
    assert_eq!(rebuilt.tiles.len(), whole.tiles_total);
    assert_eq!(
        (&*rebuilt.field, rebuilt.natural.as_deref()),
        (&*whole.field, whole.natural.as_deref())
    );
    // A world that had no terrain: everything.
    let none = World::new("none", 0);
    let rebuilt = world.rebuild_ground(&none, &whole).unwrap().unwrap();
    assert_eq!(
        (&*rebuilt.field, rebuilt.tiles.len()),
        (&*whole.field, whole.tiles_total)
    );
}

#[test]
fn without_flattening_roads_nothing_is_levelled_and_the_ground_stays() {
    let mut world = World::new("plain", 1);
    world.terrain = Some(slope(256.0, 2.0));
    let mut road = Road::new(vec![[-60.0, 0.0], [60.0, 0.0]]);
    road.tier = 3;
    let id = world
        .add_entity(EntityDraft {
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    let natural = world.terrain.as_ref().unwrap().build().unwrap();
    let before = world.clone();
    let g = ground(&world);
    assert_eq!(*g.field, natural);
    assert!(g.natural.is_none());
    assert!(!world.has_flatteners());
    assert!(world.flatteners().is_empty());
    assert!(world.same_ground(&before));
    // A change to a road that does not flatten is no change to the ground.
    world.entity_mut(id).unwrap().road_mut().unwrap().width_m = 9.0;
    assert!(world.same_ground(&before));
    let rebuilt = world.rebuild_ground(&before, &g).unwrap().unwrap();
    assert_eq!(*rebuilt.field, natural);
    assert!(rebuilt.natural.is_none());
    // One that flattens is.
    let flattening = world.clone();
    road_mut(&mut world, id).flatten = Some(LEVEL);
    assert!(world.has_flatteners());
    assert!(!world.same_ground(&before));
    assert!(!world.same_ground(&flattening));
    let with = world.clone();
    road_mut(&mut world, id).tier = 4;
    assert!(!world.same_ground(&with));
    let tiered = world.clone();
    road_mut(&mut world, id).color = [0.3, 0.3, 0.3];
    assert!(world.same_ground(&tiered));
    world.remove_entity(id);
    assert!(!world.same_ground(&tiered) && !world.has_flatteners());
    // The ground is the terrain's own again, and no second field is kept.
    let back = world
        .rebuild_ground(&tiered, &ground(&tiered))
        .unwrap()
        .unwrap();
    assert_eq!(*back.field, natural);
    assert!(back.natural.is_none());
}

#[test]
fn the_option_round_trips_and_bad_values_name_the_field() {
    let c: Component = serde_json::from_str(
        r#"{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {"shoulder_m": 4, "max_cut_m": 2}}"#,
    )
    .unwrap();
    let Component::Road(r) = &c else {
        panic!("not a road: {c:?}")
    };
    assert_eq!(
        r.flatten,
        Some(RoadFlatten {
            shoulder_m: 4.0,
            max_cut_m: Some(2.0)
        })
    );
    let text = serde_json::to_string(&c).unwrap();
    assert!(
        text.contains(r#""flatten":{"shoulder_m":4.0,"max_cut_m":2.0}"#),
        "{text}"
    );
    let plain: Component = serde_json::from_str(
        r#"{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {"shoulder_m": 4}}"#,
    )
    .unwrap();
    let text = serde_json::to_string(&plain).unwrap();
    assert!(text.contains(r#""flatten":{"shoulder_m":4.0}"#), "{text}");
    let bare: Component =
        serde_json::from_str(r#"{"type": "road", "points": [[0, 0], [10, 0]]}"#).unwrap();
    assert!(!serde_json::to_string(&bare).unwrap().contains("flatten"));
    // Bad values.
    let add = |flatten: &str| {
        let text =
            format!(r#"{{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {flatten}}}"#);
        let c: Component = serde_json::from_str(&text).unwrap();
        let mut w = World::new("check", 1);
        w.add_entity(EntityDraft {
            components: vec![c],
            ..EntityDraft::default()
        })
    };
    let e = add(r#"{"shoulder_m": -1}"#).unwrap_err();
    assert!(
        matches!(e, WorldError::Invalid { ref field, .. } if field == "road.flatten.shoulder_m"),
        "{e}"
    );
    let e = add(r#"{"shoulder_m": 4, "max_cut_m": 5000}"#).unwrap_err();
    assert!(
        matches!(e, WorldError::Invalid { ref field, .. } if field == "road.flatten.max_cut_m"),
        "{e}"
    );
    let e = add(r#"{"shoulder_m": 2000}"#).unwrap_err();
    assert!(
        e.to_string().contains("road.flatten.shoulder_m is 2000"),
        "{e}"
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {"shoulder_m": 4, "slope": 1}}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {"max_cut_m": 1}}"#
        )
        .is_err()
    );
}

#[test]
fn a_road_that_would_level_too_much_is_refused_by_the_world() {
    let mut world = World::new("wide", 1);
    world.terrain = Some(slope(1024.0, 1.0));
    // 400 segments crossing the whole terrain, each with a shoulder of 400 m.
    let points: Vec<[f64; 2]> = (0..=400)
        .map(|i| {
            if i % 2 == 0 {
                [-500.0 + i as f64, -500.0]
            } else {
                [-500.0 + i as f64, 500.0]
            }
        })
        .collect();
    let mut road = Road::new(points);
    road.flatten = Some(RoadFlatten {
        shoulder_m: 400.0,
        max_cut_m: None,
    });
    let too_much = world
        .add_entity(EntityDraft {
            components: vec![Component::Road(road.clone())],
            ..EntityDraft::default()
        })
        .unwrap();
    // The entity on its own is well formed; the world, where the terrain's grid is known,
    // refuses it (a session checks every change that way).
    let text = world.validate().unwrap_err().to_string();
    assert!(text.contains("road.flatten"), "{text}");
    let text = world
        .validate_change(&World::new("wide", 1))
        .unwrap_err()
        .to_string();
    assert!(text.contains("road.flatten"), "{text}");
    world.remove_entity(too_much);
    assert!(
        text.contains(&format!("at most {ROAD_FLATTEN_WORK_MAX} terrain samples")),
        "{text}"
    );
    // A world read from a file is checked as a whole.
    let doc = json!({
        "gamecraft": 1,
        "name": "wide",
        "terrain": serde_json::to_value(slope(1024.0, 1.0)).unwrap(),
        "entities": [
            {"id": 1, "position": [0, 0, 0], "components": [
                {"type": "road", "points": &road.points, "width_m": road.width_m,
                 "flatten": &road.flatten}
            ]}
        ]
    });
    let e = World::from_json(&doc.to_string()).unwrap_err();
    assert!(e.to_string().contains("road.flatten"), "{e}");
    // With a shoulder it can afford it is taken, and its ground is built.
    if let Some(f) = road.flatten.as_mut() {
        f.shoulder_m = 2.0;
    }
    let id = world
        .add_entity(EntityDraft {
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    assert!(world.entity(id).unwrap().road().unwrap().flatten.is_some());
    let field = &ground(&world).field;
    let h = field.height_at(0.0, 0.0).unwrap();
    assert!(h.abs() < 1e-9, "{h}");
    // A terrain with a finer grid makes the same road too much: caught with the change.
    let before = world.clone();
    world.terrain.as_mut().unwrap().cell_m = 0.5;
    assert!(world.terrain.as_ref().unwrap().validate().is_ok());
    let e = world.validate_change(&before).unwrap_err();
    assert!(e.to_string().contains("road.flatten"), "{e}");
}

#[test]
fn a_road_beyond_the_terrain_levels_nothing_and_a_world_without_terrain_has_no_ground() {
    let mut world = World::new("edge", 1);
    world.terrain = Some(slope(128.0, 2.0));
    add_road(&mut world, "afar", vec![[500.0, 0.0], [600.0, 0.0]], LEVEL);
    assert!(world.has_flatteners());
    let g = ground(&world);
    assert_eq!(*g.field, world.terrain.as_ref().unwrap().build().unwrap());
    assert!(g.natural.is_some());
    world.terrain = None;
    assert!(world.build_ground().unwrap().is_none());
    assert!(world.rebuild_ground(&world, &g).unwrap().is_none());
    // The terrain's own field of another grid is refused.
    let mut other = World::new("other", 1);
    other.terrain = Some(slope(128.0, 4.0));
    assert!(Ground::over(&other, (*g.field).clone()).is_err());
}

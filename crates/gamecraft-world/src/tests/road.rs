use crate::limits::{ROAD_TIER_STEP_M, TERRAIN_CELL_MIN_M};
use crate::{
    Component, Entity, EntityDraft, EntityId, HeightField, Road, RoadEnds, RoadSurfaces, Terrain,
    TerrainSource, World, WorldError, free_road_tier, raycast_roads, retier_roads,
};

/// A terrain of 128 m at 2 m cells: a slope of 1 in 10 along x and 1 in 20 along z with
/// rolling noise on top, so no cell is flat and no two cells are coplanar.
fn hilly() -> Terrain {
    let cols = 9u32;
    let heights: Vec<f64> = (0..cols * cols)
        .map(|i| {
            let (c, r) = (f64::from(i % cols), f64::from(i / cols));
            c * 1.6 + r * 0.8 + if (i * 7) % 3 == 0 { 1.1 } else { -0.4 }
        })
        .collect();
    Terrain::new(
        128.0,
        2.0,
        TerrainSource::Grid {
            cols,
            rows: cols,
            heights: heights.into(),
        },
    )
}

fn world_with(terrain: Terrain, roads: Vec<Road>) -> (World, HeightField, Vec<EntityId>) {
    let mut world = World::new("roads", 1);
    let field = terrain.build().unwrap();
    world.terrain = Some(terrain);
    let ids = roads
        .into_iter()
        .map(|r| {
            world
                .add_entity(EntityDraft {
                    components: vec![Component::Road(r)],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    world.validate().unwrap();
    (world, field, ids)
}

fn road_of(world: &World, id: EntityId) -> (&Entity, &Road) {
    let e = world.entity(id).unwrap();
    (e, e.road().unwrap())
}

#[test]
fn a_minimal_road_takes_its_defaults_and_round_trips() {
    let c: Component =
        serde_json::from_str(r#"{"type": "road", "points": [[0, 0], [10, 0]]}"#).unwrap();
    let Component::Road(r) = &c else {
        panic!("not a road: {c:?}")
    };
    assert_eq!(r, &Road::new(vec![[0.0, 0.0], [10.0, 0.0]]));
    assert_eq!(
        (r.width_m, r.lift_m, r.tier, r.ends),
        (6.0, 0.03, 0, RoadEnds::Round)
    );
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<Component>(&text).unwrap(), c);
    let err = serde_json::from_str::<Component>(
        r#"{"type": "road", "points": [[0, 0], [1, 0]], "wide": 3}"#,
    )
    .unwrap_err();
    assert!(err.to_string().contains("wide"), "{err}");
}

#[test]
fn bad_roads_are_refused_naming_the_field() {
    let base = Road::new(vec![[0.0, 0.0], [10.0, 0.0], [20.0, 5.0]]);
    let cases: Vec<(Road, &str)> = vec![
        (Road::new(vec![[0.0, 0.0]]), "road.points"),
        (
            Road::new(vec![[0.0, 0.0], [f64::NAN, 1.0]]),
            "road.points[1][0]",
        ),
        (Road::new(vec![[0.0, 0.0], [0.0, 0.001]]), "road.points[1]"),
        (Road::new(vec![[0.0, 0.0], [2e6, 0.0]]), "road.points[1][0]"),
        (
            Road {
                width_m: 0.0,
                ..base.clone()
            },
            "road.width_m",
        ),
        (
            Road {
                widths_m: vec![4.0, 5.0],
                ..base.clone()
            },
            "road.widths_m",
        ),
        (
            Road {
                widths_m: vec![4.0, 500.0, 4.0],
                ..base.clone()
            },
            "road.widths_m[1]",
        ),
        (
            Road {
                lift_m: 0.0,
                ..base.clone()
            },
            "road.lift_m",
        ),
        (
            Road {
                tier: 8,
                ..base.clone()
            },
            "road.tier",
        ),
        (
            Road {
                color: [0.1, 2.0, 0.1],
                ..base.clone()
            },
            "road.color[1]",
        ),
    ];
    for (road, field) in cases {
        let mut world = World::new("bad", 1);
        let err = world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        match &err {
            WorldError::Invalid { field: f, .. } => assert_eq!(f, field, "{err}"),
            other => panic!("{other}"),
        }
    }
}

#[test]
fn the_surface_follows_a_hilly_terrain_exactly() {
    let road = Road {
        widths_m: vec![5.0, 7.0, 6.0, 4.0],
        ..Road::new(vec![
            [-50.0, -40.0],
            [-10.0, -35.0],
            [20.0, 10.0],
            [45.0, 50.0],
        ])
    };
    let (world, field, ids) = world_with(hilly(), vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let mesh = r.mesh(e, &field).unwrap();
    assert!(mesh.stats.triangles > 200, "{:?}", mesh.stats);
    assert_eq!(mesh.indices.len() as u64, mesh.stats.triangles * 3);
    let offset = r.surface_offset_m();
    let above = |p: [f64; 3]| p[1] - field.height_at(p[0], p[2]).unwrap();
    for p in &mesh.positions {
        assert!((above(*p) - offset).abs() < 1e-9, "{p:?}: {}", above(*p));
    }
    // Between the vertices too: every triangle's centroid and edge midpoints lie on the
    // ground plus the offset, because no triangle spans two terrain triangles.
    for [a, b, c] in mesh.triangles() {
        let mid = |p: [f64; 3], q: [f64; 3]| {
            [
                (p[0] + q[0]) / 2.0,
                (p[1] + q[1]) / 2.0,
                (p[2] + q[2]) / 2.0,
            ]
        };
        let centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        for p in [centroid, mid(a, b), mid(b, c), mid(c, a)] {
            assert!((above(p) - offset).abs() < 1e-9, "{p:?}: {}", above(p));
        }
        // Counter-clockwise seen from above: the face normal points up.
        let (e1, e2) = ([b[0] - a[0], b[2] - a[2]], [c[0] - a[0], c[2] - a[2]]);
        assert!(e1[1] * e2[0] - e1[0] * e2[1] >= 0.0);
    }
    for n in &mesh.normals {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-12 && n[1] > 0.5, "{n:?}");
    }
}

#[test]
fn the_surface_covers_the_road_and_nothing_else() {
    let road = Road::new(vec![[-40.0, 0.0], [0.0, 0.0], [30.0, 30.0]]);
    let (world, field, ids) = world_with(hilly(), vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let mesh = r.mesh(e, &field).unwrap();
    let area: f64 = mesh
        .triangles()
        .map(|[a, b, c]| {
            ((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])).abs() / 2.0
        })
        .sum();
    // The union: 40 m and 42.43 m long, 6 m wide, a 45-degree join sector and two half discs
    // (polygons of 8 edges per half turn) over each other at the bend's inner side.
    let length = 40.0 + 30.0 * 2f64.sqrt();
    let exact = length * 6.0;
    assert!(
        area > exact && area < exact + 40.0,
        "{area} against {exact}"
    );
    // On the road and beside it.
    assert!(r.contains(e, -20.0, 2.9) && r.contains(e, 15.0, 15.0));
    assert!(!r.contains(e, -20.0, 3.1) && !r.contains(e, 0.0, 10.0));
    // The round end reaches 3 m beyond the first point; the outer side of the bend is closed.
    assert!(r.contains(e, -42.9, 0.0) && !r.contains(e, -43.1, 0.0));
    assert!(r.contains(e, 1.0, -2.6));
    let flat = Road {
        ends: RoadEnds::Flat,
        ..r.clone()
    };
    assert!(!flat.contains(e, -40.5, 0.0) && flat.contains(e, -39.5, 0.0));
}

#[test]
fn the_same_road_gives_the_same_mesh_bytes() {
    let build = || {
        let road = Road::new(vec![[-30.0, 12.0], [5.0, -7.5], [33.3, 20.1]]);
        let (world, field, ids) = world_with(hilly(), vec![road]);
        let (e, r) = road_of(&world, ids[0]);
        r.mesh(e, &field).unwrap()
    };
    let (a, b) = (build(), build());
    let bits = |m: &crate::RoadMesh| -> Vec<u64> {
        m.positions
            .iter()
            .chain(&m.normals)
            .flatten()
            .map(|v| v.to_bits())
            .collect()
    };
    assert_eq!(bits(&a), bits(&b));
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.stats, b.stats);
}

/// A piece of a road is over a terrain cell only when it has area there: beside it, or only
/// touching its border or a corner, it is not; a sliver over the border is (the drape clips
/// it and keeps what has area, as it always did).
#[test]
fn a_piece_is_over_a_cell_only_with_area_over_it() {
    let square = |lo: f64, hi: f64| vec![[lo, lo], [hi, lo], [hi, hi], [lo, hi]];
    let over_cell = |ring: &[[f64; 2]]| crate::road::over_cell(ring);
    assert!(over_cell(&square(0.2, 0.8)), "inside");
    assert!(over_cell(&square(-0.5, 0.5)), "over a side");
    assert!(over_cell(&square(-2.0, 2.0)), "around the cell");
    assert!(
        over_cell(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]),
        "a triangle in a corner"
    );
    assert!(over_cell(&square(-1.5, 1e-9)), "a sliver over a side");
    assert!(!over_cell(&square(1.0, 1.5)), "touching along a side");
    assert!(
        !over_cell(&square(-1.5, -1.0)),
        "touching along the other side"
    );
    assert!(!over_cell(&square(1.0, 1.0)), "touching in a corner");
    assert!(
        !over_cell(
            &square(0.2, 0.8)
                .iter()
                .map(|p| [p[0], 1.0])
                .collect::<Vec<_>>()
        ),
        "a line on a side"
    );
    assert!(!over_cell(&[]), "nothing");
    assert!(!over_cell(&[[0.5, 0.5]]), "a point inside: no area");
    assert!(
        !over_cell(&[[0.2, 0.2], [0.8, 0.8]]),
        "a line inside: no area"
    );
}

/// A road whose edges lie exactly on the borders of the terrain's cells gets polygons over
/// the cells between them only: the cells it merely touches are left without one, and every
/// polygon kept has area. The drape skips those cells before sampling or clipping them; the
/// polygons are those of the same road clipped everywhere.
#[test]
fn a_road_on_the_borders_of_cells_draws_the_cells_it_touches_in_nothing() {
    // Flat, 2 m cells: a 4 m road from x = 2 to x = 6 lies on the cells' borders exactly.
    let terrain = Terrain::new(64.0, 2.0, TerrainSource::Flat { height_m: 5.0 });
    let road = Road {
        width_m: 4.0,
        ..Road::new(vec![[4.0, -20.0], [4.0, 20.0]])
    };
    let (world, field, ids) = world_with(terrain, vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let mut area = 0.0;
    let mut polygons = 0;
    r.drape(e, &field, &mut |p| {
        polygons += 1;
        // Twice the area of the fan, in the plane of the ground.
        let twice: f64 = p
            .positions
            .windows(2)
            .skip(1)
            .map(|w| {
                let ([ax, _, az], [bx, _, bz], [cx, _, cz]) = (p.positions[0], w[0], w[1]);
                (bz - az) * (cx - ax) - (bx - ax) * (cz - az)
            })
            .sum();
        assert!(
            twice.abs() > 1e-9,
            "a polygon without area: {:?}",
            p.positions
        );
        area += twice.abs() / 2.0;
        for at in p.positions {
            assert!(at[0] >= 2.0 && at[0] <= 6.0, "{at:?}: outside the road");
        }
    })
    .unwrap();
    // 40 m of road 4 m wide, and at each end a half disc of radius 2 m as a polygon of
    // steps of at most 22.5 degrees: the area of the discs or a little less.
    let discs = std::f64::consts::PI * 4.0;
    let polygon_ends = 16.0 * 0.382_683_432_365_089_8;
    assert!(polygons > 20, "{polygons} polygons");
    assert!(
        area > 160.0 + polygon_ends - 1e-6 && area < 160.0 + discs + 1e-6,
        "{area}: 160 m of road and two ends from {} to {discs}",
        160.0 + polygon_ends
    );
}

#[test]
fn crossing_roads_get_different_tiers_and_are_never_coplanar() {
    let a = Road::new(vec![[-50.0, 0.0], [50.0, 3.0]]);
    let b = Road::new(vec![[0.0, -50.0], [4.0, 50.0]]);
    let (mut world, field, ids) = world_with(hilly(), vec![a, b.clone()]);
    // As road.add does: the new road takes the lowest tier its neighbours leave free.
    let (eb, rb) = road_of(&world, ids[1]);
    let tier = free_road_tier(&world, eb, rb);
    assert_eq!(tier, 1);
    world.entity_mut(ids[1]).unwrap().road_mut().unwrap().tier = tier;
    let (ea, ra) = road_of(&world, ids[0]);
    let (eb, rb) = road_of(&world, ids[1]);
    let (ma, mb) = (ra.mesh(ea, &field).unwrap(), rb.mesh(eb, &field).unwrap());
    let mut shared = 0;
    for (mine, te, tr) in [(&mb, ea, ra), (&ma, eb, rb)] {
        for p in &mine.positions {
            if tr.contains(te, p[0], p[2]) {
                shared += 1;
                let other = field.height_at(p[0], p[2]).unwrap() + tr.surface_offset_m();
                let gap = (p[1] - other).abs();
                assert!(gap > ROAD_TIER_STEP_M - 1e-9, "{p:?}: {gap}");
            }
        }
    }
    assert!(shared > 20, "{shared} vertices in the crossing");
    // A ray down at the crossing hits the upper road, beside it the lower one.
    let roads = [(ea, ra), (eb, rb)];
    let down = [0.0, -1.0, 0.0];
    let (t, id) = raycast_roads(&field, &roads, [2.0, 50.0, 1.0], down, 100.0).unwrap();
    assert_eq!(id, ids[1]);
    let ground = field.height_at(2.0, 1.0).unwrap();
    assert!((50.0 - t - ground - rb.surface_offset_m()).abs() < 1e-9);
    let (t, id) = raycast_roads(&field, &roads, [-30.0, 50.0, 0.5], down, 100.0).unwrap();
    assert_eq!(id, ids[0]);
    let ground = field.height_at(-30.0, 0.5).unwrap();
    assert!((50.0 - t - ground - ra.surface_offset_m()).abs() < 1e-9);
    assert_eq!(
        raycast_roads(&field, &roads, [-30.0, 50.0, 20.0], down, 100.0),
        None
    );
}

#[test]
fn a_slanted_ray_meets_the_road_where_the_mesh_is() {
    let road = Road::new(vec![[-50.0, 0.0], [50.0, 0.0]]);
    let (world, field, ids) = world_with(hilly(), vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    // Down onto the road at a slant: about y 16 over its near edge, 4 over its far one.
    let origin = [-20.0, 30.0, -10.0];
    let dir = [0.3, -1.0, 0.5];
    let (t, id) = raycast_roads(&field, &[(e, r)], origin, dir, 500.0).unwrap();
    assert_eq!(id, ids[0]);
    let len = (0.09f64 + 1.0 + 0.25).sqrt();
    let p = [
        origin[0] + dir[0] / len * t,
        origin[1] + dir[1] / len * t,
        origin[2] + dir[2] / len * t,
    ];
    assert!(r.contains(e, p[0], p[2]));
    let above = p[1] - field.height_at(p[0], p[2]).unwrap();
    assert!((above - r.surface_offset_m()).abs() < 1e-9, "{above}");
    // Before the terrain: the ground hit lies farther along.
    let ground = field.raycast(origin, dir, 500.0).unwrap();
    assert!(t < ground);
    // Hostile rays miss without a panic.
    for (o, d, m) in [
        ([f64::NAN, 0.0, 0.0], dir, 10.0),
        (origin, [0.0, 0.0, 0.0], 10.0),
        (origin, dir, f64::INFINITY),
        (origin, [f64::MAX, -f64::MAX, 1.0], 1e300),
    ] {
        let _ = raycast_roads(&field, &[(e, r)], o, d, m);
    }
}

#[test]
fn retiering_gives_crossing_roads_different_tiers_with_few_tiers() {
    // A main road crossed by five side streets that do not meet each other.
    let mut roads = vec![Road::new(vec![[-60.0, 0.0], [60.0, 0.0]])];
    for k in 0..5 {
        let x = -50.0 + 25.0 * f64::from(k);
        roads.push(Road::new(vec![[x, -30.0], [x + 2.0, 30.0]]));
    }
    // And one that crosses the main road and the first side street.
    roads.push(Road::new(vec![[-60.0, -20.0], [-30.0, 20.0]]));
    let (mut world, _, ids) = world_with(hilly(), roads);
    let report = retier_roads(&mut world);
    assert_eq!(report.roads, 7);
    let tier = |i: usize| world.entity(ids[i]).unwrap().road().unwrap().tier;
    assert_eq!(tier(0), 0);
    for i in 1..6 {
        assert_eq!(tier(i), 1, "side street {i}");
    }
    assert_eq!(tier(6), 2);
    assert_eq!(report.highest, 2);
    assert_eq!(report.overlaps, 7);
    assert_eq!(report.changed, 6);
    // Again: nothing changes.
    assert_eq!(retier_roads(&mut world).changed, 0);
}

#[test]
fn a_road_too_big_for_the_terrain_s_cells_is_an_error() {
    let terrain = Terrain::new(
        2048.0,
        TERRAIN_CELL_MIN_M * 4.0,
        TerrainSource::Flat { height_m: 0.0 },
    );
    let road = Road {
        width_m: 200.0,
        ..Road::new(vec![
            [-1000.0, -1000.0],
            [1000.0, 1000.0],
            [-1000.0, 1000.0],
        ])
    };
    let (world, field, ids) = world_with(terrain, vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let mut emitted = 0;
    let err = r.drape(e, &field, &mut |_| emitted += 1).unwrap_err();
    assert!(
        err.to_string().contains("split it into shorter roads"),
        "{err}"
    );
    assert_eq!(emitted, 0, "nothing is emitted before the check");
}

#[test]
fn beyond_the_terrain_nothing_is_drawn_and_hostile_roads_do_not_panic() {
    let road = Road::new(vec![[100.0, 100.0], [200.0, 120.0]]);
    let (world, field, ids) = world_with(hilly(), vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let mesh = r.mesh(e, &field).unwrap();
    assert!(mesh.positions.is_empty());
    // Numbers no valid document holds.
    let mut e = e.clone();
    for (points, scale, yaw) in [
        (vec![[f64::NAN, 0.0], [1.0, 1.0]], 1.0, 0.0),
        (vec![[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]], 1.0, 0.0),
        (vec![[1e300, -1e300], [-1e300, 1e300]], 1e300, f64::INFINITY),
        (vec![], 1.0, 0.0),
    ] {
        e.scale = crate::Scale::uniform(scale);
        e.rotation_y_deg = yaw;
        let bad = Road::new(points);
        let _ = bad.mesh(&e, &field);
        let _ = bad.contains(&e, 0.0, 0.0);
        let _ = bad.bounds(&e);
        let _ = bad.overlaps(&e, r, &e);
        let _ = raycast_roads(
            &field,
            &[(&e, &bad)],
            [0.0, 10.0, 0.0],
            [0.0, -1.0, 0.0],
            20.0,
        );
    }
}

#[test]
fn the_entity_places_turns_and_scales_the_road() {
    let road = Road::new(vec![[0.0, 0.0], [10.0, 0.0]]);
    let mut world = World::new("placed", 1);
    let id = world
        .add_entity(EntityDraft {
            position: [5.0, 0.0, 5.0],
            rotation_y_deg: 90.0,
            scale: crate::Scale::uniform(2.0),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    let (e, r) = road_of(&world, id);
    // Turned 90 degrees counter-clockwise seen from above, +x goes to -z.
    let line = r.centre_line(e);
    assert!(
        (line[1][0] - 5.0).abs() < 1e-9 && (line[1][1] - -15.0).abs() < 1e-9,
        "{line:?}"
    );
    assert!((r.length_m(e) - 20.0).abs() < 1e-9);
    assert!(r.contains(e, 5.0 + 5.9, -10.0) && !r.contains(e, 5.0 + 6.1, -10.0));
}

#[test]
fn the_boxes_of_the_segments_hold_the_road_and_its_round_pieces() {
    // A road with a width per point, a sharp bend and round ends, turned and scaled by its
    // entity: one box per segment, each the segment's ends widened by the larger half width.
    let road = Road {
        widths_m: vec![2.0, 6.0, 4.0, 10.0],
        ..Road::new(vec![[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [10.0, 30.0]])
    };
    let mut world = World::new("boxes", 1);
    let id = world
        .add_entity(EntityDraft {
            position: [100.0, 0.0, -50.0],
            rotation_y_deg: 30.0,
            scale: crate::Scale::per_axis(2.0, 1.0, 3.0),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    let (e, r) = road_of(&world, id);
    let boxes = r.segment_boxes(e);
    assert_eq!(boxes.len(), 3);
    let line = r.centre_line(e);
    let middle = e.scale.middle();
    for (i, (lo, hi)) in boxes.iter().enumerate() {
        let (a, b) = (line[i], line[i + 1]);
        let half = r.width_at(i).max(r.width_at(i + 1)) * middle / 2.0;
        for axis in 0..2 {
            assert!(
                (lo[axis] - (a[axis].min(b[axis]) - half)).abs() < 1e-9
                    && (hi[axis] - (a[axis].max(b[axis]) + half)).abs() < 1e-9,
                "segment {i}, axis {axis}: {lo:?} {hi:?} around {a:?} {b:?}"
            );
        }
    }
    // Every piece of the footprint (the trapezoids, the joins at the bends, the round ends)
    // lies in the boxes: the spatial index looks for a road there.
    let inside = |p: [f64; 2]| {
        boxes.iter().any(|(lo, hi)| {
            p[0] >= lo[0] - 1e-9
                && p[0] <= hi[0] + 1e-9
                && p[1] >= lo[1] - 1e-9
                && p[1] <= hi[1] + 1e-9
        })
    };
    let pieces = r.footprint(e);
    assert!(pieces.len() >= 3 + 2 + 2, "{}", pieces.len());
    for piece in &pieces {
        assert!(!piece.is_empty());
        for p in piece {
            assert!(inside(*p), "{p:?} outside {boxes:?}");
        }
    }
    // A road of two points has one box, and the road's bounds lie in the boxes together.
    let (world, _, ids) = world_with(hilly(), vec![Road::new(vec![[10.0, 10.0], [30.0, 60.0]])]);
    let (e, r) = road_of(&world, ids[0]);
    let boxes = r.segment_boxes(e);
    assert_eq!(boxes.len(), 1);
    let (lo, hi) = r.bounds(e).unwrap();
    for p in [lo, hi, [lo[0], hi[1]], [hi[0], lo[1]]] {
        assert!(inside_in(&boxes, p), "{p:?}");
    }
}

fn inside_in(boxes: &[([f64; 2], [f64; 2])], p: [f64; 2]) -> bool {
    boxes.iter().any(|(lo, hi)| {
        p[0] >= lo[0] - 1e-9 && p[0] <= hi[0] + 1e-9 && p[1] >= lo[1] - 1e-9 && p[1] <= hi[1] + 1e-9
    })
}

#[test]
fn a_road_survives_the_cooked_cache() {
    let road = Road {
        widths_m: vec![3.0, 4.5],
        tier: 2,
        ends: RoadEnds::Flat,
        ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
    };
    let (world, _, _) = world_with(hilly(), vec![road]);
    let bytes = world.to_cooked(7).unwrap();
    let back = World::from_cooked(&bytes, 7).unwrap();
    assert_eq!(back.to_json().unwrap(), world.to_json().unwrap());
}

// ------------------------------------------------------------- material, wear and texture coordinates

use crate::{IMAGE_EXTENSIONS, RoadMaterial, RoadUv, RoadWear, is_image_path};
use gamecraft_math::{Portable, deg_to_rad};

fn asphalt() -> RoadMaterial {
    RoadMaterial {
        base: Some("roads/asphalt.png".into()),
        normal: Some("roads/asphalt_normal.jpg".into()),
        ..RoadMaterial::default()
    }
}

#[test]
fn bad_materials_and_wear_are_refused_naming_the_field() {
    let base = Road::new(vec![[0.0, 0.0], [10.0, 0.0], [20.0, 5.0]]);
    let with_material = |m: RoadMaterial| Road {
        material: Some(m),
        ..base.clone()
    };
    let with_wear = |w: RoadWear| Road {
        wear: Some(w),
        ..base.clone()
    };
    let cases: Vec<(Road, &str)> = vec![
        (
            with_material(RoadMaterial {
                base: Some("models/crate.glb".into()),
                ..RoadMaterial::default()
            }),
            "road.material.base",
        ),
        (
            with_material(RoadMaterial {
                base: Some("../roads/a.png".into()),
                ..RoadMaterial::default()
            }),
            "road.material.base",
        ),
        (
            with_material(RoadMaterial {
                base: Some("roads/my image.png".into()),
                ..RoadMaterial::default()
            }),
            "road.material.base",
        ),
        (
            with_material(RoadMaterial {
                normal: Some("roads/n.bmp".into()),
                ..asphalt()
            }),
            "road.material.normal",
        ),
        (
            with_material(RoadMaterial {
                base: Some("".into()),
                ..RoadMaterial::default()
            }),
            "road.material.base",
        ),
        // An image path of another kind of asset: not an image.
        (
            with_material(RoadMaterial {
                base: Some("textures".into()),
                ..RoadMaterial::default()
            }),
            "road.material.base",
        ),
        // No image at all.
        (with_material(RoadMaterial::default()), "road.material"),
        (
            with_material(RoadMaterial {
                repeat_m: Some([0.0, 6.0]),
                ..asphalt()
            }),
            "road.material.repeat_m[0]",
        ),
        (
            with_material(RoadMaterial {
                repeat_m: Some([4.0, 1e9]),
                ..asphalt()
            }),
            "road.material.repeat_m[1]",
        ),
        (
            with_material(RoadMaterial {
                repeat_m: Some([f64::NAN, 6.0]),
                ..asphalt()
            }),
            "road.material.repeat_m[0]",
        ),
        (
            with_material(RoadMaterial {
                tint: [1.0, 1.5, 1.0],
                ..asphalt()
            }),
            "road.material.tint[1]",
        ),
        (
            with_material(RoadMaterial {
                tint: [-0.1, 1.0, 1.0],
                ..asphalt()
            }),
            "road.material.tint[0]",
        ),
        (
            with_wear(RoadWear {
                strength: 1.2,
                scale_m: 2.0,
            }),
            "road.wear.strength",
        ),
        (
            with_wear(RoadWear {
                strength: -0.1,
                scale_m: 2.0,
            }),
            "road.wear.strength",
        ),
        (
            with_wear(RoadWear {
                strength: 0.5,
                scale_m: 0.0,
            }),
            "road.wear.scale_m",
        ),
        (
            with_wear(RoadWear {
                strength: 0.5,
                scale_m: f64::INFINITY,
            }),
            "road.wear.scale_m",
        ),
        (
            with_wear(RoadWear {
                strength: f64::NAN,
                scale_m: 2.0,
            }),
            "road.wear.strength",
        ),
    ];
    for (road, field) in cases {
        let mut world = World::new("bad", 1);
        let err = world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        match &err {
            WorldError::Invalid { field: f, .. } => assert_eq!(f, field, "{err}"),
            other => panic!("{other}"),
        }
    }
    // A material and wear that are only just in range pass.
    let (world, _, _) = world_with(
        hilly(),
        vec![Road {
            material: Some(RoadMaterial {
                base: Some("textures/0123abcd.png".into()),
                normal: Some("roads/n.jpeg".into()),
                repeat_m: Some([0.05, 1000.0]),
                tint: [0.0, 1.0, 0.5],
            }),
            wear: Some(RoadWear {
                strength: 1.0,
                scale_m: 0.05,
            }),
            ..base
        }],
    );
    assert_eq!(world.entities().count(), 1);
    // What counts as an image path.
    for good in ["a.png", "roads/asphalt.jpg", "textures/0123abcd.jpeg"] {
        assert!(is_image_path(good), "{good}");
    }
    for bad in [
        "a.gif",
        "a.png/",
        "a.png.exe",
        "/a.png",
        "a.png/..",
        "a.png/",
    ] {
        assert!(!is_image_path(bad), "{bad}");
    }
    assert_eq!(IMAGE_EXTENSIONS, ["png", "jpg", "jpeg"]);
    // Unknown fields and wrong types are refused by the file format, naming them.
    for (text, needle) in [
        (
            r#"{"type": "road", "points": [[0, 0], [1, 0]], "material": {"colour": 1}}"#,
            "colour",
        ),
        (
            r#"{"type": "road", "points": [[0, 0], [1, 0]], "material": "roads/a.png"}"#,
            "RoadMaterial",
        ),
        (
            r#"{"type": "road", "points": [[0, 0], [1, 0]], "material": {"base": 3}}"#,
            "expected a string",
        ),
        (
            r#"{"type": "road", "points": [[0, 0], [1, 0]], "wear": {"strength": "much", "scale_m": 2}}"#,
            "expected f64",
        ),
        (
            r#"{"type": "road", "points": [[0, 0], [1, 0]], "wear": {"strength": 0.5}}"#,
            "scale_m",
        ),
        (
            r#"{"type": "road", "points": [[0, 0], [1, 0]], "wear": 1}"#,
            "RoadWear",
        ),
    ] {
        let err = serde_json::from_str::<Component>(text).unwrap_err();
        assert!(err.to_string().contains(needle), "{text}: {err}");
    }
}

#[test]
fn a_road_without_material_and_wear_keeps_its_text_and_the_fields_round_trip() {
    // The text is what it was before the fields existed: nothing is written for them.
    let plain: Component = serde_json::from_str(r#"{"type": "road", "points": [[0, 0], [10, 0]], "width_m": 6, "color": [0.05, 0.05, 0.055]}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"width_m":6.0,"widths_m":[],"color":[0.05,0.05,0.055],"lift_m":0.03,"tier":0,"ends":"round"}"#
    );
    let same: Component = serde_json::from_str(
        r#"{"type": "road", "points": [[0, 0], [10, 0]], "material": null, "wear": null}"#,
    )
    .unwrap();
    assert_eq!(same, plain);
    // A material and wear: written only with what is set, read back the same.
    let textured = r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"width_m":6.0,"widths_m":[],"color":[0.05,0.05,0.055],"lift_m":0.03,"tier":0,"ends":"round","material":{"base":"roads/asphalt.png","normal":"roads/asphalt_n.jpg","repeat_m":[4.0,7.5],"tint":[0.9,0.9,0.8]},"wear":{"strength":0.4,"scale_m":2.5}}"#;
    let c: Component = serde_json::from_str(textured).unwrap();
    let Component::Road(r) = &c else {
        panic!("not a road: {c:?}")
    };
    assert_eq!(
        r.material.as_ref().map(|m| (m.repeat_m, m.tint)),
        Some((Some([4.0, 7.5]), [0.9, 0.9, 0.8]))
    );
    assert_eq!(
        r.wear.as_ref().map(|w| (w.strength, w.scale_m)),
        Some((0.4, 2.5))
    );
    assert_eq!(serde_json::to_string(&c).unwrap(), textured);
    // A tint of white is not written.
    let c: Component = serde_json::from_str(
        r#"{"type":"road","points":[[0,0],[10,0]],"material":{"base":"roads/a.png","tint":[1,1,1]}}"#,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&c).unwrap(),
        r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"width_m":6.0,"widths_m":[],"color":[0.05,0.05,0.055],"lift_m":0.03,"tier":0,"ends":"round","material":{"base":"roads/a.png"}}"#
    );
    // Other documents built from such a road keep their text: a world with the road writes
    // the same bytes as before for a road without the fields.
    let (world, _, _) = world_with(hilly(), vec![r.clone()]);
    let text = world.to_json().unwrap();
    assert!(
        text.contains("\"material\"")
            && text.contains("\"roads/asphalt.png\"")
            && text.contains("\"wear\""),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.to_json().unwrap(), text);
}

#[test]
fn the_cooked_cache_keeps_a_material_and_wear() {
    let road = Road {
        material: Some(RoadMaterial {
            repeat_m: Some([3.0, 4.0]),
            tint: [0.5, 0.6, 0.7],
            ..asphalt()
        }),
        wear: Some(RoadWear {
            strength: 0.7,
            scale_m: 1.25,
        }),
        ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
    };
    let (world, _, _) = world_with(hilly(), vec![road]);
    let bytes = world.to_cooked(7).unwrap();
    let back = World::from_cooked(&bytes, 7).unwrap();
    assert_eq!(back.to_json().unwrap(), world.to_json().unwrap());
}

/// Flat ground, 200 m at 1 m cells, centred on the origin.
fn flat() -> Terrain {
    Terrain::new(200.0, 1.0, TerrainSource::Flat { height_m: 0.0 })
}

/// The texture coordinates at ground point `p`: those of the triangle of `mesh` holding it,
/// interpolated (a point on a shared edge gives the same from either side).
fn uv_at(mesh: &crate::RoadMesh, p: [f64; 2]) -> Option<[f64; 2]> {
    let at = |i: u32| -> Option<([f64; 2], [f64; 2])> {
        let k = i as usize;
        let pos = mesh.positions.get(k)?;
        let uv = mesh.uvs.get(k)?;
        Some(([pos[0], pos[2]], *uv))
    };
    for t in mesh.indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) = (at(t[0]), at(t[1]), at(t[2])) else {
            continue;
        };
        let (pa, pb, pc) = (a.0, b.0, c.0);
        let d = (pb[1] - pc[1]) * (pa[0] - pc[0]) + (pc[0] - pb[0]) * (pa[1] - pc[1]);
        if d == 0.0 {
            continue;
        }
        let w0 = ((pb[1] - pc[1]) * (p[0] - pc[0]) + (pc[0] - pb[0]) * (p[1] - pc[1])) / d;
        let w1 = ((pc[1] - pa[1]) * (p[0] - pc[0]) + (pa[0] - pc[0]) * (p[1] - pc[1])) / d;
        let w2 = 1.0 - w0 - w1;
        if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
            let mix = |k: usize| w0 * a.1[k] + w1 * b.1[k] + w2 * c.1[k];
            return Some([mix(0), mix(1)]);
        }
    }
    None
}

fn mesh_of(road: &Road, ends: RoadEnds) -> (Entity, crate::RoadMesh, HeightField) {
    let terrain = flat();
    let field = terrain.build().unwrap();
    let (world, _, ids) = world_with(
        terrain,
        vec![Road {
            ends,
            ..road.clone()
        }],
    );
    let e = world.entity(ids[0]).unwrap().clone();
    let mesh = e.road().unwrap().mesh(&e, &field).unwrap();
    (e, mesh, field)
}

#[test]
fn texture_coordinates_run_along_in_metres_and_across_from_zero_to_one() {
    // A straight road 30 m long and 6 m wide, running east: u is the distance along, v 0 at
    // the north edge and 1 at the south edge.
    let (e, mesh, _) = mesh_of(&Road::new(vec![[0.0, 10.0], [30.0, 10.0]]), RoadEnds::Flat);
    assert_eq!(mesh.uvs.len(), mesh.positions.len());
    for (p, uv) in mesh.positions.iter().zip(&mesh.uvs) {
        let (u, v) = (uv[0], uv[1]);
        assert!((u - (p[0])).abs() < 1e-9, "{p:?}: u {u}");
        assert!(
            (v - (0.5 + (p[2] - 10.0) / 6.0)).abs() < 1e-9,
            "{p:?}: v {v}"
        );
        assert!((0.0..=1.0).contains(&v), "{p:?}: v {v}");
    }
    assert!((uv_at(&mesh, [12.3, 10.0]).unwrap()[0] - 12.3).abs() < 1e-9);
    assert!((uv_at(&mesh, [12.3, 8.0]).unwrap()[1] - (0.5 - 2.0 / 6.0)).abs() < 1e-9);
    let _ = e;
    // A road that widens from 4 m to 8 m: v still runs 0 to 1 at every cross-section.
    let mut wide = Road::new(vec![[0.0, 0.0], [20.0, 0.0]]);
    wide.widths_m = vec![4.0, 8.0];
    let (_, mesh, _) = mesh_of(&wide, RoadEnds::Flat);
    for t in [0.1, 0.5, 0.9] {
        let (x, w) = (20.0 * t, 4.0 + 4.0 * t);
        for (side, want) in [(-1.0, 0.0), (1.0, 1.0)] {
            let uv = uv_at(&mesh, [x, side * (w / 2.0 - 0.01)]).unwrap();
            assert!(
                (uv[0] - x).abs() < 1e-9 && (uv[1] - want).abs() < 0.01,
                "{uv:?} at t {t}"
            );
        }
        let uv = uv_at(&mesh, [x, 0.0]).unwrap();
        assert!((uv[1] - 0.5).abs() < 1e-3, "{uv:?} at t {t}");
    }
}

#[test]
fn texture_coordinates_are_continuous_over_a_bend_and_the_round_ends() {
    // A road turning 45 degrees toward +z at (40, 0), 6 m wide, round ends: the outer side of
    // the bend is -z. The centre line is [[0, 0], [40, 0], [70, 30]]: 40 m, then 42.43 m.
    let bend = 2f64.sqrt();
    let road = Road::new(vec![[0.0, 0.0], [40.0, 0.0], [70.0, 30.0]]);
    let (_, mesh, _) = mesh_of(&road, RoadEnds::Round);
    let len1 = 30.0 * bend;
    let u1 = [1.0 / bend, 1.0 / bend];
    let n1 = [-u1[1], u1[0]];
    let check = |p: [f64; 2], u: f64, v: f64, tol: f64, what: &str| {
        let uv = uv_at(&mesh, p).unwrap_or_else(|| panic!("{what}: {p:?} is not on the road"));
        assert!(
            (uv[0] - u).abs() <= tol,
            "{what} {:?}: u {} not {u}",
            p,
            uv[0]
        );
        assert!(
            (uv[1] - v).abs() <= 1e-6,
            "{what} {:?}: v {} not {v}",
            p,
            uv[1]
        );
    };
    // Along the centre line: u is the distance walked, v one half.
    let length = 40.0 + len1;
    for i in 0..=2000 {
        let s = i as f64 * 0.05;
        if s <= 40.0 {
            check([s, 0.0], s, 0.5, 1e-6, "centre, first leg");
        } else {
            // Past the end the centre line runs into the round end, where u is the length.
            let d = (s - 40.0).min(len1);
            check(
                [40.0 + d * u1[0], d * u1[1]],
                if s - 40.0 > len1 { length } else { s },
                0.5,
                1e-6,
                "centre, second leg",
            );
        }
    }
    // The outer side (-z), 2.4 m from the centre line: v is 0.1 everywhere; u runs to 40,
    // holds through the round join (the foot of the perpendicular stays the bend's node) and
    // runs on: no step anywhere.
    let half = 3.0;
    let r = 0.8 * half;
    let mut outer: Vec<[f64; 2]> = (0..=800).map(|i| [i as f64 * 0.05, -r]).collect();
    let mut phi = -90.0f64;
    while phi < -45.0 {
        let (a, b) = (deg_to_rad(phi).pcos(), deg_to_rad(phi).psin());
        outer.push([40.0 + r * a, r * b]);
        phi += 0.25;
    }
    for i in 1..=840 {
        let d = i as f64 * 0.05;
        outer.push([40.0 + d * u1[0] - r * n1[0], d * u1[1] - r * n1[1]]);
    }
    let mut last = 0.0;
    for (i, &p) in outer.iter().enumerate() {
        let uv =
            uv_at(&mesh, p).unwrap_or_else(|| panic!("outer path {i}: {p:?} is not on the road"));
        // Inside the round join v is the distance to the node, which is not flat: a
        // triangle of the mesh interpolates it between its corners (a chord of the arc).
        let in_join = p[0] > 40.0 && (p[0] - 40.0) * u1[0] + p[1] * u1[1] < 0.0;
        let tol = if in_join { 0.012 } else { 1e-6 };
        assert!((uv[1] - 0.1).abs() <= tol, "outer {:?}: v {}", p, uv[1]);
        assert!(
            uv[0] >= last - 1e-6 && uv[0] - last <= 0.051,
            "outer {:?}: u {} after {last}",
            p,
            uv[0]
        );
        last = uv[0];
    }
    // The inner side (+z), 2.4 m from the centre line: v is 0.9 everywhere. Both legs'
    // trapezoids overlap in the corner, so there u may lie anywhere between the two legs'
    // positions (at most 2.4 tan(22.5 deg) = 1 m apart); away from the corner it is exact.
    let mut inner: Vec<[f64; 2]> = (0..=800).map(|i| [i as f64 * 0.05, r]).collect();
    for i in 1..=840 {
        let d = i as f64 * 0.05;
        inner.push([40.0 + d * u1[0] + r * n1[0], d * u1[1] + r * n1[1]]);
    }
    for &p in &inner {
        let uv = uv_at(&mesh, p).unwrap_or_else(|| panic!("inner path: {p:?} is not on the road"));
        // Both legs' trapezoids cover the corner on the inside of the bend, and the first
        // leg's polygons come first in the mesh: there its coordinates are the ones found
        // (the second leg's would lie up to 2.4 m further along and 0.4 across: the one step
        // the footprint has, on the inside of a bend only).
        let in_first = p[0] <= 40.0 && p[1] <= 3.0;
        let d = (p[0] - 40.0) * u1[0] + p[1] * u1[1];
        let (u, v) = if in_first {
            (p[0], 0.5 + p[1] / 6.0)
        } else {
            (40.0 + d, 0.9)
        };
        assert!(
            (uv[0] - u).abs() <= 1e-6,
            "inner {:?}: u {} not {u}",
            p,
            uv[0]
        );
        assert!(
            (uv[1] - v).abs() <= 1e-6,
            "inner {:?}: v {} not {v}",
            p,
            uv[1]
        );
        // Away from the corner the path is 2.4 m from the centre line on either leg: v 0.9.
        if !in_first || p[1] < 1.0 {
            assert!((uv[1] - 0.9).abs() < 1e-6, "inner {:?}: v {}", p, uv[1]);
        }
    }
    // The round ends: the half discs carry the texture of the road's end cross-section: u is
    // 0 (the start) or the road's length (the end), v by the lateral offset.
    check([-2.0, 0.0], 0.0, 0.5, 1e-9, "start cap");
    check([-1.0, 2.0], 0.0, 0.5 + 2.0 / 6.0, 1e-9, "start cap");
    let end = [70.0, 30.0];
    check(
        [end[0] + 2.0 * u1[0], end[1] + 2.0 * u1[1]],
        length,
        0.5,
        1e-9,
        "end cap",
    );
    check(
        [
            end[0] + 1.0 * u1[0] - 2.0 * n1[0],
            end[1] + u1[1] - 2.0 * n1[1],
        ],
        length,
        0.5 - 2.0 / 6.0,
        1e-9,
        "end cap",
    );
    // The same bits every time, coordinates included.
    let (_, again, _) = mesh_of(&road, RoadEnds::Round);
    let bits =
        |m: &crate::RoadMesh| -> Vec<u64> { m.uvs.iter().flatten().map(|v| v.to_bits()).collect() };
    assert_eq!(bits(&mesh), bits(&again));
}

#[test]
fn the_texture_coordinates_scale_with_the_tile() {
    let road = Road::new(vec![[0.0, 0.0], [40.0, 0.0], [70.0, 30.0]]);
    let terrain = flat();
    let field = terrain.build().unwrap();
    let (world, _, ids) = world_with(terrain, vec![road]);
    let e = world.entity(ids[0]).unwrap();
    let road = e.road().unwrap();
    // Road coordinates are metres along and 0 to 1 across.
    let plain = road.mesh(e, &field).unwrap();
    let [u, v] = uv_at(&plain, [30.0, 2.0]).unwrap();
    assert!((u - 30.0).abs() < 1e-9 && (v - (0.5 + 2.0 / 6.0)).abs() < 1e-9);
    // A tile of 4 m along and the road's own width across: u in tiles, v unchanged.
    let once = road
        .mesh_textured(e, &field, RoadUv::new(4.0, None))
        .unwrap();
    let [u, v] = uv_at(&once, [30.0, 2.0]).unwrap();
    assert!((u - 7.5).abs() < 1e-9 && (v - (0.5 + 2.0 / 6.0)).abs() < 1e-9);
    // A tile 6 m along and 2 m across: v is the lateral offset over 2 m (0 to 3 on a 6 m
    // road), the same for the ends of a width that changes.
    let tiled = road
        .mesh_textured(e, &field, RoadUv::new(6.0, Some(2.0)))
        .unwrap();
    let [u, v] = uv_at(&tiled, [30.0, 2.0]).unwrap();
    assert!((u - 5.0).abs() < 1e-9 && (v - (0.5 * 3.0 + 2.0 / 2.0)).abs() < 1e-9);
    let [u, v] = uv_at(&tiled, [30.0, -3.0 + 0.01]).unwrap();
    assert!((u - 5.0).abs() < 1e-9 && v.abs() < 0.01, "{u} {v}");
    assert!((uv_at(&tiled, [30.0, 3.0 - 0.01]).unwrap()[1] - 3.0).abs() < 0.01);
    // The tile changes the coordinates only: both tiles give the same mesh. (Against the plain
    // mesh the segments and the ends are the same; the round joins are cut into their wedges
    // for an image, so a textured mesh has more pieces: the oracle test below counts them.)
    assert_eq!(once.positions, tiled.positions);
    assert_eq!(once.normals, tiled.normals);
    assert_eq!(once.indices, tiled.indices);
    assert_eq!(tiled.stats, once.stats);
    assert_ne!(once.uvs, tiled.uvs);
    // A road with a material or wear scales by it: `repeat_m`, else 4 m along and the road's
    // own width across; without either there is nothing to scale.
    let scale = |m: Option<RoadMaterial>, w: Option<RoadWear>| -> Option<RoadUv> {
        Road {
            material: m,
            wear: w,
            ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
        }
        .uv_scale()
    };
    assert_eq!(scale(None, None), None);
    assert_eq!(
        scale(
            None,
            Some(RoadWear {
                strength: 0.2,
                scale_m: 3.0
            })
        ),
        Some(RoadUv::new(4.0, None))
    );
    assert_eq!(
        scale(Some(RoadMaterial::default()), None),
        Some(RoadUv::new(4.0, None))
    );
    assert_eq!(
        scale(
            Some(RoadMaterial {
                repeat_m: Some([2.5, 5.0]),
                ..asphalt()
            }),
            None
        ),
        Some(RoadUv::new(2.5, Some(5.0)))
    );
}

// ------------------------------------------- a textured road in its bends and ends

/// The centre line of a road with bends of 20, 60, 90 and 150 degrees: five legs of 40 m from
/// (-70, 0) at the headings 0, 20, 80, 170 and 20 degrees; the bends are the points 1 to 4.
/// The same road the renderer draws in `gamecraft-render/tests/road_bend.rs`.
fn bendy() -> Vec<[f64; 2]> {
    let mut points = vec![[-70.0, 0.0]];
    for deg in [0.0, 20.0, 80.0, 170.0, 20.0] {
        let last = points[points.len() - 1];
        let (s, c) = deg_to_rad(deg).psin_cos();
        points.push([last[0] + 40.0 * c, last[1] + 40.0 * s]);
    }
    points
}

/// The singular values of the map from ground metres to tiles over one triangle of `mesh`
/// (`tri`'s three indices), the larger first: the texture's scale along and across there, in
/// whatever directions it is largest and smallest. `None` for a triangle without area in the
/// ground plane.
fn scales(mesh: &crate::RoadMesh, tri: [u32; 3]) -> Option<(f64, f64)> {
    let p = |i: u32| -> Option<[f64; 2]> {
        mesh.positions
            .get(i as usize)
            .map(|v| [v[0], v[2]])
            .filter(|v| v.iter().all(|c| c.is_finite()))
    };
    let t = |i: u32| -> Option<[f64; 2]> {
        mesh.uvs
            .get(i as usize)
            .copied()
            .filter(|v| v.iter().all(|c| c.is_finite()))
    };
    let (p0, p1, p2) = (p(tri[0])?, p(tri[1])?, p(tri[2])?);
    let (t0, t1, t2) = (t(tri[0])?, t(tri[1])?, t(tri[2])?);
    // The map M with M (p1 - p0) = t1 - t0 and M (p2 - p0) = t2 - t0: M = T P^-1, P the
    // ground edges as columns, T the tile edges as columns.
    let (e1, e2) = (
        [p1[0] - p0[0], p1[1] - p0[1]],
        [p2[0] - p0[0], p2[1] - p0[1]],
    );
    let det = e1[0] * e2[1] - e1[1] * e2[0];
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let (f1, f2) = (
        [t1[0] - t0[0], t1[1] - t0[1]],
        [t2[0] - t0[0], t2[1] - t0[1]],
    );
    // P^-1 = (1 / det) [[e2[1], -e2[0]], [-e1[1], e1[0]]]: M = T P^-1.
    let (a, b) = (f1[0], f2[0]);
    let (c, d) = (f1[1], f2[1]);
    let m = [
        [(a * e2[1] - b * e1[1]) / det, (b * e1[0] - a * e2[0]) / det],
        [(c * e2[1] - d * e1[1]) / det, (d * e1[0] - c * e2[0]) / det],
    ];
    // The eigenvalues of M^T M: their sum is the sum of the squares of the entries, their
    // product the square of the determinant.
    let sum = m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[1][0] * m[1][0] + m[1][1] * m[1][1];
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let disc = (sum * sum - 4.0 * det * det).max(0.0).sqrt();
    let (hi, lo) = ((sum + disc) / 2.0, ((sum - disc) / 2.0).max(0.0));
    Some((hi.sqrt(), lo.sqrt()))
}

#[test]
fn the_texture_of_a_textured_road_is_within_a_factor_of_its_tile_on_every_triangle() {
    let points = bendy();
    let terrain = flat();
    let field = terrain.build().unwrap();
    let (world, _, ids) = world_with(terrain, vec![Road::new(points.clone())]);
    let (e, road) = road_of(&world, ids[0]);
    let half = road.width_m / 2.0;
    let nodes: Vec<[f64; 2]> = points[1..5].to_vec();
    let plain = road.mesh(e, &field).unwrap();
    let mut textured = None;
    // Both tiles: the road's own width across, and 4 m.
    for across in [None, Some(4.0)] {
        let uv = RoadUv::new(4.0, across);
        let mesh = road.mesh_textured(e, &field, uv).unwrap();
        let across_m = across.unwrap_or(road.width_m);
        let ideal = [1.0 / uv.along_m, 1.0 / across_m];
        let (least, most) = (ideal[0].min(ideal[1]), ideal[0].max(ideal[1]));
        let (mut checked, mut skipped) = (0usize, 0usize);
        let (mut smallest, mut largest) = (f64::INFINITY, 0.0f64);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let Some((large, small)) = scales(&mesh, *tri) else {
                continue;
            };
            // The smallest bit about a bend's node, where the map is singular by nature: a
            // third of the half width round it, where the image is twice compressed along.
            let near = tri.iter().any(|i| {
                let p = mesh.positions[*i as usize];
                nodes.iter().any(|n| {
                    let d = [p[0] - n[0], p[2] - n[1]];
                    (d[0] * d[0] + d[1] * d[1]).sqrt() < half / 3.0
                })
            });
            if near {
                skipped += 1;
                continue;
            }
            checked += 1;
            smallest = smallest.min(small / least);
            largest = largest.max(large / most);
            // Within a factor of two, to the ten percent a flat triangle's interpolation of
            // the curved map costs: at a third of the half width from the node the image is
            // exactly twice compressed along, at the rim 1.5 times stretched.
            assert!(
                small >= least / 2.2 && large <= most * 2.2,
                "tile {uv:?}, triangle {tri:?}: the texture's scales are {small} and {large} \
                 against the tile's {ideal:?}, more than a factor of two off"
            );
        }
        println!(
            "tile {uv:?}: {checked} triangles, the smallest scale {smallest:.3} times the \
             tile's, the largest {largest:.3}; {skipped} about the nodes"
        );
        assert!(checked > 500, "{checked} triangles checked");
        textured = Some(mesh.stats);
    }
    // The cost: the round joins of a textured road are cut into their wedges, so its mesh has
    // more pieces than the plain one's; the segments and the ends are the same mesh.
    let textured = textured.unwrap();
    println!(
        "the bendy road: plain {} pieces, {} polygons, {} triangles; textured {} pieces, {} \
         polygons, {} triangles",
        plain.stats.pieces,
        plain.stats.polygons,
        plain.stats.triangles,
        textured.pieces,
        textured.polygons,
        textured.triangles
    );
    assert!(textured.pieces > plain.stats.pieces);
    // Measured on this road (2026-12-26): 8438 triangles against 8236, 2.5 percent more, all
    // of it in the four joins' wedges.
    assert!(
        textured.triangles <= plain.stats.triangles * 103 / 100,
        "{} triangles against the plain mesh's {}",
        textured.triangles,
        plain.stats.triangles
    );
}

#[test]
fn texture_coordinates_run_on_through_a_bend_and_straight_over_a_round_end() {
    // The road of `texture_coordinates_are_continuous_over_a_bend_and_the_round_ends`, its
    // coordinates in metres along (a tile of 1 m along) and 0 to 1 across: a 45-degree bend
    // toward +z at (40, 0) on a road 6 m wide with round ends.
    let road = Road::new(vec![[0.0, 0.0], [40.0, 0.0], [70.0, 30.0]]);
    let terrain = flat();
    let field = terrain.build().unwrap();
    let (world, _, ids) = world_with(terrain, vec![road]);
    let (e, road) = road_of(&world, ids[0]);
    let mesh = road
        .mesh_textured(e, &field, RoadUv::new(1.0, None))
        .unwrap();
    let bend = 2f64.sqrt();
    let len1 = 30.0 * bend;
    let u1 = [1.0 / bend, 1.0 / bend];
    let n1 = [-u1[1], u1[0]];
    // Over the bend, u goes on with the angle at two thirds of the half width (2 m): 45
    // degrees of arc are 1.571 m, and the second leg starts there.
    let arc = 2.0 * deg_to_rad(45.0);
    let length = 40.0 + len1;
    let check = |p: [f64; 2], u: f64, v: f64, tol: f64, what: &str| {
        let uv = uv_at(&mesh, p).unwrap_or_else(|| panic!("{what}: {p:?} is not on the road"));
        assert!(
            (uv[0] - u).abs() <= tol,
            "{what} {:?}: u {} not {u}",
            p,
            uv[0]
        );
        assert!(
            (uv[1] - v).abs() <= 1e-6,
            "{what} {:?}: v {} not {v}",
            p,
            uv[1]
        );
    };
    // The first leg as it was: u the distance walked.
    for i in 0..=800 {
        let s = i as f64 * 0.05;
        check([s, 0.0], s, 0.5, 1e-6, "centre, first leg");
    }
    // The second leg starts at the bend's arc: u is the arc and the distance walked on.
    for i in 2..=840 {
        let d = i as f64 * 0.05;
        check(
            [40.0 + d * u1[0], d * u1[1]],
            40.0 + arc + d,
            0.5,
            1e-6,
            "centre, second leg",
        );
    }
    // The outer side (-z), 2.4 m from the centre line: v is 0.1 everywhere, and u runs on
    // through the round join with the angle, no step anywhere. (In the join a triangle of
    // the mesh interpolates between its corners: a chord of the arc, and the node's own u
    // at its wedge's middle.)
    let r = 0.8 * 3.0;
    let mut outer: Vec<([f64; 2], f64, f64)> = (0..=800)
        .map(|i| {
            let s = i as f64 * 0.05;
            ([s, -r], s, 1e-6)
        })
        .collect();
    let mut phi = -90.0f64;
    while phi < -45.0 {
        let (a, b) = (deg_to_rad(phi).pcos(), deg_to_rad(phi).psin());
        outer.push((
            [40.0 + r * a, r * b],
            40.0 + 2.0 * deg_to_rad(phi + 90.0),
            0.08,
        ));
        phi += 0.25;
    }
    for i in 1..=840 {
        let d = i as f64 * 0.05;
        outer.push((
            [40.0 + d * u1[0] - r * n1[0], d * u1[1] - r * n1[1]],
            40.0 + arc + d,
            1e-6,
        ));
    }
    let mut last = 0.0;
    for (i, (p, u, tol)) in outer.iter().enumerate() {
        let uv =
            uv_at(&mesh, *p).unwrap_or_else(|| panic!("outer path {i}: {p:?} is not on the road"));
        let in_join = p[0] > 40.0 && (p[0] - 40.0) * u1[0] + p[1] * u1[1] < 0.0;
        assert!(
            (uv[1] - 0.1).abs() <= if in_join { 0.012 } else { 1e-6 },
            "outer {:?}: v {}",
            p,
            uv[1]
        );
        assert!(
            (uv[0] - u).abs() <= *tol,
            "outer {:?}: u {} not {u}",
            p,
            uv[0]
        );
        // At most two thirds of a metre of u a metre of arc at this radius (2 / 2.4): 0.031 a
        // sample, and the step from the arc's last sample to the leg's first.
        assert!(
            uv[0] >= last - 1e-6 && uv[0] - last <= 0.08,
            "outer {:?}: u {} after {last}",
            p,
            uv[0]
        );
        last = uv[0];
    }
    // The round ends go straight on, as if the road were cut round: before the start u is
    // negative, past the end it runs on from the end's station, v by the lateral offset.
    check([-2.0, 0.0], -2.0, 0.5, 1e-9, "start cap");
    check([-1.0, 2.0], -1.0, 0.5 + 2.0 / 6.0, 1e-9, "start cap");
    let end = [70.0, 30.0];
    check(
        [end[0] + 2.0 * u1[0], end[1] + 2.0 * u1[1]],
        length + arc + 2.0,
        0.5,
        1e-9,
        "end cap",
    );
    check(
        [end[0] + u1[0] - 2.0 * n1[0], end[1] + u1[1] - 2.0 * n1[1]],
        length + arc + 1.0,
        0.5 - 2.0 / 6.0,
        1e-9,
        "end cap",
    );
    // The same bits every time, coordinates included.
    let again = road
        .mesh_textured(e, &field, RoadUv::new(1.0, None))
        .unwrap();
    let bits =
        |m: &crate::RoadMesh| -> Vec<u64> { m.uvs.iter().flatten().map(|v| v.to_bits()).collect() };
    assert_eq!(bits(&mesh), bits(&again));
}

// ------------------------------------------------------------- ruts

use crate::RoadRuts;

fn ruts(depth_m: f64, width_m: f64) -> RoadRuts {
    RoadRuts { depth_m, width_m }
}

/// The area of `mesh` seen from above (its footprint).
fn footprint_area(mesh: &crate::RoadMesh) -> f64 {
    mesh.triangles()
        .map(|[a, b, c]| {
            ((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])).abs() / 2.0
        })
        .sum()
}

#[test]
fn ruts_sink_the_wheel_tracks_and_tilt_their_walls() {
    // A straight road 80 m long and 6 m wide running east on flat ground, with ruts 8 cm deep
    // and 60 cm wide: the surface is the ground plus the offset, sunk to the depth on the
    // tracks' centres (a quarter of the width in from either edge) and rising to the tracks'
    // edges; the footprint is the unrutted road's.
    let mut road = Road::new(vec![[-40.0, 0.0], [40.0, 0.0]]);
    road.lift_m = 0.1;
    road.ruts = Some(ruts(0.08, 0.6));
    let (world, field, ids) = world_with(flat(), vec![road.clone()]);
    let (e, r) = road_of(&world, ids[0]);
    let mesh = r.mesh(e, &field).unwrap();
    let offset = r.surface_offset_m();
    let (depth, half) = (0.08, 0.3);
    // across = 0.5 + z / 6 (the place across grows to the south).
    let mut centres = 0;
    let mut walls = 0;
    let mut flat_normals = 0;
    for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
        let across = 0.5 + p[2] / 6.0;
        let sunk = r.ruts.as_ref().unwrap().depth_at(across, 6.0);
        let above = p[1] - field.height_at(p[0], p[2]).unwrap();
        assert!(
            (above - (offset - sunk)).abs() < 1e-9,
            "{p:?}: {above} against {}",
            offset - sunk
        );
        if sunk >= depth - 1e-9 {
            centres += 1;
        }
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-12, "{n:?}");
        // Inside a track (a wall of its groove, its centre line included): the normal tilts
        // along the place across with the wall's slope, away from the centre it descends to.
        if sunk > 1e-12 {
            walls += 1;
            let slope = depth / half;
            let (x, z) = (n[0] / n[1], n[2] / n[1]);
            assert!(x.abs() < 1e-9, "{n:?}");
            assert!((z.abs() - slope).abs() < 1e-9, "{n:?}: {slope}");
            // Off the centre line the wall is known: the normal leans away from the centre
            // the surface descends to (at the centre both walls meet, each with its own).
            if sunk < depth - 1e-9 {
                let low_wall = across < 0.25 || (across > 0.5 && across < 0.75);
                assert_eq!(z > 0.0, low_wall, "{n:?} {across}");
            }
        } else if *n == [0.0, 1.0, 0.0] {
            flat_normals += 1;
        }
    }
    assert!(
        centres >= 2 && walls >= 2 && flat_normals >= 2,
        "{centres} centres, {walls} walls, {flat_normals} flat"
    );
    // The ruts never rise above the unrutted surface, and the footprint is the same.
    road.ruts = None;
    let (plain_world, plain_field, plain_ids) = world_with(flat(), vec![road]);
    let (pe, pr) = road_of(&plain_world, plain_ids[0]);
    let plain = pr.mesh(pe, &plain_field).unwrap();
    let (a, b) = (footprint_area(&mesh), footprint_area(&plain));
    assert!((a - b).abs() < 1e-6 * b, "{a} against {b}");
    assert!(mesh.triangles().count() > plain.triangles().count());
    // How the ruts darken the surface: in proportion to the depth, from 10 cm on.
    assert!((ruts(0.0, 0.6).shade() - 1.0).abs() < 1e-12);
    assert!((ruts(0.05, 0.6).shade() - 0.775).abs() < 1e-12);
    assert!((ruts(0.5, 0.6).shade() - 0.55).abs() < 1e-12);
    // A track wider than half the road takes a quarter of the width each side of its centre.
    assert_eq!(ruts(0.05, 100.0).track_half_m(6.0), 1.5);
    assert_eq!(ruts(0.05, 0.6).track_half_m(6.0), 0.3);
    assert_eq!(ruts(0.05, 0.6).depth_at(0.25, 6.0), 0.05);
    assert!(ruts(0.05, 0.6).depth_at(0.25 + 0.3 / 6.0, 6.0) < 1e-12);
    assert_eq!(ruts(0.05, 0.6).depth_at(0.5, 6.0), 0.0);
    assert_eq!(ruts(0.05, 0.6).depth_at(f64::NAN, 6.0), 0.0);
}

#[test]
fn ruts_follow_a_widening_road_its_bends_and_its_round_ends_like_a_ray() {
    // Every kind of piece: a bendy road that widens (joins both ways, round ends, slices),
    // with ruts. Every vertex is sunk by what `rut_depth_at` gives there, never more than the
    // depth, never above the unrutted surface, and every normal stays unit and upward.
    let mut road = Road::new(vec![
        [-50.0, -40.0],
        [-10.0, -35.0],
        [20.0, 10.0],
        [45.0, 50.0],
    ]);
    road.widths_m = vec![5.0, 7.0, 6.0, 4.0];
    road.lift_m = 0.1;
    road.ruts = Some(ruts(0.06, 0.5));
    for ends in [RoadEnds::Round, RoadEnds::Flat] {
        road.ends = ends;
        let (world, field, ids) = world_with(hilly(), vec![road.clone()]);
        let (e, r) = road_of(&world, ids[0]);
        let mesh = r.mesh(e, &field).unwrap();
        assert!(mesh.stats.triangles > 300, "{:?}", mesh.stats);
        let offset = r.surface_offset_m();
        let (depth, mut exact, mut total) = (0.06, 0usize, 0usize);
        for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
            total += 1;
            let visible = r.rut_depth_at(e, p[0], p[2]);
            let above = p[1] - field.height_at(p[0], p[2]).unwrap();
            let sunk = offset - above;
            // Sunk by no more than the depth, never above the unrutted surface, and where the
            // pieces of the bend overlap (its inner side) by no less than the higher surface
            // a ray meets there; off the overlap by exactly that.
            // (A vertex a rounding step off its own piece's edge is asked of its neighbour:
            // a millimetre at most.)
            assert!(
                sunk >= -1e-9 && sunk <= depth + 1e-9 && sunk >= visible - 1e-3,
                "{p:?}: sunk {sunk}, visible {visible}"
            );
            if (sunk - visible).abs() < 1e-3 {
                exact += 1;
            }
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-12 && n[1] > 0.9, "{n:?}");
        }
        // The overlap of a bend is a small wedge: nearly every vertex is exact.
        assert!(exact * 20 > total * 19, "{exact} of {total}");
    }
    // The same road without ruts keeps the surface it always had.
    road.ruts = None;
    let (world, field, ids) = world_with(hilly(), vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let mesh = r.mesh(e, &field).unwrap();
    let offset = r.surface_offset_m();
    for p in &mesh.positions {
        let above = p[1] - field.height_at(p[0], p[2]).unwrap();
        assert!((above - offset).abs() < 1e-9, "{p:?}: {above}");
    }
}

#[test]
fn a_ray_meets_the_sunk_surface_of_a_rut() {
    let mut road = Road::new(vec![[-40.0, 0.0], [40.0, 0.0]]);
    road.lift_m = 0.1;
    road.ruts = Some(ruts(0.08, 0.6));
    let (world, field, ids) = world_with(flat(), vec![road]);
    let (e, r) = road_of(&world, ids[0]);
    let roads = [(e, r)];
    let offset = r.surface_offset_m();
    let down = [0.0, -1.0, 0.0];
    // Straight down onto a track's centre (a quarter of the width in from the north edge):
    // the sunk surface. Onto the middle of the road: the surface as it was.
    let (t, _) = raycast_roads(&field, &roads, [10.0, 20.0, -1.5], down, 100.0).unwrap();
    assert!((20.0 - t - (offset - 0.08)).abs() < 1e-9, "{}", 20.0 - t);
    let (t0, _) = raycast_roads(&field, &roads, [10.0, 20.0, 0.0], down, 100.0).unwrap();
    assert!((20.0 - t0 - offset).abs() < 1e-9, "{}", 20.0 - t0);
    assert!(t > t0);
    // A ray at 45 degrees, from 20 m up over a point 20 m north of the track's centre, comes
    // down onto it: the hit is on the sunk surface, within the depth of the ray's slope.
    let len = 2f64.sqrt();
    let dir = [0.0, -1.0 / len, 1.0 / len];
    let (t, _) = raycast_roads(&field, &roads, [10.0, 20.0, -1.5 - 20.0], dir, 200.0).unwrap();
    let at = [10.0, 20.0 + dir[1] * t, -1.5 - 20.0 + dir[2] * t];
    assert!((at[2] - -1.5).abs() < 0.08, "{at:?}");
    assert!(at[1] < offset && at[1] > offset - 0.08 - 1e-9, "{at:?}");
}

/// Roads laid out once answer what a ray down onto the roads answers, to the bit, on every
/// kind of piece: segments, a join on either side, round and square ends, a turn back, ruts,
/// two tiers and two roads of one tier over each other; and beside them.
#[test]
fn roads_laid_out_once_answer_what_a_ray_down_answers() {
    let mut bent = Road::new(vec![[-50.0, 0.0], [0.0, 6.0], [20.0, -20.0], [50.0, 3.0]]);
    bent.lift_m = 0.1;
    bent.ruts = Some(ruts(0.08, 0.6));
    let mut crossing = Road::new(vec![[0.0, -50.0], [4.0, 40.0], [3.0, 10.0]]);
    crossing.tier = 1;
    crossing.ends = RoadEnds::Round;
    let mut beside = Road::new(vec![[-40.0, -3.0], [10.0, 8.0]]);
    beside.lift_m = 0.1;
    let (world, field, ids) = world_with(hilly(), vec![bent, crossing, beside]);
    let roads: Vec<_> = ids.iter().map(|id| road_of(&world, *id)).collect();
    let laid = RoadSurfaces::near(&roads, [-60.0; 2], [60.0; 2]);
    let (mut on, mut off) = (0, 0);
    for i in 0..240_i32 {
        for j in 0..240_i32 {
            let (x, z) = (-60.0 + 0.5 * f64::from(i), -60.0 + 0.5 * f64::from(j));
            let top = field.height_at(x, z).unwrap() + 0.95;
            let ray = raycast_roads(&field, &roads, [x, top, z], [0.0, -1.0, 0.0], 1.9);
            assert_eq!(laid.below(&field, [x, top, z], 1.9), ray, "at {x}, {z}");
            let held = roads.iter().any(|(e, r)| r.contains(e, x, z));
            assert_eq!(laid.contains(x, z), held, "at {x}, {z}");
            if held { on += 1 } else { off += 1 }
        }
    }
    assert!(on > 3_000 && off > 3_000, "{on} on a road, {off} beside");
    // Laid out over a part of the map they answer the same there.
    let part = RoadSurfaces::near(&roads, [-3.0, -4.0], [21.0, 9.0]);
    for i in 0..=48_i32 {
        for j in 0..=26_i32 {
            let (x, z) = (-3.0 + 0.5 * f64::from(i), -4.0 + 0.5 * f64::from(j));
            let origin = [x, field.height_at(x, z).unwrap() + 0.95, z];
            assert_eq!(
                part.below(&field, origin, 1.9),
                laid.below(&field, origin, 1.9),
                "at {x}, {z}"
            );
        }
    }
    // Roads that do not meet the box are not laid out, and a hostile ray meets nothing.
    let far = RoadSurfaces::near(&roads, [200.0; 2], [300.0; 2]);
    assert!(!far.contains(0.0, 0.0));
    assert_eq!(laid.below(&field, [f64::NAN, 1.0, 0.0], 1.0), None);
    assert_eq!(laid.below(&field, [0.0, 50.0, 0.0], f64::INFINITY), None);
}

#[test]
fn bad_ruts_are_refused_naming_the_field_and_good_ones_round_trip() {
    let mut base = Road::new(vec![[0.0, 0.0], [10.0, 0.0], [20.0, 5.0]]);
    base.lift_m = 0.5;
    let with = |depth_m: f64, width_m: f64| Road {
        ruts: Some(ruts(depth_m, width_m)),
        ..base.clone()
    };
    let cases = [
        (with(0.0, 0.6), "road.ruts.depth_m"),
        (with(0.0009, 0.6), "road.ruts.depth_m"),
        (with(0.51, 0.6), "road.ruts.depth_m"),
        (with(f64::NAN, 0.6), "road.ruts.depth_m"),
        (with(0.05, 0.0), "road.ruts.width_m"),
        (with(0.05, 0.019), "road.ruts.width_m"),
        (with(0.05, 101.0), "road.ruts.width_m"),
        (with(0.05, f64::INFINITY), "road.ruts.width_m"),
    ];
    for (road, field) in cases {
        let mut world = World::new("bad", 1);
        let err = world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        match &err {
            WorldError::Invalid { field: f, .. } => assert_eq!(f, field, "{err}"),
            other => panic!("{other}"),
        }
    }
    // A rut deeper than the road's lift would sink the surface below the ground it is drawn
    // over: refused, naming the depth.
    let mut deep = base.clone();
    deep.lift_m = 0.03;
    deep.ruts = Some(ruts(0.05, 0.6));
    let mut world = World::new("bad", 1);
    let err = world
        .add_entity(EntityDraft {
            components: vec![Component::Road(deep)],
            ..EntityDraft::default()
        })
        .unwrap_err();
    assert!(
        matches!(&err, WorldError::Invalid { field, .. } if field == "road.ruts.depth_m"),
        "{err}"
    );
    // Ruts only just in range pass.
    let (world, _, _) = world_with(hilly(), vec![with(0.001, 0.02)]);
    assert_eq!(world.entities().count(), 1);
    let (world, _, _) = world_with(hilly(), vec![with(0.5, 100.0)]);
    assert_eq!(world.entities().count(), 1);
    // The text of a road without ruts is what it was; with ruts they are written and read back.
    let plain: Component =
        serde_json::from_str(r#"{"type": "road", "points": [[0, 0], [10, 0]], "ruts": null}"#)
            .unwrap();
    assert_eq!(
        plain,
        Component::Road(Road::new(vec![[0.0, 0.0], [10.0, 0.0]]))
    );
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"width_m":6.0,"widths_m":[],"color":[0.05,0.05,0.055],"lift_m":0.03,"tier":0,"ends":"round"}"#
    );
    let text =
        r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"ruts":{"depth_m":0.05,"width_m":0.6}}"#;
    let c: Component = serde_json::from_str(text).unwrap();
    let Component::Road(r) = &c else {
        panic!("not a road: {c:?}")
    };
    assert_eq!(r.ruts, Some(ruts(0.05, 0.6)));
    assert!(
        serde_json::to_string(&c)
            .unwrap()
            .contains(r#""ruts":{"depth_m":0.05,"width_m":0.6}"#)
    );
    // An unknown field is refused.
    let err = serde_json::from_str::<Component>(
        r#"{"type": "road", "points": [[0, 0], [10, 0]], "ruts": {"depth": 0.05, "width_m": 0.6}}"#,
    )
    .unwrap_err();
    assert!(err.to_string().contains("depth"), "{err}");
}

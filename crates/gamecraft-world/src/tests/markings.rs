//! Road markings: what a road's `markings` name, the kinds the world knows, and the paint
//! derived on the road ([`Road::drape_markings`]): dashes counted from the road's length, on
//! the road's surface and never off its road, cut where a road lies on top, worn, the same on
//! every run, and over a rutted road cut out of the triangles of the road's own surface, so that
//! it follows the ruts.

use crate::limits::MARKING_LIFT_M;
use crate::marking::{
    MarkingFrom, MarkingKind, MarkingPaint, MarkingPattern, MarkingWear, RoadMarking,
    default_marking_kinds,
};
use crate::{
    Component, DrapeStats, Entity, EntityDraft, EntityId, HeightField, Road, RoadEnds, RoadRuts,
    Terrain, TerrainSource, World, WorldError, road_neighbours,
};

/// A flat terrain of 300 m at 2 m cells.
fn flat() -> Terrain {
    Terrain::new(300.0, 2.0, TerrainSource::Flat { height_m: 0.0 })
}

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
    let mut world = World::new("markings", 1);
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

/// One polygon of paint, owned.
#[derive(Clone, Debug, PartialEq)]
struct Paint {
    marking: usize,
    positions: Vec<[f64; 3]>,
    uvs: Vec<[f64; 2]>,
}

/// The paint of every marking of the road `id`, as [`Road::drape_markings`] hands it, with the
/// roads that lie on top of it as the renderer finds them ([`road_neighbours`]).
fn paint(
    world: &World,
    field: &HeightField,
    id: EntityId,
) -> Result<(DrapeStats, Vec<Paint>), WorldError> {
    let e = world.entity(id).unwrap();
    let road = e.road().unwrap();
    let paints: Vec<MarkingPaint> = road
        .markings
        .iter()
        .filter_map(|m| MarkingPaint::resolve(m, |k| world.marking_kind(k).cloned()))
        .collect();
    let mine: Vec<(&Entity, &Road)> = world
        .entities()
        .filter(|o| o.id != id && o.road().is_some_and(|r| r.tier > road.tier))
        .map(|o| (o, o.road().unwrap()))
        .collect();
    let mut out = Vec::new();
    let stats = road.drape_markings(e, field, &paints, &mine, &mut |marking, p| {
        out.push(Paint {
            marking,
            positions: p.positions.to_vec(),
            uvs: p.uvs.to_vec(),
        })
    })?;
    Ok((stats, out))
}

/// The area of the paint in the ground plane, square metres (overlaps counted twice).
fn ground_area(polys: &[Paint]) -> f64 {
    polys
        .iter()
        .map(|p| {
            let Some(&[ax, _, az]) = p.positions.first() else {
                return 0.0;
            };
            p.positions
                .windows(2)
                .skip(1)
                .map(|w| match w {
                    [[bx, _, bz], [cx, _, cz]] => {
                        ((bx - ax) * (cz - az) - (cx - ax) * (bz - az)) / 2.0
                    }
                    _ => 0.0,
                })
                .sum::<f64>()
                .abs()
        })
        .sum()
}

fn spans(world: &World, id: EntityId, marking: usize) -> Vec<(f64, f64)> {
    let e = world.entity(id).unwrap();
    let road = e.road().unwrap();
    let paint =
        MarkingPaint::resolve(&road.markings[marking], |k| world.marking_kind(k).cloned()).unwrap();
    let mine: Vec<(&Entity, &Road)> = world
        .entities()
        .filter(|o| o.id != id && o.road().is_some_and(|r| r.tier > road.tier))
        .map(|o| (o, o.road().unwrap()))
        .collect();
    road.marking_spans(e, &paint, &mine)
}

fn kind(id: &str, pattern: Option<MarkingPattern>) -> MarkingKind {
    let mut k = MarkingKind::new(id);
    k.pattern = pattern;
    k
}

fn dashed(dash_m: f64, gap_m: f64) -> MarkingPattern {
    MarkingPattern { dash_m, gap_m }
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 1e-6, "{what}: {a} against {b}");
}

/// Whether the paint of `marking` covers the ground point `p`: it lies in one of its convex
/// polygons (of either winding).
fn covered(polys: &[Paint], marking: usize, p: [f64; 2]) -> bool {
    polys.iter().any(|paint| {
        if paint.marking != marking {
            return false;
        }
        let mut side = 0;
        for w in paint.positions.windows(2).skip(1) {
            let (a, b) = ([w[0][0], w[0][2]], [w[1][0], w[1][2]]);
            let c = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            if c.abs() <= 1e-9 {
                continue;
            }
            if side == 0 {
                side = if c > 0.0 { 1 } else { -1 };
            } else if (c > 0.0 && side < 0) || (c < 0.0 && side > 0) {
                return false;
            }
        }
        true
    })
}

/// The distance of `p` from the polyline `points`, metres.
fn distance_to(points: &[[f64; 2]], p: [f64; 2]) -> f64 {
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let len2 = d[0] * d[0] + d[1] * d[1];
            let t = if len2 > 0.0 {
                (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let foot = [a[0] + t * d[0], a[1] + t * d[1]];
            ((p[0] - foot[0]) * (p[0] - foot[0]) + (p[1] - foot[1]) * (p[1] - foot[1])).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Every vertex of the paint lies in the road's footprint and [`MARKING_LIFT_M`] above its
/// surface.
fn on_the_road(world: &World, field: &HeightField, id: EntityId, polys: &[Paint]) {
    let e = world.entity(id).unwrap();
    let road = e.road().unwrap();
    let above = road.surface_offset_m() + MARKING_LIFT_M;
    for p in polys {
        assert!(p.positions.len() >= 3);
        for v in &p.positions {
            assert!(v.iter().all(|c| c.is_finite()), "{v:?}");
            let (x, z) = (v[0], v[2]);
            assert!(
                road.contains(e, x, z) || road.clearance(e, x, z) < 1e-6,
                "{v:?} is off the road"
            );
            let ground = field.height_at(x, z).unwrap();
            near(v[1] - ground, above, "height above the ground");
        }
        for uv in &p.uvs {
            assert!(uv.iter().all(|c| c.is_finite()), "{uv:?}");
            assert!(
                (-1e-9..=1.0 + 1e-9).contains(&uv[0]),
                "across the line: {uv:?}"
            );
        }
        assert_eq!(p.positions.len(), p.uvs.len());
    }
}

#[test]
fn a_straight_road_s_dashed_centre_line_counts_its_dashes_from_its_length() {
    let mut road = Road::new(vec![[-50.0, 0.0], [50.0, 0.0]]);
    road.markings = vec![RoadMarking::new("centre-dashed")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    // 100 m, a dash of 3 m every 9 m: eleven whole dashes and one cut at the end.
    let s = spans(&world, ids[0], 0);
    assert_eq!(s.len(), 12, "{s:?}");
    for (k, &(a, b)) in s.iter().enumerate() {
        near(a, 9.0 * k as f64, "a dash starts every 9 m");
        near(b - a, if k == 11 { 1.0 } else { 3.0 }, "the dash's length");
    }
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    on_the_road(&world, &field, ids[0], &polys);
    assert!(stats.pieces as usize <= polys.len(), "{stats:?}");
    assert!(stats.triangles >= 12 * 3);
    // 34 m of paint, 0.12 m wide, on flat ground: the exact area.
    near(ground_area(&polys), 34.0 * 0.12, "the painted area");
    // The texture coordinates: 0 to 1 across the line, 0 to 1 along each dash.
    for p in &polys {
        assert!(
            p.uvs.iter().all(|uv| (-1e-9..=1.0 + 1e-9).contains(&uv[0])),
            "{:?}",
            p.uvs
        );
    }
    // The whole centre line, solid: one stretch, the road's length.
    let mut solid = world.entity(ids[0]).unwrap().road().unwrap().clone();
    solid.markings = vec![RoadMarking::new("centre")];
    let (world, field, ids) = world_with(flat(), vec![solid]);
    let s = spans(&world, ids[0], 0);
    assert_eq!(s, vec![(0.0, 100.0)]);
    let (_, polys) = paint(&world, &field, ids[0]).unwrap();
    on_the_road(&world, &field, ids[0], &polys);
    near(ground_area(&polys), 100.0 * 0.12, "the painted area");
}

/// The corner of a line's mitred path at a bend: where the line's offset path on the
/// segment of direction `u` (offset `lateral` along `n`) meets the one on the segment of
/// direction `u2` (along `n2`), both through `node`.
fn path_corner(node: [f64; 2], u: [f64; 2], u2: [f64; 2], lateral: f64) -> [f64; 2] {
    // Right of travel is +perp: perp(u) = (-u.z, u.x).
    let perp = |d: [f64; 2]| [-d[1], d[0]];
    let (n, n2) = (perp(u), perp(u2));
    let e1 = [node[0] + n[0] * lateral, node[1] + n[1] * lateral];
    let e2 = [node[0] + n2[0] * lateral, node[1] + n2[1] * lateral];
    let den = u[0] * u2[1] - u[1] * u2[0];
    let t = ((e2[0] - e1[0]) * u2[1] - (e2[1] - e1[1]) * u2[0]) / den;
    [e1[0] + u[0] * t, e1[1] + u[1] * t]
}

/// Every point of the line's path within 3 m before and after the bend's corner that lies on
/// the road is painted: a gap at the outer side of the bend would leave some bare.
fn no_gap_at_the_bend(
    e: &Entity,
    polys: &[Paint],
    marking: usize,
    node: [f64; 2],
    u: [f64; 2],
    u2: [f64; 2],
    lateral: f64,
) {
    let road = e.road().unwrap();
    let m = path_corner(node, u, u2, lateral);
    let (before, after) = (
        [m[0] - u[0] * 3.0, m[1] - u[1] * 3.0],
        [m[0] + u2[0] * 3.0, m[1] + u2[1] * 3.0],
    );
    let mut on_road = 0;
    for (a, b) in [(before, m), (m, after)] {
        for i in 0..300 {
            let t = i as f64 / 300.0;
            let p = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
            if !road.contains(e, p[0], p[1]) {
                continue;
            }
            on_road += 1;
            assert!(
                covered(polys, marking, p),
                "{p:?} on the road but not painted (marking {marking})"
            );
        }
    }
    assert!(on_road > 250, "{on_road} points of the path on the road");
}

#[test]
fn dashes_follow_the_bend_and_no_line_leaves_a_gap_at_the_outer_side() {
    // An S: east, south, east. 90 m of centre line. Right of travel is +perp: south on the
    // way east, west on the way south.
    let points = vec![[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [60.0, 30.0]];
    let mut road = Road::new(points.clone());
    road.width_m = 6.0;
    road.ends = RoadEnds::Flat;
    road.markings = vec![
        RoadMarking::new("centre"),
        RoadMarking::new("edge-right"),
        RoadMarking::new("edge-left"),
    ];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    on_the_road(&world, &field, ids[0], &polys);
    assert!(stats.clips > 0 && stats.triangles > 0, "{stats:?}");
    // The road ends flat at its first and last point: no paint beyond them.
    for p in &polys {
        for v in &p.positions {
            assert!(v[0] >= -1e-9 && v[0] <= 60.0 + 1e-9, "{v:?}");
        }
    }
    // Straight runs are exact: the first 26 m of each line (whole cells of the flat terrain), before the first bend, are
    // 26 m of 0.12 m wide paint.
    let straight: Vec<Paint> = polys
        .iter()
        .filter(|p| p.positions.iter().all(|v| v[0] <= 26.0))
        .cloned()
        .collect();
    near(
        ground_area(&straight),
        3.0 * 26.0 * 0.12,
        "three straight lines",
    );
    // Over both bends, every point of each line's path that is on the road is painted. The
    // right edge line is on the inside of the first bend and on the outside of the second
    // (where the two strips leave a gap without the wedge), the left one the other way round.
    let (east, south) = ([1.0, 0.0], [0.0, 1.0]);
    for (marking, lateral) in [(0, 0.0), (1, 2.7), (2, -2.7)] {
        no_gap_at_the_bend(
            world.entity(ids[0]).unwrap(),
            &polys,
            marking,
            [30.0, 0.0],
            east,
            south,
            lateral,
        );
        no_gap_at_the_bend(
            world.entity(ids[0]).unwrap(),
            &polys,
            marking,
            [30.0, 30.0],
            south,
            east,
            lateral,
        );
    }
    // Where two of the road's pieces overlap, at a bend, the paint is handed twice, as the
    // road's own surface is: never less than the lines' length, never a wedge more than half.
    let area = ground_area(&polys);
    assert!(
        area > 3.0 * 90.0 * 0.12 - 1e-6 && area < 1.5 * 3.0 * 90.0 * 0.12,
        "{area} m2"
    );

    // A dashed line 0.3 m inside the right edge: 3 m every 7 m, thirteen dashes, the fifth
    // over the first bend.
    let mut road = Road::new(points);
    road.width_m = 6.0;
    road.ends = RoadEnds::Flat;
    road.markings = vec![RoadMarking::new("own")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let e = world.entity(ids[0]).unwrap();
    let road = e.road().unwrap();
    let mut own = kind("own", Some(dashed(3.0, 4.0)));
    own.offset_m = 0.3;
    own.offset_from = MarkingFrom::Right;
    let paint = MarkingPaint::resolve(&road.markings[0], |_| Some(own.clone())).unwrap();
    let s = road.marking_spans(e, &paint, &[]);
    assert_eq!(s.len(), 13, "{s:?}");
    assert_eq!(s[4], (28.0, 31.0), "the dash over the bend at 30 m");
    let mut polys = Vec::new();
    let stats = road
        .drape_markings(e, &field, &[paint], &[], &mut |k, p| {
            polys.push(Paint {
                marking: k,
                positions: p.positions.to_vec(),
                uvs: p.uvs.to_vec(),
            })
        })
        .unwrap();
    assert!(stats.pieces >= 14, "13 dashes and a wedge: {stats:?}");
    on_the_road(&world, &field, ids[0], &polys);
    // The dash over the bend is whole where the road is.
    no_gap_at_the_bend(
        world.entity(ids[0]).unwrap(),
        &polys,
        0,
        [30.0, 0.0],
        east,
        south,
        2.7,
    );
    let before_bend: Vec<Paint> = polys
        .iter()
        .filter(|p| p.positions.iter().all(|v| v[0] <= 26.0))
        .cloned()
        .collect();
    near(
        ground_area(&before_bend),
        4.0 * 3.0 * 0.12,
        "four dashes before the bend",
    );
    let corner: Vec<Paint> = polys
        .iter()
        .filter(|p| {
            p.positions
                .iter()
                .any(|v| v[0] < 29.9 && v[0] > 26.9 && v[2] > 0.1 && v[2] < 2.6)
        })
        .cloned()
        .collect();
    assert!(!corner.is_empty(), "paint in the corner of the bend");
}

#[test]
fn a_marking_stops_where_a_road_on_top_covers_it() {
    // A main road east to west, 8 m wide, on top; a side road from the south that runs 6 m
    // into it, 4 m wide. The side road's centre line stops at the main road's edge (z = 6,
    // 56 m along), the main road's runs on over the side street.
    let mut main = Road::new(vec![[-100.0, 10.0], [100.0, 10.0]]);
    main.width_m = 8.0;
    main.tier = 1;
    main.markings = vec![RoadMarking::new("centre")];
    let mut side = Road::new(vec![[0.0, -50.0], [0.0, 12.0]]);
    side.width_m = 4.0;
    side.markings = vec![RoadMarking::new("centre")];
    let (world, field, ids) = world_with(flat(), vec![main, side]);
    assert_eq!(spans(&world, ids[0], 0), vec![(0.0, 200.0)]);
    let s = spans(&world, ids[1], 0);
    assert_eq!(s.len(), 1, "{s:?}");
    near(s[0].0, 0.0, "from the start");
    near(s[0].1, 56.0, "to the main road's edge");
    let (_, polys) = paint(&world, &field, ids[1]).unwrap();
    on_the_road(&world, &field, ids[1], &polys);
    let e = world.entity(ids[0]).unwrap();
    let main = e.road().unwrap();
    for p in &polys {
        for v in &p.positions {
            assert!(
                !main.contains(e, v[0], v[2]),
                "{v:?} is under the main road"
            );
        }
    }
    // A kind that stops short: 2 m before the road on top.
    let mut shy = MarkingKind::new("shy");
    shy.stop_m = 2.0;
    let e = world.entity(ids[1]).unwrap();
    let side = e.road().unwrap();
    let s = side.marking_spans(
        e,
        &MarkingPaint::resolve(&side.markings[0], |_| Some(shy.clone())).unwrap(),
        &{
            let e = world.entity(ids[0]).unwrap();
            vec![(e, e.road().unwrap())]
        },
    );
    assert_eq!(s.len(), 1, "{s:?}");
    near(s[0].1, 54.0, "2 m short");
    // The other way round: the side road on top, the main road's centre line is cut where the
    // side road covers it, on both sides of it alike.
    let mut main = Road::new(vec![[-100.0, 10.0], [100.0, 10.0]]);
    main.width_m = 8.0;
    main.markings = vec![RoadMarking::new("centre")];
    let mut side = Road::new(vec![[0.0, -50.0], [0.0, 12.0]]);
    side.width_m = 4.0;
    side.tier = 1;
    let (world, field, ids) = world_with(flat(), vec![main, side]);
    let s = spans(&world, ids[0], 0);
    assert_eq!(s.len(), 2, "{s:?}");
    near(s[0].1, 98.0, "the side road's west edge");
    near(s[1].0, 102.0, "its east edge");
    let (_, polys) = paint(&world, &field, ids[0]).unwrap();
    let e = world.entity(ids[1]).unwrap();
    let side = e.road().unwrap();
    for p in &polys {
        for v in &p.positions {
            assert!(
                !side.contains(e, v[0], v[2]),
                "{v:?} is under the side road"
            );
        }
    }
    // The pairs the renderer finds: roads that meet, and roads within the pad.
    let (world, _, ids) = world_with(
        flat(),
        vec![
            Road::new(vec![[-20.0, 0.0], [20.0, 0.0]]),
            Road::new(vec![[-20.0, 10.0], [20.0, 10.0]]),
            Road::new(vec![[-20.0, 15.0], [20.0, 15.0]]),
        ],
    );
    // 6 m wide: the second and third overlap (7 to 13 against 12 to 18); the first and second
    // are 4 m apart, the first and third 9 m.
    assert_eq!(road_neighbours(&world, 0.0), vec![(ids[1], ids[2])]);
    assert_eq!(road_neighbours(&world, 3.0), vec![(ids[1], ids[2])]);
    assert_eq!(
        road_neighbours(&world, 4.0),
        vec![(ids[0], ids[1]), (ids[1], ids[2])]
    );
    // A road that merely touches (the same tier, end to end) is not on top: nothing is cut.
    let mut a = Road::new(vec![[-40.0, 0.0], [0.0, 0.0]]);
    a.markings = vec![RoadMarking::new("centre")];
    let b = Road::new(vec![[0.0, 0.0], [40.0, 0.0]]);
    let (world, _, ids) = world_with(flat(), vec![a, b]);
    assert_eq!(spans(&world, ids[0], 0), vec![(0.0, 40.0)]);
}

#[test]
fn wear_breaks_a_line_into_patches_and_leaves_a_share_out() {
    let mut road = Road::new(vec![[-100.0, 0.0], [100.0, 0.0]]);
    road.markings = vec![RoadMarking::new("centre")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let e = world.entity(ids[0]).unwrap();
    let road = e.road().unwrap();
    let mut worn = MarkingKind::new("worn");
    worn.wear = Some(MarkingWear {
        strength: 0.5,
        scale_m: 2.0,
    });
    let intact =
        MarkingPaint::resolve(&road.markings[0], |_| Some(MarkingKind::new("centre"))).unwrap();
    let s = road.marking_spans(e, &intact, &[]);
    assert_eq!(s, vec![(0.0, 200.0)], "no wear: one line");
    let paint = MarkingPaint::resolve(&road.markings[0], |_| Some(worn.clone())).unwrap();
    let s = road.marking_spans(e, &paint, &[]);
    let kept: f64 = s.iter().map(|&(a, b)| b - a).sum();
    assert!(s.len() > 15, "{} stretches of kept patches", s.len());
    assert!(
        (80.0..=120.0).contains(&kept),
        "{kept} m of paint kept of 200 at 0.5"
    );
    for &(a, b) in &s {
        near(
            a / 2.0,
            (a / 2.0).round(),
            "patches start on multiples of scale_m",
        );
        if b < 200.0 {
            near(b / 2.0, (b / 2.0).round(), "and end on them");
        }
    }
    // The same on every run.
    assert_eq!(road.marking_spans(e, &paint, &[]), s);
    // Full wear keeps a tenth; none keeps all.
    let mut gone = worn.clone();
    gone.wear = Some(MarkingWear {
        strength: 1.0,
        scale_m: 2.0,
    });
    let kept: f64 = road
        .marking_spans(
            e,
            &MarkingPaint::resolve(&road.markings[0], |_| Some(gone.clone())).unwrap(),
            &[],
        )
        .iter()
        .map(|&(a, b)| b - a)
        .sum();
    assert!(kept > 10.0 && kept < 50.0, "{kept} m kept at 1");
    let mut none = worn.clone();
    none.wear = Some(MarkingWear {
        strength: 0.0,
        scale_m: 2.0,
    });
    assert_eq!(
        road.marking_spans(
            e,
            &MarkingPaint::resolve(&road.markings[0], |_| Some(none.clone())).unwrap(),
            &[]
        ),
        vec![(0.0, 200.0)]
    );
    // A worn line still lies on the road.
    let mut polys = Vec::new();
    let stats = road
        .drape_markings(e, &field, &[paint], &[], &mut |k, p| {
            assert_eq!(k, 0);
            polys.push(Paint {
                marking: k,
                positions: p.positions.to_vec(),
                uvs: p.uvs.to_vec(),
            })
        })
        .unwrap();
    assert!(stats.polygons > 40, "{stats:?}");
    on_the_road(&world, &field, ids[0], &polys);
}

#[test]
fn a_marking_never_leaves_its_road_and_a_place_beyond_it_paints_nothing() {
    // A road that narrows from 8 m to 2 m: its right edge line follows the edge in, and is
    // clipped where the road is narrower than its place.
    let mut road = Road::new(vec![[0.0, 0.0], [100.0, 0.0]]);
    road.widths_m = vec![8.0, 2.0];
    road.ends = RoadEnds::Flat;
    road.markings = vec![RoadMarking::new("edge-right")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let (_, polys) = paint(&world, &field, ids[0]).unwrap();
    on_the_road(&world, &field, ids[0], &polys);
    assert!(!polys.is_empty());
    // Farther out than the road is wide: no paint at all (the stretch itself is whole).
    let mut far = Road::new(vec![[0.0, 0.0], [100.0, 0.0]]);
    far.markings = vec![RoadMarking {
        kind: "centre".into(),
        offset_m: Some(10.0),
        from_m: None,
        to_m: None,
    }];
    let (world, field, ids) = world_with(flat(), vec![far]);
    assert_eq!(spans(&world, ids[0], 0), vec![(0.0, 100.0)]);
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    assert!(polys.is_empty() && stats.polygons == 0, "{stats:?}");
    // Over part of the road only: from 20 m to 80 m.
    let mut part = Road::new(vec![[0.0, 0.0], [100.0, 0.0]]);
    part.markings = vec![RoadMarking {
        kind: "centre".into(),
        offset_m: None,
        from_m: Some(20.0),
        to_m: Some(80.0),
    }];
    let (world, _, ids) = world_with(flat(), vec![part]);
    assert_eq!(spans(&world, ids[0], 0), vec![(20.0, 80.0)]);
    // Beyond the road's end: refused, with the road's length as the nearest valid value.
    let mut over = Road::new(vec![[0.0, 0.0], [100.0, 0.0]]);
    over.markings = vec![RoadMarking {
        kind: "centre-dashed".into(),
        offset_m: None,
        from_m: Some(0.0),
        to_m: Some(500.0),
    }];
    let mut late = Road::new(vec![[0.0, 0.0], [100.0, 0.0]]);
    late.markings = vec![RoadMarking {
        kind: "centre".into(),
        offset_m: None,
        from_m: Some(150.0),
        to_m: None,
    }];
    for (road, needle) in [
        (over, "road.markings[0].to_m"),
        (late, "road.markings[0].from_m"),
    ] {
        let mut world = World::new("markings", 1);
        let err = world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains(needle) && text.contains("100"), "{text}");
    }
}

#[test]
fn an_image_s_coordinates_run_across_the_line_and_along_it() {
    let mut arrow = MarkingKind::new("arrow");
    arrow.image = Some("markings/arrow.png".into());
    arrow.width_m = 1.5;
    arrow.length_m = Some(4.0);
    let mut road = Road::new(vec![[0.0, 0.0], [40.0, 0.0]]);
    road.ends = RoadEnds::Flat;
    road.markings = vec![RoadMarking::new("arrow")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let e = world.entity(ids[0]).unwrap();
    let road = e.road().unwrap();
    let paint = MarkingPaint::resolve(&road.markings[0], |_| Some(arrow.clone())).unwrap();
    let mut polys = Vec::new();
    road.drape_markings(e, &field, &[paint], &[], &mut |k, p| {
        assert_eq!(k, 0);
        polys.push(Paint {
            marking: k,
            positions: p.positions.to_vec(),
            uvs: p.uvs.to_vec(),
        })
    })
    .unwrap();
    on_the_road(&world, &field, ids[0], &polys);
    // Across: 0 at the left edge of the line (north, -z), 1 at its right; along: 0 at the
    // start and 10 times 4 m over 40 m.
    for p in &polys {
        for (v, uv) in p.positions.iter().zip(&p.uvs) {
            near(uv[0], 0.5 + v[2] / 1.5, "across the line");
            near(uv[1], v[0] / 4.0, "along the line, every 4 m");
        }
    }
    // A dash shows the image once: 0 to 1 over the dash.
    let mut bar = MarkingKind::new("bar");
    bar.image = Some("markings/bar.png".into());
    bar.pattern = Some(dashed(3.0, 3.0));
    let paint = MarkingPaint::resolve(&road.markings[0], |_| Some(bar.clone())).unwrap();
    let mut polys = Vec::new();
    road.drape_markings(e, &field, &[paint], &[], &mut |k, p| {
        polys.push(Paint {
            marking: k,
            positions: p.positions.to_vec(),
            uvs: p.uvs.to_vec(),
        })
    })
    .unwrap();
    for p in &polys {
        for (v, uv) in p.positions.iter().zip(&p.uvs) {
            near(uv[1], (v[0] % 6.0) / 3.0, "once over the dash");
        }
    }
}

#[test]
fn the_paint_is_the_same_on_every_run_and_hilly_ground_moves_it_with_the_road() {
    let mut road = Road::new(vec![[-60.0, -60.0], [0.0, 60.0], [60.0, -60.0]]);
    road.width_m = 5.0;
    road.markings = vec![
        RoadMarking::new("centre-dashed"),
        RoadMarking::new("edge-left"),
        RoadMarking::new("edge-right"),
    ];
    let (world, field, ids) = world_with(hilly(), vec![road.clone()]);
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    assert!(stats.polygons > 100, "{stats:?}");
    on_the_road(&world, &field, ids[0], &polys);
    let (_, again) = paint(&world, &field, ids[0]).unwrap();
    assert_eq!(polys.len(), again.len());
    for (a, b) in polys.iter().zip(&again) {
        assert_eq!(a.marking, b.marking);
        for (x, y) in a.positions.iter().zip(&b.positions) {
            assert_eq!(x.map(f64::to_bits), y.map(f64::to_bits));
        }
    }
    // The edge lines follow the road's edges on both sides of it: 0.3 m in, give or take
    // half their width, everywhere but at the two ends (where the line stops at the node and
    // the round end curves away).
    let e = world.entity(ids[0]).unwrap();
    let road = e.road().unwrap();
    // (The entity stands at the origin without rotation or scale.)
    let nodes: Vec<[f64; 2]> = road.points.clone();
    for (marking, _side) in [(1, -1.0), (2, 1.0)] {
        let mine: Vec<&Paint> = polys.iter().filter(|p| p.marking == marking).collect();
        assert!(mine.len() > 20, "marking {marking}");
        let mut checked = 0;
        for p in &mine {
            for v in &p.positions {
                // Away from the nodes: at the ends (the line stops at the node and the round
                // end curves away) and at the sharp bend (the mitred line fans out there).
                let near_node = nodes
                    .iter()
                    .any(|n| (n[0] - v[0]) * (n[0] - v[0]) + (n[1] - v[2]) * (n[1] - v[2]) < 36.0);
                if near_node {
                    continue;
                }
                let inside = 2.5 - distance_to(&road.points, [v[0], v[2]]);
                assert!(inside <= 0.42 + 1e-6, "{v:?} is {inside} m inside the edge");
                assert!(inside >= 0.24 - 1e-6, "{v:?} is {inside} m inside the edge");
                checked += 1;
            }
        }
        assert!(
            checked > 100,
            "marking {marking}: {checked} vertices checked"
        );
    }
}

#[test]
fn too_much_paint_is_an_error_naming_the_markings() {
    // 2000 segments of 20 m and a dash of 5 cm every 10 cm: 400 000 dashes.
    let points: Vec<[f64; 2]> = (0..2001)
        .map(|i| {
            let x = i as f64 * 0.01;
            if i % 2 == 0 {
                [x, 0.0]
            } else {
                [x + 20.0, 0.0]
            }
        })
        .collect();
    let mut road = Road::new(points);
    let mut tiny = MarkingKind::new("tiny");
    tiny.pattern = Some(dashed(0.05, 0.05));
    road.markings = vec![RoadMarking::new("tiny")];
    let (mut world, field, ids) = world_with(flat(), vec![road]);
    world.set_marking_catalog(vec![tiny]);
    let err = paint(&world, &field, ids[0]).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("road.markings"), "{text}");
    assert!(text.contains("split the road"), "{text}");
    // The same road with a kind it does not have: nothing to paint, and no error.
    let mut road = Road::new(vec![[0.0, 0.0], [20.0, 0.0]]);
    road.markings = vec![RoadMarking::new("nowhere")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    assert!(polys.is_empty() && stats.polygons == 0);
}

#[test]
fn hostile_numbers_in_a_paint_paint_nothing_wrong() {
    let mut road = Road::new(vec![[0.0, 0.0], [20.0, 0.0]]);
    road.markings = vec![RoadMarking::new("centre")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let e = world.entity(ids[0]).unwrap();
    let road = e.road().unwrap();
    let base = MarkingKind::new("centre");
    for (offset, from, to) in [
        (Some(f64::NAN), None, None),
        (Some(f64::INFINITY), None, None),
        (None, Some(f64::NAN), None),
        (None, Some(0.0), Some(f64::NAN)),
        (None, Some(f64::INFINITY), None),
        (None, None, Some(f64::NEG_INFINITY)),
    ] {
        let paint = MarkingPaint {
            kind: base.clone(),
            offset_m: offset,
            from_m: from,
            to_m: to,
        };
        let s = road.marking_spans(e, &paint, &[]);
        let mut n = 0;
        let stats = road
            .drape_markings(e, &field, &[paint], &[], &mut |_, p| {
                assert!(p.positions.iter().all(|v| v.iter().all(|c| c.is_finite())));
                n += 1;
            })
            .unwrap();
        assert_eq!(n, stats.polygons);
        if s.is_empty() {
            assert_eq!(n, 0, "{s:?}");
        } else {
            assert!(n > 0, "{s:?}");
        }
    }
    // A kind with hostile numbers of its own (one a validation would refuse) is drawn
    // where the road is, not off it.
    let mut odd = MarkingKind::new("odd");
    odd.width_m = f64::NAN;
    odd.offset_m = f64::NAN;
    odd.stop_m = f64::NAN;
    odd.wear = Some(MarkingWear {
        strength: f64::NAN,
        scale_m: f64::NAN,
    });
    let paint = MarkingPaint::resolve(&road.markings[0], |_| Some(odd.clone())).unwrap();
    let stats = road.drape_markings(e, &field, &[paint], &[], &mut |_, p| {
        for v in p.positions {
            assert!(v.iter().all(|c| c.is_finite()), "{v:?}");
            assert!(road.contains(e, v[0], v[2]), "{v:?}");
        }
    });
    assert!(stats.is_ok(), "{stats:?}");
}

#[test]
fn a_road_keeps_its_markings_in_its_file_and_nothing_is_written_without_them() {
    // A road without markings keeps the text it always had.
    let plain: Component =
        serde_json::from_str(r#"{"type": "road", "points": [[0, 0], [10, 0]]}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"width_m":6.0,"widths_m":[],"color":[0.05,0.05,0.055],"lift_m":0.03,"tier":0,"ends":"round"}"#
    );
    let same: Component =
        serde_json::from_str(r#"{"type": "road", "points": [[0, 0], [10, 0]], "markings": []}"#)
            .unwrap();
    assert_eq!(same, plain);
    let marked = r#"{"type":"road","points":[[0.0,0.0],[10.0,0.0]],"width_m":6.0,"widths_m":[],"color":[0.05,0.05,0.055],"lift_m":0.03,"tier":0,"ends":"round","markings":[{"kind":"centre-dashed"},{"kind":"lane-dashed","offset_m":-1.8,"from_m":2.0,"to_m":8.0}]}"#;
    let c: Component = serde_json::from_str(marked).unwrap();
    let Component::Road(r) = &c else {
        panic!("not a road: {c:?}")
    };
    assert_eq!(r.markings.len(), 2);
    assert_eq!(r.markings[1].offset_m, Some(-1.8));
    assert_eq!(serde_json::to_string(&c).unwrap(), marked);
    // A bad marking is refused by the world, naming the field.
    for (json, needle) in [
        (r#"{"kind": "not a kind"}"#, "road.markings[0].kind"),
        (r#"{"kind": "centre", "to_m": -5}"#, "road.markings[0].to_m"),
        (
            r#"{"kind": "centre", "offset_m": 1e30}"#,
            "road.markings[0].offset_m",
        ),
        (r#"{"kind": "centre"}"#, "road.markings"),
    ] {
        let mut road = Road::new(vec![[0.0, 0.0], [10.0, 0.0]]);
        let m: RoadMarking = serde_json::from_str(json).unwrap();
        road.markings = vec![m];
        if needle == "road.markings" {
            road.markings = vec![RoadMarking::new("centre"); crate::limits::ROAD_MARKINGS_MAX + 1];
        }
        let mut world = World::new("markings", 1);
        let err = world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        assert!(err.to_string().contains(needle), "{json}: {err}");
    }
}

#[test]
fn the_world_knows_the_engine_s_kinds_and_a_pack_s_stand_in_their_place() {
    let mut world = World::new("markings", 1);
    assert_eq!(world.marking_kinds().count(), default_marking_kinds().len());
    assert!(world.marking_kind("centre").is_some());
    assert!(world.marking_kind("nope").is_none());
    assert_eq!(
        world.marking_kind("centre").unwrap().color,
        [0.8, 0.8, 0.78]
    );
    // A pack replaces `centre` by its id and adds one; an invalid kind is left out, and the
    // first of two with one id stands.
    let mut red = MarkingKind::new("centre");
    red.color = [0.9, 0.1, 0.1];
    let mut twice = MarkingKind::new("twice");
    twice.width_m = 0.3;
    let mut other = twice.clone();
    other.width_m = 0.5;
    let mut bad = MarkingKind::new("bad");
    bad.width_m = 0.0;
    world.set_marking_catalog(vec![red, twice, other, bad]);
    assert_eq!(world.marking_kind("centre").unwrap().color, [0.9, 0.1, 0.1]);
    assert_eq!(world.marking_kind("twice").unwrap().width_m, 0.3);
    assert!(world.marking_kind("bad").is_none());
    let ids: Vec<&str> = world.marking_kinds().map(|k| k.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "centre",
            "twice",
            "centre-dashed",
            "lane-dashed",
            "edge-left",
            "edge-right"
        ]
    );
    // Nothing of this is in the document's text.
    let text = world.to_json_unchecked().unwrap();
    assert!(text.contains("\"gamecraft\"") && !text.contains("edge-left"));
}

/// The surface of the road `id` as the renderer gets it: every polygon of [`Road::drape`].
fn surface(world: &World, field: &HeightField, id: EntityId) -> Vec<Vec<[f64; 3]>> {
    let e = world.entity(id).unwrap();
    let road = e.road().unwrap();
    let mut out = Vec::new();
    road.drape(e, field, &mut |p| out.push(p.positions.to_vec()))
        .unwrap();
    out
}

/// The heights a road's mesh ([`surface`]) has at the ground point `p`: one for each triangle
/// of its polygons' fans that holds the point or has it within a hair of its edge (a vertex of
/// paint cut on an edge is on it to the last bit; more than one where the road overlaps itself,
/// at a bend), none off the mesh.
fn mesh_heights(mesh: &[Vec<[f64; 3]>], p: [f64; 2]) -> Vec<f64> {
    let dot = |a: [f64; 2], b: [f64; 2]| a[0] * b[0] + a[1] * b[1];
    let mut out = Vec::new();
    for poly in mesh {
        let Some(&o) = poly.first() else {
            continue;
        };
        let (o2, p2) = ([o[0], o[2]], p);
        for w in poly.windows(2).skip(1) {
            let (a, b) = (w[0], w[1]);
            let (a2, b2) = ([a[0] - o2[0], a[2] - o2[1]], [b[0] - o2[0], b[2] - o2[1]]);
            let q = [p2[0] - o2[0], p2[1] - o2[1]];
            let (d00, d01, d11) = (dot(a2, a2), dot(a2, b2), dot(b2, b2));
            let (d20, d21) = (dot(q, a2), dot(q, b2));
            let den = d00 * d11 - d01 * d01;
            if !den.is_finite() || den <= 0.0 {
                continue;
            }
            let (u, v) = ((d11 * d20 - d01 * d21) / den, (d00 * d21 - d01 * d20) / den);
            if u >= -1e-7 && v >= -1e-7 && u + v <= 1.0 + 1e-7 {
                out.push(o[1] + u * (a[1] - o[1]) + v * (b[1] - o[1]));
            }
        }
    }
    out
}

#[test]
fn paint_follows_the_ruts_of_its_road() {
    // A road that bends and widens from 6 m to 7 m, lifted 10 cm, with ruts 8 cm deep and
    // 60 cm wide, on hilly ground: its surface is a mesh of flat triangles over a cone at the
    // bend. A line on the flat middle, one over each track and one on a track's wall.
    let line = |offset_m: Option<f64>| RoadMarking {
        kind: "centre".into(),
        offset_m,
        from_m: None,
        to_m: None,
    };
    let mut road = Road::new(vec![[-60.0, -40.0], [0.0, 40.0], [70.0, 20.0]]);
    road.widths_m = vec![6.0, 7.0, 7.0];
    road.lift_m = 0.1;
    road.ruts = Some(RoadRuts {
        depth_m: 0.08,
        width_m: 0.6,
    });
    road.markings = vec![
        line(None),
        line(Some(1.6)),
        line(Some(-1.6)),
        line(Some(1.2)),
        line(Some(-1.2)),
    ];
    let (world, field, ids) = world_with(hilly(), vec![road]);
    let id = ids[0];
    let mesh = surface(&world, &field, id);
    assert!(mesh.len() > 100, "{} polygons of road", mesh.len());
    let (stats, polys) = paint(&world, &field, id).unwrap();
    assert!(stats.polygons > 100, "{stats:?}");
    assert!(stats.clips > 0, "{stats:?}");
    let e = world.entity(id).unwrap();
    let road = e.road().unwrap();
    // Every vertex of paint lies on a triangle of the road's own mesh, the lift above it:
    // the paint is the road's surface raised, nowhere a plane of its own.
    let (mut checked, mut lowest) = (0, f64::INFINITY);
    for p in &polys {
        assert!(p.positions.len() >= 3 && p.positions.len() == p.uvs.len());
        for v in &p.positions {
            assert!(v.iter().all(|c| c.is_finite()), "{v:?}");
            assert!(road.contains(e, v[0], v[2]), "{v:?} is off the road");
            let hs = mesh_heights(&mesh, [v[0], v[2]]);
            assert!(!hs.is_empty(), "{v:?} is off the road's mesh");
            let best = hs
                .iter()
                .map(|h| (v[1] - h - MARKING_LIFT_M).abs())
                .fold(f64::INFINITY, f64::min);
            assert!(
                best < 1e-9,
                "{v:?}: {best} m off the lift above its mesh, {hs:?}"
            );
            let ground = field.height_at(v[0], v[2]).unwrap();
            lowest = lowest.min(v[1] - ground - MARKING_LIFT_M);
            checked += 1;
        }
    }
    assert!(checked > 500, "{checked} vertices of paint");
    // The paint sinks with the ruts: the lowest of it lies nearly a rut's depth under the
    // flat surface (the lift above the ground, less the sinking), and along the straight
    // part of the road, away from its nodes, every vertex is exactly the surface there: the
    // lift, sunk as the road says at that place.
    assert!(
        lowest < 0.1 - 0.07,
        "the lowest paint is {lowest} above the ground without its lift"
    );
    let nodes = [-60.0, -40.0, 0.0, 40.0, 70.0, 20.0];
    let mut straight = 0;
    for p in &polys {
        for v in &p.positions {
            let far = (0..3).all(|k| {
                let (nx, nz) = (nodes[2 * k], nodes[2 * k + 1]);
                ((nx - v[0]) * (nx - v[0]) + (nz - v[2]) * (nz - v[2])).sqrt() > 6.0
            });
            if !far {
                continue;
            }
            let ground = field.height_at(v[0], v[2]).unwrap();
            let want = road.surface_offset_m() - road.rut_depth_at(e, v[0], v[2]) + MARKING_LIFT_M;
            assert!(
                (v[1] - ground - want).abs() < 1e-9,
                "{v:?}: {} against {want}",
                v[1] - ground
            );
            straight += 1;
        }
    }
    assert!(straight > 400, "{straight} vertices on the straight parts");
    // The line over a track is lower than the one on the middle at the same station, by the
    // sinking: it went down into the rut.
    let top = |marking: usize| {
        polys
            .iter()
            .filter(|p| p.marking == marking && p.positions.iter().all(|v| v[0] < -10.0))
            .flat_map(|p| p.positions.iter())
            .map(|v| v[1] - field.height_at(v[0], v[2]).unwrap())
            .fold(f64::INFINITY, f64::min)
    };
    assert!((top(0) - 0.1 - MARKING_LIFT_M).abs() < 1e-9, "{}", top(0));
    assert!(
        top(1) < 0.1 + MARKING_LIFT_M - 0.06,
        "the line in a rut: {} above the ground",
        top(1)
    );
    // The road's own surface is the same with and without its markings, to the bit, and so
    // is the paint from one run to the next.
    let (_, again) = paint(&world, &field, id).unwrap();
    assert_eq!(polys.len(), again.len());
    for (a, b) in polys.iter().zip(&again) {
        assert_eq!(a.marking, b.marking);
        for (x, y) in a.positions.iter().zip(&b.positions) {
            assert_eq!(x.map(f64::to_bits), y.map(f64::to_bits));
        }
    }
    let mut bare = world.clone();
    bare.entity_mut(id)
        .unwrap()
        .road_mut()
        .unwrap()
        .markings
        .clear();
    let bare_e = bare.entity(id).unwrap();
    let mut bare_mesh = Vec::new();
    bare_e
        .road()
        .unwrap()
        .drape(bare_e, &field, &mut |p| {
            bare_mesh.push(p.positions.to_vec())
        })
        .unwrap();
    assert_eq!(mesh.len(), bare_mesh.len());
    for (a, b) in mesh.iter().zip(&bare_mesh) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert_eq!(x.map(f64::to_bits), y.map(f64::to_bits));
        }
    }
}

#[test]
fn a_rutted_road_without_markings_paints_nothing_and_the_markings_never_move_the_road() {
    // Ruts alone: no paint, no error, whatever kinds the world knows.
    let mut road = Road::new(vec![[0.0, 0.0], [40.0, 0.0]]);
    road.lift_m = 0.1;
    road.ruts = Some(RoadRuts {
        depth_m: 0.05,
        width_m: 0.5,
    });
    let (world, field, ids) = world_with(flat(), vec![road]);
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    assert!(polys.is_empty() && stats.polygons == 0, "{stats:?}");
    // A kind the road does not name, on a rutted road: nothing either.
    let mut road = Road::new(vec![[0.0, 0.0], [40.0, 0.0]]);
    road.lift_m = 0.1;
    road.ruts = Some(RoadRuts {
        depth_m: 0.05,
        width_m: 0.5,
    });
    road.markings = vec![RoadMarking::new("nowhere")];
    let (world, field, ids) = world_with(flat(), vec![road]);
    let (stats, polys) = paint(&world, &field, ids[0]).unwrap();
    assert!(polys.is_empty() && stats.polygons == 0, "{stats:?}");
}

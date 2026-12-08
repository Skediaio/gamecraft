//! Junction patches, balanced profiles, retaining walls and painted shoulders of roads that
//! flatten the ground (`road.flatten`): what the ground is where they are, and that a rebuild
//! is the whole build.

use crate::flatten::Plan;
use crate::sculpt::Grid;
use crate::{
    Component, EntityDraft, EntityId, Ground, Road, RoadFlatten, RoadProfile, Terrain, TerrainEdit,
    TerrainLayer, TerrainSource, World, WorldError,
};
use gamecraft_math::Portable;
use serde_json::json;

/// A flat terrain of `size` metres at `cell` metre cells, with the layers `grass` and `dirt`.
fn flat(size: f64, cell: f64) -> Terrain {
    let mut terrain = Terrain::new(
        size,
        cell,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![0.0, 0.0, 0.0, 0.0].into(),
        },
    );
    terrain.layers = vec![
        TerrainLayer {
            name: "grass".into(),
            color: [0.1, 0.4, 0.1],
            roughness: 0.9,
            material: None,
            made_of: None,
        },
        TerrainLayer {
            name: "dirt".into(),
            color: [0.4, 0.3, 0.2],
            roughness: 0.95,
            material: None,
            made_of: None,
        },
    ]
    .into();
    terrain
}

/// A `road` component from JSON `flatten`, on a straight road along x through the origin.
fn road(points: Vec<[f64; 2]>, flatten: &serde_json::Value) -> Component {
    let text = json!({"type": "road", "points": points, "width_m": 6.0, "flatten": flatten});
    serde_json::from_value(text).unwrap()
}

fn add(
    world: &mut World,
    name: &str,
    points: Vec<[f64; 2]>,
    flatten: &serde_json::Value,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            components: vec![road(points, flatten)],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn ground(world: &World) -> Ground {
    world.build_ground().unwrap().unwrap()
}

fn h(ground: &Ground, x: f64, z: f64) -> f64 {
    ground.field.height_at(x, z).unwrap()
}

/// Three roads that end at the origin: from the west, the east and the north, all flattening
/// with a shoulder of 24 m, over flat ground with a rise west of the junction that comes down
/// to the junction.
fn t_junction() -> (World, EntityId, EntityId, EntityId) {
    let mut world = World::new("t", 1);
    let mut terrain = flat(256.0, 1.0);
    terrain.edits.push(TerrainEdit::Raise {
        center: [-60.0, 0.0],
        radius_m: 60.0,
        strength_m: 8.0,
        falloff: 1.0,
    });
    world.terrain = Some(terrain);
    let shoulder = json!({"shoulder_m": 24});
    let west = add(
        &mut world,
        "west",
        vec![[-120.0, 0.0], [0.0, 0.0]],
        &shoulder,
    );
    let east = add(
        &mut world,
        "east",
        vec![[0.0, 0.0], [120.0, 0.0]],
        &shoulder,
    );
    let north = add(
        &mut world,
        "north",
        vec![[0.0, 120.0], [0.0, 0.0]],
        &shoulder,
    );
    world.validate().unwrap();
    (world, west, east, north)
}

/// The greatest step between consecutive samples along a line.
fn steepest(ground: &Ground, from: [f64; 2], dir: [f64; 2], step: f64, count: usize) -> f64 {
    let mut worst = 0.0f64;
    let mut prev = h(ground, from[0], from[1]);
    for k in 1..=count {
        let x = from[0] + dir[0] * step * k as f64;
        let z = from[1] + dir[1] * step * k as f64;
        let next = h(ground, x, z);
        worst = worst.max((next - prev).abs() / step);
        prev = next;
    }
    worst
}

#[test]
fn three_roads_that_end_together_have_one_level_patch_the_roads_run_into() {
    let (world, west, east, north) = t_junction();
    let g = ground(&world);
    let junctions = world.road_junctions();
    assert_eq!(junctions.len(), 1, "{junctions:?}");
    let j = &junctions[0];
    let mut ids = vec![west, east, north];
    ids.sort();
    assert_eq!(j.roads, ids);
    assert_eq!(j.centre, [0.0, 0.0]);
    assert_eq!(j.radius, 3.0, "the half width of the roads");
    assert_eq!(j.shoulder, 24.0);
    // The level: the mean of the three profiles at the centre, as the plan computes it. Each
    // road ends there, and a profile at a road's end is the ground at that end: the level is
    // the ground at the centre.
    let terrain = world.terrain.as_ref().unwrap();
    let natural = terrain.build().unwrap();
    let plan = Plan::of(&world.flatteners(), &natural, &terrain.grid().unwrap()).unwrap();
    let (.., level) = &plan.junctions()[0];
    let level = *level;
    assert!((level - natural.height_at(0.0, 0.0).unwrap()).abs() < 1e-9);
    let west_profile = &plan.road(west).unwrap().1;
    // The west road climbs over the rise and comes down to the patch: without its profile
    // ending at the ground, the patch would be a step.
    assert!(
        west_profile.at(60.0) > west_profile.at(116.0) + 1.0,
        "{} {}",
        west_profile.at(60.0),
        west_profile.at(116.0)
    );
    // Inside the disc the ground is that one level.
    for k in 0..24 {
        let a = core::f64::consts::TAU * k as f64 / 24.0;
        for r in [0.0, 1.5, 2.5] {
            let x = r * a.pcos();
            let z = r * a.psin();
            assert!(
                (h(&g, x, z) - level).abs() < 1e-3,
                "({x}, {z}): {}",
                h(&g, x, z)
            );
        }
    }
    // Each road runs into it without a step: along every centre line from the rim out
    // through the shoulder, the ground rises or falls gently...
    for dir in [[-1.0, 0.0], [1.0, 0.0], [0.0, 1.0]] {
        let from = [dir[0] * 3.0, dir[1] * 3.0];
        let grade = steepest(&g, from, dir, 0.25, 4);
        assert!(grade < 0.1, "{dir:?}: {grade}");
    }
    // ...where the west road's rise, 4 m before the junction, is more than half a metre
    // above the patch: without the patch that is a step.
    assert!((h(&g, -27.5, 0.0) - west_profile.at(120.0 - 27.5)).abs() < 1e-3);
    assert!(
        (h(&g, -3.25, 0.0) - level).abs() < 0.1,
        "{}",
        h(&g, -3.25, 0.0)
    );
    // Without the third road there is no patch.
    let mut two = world.clone();
    two.remove_entity(north);
    assert!(two.road_junctions().is_empty());
    assert_eq!(ground(&two).levelled.junctions, 0);
    // Every road's zone covers the patch and its blend.
    for f in world.flatteners() {
        let (lo, hi) = f.zone();
        assert!(lo[0] <= -27.0 && lo[1] <= -27.0 && hi[0] >= 27.0 && hi[1] >= 27.0);
        assert_eq!(f.junctions().len(), 1);
    }
    assert_eq!(g.levelled.junctions, 1);
}

#[test]
fn two_roads_that_cross_have_no_patch_and_three_do() {
    let mut world = World::new("cross", 1);
    let mut terrain = flat(256.0, 1.0);
    terrain.edits.push(TerrainEdit::Raise {
        center: [0.0, 30.0],
        radius_m: 40.0,
        strength_m: 6.0,
        falloff: 1.0,
    });
    world.terrain = Some(terrain);
    let shoulder = json!({"shoulder_m": 4});
    add(
        &mut world,
        "ns",
        vec![[0.0, -120.0], [0.0, 120.0]],
        &shoulder,
    );
    add(
        &mut world,
        "ew",
        vec![[-120.0, 0.0], [120.0, 0.0]],
        &shoulder,
    );
    assert!(world.road_junctions().is_empty());
    assert_eq!(ground(&world).levelled.junctions, 0);
    // A third road through the crossing.
    add(
        &mut world,
        "diag",
        vec![[-120.0, -120.0], [120.0, 120.0]],
        &shoulder,
    );
    let junctions = world.road_junctions();
    assert_eq!(junctions.len(), 1, "{junctions:?}");
    let j = &junctions[0];
    assert_eq!(j.roads.len(), 3);
    assert!(
        (j.centre[0].abs() + j.centre[1].abs()).abs() < 1e-9,
        "{:?}",
        j.centre
    );
    assert_eq!(j.radius, 3.0);
    let g = ground(&world);
    let terrain = world.terrain.as_ref().unwrap();
    let natural = terrain.build().unwrap();
    let plan = Plan::of(&world.flatteners(), &natural, &terrain.grid().unwrap()).unwrap();
    let level = plan.junctions()[0].1;
    let here = natural.height_at(0.0, 0.0).unwrap();
    // The level is the mean of the three profiles at the centre; they differ there, and
    // without the patch each road would bring its own height to the crossing.
    let mut at_centre = Vec::new();
    for (name, s_centre) in [
        ("ns", 120.0),
        ("ew", 120.0),
        ("diag", 120.0 * 2.0f64.sqrt()),
    ] {
        let e = world.entities().find(|e| e.name == name).unwrap();
        let (_, prof) = plan.road(e.id).unwrap();
        at_centre.push(prof.at(s_centre));
    }
    let mean = at_centre.iter().sum::<f64>() / 3.0;
    assert!((level - mean).abs() < 1e-9, "{level} against {mean}");
    assert!(
        (level - here).abs() > 0.05,
        "{level} against the ground {here}"
    );
    assert!(
        at_centre.iter().cloned().fold(f64::MIN, f64::max)
            - at_centre.iter().cloned().fold(f64::MAX, f64::min)
            > 0.3,
        "{at_centre:?}"
    );
    assert!(
        (h(&g, 0.5, 0.5) - level).abs() < 1e-3,
        "{} vs {level}",
        h(&g, 0.5, 0.5)
    );
    assert!((h(&g, -2.0, 1.0) - level).abs() < 1e-3);
    assert_eq!(g.levelled.junctions, 1);
}

#[test]
fn a_junction_s_ground_follows_from_every_road_that_meets_there_and_a_rebuild_is_the_whole_build() {
    let (mut world, _west, _east, north) = t_junction();
    let before = world.clone();
    let first = ground(&world);
    // The north road's shoulder: the patch's blend is the widest shoulder among the roads.
    if let Some(f) = world
        .entity_mut(north)
        .unwrap()
        .road_mut()
        .unwrap()
        .flatten
        .as_mut()
    {
        f.shoulder_m = 20.0;
    }
    world.validate().unwrap();
    let rebuilt = world.rebuild_ground(&before, &first).unwrap().unwrap();
    let whole = ground(&world);
    assert_eq!(
        rebuilt.field, whole.field,
        "a rebuild is not the whole build"
    );
    assert_eq!(rebuilt.natural, whole.natural);
    // The zones the navigation mesh is told about cover the meeting roads too.
    let zones: Vec<_> = world.flattening_zones_changed(&before, &[north]).collect();
    assert!(zones.len() >= 3, "{zones:?}");
    // And the patch's tiles are among those computed again.
    assert!(!rebuilt.tiles.is_empty());
}

#[test]
fn a_road_that_crosses_close_by_counts_as_meeting_but_a_distant_one_does_not() {
    let mut world = World::new("near", 1);
    world.terrain = Some(flat(512.0, 2.0));
    let shoulder = json!({"shoulder_m": 4});
    add(
        &mut world,
        "ns",
        vec![[0.0, -200.0], [0.0, 200.0]],
        &shoulder,
    );
    add(
        &mut world,
        "ew",
        vec![[-200.0, 0.0], [200.0, 0.0]],
        &shoulder,
    );
    // Ends at (1, 1): within the tolerance of the crossing.
    add(
        &mut world,
        "short",
        vec![[60.0, 1.0], [1.0, 1.0]],
        &shoulder,
    );
    assert_eq!(world.road_junctions().len(), 1);
    let mut other = world.clone();
    let short = other.find("short").unwrap();
    other.entity_mut(short).unwrap().road_mut().unwrap().points = vec![[60.0, 6.5], [6.5, 6.5]];
    other.validate().unwrap();
    assert!(
        other.road_junctions().is_empty(),
        "beyond 2 m of its surface is not a meeting: {:?}",
        other.road_junctions()
    );
}

#[test]
fn the_patch_is_one_surface_a_tier_step_above_the_roads_and_their_paint() {
    let (world, _west, _east, north) = t_junction();
    let j = world.road_junctions().pop().unwrap();
    assert_eq!(j.top, north, "the last in tier order draws on top");
    // The roads' lift (0.03), the paint's and a tier's step.
    assert!((j.offset - 0.044).abs() < 1e-9, "{}", j.offset);
    let g = ground(&world);
    let mesh = j.mesh(&g.field).unwrap();
    assert!(mesh.stats.polygons > 10, "{:?}", mesh.stats);
    // Every vertex lies at the patch's level plus its offset, and inside the disc.
    for p in &mesh.positions {
        assert!((p[1] - j.offset).abs() < 1e-3, "{p:?}");
        assert!(p[0] * p[0] + p[2] * p[2] <= 9.0 + 1e-6, "{p:?}");
    }
}

#[test]
fn a_balanced_profile_keeps_the_grade_and_balances_cut_against_fill() {
    let mut world = World::new("hill", 1);
    let mut terrain = flat(1024.0, 2.0);
    // A dome of 12 m over 240 m: up to 15 percent.
    terrain.edits.push(TerrainEdit::Raise {
        center: [0.0, 0.0],
        radius_m: 120.0,
        strength_m: 12.0,
        falloff: 1.0,
    });
    world.terrain = Some(terrain);
    let follow = add(
        &mut world,
        "follow",
        vec![[-300.0, -50.0], [300.0, -50.0]],
        &json!({"shoulder_m": 4}),
    );
    let balanced = add(
        &mut world,
        "balanced",
        vec![[-300.0, 50.0], [300.0, 50.0]],
        &json!({"shoulder_m": 4, "profile": "balanced", "max_grade": 8}),
    );
    world.validate().unwrap();
    let terrain = world.terrain.as_ref().unwrap();
    let natural = terrain.build().unwrap();
    let plan = Plan::of(&world.flatteners(), &natural, &terrain.grid().unwrap()).unwrap();
    let (.., following) = plan.road(follow).unwrap();
    let (.., profile) = plan.road(balanced).unwrap();
    let mut worst_follow = 0.0f64;
    let mut worst = 0.0f64;
    let mut cut = 0.0f64;
    let mut fill = 0.0f64;
    let (mut prev_f, mut prev_b, mut prev_g) = (f64::NAN, f64::NAN, f64::NAN);
    for st in profile.stations() {
        let (s, height) = (st.s_m, st.height_m);
        let ground = natural.height_at(-300.0 + s, 50.0).unwrap();
        let f = following.at(s);
        if s > 0.0 {
            worst = worst.max((height - prev_b).abs() / 4.0);
            worst_follow = worst_follow.max((f - prev_f).abs() / 4.0);
            cut += (prev_g - (prev_b + height) / 2.0).max(0.0) * 4.0;
            fill += ((prev_b + height) / 2.0 - prev_g).max(0.0) * 4.0;
        }
        prev_b = height;
        prev_f = f;
        prev_g = ground;
    }
    assert!(worst <= 0.08 + 1e-9, "balanced grade {worst}");
    assert!(
        worst_follow > 0.1,
        "the ground itself is steeper: {worst_follow}"
    );
    assert!(
        (0.8..=1.25).contains(&(cut / fill)),
        "cut {cut} fill {fill}"
    );
    // The ends are the ground's, and the top is cut where the following road keeps it.
    assert!((profile.at(0.0) - natural.height_at(-300.0, 50.0).unwrap()).abs() < 0.6);
    assert!(
        profile.at(300.0) < following.at(300.0) - 1.0,
        "{} {}",
        profile.at(300.0),
        following.at(300.0)
    );
    // A smaller window hugs the ground more; the default grade is 8.
    let mut other = world.clone();
    if let Some(f) = other
        .entity_mut(balanced)
        .unwrap()
        .road_mut()
        .unwrap()
        .flatten
        .as_mut()
    {
        f.balance_window_m = Some(40.0);
        f.max_grade = None;
        assert_eq!(f.profile, RoadProfile::Balanced);
    }
    let terrain = other.terrain.as_ref().unwrap();
    let plan = Plan::of(&other.flatteners(), &natural, &terrain.grid().unwrap()).unwrap();
    let (.., narrow) = plan.road(balanced).unwrap();
    assert!(
        narrow.at(300.0) > profile.at(300.0),
        "a narrower window cuts less at the top"
    );
    assert_ne!(
        narrow.stations().collect::<Vec<_>>(),
        profile.stations().collect::<Vec<_>>()
    );
}

#[test]
fn a_wall_holds_the_ground_beside_a_deep_cut_or_a_high_fill_and_its_faces_are_found() {
    let mut world = World::new("wall", 1);
    world.terrain = Some(flat(256.0, 1.0));
    // Ground that falls away from the road: a high fill on both sides.
    let mut road = Road::new(vec![[-100.0, 0.0], [100.0, 0.0]]);
    road.width_m = 6.0;
    let mut flatten = RoadFlatten::new(8.0, None);
    flatten.wall = Some(crate::RoadWall {
        above_m: 1.0,
        color: [0.2, 0.19, 0.17],
        material: None,
    });
    flatten.shoulder_layer = Some("dirt".into());
    road.flatten = Some(flatten);
    let id = world
        .add_entity(EntityDraft {
            name: "fill".into(),
            components: vec![Component::Road(road.clone())],
            ..EntityDraft::default()
        })
        .unwrap();
    // Lower the ground on both sides beyond a metre from the road: the shoulder keeps its
    // natural height up to the edge (a wall), except within `above_m`.
    let _ = id;
    world.validate().unwrap();
    let g = ground(&world);
    let walls = world.retaining_walls(&g).unwrap();
    assert!(walls.is_empty(), "flat ground: nothing to hold back");
    assert_eq!(g.levelled.walls, 0);
    // A trench from the road's edge: the ground 4 m lower from 3 m out, as far as the road
    // runs.
    let mut trenched = world.clone();
    trenched
        .terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Lower {
            center: [0.0, 600.0],
            radius_m: 597.0,
            strength_m: 4.0,
            falloff: 0.0,
        });
    let mut plain = trenched.clone();
    if let Some(f) = plain
        .entity_mut(id)
        .unwrap()
        .road_mut()
        .unwrap()
        .flatten
        .as_mut()
    {
        f.wall = None;
    }
    let g = ground(&trenched);
    let plain_g = ground(&plain);
    let walls = trenched.retaining_walls(&g).unwrap();
    assert!(!walls.is_empty());
    assert!(walls.iter().all(|w| w.road == id));
    assert!(g.levelled.walls > 100, "{}", g.levelled.walls);
    // In the trench the shoulder is held: the ground right beside the road is the natural
    // ground, where the plain road would have blended its bed out over it.
    for x in [-40.0, 0.0, 40.0] {
        // Six metres from the centre line: 3 m into the shoulder, over the trench.
        let (walled, natural, blended) = (h(&g, x, 6.0), h(&plain_g, x, 60.0), h(&plain_g, x, 6.0));
        assert!(
            (natural - h(&g, x, 0.0) + 4.0).abs() < 1e-6,
            "{x}: the trench is 4 m down"
        );
        assert!(
            (walled - natural).abs() < 1e-6,
            "{x}: {walled} vs {natural}"
        );
        assert!(
            (blended - natural).abs() > 1.0,
            "{x}: the plain road blends: {blended} vs {natural}"
        );
        assert!(
            (h(&g, x, 2.5) - h(&g, x, 0.0)).abs() < 1e-6,
            "the bed is level"
        );
    }
    // Every wall stands between the two grounds and has faces.
    let mut total = 0usize;
    for w in &walls {
        assert!(w.top() - w.bottom() > 0.0);
        let mesh = w.surface().unwrap();
        assert!(
            mesh.triangle_count() >= 4,
            "three walls and the ground at the road's side"
        );
        for p in &mesh.positions {
            assert!(p[1] >= w.bottom() - 1e-9 && p[1] <= w.top() + 1e-9, "{p:?}");
        }
        total += mesh.triangle_count();
    }
    // 139 cells along the road where the trench begins: about five triangles each.
    assert!(total > 500, "{total}");
    // The plan is counter-clockwise as the algebra counts it.
    for w in &walls {
        assert!(crate::prism::twice_signed_area(&w.plan) > 0.0);
    }
    // The shoulder is painted as dirt out to half the shoulder.
    let terrain = trenched.terrain.as_ref().unwrap();
    let dirt = terrain.layer_index("dirt").unwrap();
    for (z, painted) in [
        (3.5, true),
        (6.0, true),
        (7.9, true),
        (11.5, false),
        (0.0, false),
    ] {
        let weight = g.field.weight_at(0.0, z).unwrap();
        let share = weight.get(dirt).copied().unwrap_or(0);
        if painted {
            assert!(share > 100, "{z}: {weight:?}");
        } else {
            assert_eq!(share, 0, "{z}: {weight:?}");
        }
    }
}

#[test]
fn the_new_options_round_trip_and_bad_values_name_the_field() {
    let c: Component = serde_json::from_str(
        r#"{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {"shoulder_m": 4, "profile": "balanced", "max_grade": 6, "balance_window_m": 150, "wall": {"above_m": 2.5, "color": [0.3, 0.2, 0.1]}, "shoulder_layer": "dirt"}}"#,
    )
    .unwrap();
    let Component::Road(r) = &c else {
        panic!("not a road")
    };
    let f = r.flatten.as_ref().unwrap();
    assert_eq!(f.profile, RoadProfile::Balanced);
    assert_eq!(f.max_grade, Some(6.0));
    assert_eq!(f.balance_window_m, Some(150.0));
    assert_eq!(f.wall.as_ref().map(|w| w.above_m), Some(2.5));
    assert_eq!(f.shoulder_layer.as_deref(), Some("dirt"));
    let text = serde_json::to_string(&c).unwrap();
    assert!(text.contains(r#""profile":"balanced""#), "{text}");
    assert!(text.contains(r#""max_grade":6.0,"balance_window_m":150.0,"wall":{"above_m":2.5,"color":[0.3,0.2,0.1]},"shoulder_layer":"dirt""#), "{text}");
    // Left out: not written, and the document is as before.
    let plain: Component = serde_json::from_str(
        r#"{"type": "road", "points": [[0, 0], [10, 0]], "flatten": {"shoulder_m": 4}}"#,
    )
    .unwrap();
    let text = serde_json::to_string(&plain).unwrap();
    assert!(text.contains(r#""flatten":{"shoulder_m":4.0}}"#), "{text}");
    for absent in [
        "profile",
        "max_grade",
        "balance_window",
        "wall",
        "shoulder_layer",
    ] {
        assert!(!text.contains(absent), "{text}");
    }
    let mut world = World::new("check", 1);
    world.terrain = Some(flat(64.0, 1.0));
    let add = |world: &mut World, flatten: &str| {
        let text = format!(
            r#"{{"type": "road", "points": [[-20, 0], [20, 0]], "width_m": 4, "flatten": {flatten}}}"#
        );
        let c: Component = serde_json::from_str(&text).unwrap();
        world.add_entity(EntityDraft {
            components: vec![c],
            ..EntityDraft::default()
        })
    };
    let field_of = |r: Result<EntityId, WorldError>| match r {
        Err(WorldError::Invalid { field, .. }) => field,
        other => panic!("not refused: {other:?}"),
    };
    assert_eq!(
        field_of(add(&mut world, r#"{"shoulder_m": 4, "max_grade": 8}"#)),
        "road.flatten.max_grade"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "balance_window_m": 100}"#
        )),
        "road.flatten.balance_window_m"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "profile": "balanced", "max_grade": 0}"#
        )),
        "road.flatten.max_grade"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "profile": "balanced", "max_grade": 101}"#
        )),
        "road.flatten.max_grade"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "profile": "balanced", "balance_window_m": 7}"#
        )),
        "road.flatten.balance_window_m"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "wall": {"above_m": 0}}"#
        )),
        "road.flatten.wall.above_m"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "wall": {"above_m": 1, "color": [2, 0, 0]}}"#
        )),
        "road.flatten.wall.color[0]"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "wall": {"above_m": 1, "material": {"tint": [1, 1, 1]}}}"#
        )),
        "road.flatten.wall.material"
    );
    assert_eq!(
        field_of(add(
            &mut world,
            r#"{"shoulder_m": 4, "shoulder_layer": "wet dirt!"}"#
        )),
        "road.flatten.shoulder_layer"
    );
    // Taken: the options need no balanced profile but a grade does.
    add(&mut world, r#"{"shoulder_m": 4, "profile": "balanced"}"#).unwrap();
    add(
        &mut world,
        r#"{"shoulder_m": 4, "wall": {"above_m": 1}, "shoulder_layer": "grass"}"#,
    )
    .unwrap();
    world.validate().unwrap();
}

#[test]
fn a_layer_the_terrain_does_not_have_paints_nothing() {
    let mut world = World::new("nolayer", 1);
    world.terrain = Some(flat(128.0, 1.0));
    add(
        &mut world,
        "r",
        vec![[-40.0, 0.0], [40.0, 0.0]],
        &json!({"shoulder_m": 6, "shoulder_layer": "mud"}),
    );
    let plain = {
        let mut other = world.clone();
        if let Some(f) = other
            .entity_mut(other.find("r").unwrap())
            .unwrap()
            .road_mut()
            .unwrap()
            .flatten
            .as_mut()
        {
            f.shoulder_layer = None;
        }
        other
    };
    assert_eq!(ground(&world).field, ground(&plain).field);
    // A dirt shoulder with a real layer differs from the plain road in its weights only.
    if let Some(f) = world
        .entity_mut(world.find("r").unwrap())
        .unwrap()
        .road_mut()
        .unwrap()
        .flatten
        .as_mut()
    {
        f.shoulder_layer = Some("dirt".into());
    }
    let (a, b) = (ground(&world).field, ground(&plain).field);
    assert_eq!(a.heights(), b.heights());
    assert_ne!(a.weights(), b.weights());
    // Out of the shoulder nothing is painted.
    let dirt = world.terrain.as_ref().unwrap().layer_index("dirt").unwrap();
    assert_eq!(a.weight_at(0.0, 10.0).unwrap().get(dirt), Some(&0));
    // Half the shoulder out (the road is 6 m wide, the shoulder 6) it is all dirt.
    assert!(a.weight_at(0.0, 5.0).unwrap().get(dirt) > Some(&200));
}

#[test]
fn the_ground_of_a_walled_road_is_exact_by_tile() {
    let mut world = World::new("exact", 1);
    let mut terrain = flat(256.0, 2.0);
    terrain.edits.push(TerrainEdit::Lower {
        center: [0.0, 40.0],
        radius_m: 35.0,
        strength_m: 4.0,
        falloff: 0.0,
    });
    world.terrain = Some(terrain);
    add(
        &mut world,
        "w",
        vec![[-100.0, 0.0], [100.0, 0.0]],
        &json!({"shoulder_m": 8, "wall": {"above_m": 1}, "shoulder_layer": "dirt"}),
    );
    let before = world.clone();
    let first = ground(&world);
    let mut other = world.clone();
    if let Some(r) = other
        .entity_mut(other.find("w").unwrap())
        .unwrap()
        .road_mut()
    {
        r.points = vec![[-100.0, 2.0], [100.0, 2.0]];
    }
    let rebuilt = other.rebuild_ground(&before, &first).unwrap().unwrap();
    let whole = ground(&other);
    assert_eq!(rebuilt.field, whole.field);
    assert_eq!(rebuilt.natural, whole.natural);
}

#[test]
fn a_grid_query_of_the_junctions_is_empty_without_roads() {
    let mut world = World::new("none", 1);
    world.terrain = Some(flat(64.0, 1.0));
    assert!(world.road_junctions().is_empty());
    let g = ground(&world);
    assert!(world.retaining_walls(&g).unwrap().is_empty());
    let grid: Grid = world.terrain.as_ref().unwrap().grid().unwrap();
    assert!(grid.cols > 0);
}

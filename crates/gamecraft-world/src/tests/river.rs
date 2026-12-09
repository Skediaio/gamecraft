//! A river along a line: where it covers, how its level falls and its water runs along its
//! course (fastest in mid-stream, at a bend, at a vertex, where it crosses itself); the checks
//! of the block; the entity's frame; the file format with a river; where a way coming down meets
//! it; and a river beside the sea.

use crate::limits::{RIVER_POINTS_MAX, RIVER_WIDTH_MAX_M, WATER_FLOW_MAX_MPS};
use crate::river::{RIVER_BANK_FLOW_SHARE, River, RiverCourse, flow_profile};
use crate::water::{Water, WaterArea, depth_at, flow_at, surface_at, water_areas};
use crate::{Component, EntityDraft, Scale, Terrain, TerrainSource, World};

/// A river from (0, 0) to (100, 0): 10 m high at its source and 9 m at its mouth, 6 m wide,
/// running east at 2 m/s; its entity at the origin.
fn straight(speed: f64) -> River {
    River::new(vec![[0.0, 0.0], [100.0, 0.0]], vec![10.0, 9.0])
        .with_width(6.0)
        .with_speed(speed)
}

/// A river that turns at (40, 0) towards (70, 30): its outer bank is on the -z side of the
/// bend, 6 m wide, running at 1 m/s.
fn bent() -> River {
    River::new(
        vec![[0.0, 0.0], [40.0, 0.0], [70.0, 30.0]],
        vec![10.0, 9.8, 9.5],
    )
    .with_speed(1.0)
}

/// A river that crosses itself: its last piece runs back over its first, through (20, 0), a
/// metre lower there.
fn crossing() -> River {
    River::new(
        vec![[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, -20.0]],
        vec![10.0, 9.0, 8.0, 7.0],
    )
    .with_speed(1.0)
}

fn world_with(river: River) -> World {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "River".into(),
        components: vec![Component::Water(Water::with_river(river))],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9
}

#[test]
fn a_river_covers_half_its_width_and_its_level_falls_along_its_course() {
    let w = world_with(straight(2.0));
    let areas = water_areas(&w);
    assert_eq!(areas.len(), 1);
    let area = &areas[0];
    assert!(area.is_river() && area.outline.is_empty() && area.flow == [0.0; 2]);
    assert!(area.flows(), "a river that runs flows");
    assert_eq!(area.level, 10.0, "the level at its source");
    assert!((area.signed_area_m2() - (600.0 + std::f64::consts::PI * 9.0)).abs() < 1e-9);
    // In the river, from the source's disc to the mouth's: the level halfway is halfway.
    for x in [-2.9, 0.0, 25.0, 50.0, 75.0, 100.0, 102.9] {
        assert!(area.covers(x, 0.0), "x {x}");
    }
    for (x, z) in [
        (-3.1, 0.0),
        (50.0, 3.1),
        (50.0, -3.1),
        (103.1, 0.0),
        (120.0, 0.0),
    ] {
        assert!(!area.covers(x, z), "{x} {z}");
    }
    assert_eq!(area.level_at(50.0, 0.0), Some(9.5));
    assert_eq!(
        area.level_at(25.0, 2.0),
        Some(9.75),
        "level across the strip"
    );
    assert_eq!(area.level_at(-2.0, 0.0), Some(10.0), "the source's disc");
    assert_eq!(area.level_at(101.0, 0.0), Some(9.0), "the mouth's disc");
    assert_eq!(area.level_at(50.0, 5.0), None);
    assert!(!area.covers(f64::NAN, 0.0) && !area.covers(50.0, f64::NAN));
    assert_eq!(depth_at(&areas, 50.0, 0.0, 8.0), Some(1.5));
    assert_eq!(depth_at(&areas, 50.0, 0.0, 9.5), None, "at the surface");
    assert_eq!(depth_at(&areas, 50.0, 5.0, 0.0), None, "the bank");
    assert_eq!(surface_at(&areas, 50.0, 0.0).map(|s| s.level), Some(9.5));
    assert_eq!(surface_at(&areas, 50.0, 5.0), None);
}

#[test]
fn a_river_runs_along_its_course_fastest_mid_stream_and_a_quarter_at_the_banks() {
    let w = world_with(straight(2.0));
    let areas = water_areas(&w);
    // Mid-stream: the whole of 2 m/s, east. Half way to the bank: the profile's share. At the
    // bank: a quarter. Nowhere else.
    assert_eq!(flow_at(&areas, 50.0, 0.0), Some([2.0, 0.0]));
    let half = 2.0 * flow_profile(1.5, 3.0);
    let [fx, fz] = flow_at(&areas, 50.0, 1.5).unwrap();
    assert!(close(fx, half) && fz == 0.0, "{fx} {fz}");
    let [fx, fz] = flow_at(&areas, 50.0, -3.0).unwrap();
    assert!(
        close(fx, 2.0 * RIVER_BANK_FLOW_SHARE) && fz == 0.0,
        "the bank: {fx} {fz}"
    );
    assert_eq!(flow_at(&areas, 50.0, 3.1), None);
    // At the source and the mouth the water still runs along the course.
    let [fx, fz] = flow_at(&areas, -2.0, 0.0).unwrap();
    assert!(
        close(fx, 2.0 * flow_profile(2.0, 3.0)) && fz == 0.0,
        "{fx} {fz}"
    );
    // A river that does not run is still water: it covers, and carries nothing.
    let still = water_areas(&world_with(straight(0.0)));
    assert!(!still[0].flows());
    assert_eq!(flow_at(&still, 50.0, 0.0), Some([0.0, 0.0]));
    assert_eq!(depth_at(&still, 50.0, 0.0, 0.0), Some(9.5));
}

#[test]
fn at_a_bend_the_water_downstream_counts_and_the_course_is_followed_exactly() {
    let areas = water_areas(&world_with(bent()));
    let area = &areas[0];
    // A point of the outer bank beyond both cross-sections of the bend (41, -2.5): both pieces
    // are as near; the downstream one says the water turns with the river, at the bend's level.
    let place = area.river.as_ref().unwrap().place(41.0, -2.5).unwrap();
    assert!(close(place.level, 9.8), "{}", place.level);
    assert!(
        close(place.along[0], std::f64::consts::FRAC_1_SQRT_2)
            && close(place.along[1], std::f64::consts::FRAC_1_SQRT_2)
    );
    let [fx, fz] = flow_at(&areas, 41.0, -2.5).unwrap();
    let speed = flow_profile(7.25f64.sqrt(), 3.0);
    assert!(
        close(fx, std::f64::consts::FRAC_1_SQRT_2 * speed)
            && close(fz, std::f64::consts::FRAC_1_SQRT_2 * speed),
        "{fx} {fz}"
    );
    // Exactly on the vertex: in the water, at its level, along the piece that leaves it.
    let place = area.river.as_ref().unwrap().place(40.0, 0.0).unwrap();
    assert!(place.across_m == 0.0 && close(place.level, 9.8));
    assert_eq!(area.level_at(40.0, 0.0), Some(9.8));
    let [fx, fz] = flow_at(&areas, 40.0, 0.0).unwrap();
    assert!(
        close(fx, std::f64::consts::FRAC_1_SQRT_2) && close(fz, std::f64::consts::FRAC_1_SQRT_2),
        "{fx} {fz}"
    );
    // On the inside of the bend the first piece is the nearer, and says its own level.
    assert!(close(area.level_at(39.5, 1.0).unwrap(), 9.8025));
    let place = area.river.as_ref().unwrap().place(39.5, 1.0).unwrap();
    assert!(close(place.along[0], 1.0) && place.along[1] == 0.0);
    // The end of the course is a disc too, at the mouth's level.
    assert_eq!(area.level_at(72.0, 32.0), Some(9.5));
    assert!(!area.covers(74.0, 34.0));
    // The length of the course and the area of its strip.
    let course = area.river.as_ref().unwrap();
    assert!(close(course.length_m(), 40.0 + 30.0 * 2f64.sqrt()));
    assert!(
        (course.area_m2() - (course.length_m() * 6.0 + std::f64::consts::PI * 9.0)).abs() < 1e-9
    );
    let (lo, hi) = course.bounds().unwrap();
    assert_eq!(lo, [-3.0, -3.0]);
    assert!((hi[0] - 73.0).abs() < 1e-9 && (hi[1] - 33.0).abs() < 1e-9);
}

#[test]
fn where_a_river_crosses_itself_the_downstream_branch_counts() {
    let areas = water_areas(&world_with(crossing()));
    // (20, 0) is the middle of the last piece and of the first: the last, downstream and
    // 2 m lower there, counts, and its water runs back along it.
    let place = surface_at(&areas, 20.0, 0.0).unwrap();
    assert!(close(place.level, 7.5), "{}", place.level);
    let expected = [-40.0 / 3200f64.sqrt(), -40.0 / 3200f64.sqrt()];
    assert!(
        close(place.flow[0], expected[0]) && close(place.flow[1], expected[1]),
        "{:?}",
        place.flow
    );
    // Beside the crossing itself the downstream branch is the nearer of the two, a diagonal
    // away; a point on the first piece a stretch before the crossing is the first piece's.
    assert!((surface_at(&areas, 20.0, 2.5).unwrap().level - 7.53125).abs() < 1e-9);
    assert!((surface_at(&areas, 10.0, 1.0).unwrap().level - 9.75).abs() < 1e-9);
    // Every answer is a number, whatever is asked of the crossing.
    for (x, z) in [
        (20.0, 0.0),
        (20.0, 1e-9),
        (19.9999999, 0.0),
        (40.0, 20.0),
        (0.0, -20.0),
    ] {
        let s = surface_at(&areas, x, z).unwrap();
        assert!(
            s.level.is_finite() && s.flow.iter().all(|f| f.is_finite()),
            "{x} {z}"
        );
    }
}

#[test]
fn a_river_is_checked_and_its_faults_name_the_field() {
    let mut w = World::new("w", 1);
    let mut add = |river: River| {
        w.add_entity(EntityDraft {
            name: "River".into(),
            components: vec![Component::Water(Water::with_river(river))],
            ..EntityDraft::default()
        })
    };
    let two = || vec![[0.0, 0.0], [10.0, 0.0]];
    assert!(add(straight(0.0)).is_ok());
    assert!(add(River::new(two(), vec![5.0, -5.0]).with_width(RIVER_WIDTH_MAX_M)).is_ok());
    assert!(
        add(River::new(two(), vec![5.0, 5.0])).is_ok(),
        "a level may stay"
    );
    assert!(add(straight(WATER_FLOW_MAX_MPS)).is_ok());
    let long: Vec<[f64; 2]> = (0..=RIVER_POINTS_MAX).map(|i| [i as f64, 0.0]).collect();
    let many = long.iter().map(|_| 1.0).collect();
    for (river, needles) in [
        (
            River::new(vec![[0.0, 0.0]], vec![1.0]),
            &["water.river.points", "1 points", "2 to 256"][..],
        ),
        (
            River::new(Vec::new(), Vec::new()),
            &["water.river.points", "0 points"][..],
        ),
        (
            River::new(long, many),
            &["water.river.points", "257 points"][..],
        ),
        (
            River::new(two(), vec![1.0]),
            &["water.river.levels_m", "1 heights", "one per point"][..],
        ),
        (
            River::new(two(), vec![1.0, 2.0, 3.0]),
            &["water.river.levels_m", "3 heights"][..],
        ),
        (
            straight(2.0).with_width(0.0),
            &["water.river.width_m", "0", "0.1 to 500"][..],
        ),
        (
            straight(2.0).with_width(501.0),
            &["water.river.width_m", "501"][..],
        ),
        (
            straight(-0.5),
            &["water.river.speed_mps", "-0.5", "0 to 20"][..],
        ),
        (straight(20.5), &["water.river.speed_mps", "20.5"][..]),
        (
            River::new(vec![[0.0, 0.0], [1e7, 0.0]], vec![1.0, 1.0]),
            &["water.river.points[1][0]"][..],
        ),
        (
            River::new(vec![[0.0, 0.0], [1.0, 0.0]], vec![2e6, 1.0]),
            &["water.river.levels_m[0]", "2000000"][..],
        ),
        (
            River::new(vec![[0.0, 0.0], [0.0, 0.0]], vec![1.0, 1.0]),
            &["water.river.points[1]", "0 m from"][..],
        ),
        (
            River::new(
                vec![[0.0, 0.0], [10.0, 0.0], [10.0, 0.005]],
                vec![3.0, 2.0, 2.0],
            ),
            &["water.river.points[2]", "0.005 m from", "0.01 m apart"][..],
        ),
        (
            River::new(two(), vec![1.0, 1.5]),
            &["water.river.levels_m[1]", "1.5", "at most 1"][..],
        ),
        (
            River::new(
                vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]],
                vec![5.0, 4.0, 4.5],
            ),
            &["water.river.levels_m[2]", "4.5", "at most 4"][..],
        ),
    ] {
        let e = add(river).unwrap_err().to_string();
        for n in needles {
            assert!(e.contains(n), "`{n}` not in `{e}`");
        }
    }
    assert_eq!(w.entity_count(), 4, "nothing was added");
    // A river is not an area too: an outline, a level or a flow beside it is refused.
    let mut both = |water: Water| {
        w.add_entity(EntityDraft {
            name: "Both".into(),
            components: vec![Component::Water(water)],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string()
    };
    let mut water = Water::with_river(straight(1.0));
    water.outline = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let e = both(water);
    assert!(e.contains("water.outline") && e.contains("not both"), "{e}");
    let mut water = Water::with_river(straight(1.0));
    water.level_m = 0.5;
    let e = both(water);
    assert!(
        e.contains("water.level_m") && e.contains("river.levels_m"),
        "{e}"
    );
    let mut water = Water::with_river(straight(1.0));
    water.flow = [1.0, 0.0];
    let e = both(water);
    assert!(
        e.contains("water.flow") && e.contains("river.speed_mps"),
        "{e}"
    );
    assert_eq!(w.entity_count(), 4);
}

#[test]
fn a_river_follows_its_entity_s_frame_and_moves_with_it() {
    let mut w = World::new("w", 1);
    let id = w
        .add_entity(EntityDraft {
            name: "River".into(),
            position: [100.0, 50.0, -20.0],
            rotation_y_deg: 90.0,
            scale: Scale::per_axis(2.0, 1.0, 2.0),
            components: vec![Component::Water(Water::with_river(
                River::new(vec![[0.0, 0.0], [10.0, 0.0]], vec![3.0, 1.0]).with_width(3.0),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let areas = water_areas(&w);
    let course = areas[0].river.as_ref().unwrap();
    // Local x, scaled 2 and turned 90 degrees, is world -z: from (100, -20) to (100, -40),
    // falling from 53 to 51; the width takes the middle of the scale, 2 here.
    assert_eq!(course.points.len(), 2);
    assert!(
        (course.points[0][0] - 100.0).abs() < 1e-9 && (course.points[0][2] + 20.0).abs() < 1e-9
    );
    assert!(
        (course.points[1][0] - 100.0).abs() < 1e-9 && (course.points[1][2] + 40.0).abs() < 1e-9
    );
    assert!((course.points[1][1] - 51.0).abs() < 1e-9);
    assert!((course.width_m - 6.0).abs() < 1e-9);
    assert!(areas[0].covers(102.0, -30.0) && areas[0].covers(102.9, -30.0));
    assert!(!areas[0].covers(103.1, -30.0));
    assert!((areas[0].level_at(100.0, -30.0).unwrap() - 52.0).abs() < 1e-9);
    // Moving the entity moves its river; a level scaled along y falls further.
    w.place_entity(id, [0.0, 5.0, 0.0], 0.0).unwrap();
    let areas = water_areas(&w);
    assert!(areas[0].covers(0.0, 0.0) && !areas[0].covers(100.0, -30.0));
    w.entity_mut(id).unwrap().scale.y = 4.0;
    let areas = water_areas(&w);
    // Halfway: the average of 5 + 3 x 4 and 5 + 1 x 4.
    assert!((areas[0].level_at(10.0, 0.0).unwrap() - 13.0).abs() < 1e-9);
    // An entity whose course does not lie within the coordinate limit has no surface.
    w.place_entity(id, [0.0, 1e6, 0.0], 0.0).unwrap();
    assert!(water_areas(&w).is_empty());
}

#[test]
fn a_river_round_trips_through_the_file_and_leaves_areas_as_they_were() {
    let json = serde_json::to_string(&Component::Water(Water::with_river(River::new(
        vec![[0.0, 0.0], [10.0, 0.0]],
        vec![2.0, 1.5],
    ))))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","river":{"points":[[0.0,0.0],[10.0,0.0]],"levels_m":[2.0,1.5]}}"#
    );
    // The default width is left out, as a still speed is.
    let wide = River::new(vec![[0.0, 0.0], [100.0, 0.0]], vec![10.0, 9.0])
        .with_width(8.0)
        .with_speed(1.5);
    let json = serde_json::to_string(&Component::Water(Water::with_river(wide))).unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","river":{"points":[[0.0,0.0],[100.0,0.0]],"levels_m":[10.0,9.0],"width_m":8.0,"speed_mps":1.5}}"#
    );
    let json = serde_json::to_string(&Component::Water(Water::with_river(straight(0.0)))).unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","river":{"points":[[0.0,0.0],[100.0,0.0]],"levels_m":[10.0,9.0]}}"#
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"water","river":{"points":[[0,0],[10,0],[10,10]],"levels":[1,1,0]}}"#
        )
        .is_err(),
        "levels_m is the field's name"
    );
    let parsed: Component = serde_json::from_str(
        r#"{"type":"water","river":{"points":[[0,0],[10,0]],"levels_m":[1,0.5],"speed_mps":1}}"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        Component::Water(Water::with_river(
            River::new(vec![[0.0, 0.0], [10.0, 0.0]], vec![1.0, 0.5]).with_speed(1.0)
        ))
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"water","river":{"points":[[0,0]],"levels_m":[1]}}"#
        )
        .is_ok()
    );
    // A world with a river round-trips, and a world of areas keeps its text.
    let w = world_with(bent());
    let text = w.to_json().unwrap();
    assert!(
        text.contains(r#""river""#) && !text.contains("outline"),
        "{text}"
    );
    assert_eq!(&World::from_json(&text).unwrap(), &w);
    // A world of areas keeps its text.
    let mut plain = World::new("w", 1);
    plain
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [0.0, 1.0, 0.0],
            components: vec![Component::Water(
                Water::new(
                    0.5,
                    vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
                )
                .with_flow([1.0, 0.0]),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = plain.to_json().unwrap();
    assert!(
        text.contains("\"outline\"") && !text.contains("river"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap().to_json().unwrap(), text);
}

#[test]
fn a_way_coming_down_meets_a_river_where_it_reaches_its_surface_there() {
    let course = RiverCourse::new(vec![[0.0, 10.0, 0.0], [100.0, 9.0, 0.0]], 6.0, 2.0);
    // Straight down at x = 50: the surface is 9.5 m up there.
    let p = course
        .crossing([50.0, 12.0, 0.0], [50.0, 7.0, 0.0], None)
        .unwrap();
    assert!(
        close(p[0], 50.0) && close(p[1], 9.5) && close(p[2], 0.0),
        "{p:?}"
    );
    // A slanted way: the level falls along the way, and is met where the two lines cross.
    let p = course
        .crossing([40.0, 12.0, 0.0], [60.0, 7.0, 0.0], None)
        .unwrap();
    assert!(
        (p[0] - 50.0).abs() < 1e-8 && (p[1] - 9.5).abs() < 1e-8,
        "{p:?}"
    );
    // Over the bank, a way that does not go down, one that starts in the water, and one that
    // ends above the surface: none.
    assert!(
        course
            .crossing([50.0, 12.0, 5.0], [50.0, 7.0, 5.0], None)
            .is_none()
    );
    assert!(
        course
            .crossing([50.0, 8.0, 0.0], [50.0, 12.0, 0.0], None)
            .is_none()
    );
    assert!(
        course
            .crossing([50.0, 9.4, 0.0], [50.0, 7.0, 0.0], None)
            .is_none()
    );
    assert!(
        course
            .crossing([50.0, 12.0, 0.0], [50.0, 9.6, 0.0], None)
            .is_none()
    );
    assert!(
        course
            .crossing([500.0, 12.0, 0.0], [500.0, 0.0, 0.0], None)
            .is_none()
    );
    assert!(
        course
            .crossing([f64::NAN, 12.0, 0.0], [50.0, 7.0, 0.0], None)
            .is_none()
    );
    // The source's disc is water at its level, and beyond it is nothing.
    let p = course
        .crossing([-2.0, 12.0, 0.0], [-2.0, 7.0, 0.0], None)
        .unwrap();
    assert!((p[1] - 10.0).abs() < 1e-8, "{p:?}");
    assert!(
        course
            .crossing([-4.0, 12.0, 0.0], [-4.0, 7.0, 0.0], None)
            .is_none()
    );
    // Over ground above the surface the water does not count, as for an area.
    let terrain = Terrain::new(256.0, 2.0, TerrainSource::Flat { height_m: 9.6 });
    let field = terrain.build().unwrap();
    assert!(
        course
            .crossing([50.0, 12.0, 0.0], [50.0, 7.0, 0.0], Some(&field))
            .is_none()
    );
    let terrain = Terrain::new(256.0, 2.0, TerrainSource::Flat { height_m: 8.0 });
    let field = terrain.build().unwrap();
    let p = course
        .crossing([50.0, 12.0, 0.0], [50.0, 7.0, 0.0], Some(&field))
        .unwrap();
    assert!((p[1] - 9.5).abs() < 1e-8, "{p:?}");
    // A river that crosses itself is asked without a fault: the way meets the lower branch,
    // the surface that counts there.
    let w = world_with(crossing());
    let course = water_areas(&w)[0].river.clone().unwrap();
    let p = course
        .crossing([20.0, 12.0, 0.0], [20.0, 5.0, 0.0], None)
        .unwrap();
    assert!((p[1] - 7.5).abs() < 1e-8 && p[0] == 20.0, "{p:?}");
}

#[test]
fn a_sea_and_a_river_count_the_higher_surface_at_each_point() {
    let mut w = world_with(straight(2.0));
    w.add_entity(EntityDraft {
        name: "Sea".into(),
        position: [0.0, 9.2, 0.0],
        components: vec![Component::Water(Water::default())],
        ..EntityDraft::default()
    })
    .unwrap();
    let areas = water_areas(&w);
    assert_eq!(areas.len(), 2);
    // Upstream the river is above the sea and counts; downstream it is below it and the sea
    // counts, still as it is.
    let s = surface_at(&areas, 50.0, 0.0).unwrap();
    assert!(s.area.is_river() && close(s.level, 9.5) && s.flow == [2.0, 0.0]);
    let s = surface_at(&areas, 90.0, 0.0).unwrap();
    assert!(!s.area.is_river() && close(s.level, 9.2) && s.flow == [0.0; 2]);
    assert_eq!(depth_at(&areas, 90.0, 0.0, 0.0), Some(9.2));
    // Off the river the sea is water everywhere.
    assert_eq!(flow_at(&areas, 50.0, 50.0), Some([0.0; 2]));
    // Every point asked of the two answers with a number.
    for x in [-10.0, 0.0, 50.0, 80.0, 100.0, 110.0, 1e5] {
        let s = surface_at(&areas, x, 0.0).unwrap();
        assert!(s.level.is_finite() && s.flow.iter().all(|f| f.is_finite()));
    }
    // A WaterArea built by hand, as a navigation test does, is an area without a river.
    let plain = WaterArea {
        entity: crate::EntityId(7),
        level: 1.0,
        outline: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        flow: [0.0; 2],
        visibility_m: crate::limits::WATER_VISIBILITY_DEFAULT_M,
        river: None,
    };
    assert!(!plain.is_river() && plain.covers(0.2, 0.2) && plain.level_near(9.0, 9.0) == 1.0);
}

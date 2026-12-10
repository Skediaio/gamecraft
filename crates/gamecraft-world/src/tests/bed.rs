//! A river's bed (`river.bed`): the ground under a river follows the profile across its width
//! in closed form, on flat and on sloping ground, along a course that bends and where the river
//! narrows; the cut never raises the ground; where two rivers meet the deeper cut counts; a
//! world without a bed is what it was, text and ground; a road is levelled before a river
//! cuts; what is refused names the field; the entity's frame; the file format; too much work;
//! and a rebuild gives the bits of the whole build.

use crate::limits::RIVER_BED_WORK_MAX;
use crate::river::{River, RiverBed};
use crate::sculpt::PaintRule;
use crate::water::depth_at;
use crate::{
    Component, EntityDraft, EntityId, GridHeights, Ground, Road, RoadFlatten, Scale, Shape,
    ShapeKind, Terrain, TerrainEdit, TerrainLayer, TerrainSource, Water, World, water_areas,
};

/// The tangent of 20 degrees.
const TAN_20: f64 = 0.363_970_234_266_202_34;

/// A flat terrain of `size` metres at `cell` metre cells, `height` metres high.
fn flat(size: f64, cell: f64, height: f64) -> Terrain {
    Terrain::new(size, cell, TerrainSource::Flat { height_m: height })
}

/// A terrain of `size` metres at `cell` metre cells rising towards +z at 20 degrees
/// (`height = z * tan(20 degrees)`).
fn rising(size: f64, cell: f64) -> Terrain {
    let h = size / 2.0 * TAN_20;
    Terrain::new(
        size,
        cell,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(vec![-h, -h, h, h]),
        },
    )
}

/// A river along x from one side of any terrain here to the other, its surface at `level`, 6 m
/// wide, that cuts a bed `depth` deep with banks of one in two and a blend of 2 m.
fn brook(depth: f64, level: f64) -> River {
    River::new(vec![[-200.0, 0.0], [200.0, 0.0]], vec![level, level])
        .with_width(6.0)
        .with_bed(RiverBed::new(depth))
}

/// A world of `terrain` with one river, on its entity "River" at the origin.
fn with(terrain: Terrain, river: River) -> World {
    let mut world = World::new("brook", 1);
    world.terrain = Some(terrain);
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            components: vec![Component::Water(Water::with_river(river))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

fn ground(world: &World) -> Ground {
    world.build_ground().unwrap().unwrap()
}

fn world_natural(world: &World) -> crate::HeightField {
    world.terrain.as_ref().unwrap().build().unwrap()
}

fn id(world: &World) -> EntityId {
    world.find("River").unwrap()
}

fn river_mut(world: &mut World) -> &mut River {
    world
        .entity_mut(id(world))
        .unwrap()
        .water_mut()
        .unwrap()
        .river
        .as_mut()
        .unwrap()
}

/// `a` and `b` as the `f32` sample keeps them: within a part in a million (a height of a
/// hundred metres is kept to ten microns).
fn close(a: f64, b: f64, what: &str) {
    assert!(
        (a - b).abs() <= 1e-6 * b.abs().max(1.0),
        "{what}: {a} against {b}"
    );
}

/// The profile of a bed written out as the design says it, across the river at a sample whose
/// ground is `before`: the surface less the depth over the flat of the bed (up to
/// `half - depth * slope` from the centre line), rising in a straight line to the surface at
/// the bank (`half`), then, where the ground stands above the surface, down to it over the
/// blend with a smoothstep. Never a fill.
fn profile(
    level: f64,
    depth: f64,
    slope: f64,
    half: f64,
    blend: f64,
    across: f64,
    before: f64,
) -> f64 {
    let flat = (half - depth * slope).max(0.0);
    let target = if across >= half {
        level
    } else if across <= flat {
        level - depth
    } else {
        level - depth * (half - across) / (half - flat)
    };
    if before <= target {
        return before;
    }
    if across >= half + blend {
        return before;
    }
    if across <= half {
        return target;
    }
    let t = (across - half) / blend;
    before - (before - target) * (1.0 - t * t * (3.0 - 2.0 * t))
}

#[test]
fn the_ground_under_a_river_with_a_bed_follows_its_profile_across() {
    // A meadow 1 m above the river's surface. The river is 6 m wide and 1 m deep over its
    // centre line, with banks of one in two: the bed is flat 1 m down out to 1 m from the
    // centre line, rises in a straight line to the water's edge 3 m out (the ground meets the
    // surface there), and comes back up to the meadow over the 2 m blend beyond.
    let world = with(flat(64.0, 1.0, 1.0), brook(1.0, 0.0));
    let g = ground(&world);
    assert!(g.natural.is_some(), "the terrain's own field is kept");
    for x in [-30.0, 0.0, 30.0] {
        for (z, want) in [
            (0.0, -1.0),
            (1.0, -1.0),
            (2.0, -0.5),
            (3.0, 0.0),
            (4.0, 0.5),
            (5.0, 1.0),
            (6.0, 1.0),
        ] {
            for side in [1.0, -1.0] {
                close(
                    g.field.height_at(x, side * z).unwrap(),
                    want,
                    &format!("({x}, {})", side * z),
                );
            }
        }
    }
    // Beyond the bank and the blend, and one sample further, not one bit moved.
    let natural = world_natural(&world);
    let (cell, min) = (g.field.cell_m(), g.field.min());
    for row in 0..g.field.rows() {
        let z = min[1] + row as f64 * cell;
        if z.abs() <= 6.0 {
            continue;
        }
        for col in 0..g.field.cols() {
            assert_eq!(g.field.sample(col, row), natural.sample(col, row));
        }
        assert_eq!(g.field.weight_at(0.0, z), natural.weight_at(0.0, z));
    }
    // What it did is counted: one river, the 65 columns of the terrain over the 7 rows of its
    // bed and banks, and the 2 rows of its blend.
    assert_eq!(g.levelled.rivers, 1, "{:?}", g.levelled);
    assert_eq!(g.levelled.roads, 0);
    assert_eq!((g.levelled.samples, g.levelled.changed), (65 * 9, 65 * 9));
    assert_eq!(
        g.natural.as_deref().unwrap().height_at(0.0, 0.0).unwrap(),
        1.0
    );
    // The water is as deep as the bed: 1 m in mid-stream, half a metre over the bank.
    let areas = water_areas(&world);
    let deep = g.field.height_at(0.0, 0.0).unwrap();
    assert_eq!(depth_at(&areas, 0.0, 0.0, deep), Some(1.0));
    let bank = g.field.height_at(0.0, 2.0).unwrap();
    assert_eq!(depth_at(&areas, 0.0, 2.0, bank), Some(0.5));
}

#[test]
fn the_cut_is_never_a_fill_and_on_sloping_ground_it_is_in_the_upper_bank_only() {
    // Ground rising towards +z at 20 degrees, a river along x with its surface at 0, 1 m deep
    // over its centre line. On the high side (+z) the bed is cut as the profile says, bank and
    // blend; on the low side (-z) the ground is below the bed where it slopes away, and stays.
    let world = with(rising(64.0, 1.0), brook(1.0, 0.0));
    let natural = world_natural(&world);
    let g = ground(&world);
    let at = |z: f64| g.field.height_at(0.0, z).unwrap();
    for z in -6..=6 {
        let z = f64::from(z);
        let want = profile(0.0, 1.0, 2.0, 3.0, 2.0, z.abs(), z * TAN_20);
        close(at(z), want, &format!("z = {z}"));
    }
    // In numbers: on the upper bank z = 1 is the flat of the bed, a metre under the surface
    // whatever the slope was; z = 2 half way up; at z = 4 (the blend) half way back to the
    // slope; at z = 5 the slope again, to the bit.
    close(at(1.0), -1.0, "the flat");
    close(at(2.0), -0.5, "the upper bank");
    close(at(3.0), 0.0, "the water's edge");
    close(at(4.0), 2.0 * TAN_20, "half way back at z = 4");
    assert_eq!(
        g.field.sample(32, 32 + 5),
        natural.sample(32, 32 + 5),
        "the slope at z = 5, to the bit"
    );
    // The lower bank: the ground was already under the bed from 2 m out, and not one bit of it
    // is raised.
    for r in [32 - 2, 32 - 3, 32 - 4, 32 - 5] {
        assert_eq!(g.field.sample(32, r), natural.sample(32, r), "row {r}");
    }
    // A river whose whole bed lies above the ground cuts nothing, and nothing is counted.
    let low = with(flat(64.0, 1.0, -5.0), brook(1.0, 0.0));
    let g = ground(&low);
    let low_natural = world_natural(&low);
    assert_eq!(*g.field, low_natural);
    assert_eq!((g.levelled.samples, g.levelled.changed), (0, 0));
}

#[test]
fn a_narrow_river_has_a_v_for_a_bed_and_one_that_narrows_follows_its_width_there() {
    // 2 m wide and 1 m deep with banks of one in two: too narrow for a flat, so a V from the
    // centre line to the water's edge 1 m out.
    let narrow = River::new(vec![[-200.0, 0.0], [200.0, 0.0]], vec![0.0, 0.0])
        .with_width(2.0)
        .with_bed(RiverBed::new(1.0));
    let world = with(flat(32.0, 0.5, 0.0), narrow);
    let g = ground(&world);
    for (across, want) in [(0.0, -1.0), (0.5, -0.5), (1.0, 0.0), (1.5, 0.0)] {
        for side in [1.0, -1.0] {
            close(
                g.field.height_at(0.0, side * across).unwrap(),
                want,
                &format!("across {across}"),
            );
        }
    }
    // A steeper bank (one for one) of the same river leaves a flat half a metre wide.
    let steep = River::new(vec![[-200.0, 0.0], [200.0, 0.0]], vec![0.0, 0.0])
        .with_width(2.0)
        .with_bed(RiverBed::new(1.0).with_bank_slope(0.5));
    let world = with(flat(32.0, 0.5, 0.0), steep);
    let g = ground(&world);
    for (across, want) in [(0.0, -1.0), (0.5, -1.0), (1.0, 0.0)] {
        close(
            g.field.height_at(0.0, across).unwrap(),
            want,
            &format!("steep, across {across}"),
        );
    }
    // 8 m wide at its ends and 2 m at the middle point of its course, over a meadow 1 m above
    // the surface: at every sample the bed is the profile of the width there, which goes in a
    // straight line between the points.
    let narrowing = River::new(
        vec![[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]],
        vec![0.0, 0.0, 0.0],
    )
    .with_width(8.0)
    .with_widths(vec![None, Some(2.0), None])
    .with_bed(RiverBed::new(1.0));
    let world = with(flat(200.0, 1.0, 1.0), narrowing);
    let g = ground(&world);
    let course = water_areas(&world)[0].river.clone().unwrap();
    for x in [-80.0_f64, -40.0, -10.0, 0.0, 10.0, 40.0, 80.0] {
        // Half the width at x: 1 at the middle, 4 two hundred metres out.
        let half = 4.0 - 3.0 * (1.0 - x.abs() / 200.0);
        let place = course.place(x, 0.0).unwrap();
        assert!((place.half_width_m - half).abs() < 1e-9, "{place:?}");
        for z in -9..=9 {
            let z = f64::from(z);
            let want = profile(0.0, 1.0, 2.0, half, 2.0, z.abs(), 1.0);
            close(
                g.field.height_at(x, z).unwrap(),
                want,
                &format!("({x}, {z})"),
            );
        }
    }
    // In numbers, at the samples of the 1 m cells. Narrow in the middle (half 1): a V, 1 m
    // deep in mid-stream, up at 1 m, and half way back to the meadow at 2 m.
    let at = |x: f64, z: f64| g.field.height_at(x, z).unwrap();
    for across in [0.0, 1.0, 2.0, 3.0] {
        let want = profile(0.0, 1.0, 2.0, 1.0, 2.0, across, 1.0);
        close(at(0.0, across), want, &format!("(0, {across})"));
    }
    close(at(0.0, 0.5), -0.5, "half way up the V, on the mesh");
    // At x = -80 (half 2.2): a flat 0.2 m either side of the centre line (so only the sample of
    // the centre line is on it), three fifths of the way up at 1 m out, the bank at 2, and
    // the blend back to the meadow over 2.2 to 4.2.
    for across in [0.0, 1.0, 2.0, 3.0, 4.0, 5.0] {
        let want = profile(0.0, 1.0, 2.0, 2.2, 2.0, across, 1.0);
        close(at(-80.0, across), want, &format!("(-80, {across})"));
    }
    close(at(-80.0, 0.0), -1.0, "the flat at the centre line");
    close(at(-80.0, 1.0), -0.6, "three fifths of the way up");
    close(
        at(-80.0, 0.5),
        -0.8,
        "half way between two samples, on the mesh",
    );
}

#[test]
fn a_river_that_bends_cuts_its_bed_along_its_course() {
    // From (0, 10) east to (40, 9.8), then south to (40, 40) at 9.5, over a meadow 10 m high.
    let river = River::new(
        vec![[0.0, 0.0], [40.0, 0.0], [40.0, 40.0]],
        vec![10.0, 9.8, 9.5],
    )
    .with_width(6.0)
    .with_bed(RiverBed::new(1.0));
    let world = with(flat(160.0, 1.0, 10.0), river);
    let g = ground(&world);
    // On the second leg, at z = 20, the surface is half way between 9.8 and 9.5.
    let level = 9.65;
    let at = |x: f64| g.field.height_at(x, 20.0).unwrap();
    for (x, want) in [
        (40.0, level - 1.0),
        (41.0, level - 1.0),
        (39.0, level - 1.0),
        (42.0, level - 0.5),
        (38.0, level - 0.5),
        (43.0, level),
        (37.0, level),
        (44.0, 10.0 - (10.0 - level) * 0.5),
        (36.0, 10.0 - (10.0 - level) * 0.5),
        (45.0, 10.0),
        (35.0, 10.0),
    ] {
        close(at(x), want, &format!("x = {x}"));
    }
    // And on the first leg, at x = 20, where the surface is 9.9.
    let at = |z: f64| g.field.height_at(20.0, z).unwrap();
    for (z, want) in [(0.0, 8.9), (2.0, 9.4), (3.0, 9.9), (5.0, 10.0)] {
        for side in [1.0, -1.0] {
            close(at(side * z), want, &format!("z = {}", side * z));
        }
    }
    // The ground under the water is the bed wherever the water is: at every sample the water
    // covers, the ground is the profile of the piece the water reads there, including the
    // inside of the bend, where two pieces are as near.
    let areas = water_areas(&world);
    let course = areas[0].river.as_ref().unwrap();
    let natural = world_natural(&world);
    let (cell, min) = (g.field.cell_m(), g.field.min());
    let mut wet = 0;
    for row in 0..g.field.rows() {
        for col in 0..g.field.cols() {
            let (x, z) = (min[0] + col as f64 * cell, min[1] + row as f64 * cell);
            let Some(place) = course.place(x, z).filter(|p| p.across_m <= p.half_width_m) else {
                continue;
            };
            wet += 1;
            let want = profile(
                place.level,
                1.0,
                2.0,
                place.half_width_m,
                2.0,
                place.across_m,
                natural.height_at(x, z).unwrap(),
            );
            close(
                f64::from(g.field.sample(col, row).unwrap()),
                want,
                &format!("under the water at ({x}, {z})"),
            );
        }
    }
    assert!(wet > 500, "{wet} samples under the water");
}

#[test]
fn where_two_rivers_meet_the_deeper_cut_counts() {
    // Two rivers crossing at the origin over a meadow 1 m above their surfaces, at cells of
    // half a metre: one along x, 1 m deep and 6 m wide with banks of one in two (a flat 1 m
    // either side of its centre line, the water's edge 3 m out); one along z, 3 m deep and 4 m
    // wide with a bank of one in two too (a flat half a metre either side of its centre line,
    // the water's edge 2 m out). Where both reach a sample the ground is the lower of the two.
    let mut world = with(flat(64.0, 0.5, 1.0), brook(1.0, 0.0));
    let deep = River::new(vec![[0.0, -200.0], [0.0, 200.0]], vec![0.0, 0.0])
        .with_width(4.0)
        .with_bed(RiverBed::new(3.0).with_bank_slope(0.5));
    world
        .add_entity(EntityDraft {
            name: "Deep".into(),
            components: vec![Component::Water(Water::with_river(deep))],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let g = ground(&world);
    assert_eq!(g.levelled.rivers, 2, "{:?}", g.levelled);
    let at = |x: f64, z: f64| g.field.height_at(x, z).unwrap();
    // Along the shallow river's centre line (z = 0, its own bed 1 m down everywhere): the
    // deep river's flat out to half a metre either side of its centre line, two thirds of the
    // way up its bank at 1, as deep as the shallow river's own bed at 1.5, and that bed (-1)
    // from the deep river's edge at 2 m out on (the deep river cuts to its surface there, and
    // a cut never fills).
    for (x, want) in [
        (0.0, -3.0),
        (0.5, -3.0),
        (1.0, -2.0),
        (1.5, -1.0),
        (2.0, -1.0),
        (2.5, -1.0),
        (4.0, -1.0),
    ] {
        close(at(x, 0.0), want, &format!("({x}, 0)"));
    }
    // Along the deep river's bank (2 m from its centre line, where its own cut comes up to the
    // surface), across the shallow river: the shallow river's bed where it lies below the
    // surface, and its blend, which stood above it, brought down to the surface (the deep
    // river cuts to its level all along its bank, and never fills).
    for (z, want) in [
        (0.0, -1.0),
        (1.0, -1.0),
        (1.5, -0.75),
        (2.0, -0.5),
        (2.5, -0.25),
        (3.0, 0.0),
        (3.5, 0.0),
        (4.0, 0.0),
        (5.0, 0.0),
        (10.0, 0.0),
    ] {
        for side in [1.0, -1.0] {
            close(at(2.0, side * z), want, &format!("(2, {})", side * z));
        }
    }
    // And a sample in from that bank, 1.5 m from its centre line (a third of the way up: 1 m
    // down): as deep as the shallow river's bed in its middle, and deeper than its bank, its
    // edge and its blend, all along.
    for z in [0.0, 1.0, 1.5, 2.0, 3.0, 5.0, 10.0] {
        for side in [1.0, -1.0] {
            close(at(1.5, side * z), -1.0, &format!("(1.5, {})", side * z));
        }
    }
    // Away from the crossing each is itself: its profile across, to the bit of the rule.
    for (x, z, want) in [
        (10.0, 0.0, -1.0),
        (10.0, 2.0, -0.5),
        (10.0, 3.0, 0.0),
        (10.0, 4.0, 0.5),
        (10.0, 5.0, 1.0),
        (0.0, 10.0, -3.0),
        (0.5, 10.0, -3.0),
        (1.0, 10.0, -2.0),
        (1.5, 10.0, -1.0),
        (2.0, 10.0, 0.0),
        (2.5, 10.0, 0.15625),
        (3.0, 10.0, 0.5),
        (4.0, 10.0, 1.0),
    ] {
        close(at(x, z), want, &format!("({x}, {z})"));
    }
}

#[test]
fn a_world_without_a_bed_is_what_it_was() {
    // No bed: the ground is the terrain's own field, nothing else is kept, and nothing is cut.
    let mut world = with(flat(64.0, 1.0, 1.0), brook(1.0, 0.0));
    river_mut(&mut world).bed = None;
    world.validate().unwrap();
    let before = world.clone();
    let natural = world_natural(&world);
    let g = ground(&world);
    assert_eq!(*g.field, natural);
    assert!(g.natural.is_none());
    assert_eq!(g.levelled, Default::default());
    assert!(world.cutters().is_empty() && !world.has_cutters());
    assert!(world.same_ground(&before));
    // The text of a river is what it was: no `bed` where there is none, and one number with
    // the defaults.
    let plain = River::new(vec![[0.0, 0.0], [40.0, 0.0]], vec![10.0, 9.0]);
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"points":[[0.0,0.0],[40.0,0.0]],"levels_m":[10.0,9.0]}"#
    );
    let bed = plain.clone().with_bed(RiverBed::new(1.0));
    assert_eq!(
        serde_json::to_string(&bed).unwrap(),
        r#"{"points":[[0.0,0.0],[40.0,0.0]],"levels_m":[10.0,9.0],"bed":{"depth_m":1.0}}"#
    );
    let all = plain
        .clone()
        .with_bed(RiverBed::new(1.0).with_bank_slope(3.0).with_blend_m(4.0));
    assert_eq!(
        serde_json::to_string(&all).unwrap(),
        r#"{"points":[[0.0,0.0],[40.0,0.0]],"levels_m":[10.0,9.0],"bed":{"depth_m":1.0,"bank_slope":3.0,"blend_m":4.0}}"#
    );
    // Round trips: the defaults written out read as the defaults, to the bit.
    for river in [bed.clone(), all] {
        let read: River = serde_json::from_str(&serde_json::to_string(&river).unwrap()).unwrap();
        assert_eq!(read, river);
    }
    let read: River = serde_json::from_str(
        r#"{"points": [[0, 0], [40, 0]], "levels_m": [10, 9], "bed": {"depth_m": 1, "bank_slope": 2.0, "blend_m": 2.0}}"#,
    )
    .unwrap();
    assert_eq!(read, bed);
    // A document with a river and no bed keeps its text, and one with a bed reads back.
    let mut doc = World::new("plain", 1);
    doc.terrain = Some(flat(64.0, 1.0, 0.0));
    for river in [plain.clone(), bed.clone()] {
        let mut d = doc.clone();
        d.add_entity(EntityDraft {
            name: "River".into(),
            components: vec![Component::Water(Water::with_river(river.clone()))],
            ..EntityDraft::default()
        })
        .unwrap();
        let text = d.to_json().unwrap();
        assert_eq!(text.contains("bed"), river.bed.is_some(), "{text}");
        let read = World::from_json(&text).unwrap();
        assert_eq!(read.to_json().unwrap(), text);
    }
    // A change that is no change to the ground: the river's speed.
    let mut faster = world.clone();
    river_mut(&mut faster).speed_mps = 2.0;
    assert!(faster.same_ground(&world));
    // The bed is one.
    river_mut(&mut faster).bed = Some(RiverBed::new(1.0));
    assert!(!faster.same_ground(&world));
    let same = faster.clone();
    river_mut(&mut faster).bed = Some(RiverBed::new(1.5));
    assert!(!faster.same_ground(&same));
    assert!(faster.has_cutters());
    let same = faster.clone();
    river_mut(&mut faster).speed_mps = 3.0;
    assert!(faster.same_ground(&same), "the speed moves no ground");
    // An entity that is neither a road nor a river, added or removed, moves no ground either:
    // the ground of the step before is still the ground.
    let plain = faster.clone();
    let mut with_box = plain.clone();
    let box_id = with_box
        .add_entity(EntityDraft {
            name: "Box".into(),
            ..EntityDraft::default()
        })
        .unwrap();
    assert!(
        with_box.same_ground(&plain),
        "an entity that shapes no ground, added"
    );
    with_box.remove_entity(box_id);
    assert!(with_box.same_ground(&plain), "and removed");
    // The river itself, removed, is another ground.
    with_box.remove_entity(id(&with_box));
    assert!(!with_box.same_ground(&plain), "the river removed");
}

#[test]
fn a_road_is_levelled_first_and_the_river_cuts_its_bed_out_of_what_the_road_made() {
    // Ground rising towards +z at 20 degrees. A road along z through the origin levels the
    // ground to its profile (0 there); a river along x crosses it, its surface at 0 and 1 m
    // deep. The crossing is cut after the road: 1 m under the surface, water a metre deep.
    let mut world = with(rising(256.0, 2.0), brook(1.0, 0.0));
    let mut road = Road::new(vec![[0.0, -120.0], [0.0, 120.0]]);
    road.width_m = 6.0;
    road.flatten = Some(RoadFlatten::new(4.0, None));
    let road_id = world
        .add_entity(EntityDraft {
            name: "Road".into(),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let g = ground(&world);
    assert_eq!(
        (g.levelled.roads, g.levelled.rivers),
        (1, 1),
        "{:?}",
        g.levelled
    );
    let at = |x: f64, z: f64| g.field.height_at(x, z).unwrap();
    close(at(0.0, 0.0), -1.0, "the crossing is the river's");
    close(at(8.0, 0.0), -1.0, "and so is the river away from the road");
    // With the road alone the crossing is level (the road's profile at the origin).
    let mut only_road = world.clone();
    only_road.remove_entity(id(&only_road));
    let only_road = ground(&only_road);
    close(
        only_road.field.height_at(0.0, 0.0).unwrap(),
        0.0,
        "the road alone",
    );
    let mut only_river = world.clone();
    only_river.remove_entity(road_id);
    let only_river = ground(&only_river);
    // Away from the river the ground is the road's, to the bit; away from the road it is the
    // river's, to the bit.
    assert_eq!(
        g.field.height_at(0.0, 20.0).unwrap(),
        only_road.field.height_at(0.0, 20.0).unwrap()
    );
    assert_eq!(
        g.field.height_at(20.0, 1.0).unwrap(),
        only_river.field.height_at(20.0, 1.0).unwrap()
    );
    assert_ne!(
        g.field.height_at(0.0, 0.0).unwrap(),
        only_road.field.height_at(0.0, 0.0).unwrap(),
        "cut after the road, not levelled over"
    );
}

#[test]
fn the_bed_round_trips_and_bad_values_name_the_field() {
    let c: Component = serde_json::from_str(
        r#"{"type": "water", "river": {"points": [[0, 0], [10, 0]], "levels_m": [1, 0], "bed": {"depth_m": 0.5, "bank_slope": 1.5}}}"#,
    )
    .unwrap();
    let Component::Water(w) = &c else {
        panic!("not a water: {c:?}")
    };
    let bed = w.river.as_ref().unwrap().bed.as_ref().unwrap();
    assert_eq!((bed.depth_m, bed.bank_slope, bed.blend_m), (0.5, 1.5, 2.0));
    // `null` is no bed.
    let c: Component = serde_json::from_str(
        r#"{"type": "water", "river": {"points": [[0, 0], [10, 0]], "levels_m": [1, 0], "bed": null}}"#,
    )
    .unwrap();
    let Component::Water(w) = &c else {
        panic!("not a water: {c:?}")
    };
    assert!(w.river.as_ref().unwrap().bed.is_none());
    // A missing depth, one that is not a number and a key that does not exist are errors that
    // say so.
    for (text, needle) in [
        (
            r#"{"type": "water", "river": {"points": [[0, 0], [10, 0]], "levels_m": [1, 0], "bed": {"bank_slope": 1}}}"#,
            "missing field `depth_m`",
        ),
        (
            r#"{"type": "water", "river": {"points": [[0, 0], [10, 0]], "levels_m": [1, 0], "bed": {"depth_m": "deep"}}}"#,
            "expected f64",
        ),
        (
            r#"{"type": "water", "river": {"points": [[0, 0], [10, 0]], "levels_m": [1, 0], "bed": {"depth_m": 1, "slope": 2}}}"#,
            "unknown field `slope`",
        ),
        (
            r#"{"type": "water", "river": {"points": [[0, 0], [10, 0]], "levels_m": [1, 0], "bed": 1}}"#,
            "RiverBed",
        ),
    ] {
        let e = serde_json::from_str::<Component>(text)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(e.contains(needle), "{text}: {e}");
    }
    // The ranges: refused by the world, naming the field, the value and the range.
    let mut world = World::new("ranges", 1);
    for (bed, field, value) in [
        (RiverBed::new(-0.5), "water.river.bed.depth_m", "-0.5"),
        (
            RiverBed::new(crate::limits::RIVER_BED_DEPTH_MAX_M + 1.0),
            "water.river.bed.depth_m",
            "1001",
        ),
        (RiverBed::new(f64::NAN), "water.river.bed.depth_m", "NaN"),
        (
            RiverBed::new(1.0).with_bank_slope(0.05),
            "water.river.bed.bank_slope",
            "0.05",
        ),
        (
            RiverBed::new(1.0).with_bank_slope(f64::INFINITY),
            "water.river.bed.bank_slope",
            "inf",
        ),
        (
            RiverBed::new(1.0).with_bank_slope(101.0),
            "water.river.bed.bank_slope",
            "101",
        ),
        (
            RiverBed::new(1.0).with_blend_m(-1.0),
            "water.river.bed.blend_m",
            "-1",
        ),
        (
            RiverBed::new(1.0).with_blend_m(1001.0),
            "water.river.bed.blend_m",
            "1001",
        ),
    ] {
        let mut river = brook(bed.depth_m, 0.0);
        river.bed = Some(bed.clone());
        // The river itself is refused as it is added, naming the field, the value and the
        // range.
        let e = world
            .add_entity(EntityDraft {
                components: vec![Component::Water(Water::with_river(river))],
                ..EntityDraft::default()
            })
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(e.contains(field) && e.contains(value), "{e}");
        // And read from a document (a number that is not finite cannot be written as JSON:
        // serde writes `null` for it, and the text is refused as a number that is missing).
        if !bed.depth_m.is_finite() || !bed.bank_slope.is_finite() {
            continue;
        }
        let doc = serde_json::json!({
            "gamecraft": 1,
            "name": "ranges",
            "entities": [
                {"id": 1, "position": [0, 0, 0], "components": [
                    {"type": "water", "river": serde_json::to_value(brook(0.0, 0.0).with_bed(bed)).unwrap()}
                ]}
            ]
        });
        let e = World::from_json(&doc.to_string())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(e.contains(field) && e.contains(value), "{e}");
    }
    // The ends of the ranges are taken: 0 and the caps.
    for bed in [
        RiverBed::new(0.0),
        RiverBed::new(crate::limits::RIVER_BED_DEPTH_MAX_M),
        RiverBed::new(1.0)
            .with_bank_slope(crate::limits::RIVER_BANK_SLOPE_MIN)
            .with_blend_m(0.0),
        RiverBed::new(1.0)
            .with_bank_slope(crate::limits::RIVER_BANK_SLOPE_MAX)
            .with_blend_m(crate::limits::RIVER_BED_BLEND_MAX_M),
    ] {
        let mut w = world.clone();
        let mut river = brook(1.0, 0.0);
        river.bed = Some(bed);
        w.add_entity(EntityDraft {
            components: vec![Component::Water(Water::with_river(river))],
            ..EntityDraft::default()
        })
        .unwrap();
        w.validate().unwrap();
    }
}

#[test]
fn a_river_that_would_cut_too_much_is_refused_by_the_world() {
    // 1024 m at 0.5 m cells (2049 x 2049 samples); a course of nine pieces across the whole
    // of it, each grown by a blend of 1000 m: far over the cap.
    let mut world = World::new("wide", 1);
    world.terrain = Some(flat(1024.0, 0.5, 0.0));
    let points: Vec<[f64; 2]> = (0..10)
        .map(|i| {
            if i % 2 == 0 {
                [-500.0 + f64::from(i), -500.0]
            } else {
                [-500.0 + f64::from(i), 500.0]
            }
        })
        .collect();
    let mut river = River::new(points, vec![0.0; 10])
        .with_width(6.0)
        .with_bed(RiverBed::new(1.0).with_blend_m(1000.0));
    let too_much = world
        .add_entity(EntityDraft {
            components: vec![Component::Water(Water::with_river(river.clone()))],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = world.validate().unwrap_err().to_string();
    assert!(text.contains("water.river.bed"), "{text}");
    assert!(
        text.contains(&format!("at most {RIVER_BED_WORK_MAX} terrain samples")),
        "{text}"
    );
    let e = world
        .validate_change(&World::new("wide", 1))
        .unwrap_err()
        .to_string();
    assert!(e.contains("water.river.bed"), "{e}");
    world.remove_entity(too_much);
    // A world read from a file is checked as a whole.
    let doc = serde_json::json!({
        "gamecraft": 1,
        "name": "wide",
        "terrain": serde_json::to_value(flat(1024.0, 0.5, 0.0)).unwrap(),
        "entities": [
            {"id": 1, "position": [0, 0, 0], "components": [
                {"type": "water", "river": serde_json::to_value(&river).unwrap()}
            ]}
        ]
    });
    let e = World::from_json(&doc.to_string()).unwrap_err();
    assert!(e.to_string().contains("water.river.bed"), "{e}");
    // With a blend it can afford it is taken.
    if let Some(bed) = river.bed.as_mut() {
        bed.blend_m = 2.0;
    }
    let mut w = World::new("wide", 1);
    w.terrain = Some(flat(1024.0, 0.5, 0.0));
    w.add_entity(EntityDraft {
        components: vec![Component::Water(Water::with_river(river))],
        ..EntityDraft::default()
    })
    .unwrap();
    w.validate().unwrap();
}

#[test]
fn the_bed_follows_the_entity_s_frame_and_scale() {
    // The river 1 m under the surface of its own frame, turned a right angle and scaled 2 on
    // every axis: the bed is 2 m deep, its blend 4 m, its banks the same slope, and the course
    // 80 m long and 12 m wide.
    let mut world = World::new("framed", 1);
    world.terrain = Some(flat(256.0, 1.0, 1.0));
    let river = River::new(vec![[0.0, 0.0], [40.0, 0.0]], vec![0.0, 0.0])
        .with_width(6.0)
        .with_bed(RiverBed::new(1.0));
    let source = [10.0, -1.0, 20.0];
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            position: source,
            rotation_y_deg: 90.0,
            scale: Scale::uniform(2.0),
            components: vec![Component::Water(Water::with_river(river))],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let cutters = world.cutters();
    assert_eq!(cutters.len(), 1);
    assert_eq!(*cutters[0].bed(), RiverBed::new(2.0).with_blend_m(4.0));
    let course = water_areas(&world)[0].river.clone().unwrap();
    let (a, b) = (course.points[0], course.points[1]);
    assert_eq!((a[0], a[1], a[2]), (10.0, -1.0, 20.0));
    // Turned a right angle: the course leaves the source along z, 80 m.
    let along = [b[0] - a[0], b[2] - a[2]];
    assert!(
        along[0].abs() < 1e-9 && (along[1].abs() - 80.0).abs() < 1e-9,
        "{along:?}"
    );
    let unit = [along[0] / 80.0, along[1] / 80.0];
    let across = [-unit[1], unit[0]];
    let g = ground(&world);
    // Half way along: the surface at -1, the bed 2 m under it over the flat (2 m either side
    // of the centre line; half the width is 6), half way up the bank at 4 and at 5, the
    // water's edge at 6, half the blend back at 8, the meadow at 10.
    let mid = [a[0] + along[0] * 0.5, a[2] + along[1] * 0.5];
    for (d, want) in [
        (0.0, -3.0),
        (2.0, -3.0),
        (4.0, -2.0),
        (5.0, -1.5),
        (6.0, -1.0),
        (8.0, 0.0),
        (10.0, 1.0),
    ] {
        for side in [1.0, -1.0] {
            let got = g
                .field
                .height_at(mid[0] + across[0] * side * d, mid[1] + across[1] * side * d)
                .unwrap();
            close(got, want, &format!("across {d}"));
        }
    }
    // The round end beyond the last point is cut too: 4 m past the mouth, 2 m over the centre
    // line's end, the bed is half way up; 20 m past it nothing moved.
    let end = [b[0] + unit[0] * 4.0, b[2] + unit[1] * 4.0];
    close(
        g.field.height_at(end[0], end[1]).unwrap(),
        -2.0,
        "the round end",
    );
    let far = [b[0] + unit[0] * 20.0, b[2] + unit[1] * 20.0];
    close(
        g.field.height_at(far[0], far[1]).unwrap(),
        1.0,
        "beyond the mouth",
    );
}

/// A change of the world in the test of a rebuild: its name, how many tiles may hold a height
/// that moved, and the change itself.
type Change = (&'static str, usize, Box<dyn Fn(&mut World)>);

/// How many tiles hold a sample whose height differs between `a` and `b`.
fn changed_tiles(a: &crate::HeightField, b: &crate::HeightField) -> usize {
    let grid = crate::sculpt::Grid {
        cols: a.cols(),
        rows: a.rows(),
        cell: a.cell_m(),
        min: a.min(),
    };
    let mut n = 0;
    for row in 0..a.tile_count()[1] {
        for col in 0..a.tile_count()[0] {
            let rect = crate::tiles::tile_rect(&grid, [col, row]);
            n += usize::from(
                rect.samples()
                    .any(|(c, r)| a.sample(c, r) != b.sample(c, r)),
            );
        }
    }
    n
}

#[test]
fn a_rebuild_gives_the_bits_of_the_whole_build() {
    // 1000 m of the 20 degree slope at 2 m cells, in 16 tiles of 128 cells (256 m), with two
    // layers and a rule that paints rock on ground steeper than 10 degrees: the flat of the
    // river's bed is grass where the slope is rock. The river lies along z = 0 from x = -120
    // to 120, 6 m wide: two tiles long. Each change names how many tiles may hold a height
    // that moved: the zones of the river as it was and as it is.
    let mut world = World::new("slope", 1);
    let mut terrain = rising(1000.0, 2.0);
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
    world.terrain = Some(terrain);
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            components: vec![Component::Water(Water::with_river(
                River::new(vec![[-120.0, 0.0], [120.0, 0.0]], vec![0.0, 0.0]).with_width(6.0),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let mut before = world.clone();
    let mut before_ground = ground(&world);
    assert!(before_ground.natural.is_none());
    let changes: Vec<Change> = vec![
        (
            "the river gets a bed",
            2,
            Box::new(move |w| {
                river_mut(w).bed = Some(RiverBed::new(2.0));
            }),
        ),
        (
            "the bed deepens",
            2,
            Box::new(move |w| {
                river_mut(w).bed = Some(RiverBed::new(3.0).with_blend_m(6.0));
            }),
        ),
        (
            "the river moves",
            4,
            Box::new(move |w| {
                river_mut(w).points = vec![[-120.0, 40.0], [120.0, 60.0]];
            }),
        ),
        (
            "a second river crosses it",
            2,
            Box::new(move |w| {
                w.add_entity(EntityDraft {
                    name: "Deep".into(),
                    components: vec![Component::Water(Water::with_river(
                        River::new(vec![[0.0, -120.0], [0.0, 120.0]], vec![0.0, 0.0])
                            .with_width(4.0)
                            .with_bed(RiverBed::new(1.0)),
                    ))],
                    ..EntityDraft::default()
                })
                .unwrap();
            }),
        ),
        (
            "the river narrows",
            2,
            Box::new(move |w| {
                river_mut(w).width_m = 8.0;
                river_mut(w).widths_m = vec![Some(8.0), Some(2.0)];
            }),
        ),
        (
            "the river's speed",
            0,
            Box::new(move |w| {
                river_mut(w).speed_mps = 1.5;
            }),
        ),
        (
            "both beds go",
            // With neither a road nor a river left the terrain's own field is the ground over the
            // zones as they were, and no weights are written again.
            4,
            Box::new(move |w| {
                let deep = w.find("Deep").unwrap();
                w.remove_entity(deep);
                river_mut(w).bed = None;
            }),
        ),
        (
            "the bed is back",
            2,
            Box::new(move |w| {
                river_mut(w).bed = Some(RiverBed::new(1.0));
            }),
        ),
    ];
    let mut exact = 0;
    for (name, tiles, change) in changes {
        change(&mut world);
        world.validate().unwrap();
        let rebuilt = world
            .rebuild_ground(&before, &before_ground)
            .unwrap()
            .unwrap();
        assert_eq!(rebuilt.tiles_total, 16, "{name}");
        // Only the tiles of the zones that went and came hold a height that moved. (The tiles
        // the rebuild says it computed again are those and the ring of them round each, whose
        // border samples' weights are written again.)
        let moved = changed_tiles(&before_ground.field, &rebuilt.field);
        assert!(
            moved <= tiles,
            "{name}: {moved} tiles hold a height that moved, at most {tiles}; computed again: {:?}",
            rebuilt.tiles
        );
        assert!(rebuilt.tiles.len() <= 16, "{name}: {}", rebuilt.tiles.len());
        let whole = ground(&world);
        assert_eq!(
            (&*rebuilt.field, rebuilt.natural.as_deref()),
            (&*whole.field, whole.natural.as_deref()),
            "{name}: a rebuild is not the whole build"
        );
        exact += 1;
        before = world.clone();
        before_ground = whole;
    }
    assert_eq!(exact, 8);
    // The last bed is the whole build's: at x = 0 the narrowed river is 5 m wide (half 2.5)
    // over the centre line at z = 50; the flat of its bed is grass where the slope is rock.
    let g = ground(&world);
    close(
        g.field.height_at(0.0, 50.0).unwrap(),
        -1.0,
        "the bed in mid-stream",
    );
    let bed = g.field.weight_at(0.0, 50.0).unwrap();
    assert!(bed[0] > 200, "grass in the bed: {bed:?}");
    let slope = g.natural.as_deref().unwrap().weight_at(0.0, 50.0).unwrap();
    assert!(slope[1] > 200, "rock on the slope: {slope:?}");
    // A sculpt edit under the river: the tile of the edit again, and the whole build's bits.
    let before = world.clone();
    let before_ground = g;
    world
        .terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Raise {
            center: [30.0, 50.0],
            radius_m: 12.0,
            strength_m: 3.0,
            falloff: 0.5,
        });
    world.validate().unwrap();
    let rebuilt = world
        .rebuild_ground(&before, &before_ground)
        .unwrap()
        .unwrap();
    assert!(
        changed_tiles(&before_ground.field, &rebuilt.field) <= 1,
        "the tile of the edit: {:?}",
        rebuilt.tiles
    );
    let whole = ground(&world);
    assert_eq!(
        (&*rebuilt.field, rebuilt.natural.as_deref()),
        (&*whole.field, whole.natural.as_deref()),
        "a sculpt edit under the river"
    );
}

#[test]
fn the_zone_of_a_river_s_bed_is_its_course_grown_by_its_reach_and_what_is_stale_follows() {
    let mut world = with(flat(128.0, 2.0, 0.0), brook(1.0, 0.0));
    river_mut(&mut world).bed = Some(RiverBed::new(1.0).with_blend_m(4.0));
    world.validate().unwrap();
    let cutters = world.cutters();
    assert_eq!(cutters.len(), 1);
    // Half the width (3) and the blend (4) round the course's box: the course runs on past
    // the terrain, from x = -200 to 200, so the zone is 414 long (207 from the origin) and
    // 7 m either side of z = 0.
    let zone = cutters[0].zone();
    assert_eq!(zone, ([-207.0, -7.0], [207.0, 7.0]));
    // Nothing changed: no zone. The bed changed: its zone as it was and as it is.
    let same = world.clone();
    assert_eq!(
        world.flattening_zones_changed(&same, &[id(&world)]).count(),
        0
    );
    let mut cut = world.clone();
    river_mut(&mut cut).bed = Some(RiverBed::new(2.0).with_blend_m(6.0));
    let zones: Vec<([f64; 2], [f64; 2])> =
        cut.flattening_zones_changed(&world, &[id(&cut)]).collect();
    assert_eq!(zones, vec![zone, ([-209.0, -9.0], [209.0, 9.0])]);
    // An entity that is no river makes no zone, however it changes.
    let mut other = world.clone();
    other
        .add_entity(EntityDraft {
            name: "Rock".into(),
            position: [0.0, 0.0, 50.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0; 3],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let rock = other.find("Rock").unwrap();
    assert_eq!(other.flattening_zones_changed(&world, &[rock]).count(), 0);
}

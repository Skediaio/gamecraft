//! A walking character is no scene change (`docs/decisions.md`, 2026-12-24, the second
//! entry, and 2026-12-25): a character that moves within its ground cell has its instance
//! written where it is in every item that draws it (its body's skinned items, its rigid gear,
//! the weapon in its hand), and one that leaves its cell has the lists of its group given as
//! a move; no list is given whole. By count for 1, 20 and 60 walkers, and by picture: walkers
//! followed, one of them out of its cell, draw as a renderer that built the world whole where
//! they stand now, with the same clock behind it, the clips and the shadows included; and the
//! frames after (back into the cell, a change of the level of detail) draw the same after
//! either history. The list of what a play moved is gone through once a sync. Whole live
//! frames of 60 walkers are measured in `tests/walkers_bench.rs`. The stills are written to
//! `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and
//! fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::soldier::*;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, Shot, WorldRenderer};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, HeightField, Model, Terrain, TerrainSource,
    Weapons, World,
};
use std::collections::BTreeMap;
use std::time::Instant;

/// The renderer's ground cell, metres: the walkers start at the middle of one each.
const CELL_M: f64 = 8.0;

/// How far a walker goes in a frame, metres: 1.2 m/s at 60 frames a second.
const STEP_M: f64 = 0.02;

/// Where walker `k` of a crowd starts: the middle of a ground cell, ten cells a row.
fn start(k: usize) -> [f64; 2] {
    let (column, row) = ((k % 10) as f64, (k / 10) as f64);
    [
        (column - 5.0) * CELL_M + CELL_M / 2.0,
        (row - 3.0) * CELL_M + CELL_M / 2.0,
    ]
}

/// `n` soldiers of the mannequin on flat ground, each with the example weapon in its right
/// hand, a rigid helmet on its head and a vest skinned on its skeleton.
fn crowd(n: usize) -> (World, HeightField, Vec<EntityId>) {
    let mut world = World::new("walkers", 1);
    let terrain = Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let field = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.35;
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &read("examples/models/example-weapon.glb")),
        (HELMET, &helmet()),
    ]));
    let ids = (0..n)
        .map(|k| {
            let [x, z] = start(k);
            let mut model = Model::of(BODY);
            model.wears = vec![vest_item(), helmet_item()];
            world
                .add_entity(EntityDraft {
                    name: format!("Walker {k}"),
                    position: [x, 0.0, z],
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Model(model),
                        Component::Weapons(Weapons {
                            slots: vec![slot("hand_r")],
                            active: 0,
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    (world, field, ids)
}

/// Every walker `steps` steps east of its start.
fn walked(world: &mut World, ids: &[EntityId], steps: f64) {
    for (k, id) in ids.iter().enumerate() {
        let [x, z] = start(k);
        world
            .place_entity(*id, [x + STEP_M * steps, 0.0, z], 0.0)
            .unwrap();
    }
}

/// The bodies of walkers: upright, walking east.
fn walking(ids: &[EntityId]) -> BTreeMap<EntityId, BodyMotion> {
    ids.iter()
        .map(|id| {
            (
                *id,
                BodyMotion {
                    velocity: [1.2, 0.0, 0.0],
                    ..body(1.0, false, 0.0)
                },
            )
        })
        .collect()
}

/// From the south over the first walkers of the first row.
fn near() -> Camera {
    let [x, z] = start(1);
    Camera {
        position: [x + 4.0, 2.2, z + 7.0],
        target: [x + 4.0, 1.0, z],
        fov_y_deg: 50.0,
    }
}

/// From so far that a model with levels of detail draws another one.
fn far() -> Camera {
    let [x, z] = start(1);
    Camera {
        position: [x + 4.0, 30.0, z + 400.0],
        target: [x + 4.0, 1.0, z],
        fov_y_deg: 50.0,
    }
}

fn small(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: 640,
        height: 360,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// 1, 20 and 60 walkers within their ground cells: after the frames that settle the levels,
/// no frame gives a list whole, and the instances written are in proportion to the walkers.
#[test]
fn walkers_within_their_cells_give_no_list() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let mut per_walker = Vec::new();
    for n in [1usize, 20, 60] {
        let (mut world, field, ids) = crowd(n);
        r.release_world();
        r.set_bodies(walking(&ids));
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        let mut t = 0.0;
        // The frames that pose the bodies first: the lists and the levels settle.
        for _ in 0..3 {
            t += 1.0 / 60.0;
            r.advance(near(), t).unwrap();
        }
        let builds = r.rebuild_count();
        let (mut lists, mut writes) = (Vec::new(), Vec::new());
        let (mut sync_ms, mut pose_ms) = (0.0, 0.0);
        for frame in 1..=30 {
            walked(&mut world, &ids, f64::from(frame));
            t += 1.0 / 60.0;
            let before = (r.instance_lists(), r.instance_writes());
            let clock = Instant::now();
            assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
            sync_ms += clock.elapsed().as_secs_f64() * 1000.0;
            let clock = Instant::now();
            r.advance(near(), t).unwrap();
            pose_ms += clock.elapsed().as_secs_f64() * 1000.0;
            lists.push(r.instance_lists() - before.0);
            writes.push(r.instance_writes() - before.1);
        }
        println!(
            "COUNT {n} walkers within their ground cells, 30 frames: lists given whole {} in \
             all, per frame {:?} to {:?}; instances written in place per frame {:?} to {:?}; \
             items {}, of them skinned {}; ms a frame (shared machine): sync {:.2}, pose {:.2}",
            lists.iter().sum::<u64>(),
            lists.iter().min().unwrap(),
            lists.iter().max().unwrap(),
            writes.iter().min().unwrap(),
            writes.iter().max().unwrap(),
            r.item_count(),
            r.skinned_items(),
            sync_ms / 30.0,
            pose_ms / 30.0,
        );
        assert_eq!(r.rebuild_count(), builds, "{n} walkers: nothing is built");
        assert_eq!(
            lists.iter().sum::<u64>(),
            0,
            "{n} walkers within their cells: no list is given whole: {lists:?}"
        );
        assert!(
            writes.iter().all(|&w| w >= n as u64 && w == writes[0]),
            "{n} walkers: every frame writes the same instances in place: {writes:?}"
        );
        per_walker.push(writes[0] as f64 / n as f64);

        // A walker that leaves its cell: the lists of its group are given as a move in that
        // frame (sorted by cell again, no change of the scene), none whole, and the frame
        // after is in place again.
        let [x, z] = start(0);
        let before = (r.instance_lists(), r.instance_list_moves());
        world
            .place_entity(ids[0], [x + CELL_M, 0.0, z], 0.0)
            .unwrap();
        t += 1.0 / 60.0;
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        r.advance(near(), t).unwrap();
        let crossing = r.instance_list_moves() - before.1;
        assert!(
            crossing > 0,
            "{n} walkers: a walker that left its cell has its lists given as a move"
        );
        assert_eq!(
            r.instance_lists(),
            before.0,
            "{n} walkers: and no list is given whole"
        );
        let before = (r.instance_lists(), r.instance_list_moves());
        world
            .place_entity(ids[0], [x + CELL_M + STEP_M, 0.0, z], 0.0)
            .unwrap();
        t += 1.0 / 60.0;
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        r.advance(near(), t).unwrap();
        assert_eq!(
            (r.instance_lists(), r.instance_list_moves()),
            before,
            "{n} walkers: and the frame after gives none"
        );
        println!(
            "COUNT {n} walkers: one leaving its cell gave {crossing} lists as a move, 0 whole"
        );
    }
    // In proportion to the walkers: a walker's count is that of the items of its level of
    // detail, so the far ones of a crowd may write fewer than the one alone.
    println!("COUNT instances written in place a walker a frame: {per_walker:?}");
    assert!(
        per_walker.iter().all(|&w| w <= per_walker[0]),
        "no walker of a crowd costs more than the one alone: {per_walker:?}"
    );
}

/// Walkers followed in place, one of them out of its ground cell on the way, draw as a whole
/// build of where they stand, the clips at the same moment; and what comes after (one leaves its cell, the level of detail changes) draws the
/// same after either history.
#[test]
fn walkers_followed_in_place_are_the_picture_of_a_whole_build() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (mut world, field, ids) = crowd(4);
    let clock = |k: u32| f64::from(k) * 0.2;

    // Followed: built where they start, then five steps of 10 cm, each with its frame.
    let mut r = gear_renderer(&adapter);
    r.set_bodies(walking(&ids));
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    r.advance(near(), clock(0)).unwrap();
    let start_picture = small(&mut r, near(), clock(0));
    let before = (r.rebuild_count(), r.instance_lists(), r.instance_writes());
    let moves = r.instance_list_moves();
    for k in 1..=5 {
        walked(&mut world, &ids, 5.0 * f64::from(k));
        if k >= 3 {
            // The second walker, in the middle of the picture, is over the edge of its cell
            // from the third step on.
            let [x, z] = start(1);
            let over = CELL_M / 2.0 + STEP_M * 5.0 * f64::from(k);
            world.place_entity(ids[1], [x + over, 0.0, z], 0.0).unwrap();
        }
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        r.advance(near(), clock(k)).unwrap();
    }
    assert_eq!(r.rebuild_count(), before.0, "following builds nothing");
    assert_eq!(r.instance_lists(), before.1, "and gives no list whole");
    assert!(
        r.instance_writes() > before.2,
        "the walkers are written in place"
    );
    assert!(
        r.instance_list_moves() > moves,
        "the one that left its cell had its lists given as a move"
    );

    // Whole: built where they stand now, with the same frames behind it.
    let mut whole = gear_renderer(&adapter);
    whole.set_bodies(walking(&ids));
    assert_eq!(whole.sync(&world, Some(&field)), Vec::<String>::new());
    whole.advance(near(), clock(0)).unwrap();
    for k in 1..=5 {
        whole.advance(near(), clock(k)).unwrap();
    }

    let same = |r: &mut WorldRenderer, whole: &mut WorldRenderer, t: f64, name: &str| {
        let followed = small(r, near(), t);
        let built = small(whole, near(), t);
        save(&format!("char-move-{name}.png"), &followed);
        let differing = differing_pixels(&followed, &built);
        if differing != 0 {
            save(&format!("char-move-{name}-whole.png"), &built);
        }
        assert_eq!(
            differing, 0,
            "{name}: the walkers followed draw as the whole build draws"
        );
        followed
    };
    let walked_picture = same(&mut r, &mut whole, clock(5), "walked");
    assert!(
        differing_pixels(&start_picture, &walked_picture) > 200,
        "the walkers moved in the picture"
    );

    // The one that left its cell comes back into it while the others walk on: its lists as a
    // move again, the others in place.
    let step = |world: &World, r: &mut WorldRenderer, whole: &mut WorldRenderer, k| {
        for each in [&mut *r, &mut *whole] {
            assert_eq!(each.sync(world, Some(&field)), Vec::<String>::new());
            each.advance(near(), clock(k)).unwrap();
        }
    };
    walked(&mut world, &ids, 30.0);
    let moves = r.instance_list_moves();
    step(&world, &mut r, &mut whole, 6);
    assert!(
        r.instance_list_moves() > moves,
        "a walker that left its cell"
    );
    same(&mut r, &mut whole, clock(6), "left-its-cell");

    // A frame from far (another level of detail where the model has one), a step there, and
    // back with a step: the lists of the levels are given again, then written in place.
    walked(&mut world, &ids, 35.0);
    for each in [&mut r, &mut whole] {
        assert_eq!(each.sync(&world, Some(&field)), Vec::<String>::new());
        each.advance(far(), clock(7)).unwrap();
    }
    walked(&mut world, &ids, 40.0);
    for each in [&mut r, &mut whole] {
        assert_eq!(each.sync(&world, Some(&field)), Vec::<String>::new());
        each.advance(far(), clock(8)).unwrap();
    }
    walked(&mut world, &ids, 45.0);
    step(&world, &mut r, &mut whole, 9);
    walked(&mut world, &ids, 50.0);
    step(&world, &mut r, &mut whole, 10);
    same(&mut r, &mut whole, clock(10), "after-far");
}

/// The list of what a play moved (put back at the next frame) is gone through once a sync for
/// the instances written in place, however many were written: sixty soldiers who shot and
/// walk cost sixty times one soldier's entries, not that times the instances written.
#[test]
fn the_list_of_what_a_play_moved_is_gone_through_once_a_sync() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let mut checked = Vec::new();
    for n in [1usize, 60] {
        let (mut world, field, ids) = crowd(n);
        r.release_world();
        r.set_bodies(walking(&ids));
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        let mut t = 0.0;
        for _ in 0..3 {
            t += 1.0 / 60.0;
            r.advance(near(), t).unwrap();
        }
        // Every soldier fires: its weapon kicks, and plays its clip where it has one.
        for (k, id) in ids.iter().enumerate() {
            let [x, z] = start(k);
            r.shot(*id, Shot::Fire, t, [x, 1.3, z - 0.6], None);
        }
        let (mut checks, mut writes) = (Vec::new(), Vec::new());
        for frame in 1..=6 {
            t += 1.0 / 60.0;
            r.advance(near(), t).unwrap();
            walked(&mut world, &ids, f64::from(frame));
            let before = (r.put_back_checks(), r.instance_writes());
            assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
            checks.push(r.put_back_checks() - before.0);
            writes.push(r.instance_writes() - before.1);
        }
        println!(
            "COUNT {n} walkers that shot: entries of the put-back list looked at per sync \
             {checks:?}, instances written in place per sync {writes:?}"
        );
        checked.push(*checks.iter().max().unwrap());
    }
    assert!(
        checked[1] <= 60 * checked[0].max(1),
        "sixty cost no more than sixty times one: {checked:?}"
    );
}

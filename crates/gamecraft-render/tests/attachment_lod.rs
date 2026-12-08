//! An attachment's levels of detail are those of its root entity's model, on a real GPU: it
//! changes level where that model does, at the root's switch distances (what the root's
//! component says, else its file's, else the rule from its size), never at those of its own
//! extent; it keeps its own draw distance, and is never drawn beyond its root. Asserted on
//! the numbers the renderer reports with a picture (`Picture::stats`), checked against what
//! the renderer submitted. The GPU test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test: unit cubes, in nodes named
//! `<object>_LOD<n>`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::lod::{LodDistances, rule, size_across};
use gamecraft_render::{
    Camera, LevelCount, ModelStats, Picture, PictureRequest, WorldRenderer, headless_gpu,
};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::{Component, EntityDraft, Model, World};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};

const RIG: &str = "models/rig.glb";
const CAP: &str = "models/cap.glb";
/// The box of the rig's finest level: three unit cubes side by side along x.
const RIG_BOX: ([f64; 3], [f64; 3]) = ([0.0, 0.0, -0.5], [3.0, 1.0, 0.5]);
/// The box of the cap's finest level: two unit cubes side by side, a tenth as large.
const CAP_BOX: ([f64; 3], [f64; 3]) = ([0.0, 0.0, -0.05], [0.2, 0.1, 0.05]);
/// The rig's socket, in the middle of its top: where the cap stands.
const TOP: [f64; 3] = [1.5, 1.0, 0.0];
/// Triangles of each level of the two models, finest first.
const RIG_TRIANGLES: [u64; 2] = [36, 12];
const CAP_TRIANGLES: [u64; 2] = [24, 12];

/// One level of a test model: a node named `name` whose mesh is `cubes` unit cubes side by
/// side along x, under the node's `scale`.
struct Level {
    name: &'static str,
    cubes: usize,
    scale: [f64; 3],
}

fn node(name: &'static str, cubes: usize, scale: [f64; 3]) -> Level {
    Level { name, cubes, scale }
}

/// Corner `corner` (0 to 5) of side `face` of the unit cube at x = `b`, standing on y = 0,
/// counter-clockwise from outside.
fn corner(face: usize, corner: usize, b: usize) -> [f32; 3] {
    let (axis, sign) = [
        (0, 0.0f32),
        (0, 1.0),
        (1, 0.0),
        (1, 1.0),
        (2, 0.0),
        (2, 1.0),
    ][face];
    let (a, c) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let (u, v) = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 0.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ][corner];
    let mut p = [0.0; 3];
    p[axis] = sign;
    p[a] = u;
    p[c] = v;
    p[0] += b as f32;
    p
}

/// A GLB without materials: the `levels` as the nodes of its scene, and a `socket_top` node
/// at `socket` when one is given.
fn glb(levels: &[Level], socket: Option<[f64; 3]>) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for l in levels {
        let offset = bin.len();
        for b in 0..l.cubes {
            for face in 0..6 {
                for k in 0..6 {
                    for v in corner(face, k, b) {
                        bin.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1,
            "componentType": 5126,
            "count": l.cubes * 36,
            "type": "VEC3",
            "min": [0.0, 0.0, -0.5],
            "max": [l.cubes, 1.0, 0.5],
        }));
        meshes.push(json!({"primitives": [{"attributes": {"POSITION": accessors.len() - 1}}]}));
        nodes.push(json!({"name": l.name, "scale": l.scale, "mesh": meshes.len() - 1}));
    }
    if let Some(at) = socket {
        nodes.push(json!({"name": "socket_top", "translation": at}));
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A world without terrain, with one entity: the rig, its levels' distances given by its
/// component when `distances` is some (`lod_distances_m`, `draw_distance_m`), and the cap on
/// its socket `top`. The sockets are the host's measurements.
fn world(distances: Option<(Vec<f64>, f64)>) -> World {
    let mut w = World::new("attachment-levels", 1);
    w.set_model_sockets(
        [(
            RIG.to_string(),
            [(
                "top".to_string(),
                Socket {
                    position: TOP,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        )]
        .into_iter()
        .collect(),
    );
    let mut rig = Model::of(RIG);
    if let Some((switch_m, draw_m)) = distances {
        rig.lod_distances_m = Some(switch_m);
        rig.draw_distance_m = Some(draw_m);
    }
    rig.attachments = vec![Attachment::new("top", CAP)];
    w.add_entity(EntityDraft {
        name: "Rig".into(),
        position: [0.0; 3],
        components: vec![Component::Model(rig)],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A camera `z` metres in front of the socket, looking at it, 60 degrees.
fn looking_from(z: f64) -> Camera {
    Camera {
        position: [TOP[0], TOP[1], z],
        target: TOP,
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Triangles the view pass submits with nothing but the sky: the base every model adds to.
fn baseline(r: &mut WorldRenderer, camera: Camera) -> u64 {
    r.sync(&World::new("sky", 1), None);
    picture(r, camera).stats.forward_triangles
}

/// The row of `asset` in the models of a picture.
fn row<'a>(p: &'a Picture, asset: &str) -> &'a ModelStats {
    p.stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| {
            panic!(
                "{asset} is not among the models of the picture: {:?}",
                p.stats.models
            )
        })
}

/// The row of the file's level `k` (nothing drawn when the row is missing).
fn level(list: Vec<LevelCount>, k: usize) -> LevelCount {
    list.iter()
        .find(|l| l.level == k)
        .copied()
        .unwrap_or(lc(k, 0, 0))
}

/// The row of the file's level `level`.
fn lc(level: usize, instances: usize, triangles: u64) -> LevelCount {
    LevelCount {
        level,
        instances,
        triangles,
    }
}

/// The rows of the cap's two levels when it draws at `drawn` (none: nothing drawn).
fn cap_rows(drawn: Option<usize>) -> Vec<LevelCount> {
    (0..2)
        .map(|k| match drawn {
            Some(at) if at == k => lc(k, 1, CAP_TRIANGLES[k]),
            _ => lc(k, 0, 0),
        })
        .collect()
}

/// One picture of a case: from how far the camera looks (`z`, metres), the level the rig
/// draws at (`rig`) and the cap's (`cap`: `None` when it is not drawn, beyond its own draw
/// distance).
#[derive(Clone, Copy)]
struct View {
    z: f64,
    rig: usize,
    cap: Option<usize>,
}

/// Whether two lists of distances agree, each to within a millionth.
fn near(list: &[f64], want: &[f64]) -> bool {
    list.len() == want.len()
        && list
            .iter()
            .zip(want)
            .all(|(a, b)| (a - b).abs() <= 1e-6 * b.abs().max(1.0))
}

#[test]
fn an_attachment_changes_level_where_its_root_s_model_does() {
    // What the rule says of each model on its own, from its extent: the cap, a tenth of the
    // rig, would change level at under a metre and vanish within sixty.
    let (rig_rule, cap_rule): (LodDistances, LodDistances) = (
        rule(size_across(RIG_BOX.0, RIG_BOX.1), 2),
        rule(size_across(CAP_BOX.0, CAP_BOX.1), 2),
    );
    assert!(
        cap_rule.switch_m[0] < 1.0 && cap_rule.draw_m < 60.0,
        "{cap_rule:?}"
    );
    assert!(rig_rule.switch_m[0] > 10.0, "{rig_rule:?}");
    // Per rig: whether its component gives its distances (30 m and 120 m; else its rule's),
    // and the pictures taken of it.
    let cases: [(bool, &[View]); 2] = [
        (
            true,
            &[
                View {
                    z: 10.0,
                    rig: 0,
                    cap: Some(0),
                },
                View {
                    z: 50.0,
                    rig: 1,
                    cap: Some(1),
                },
                View {
                    z: 100.0,
                    rig: 1,
                    cap: None,
                },
            ],
        ),
        (
            false,
            &[
                View {
                    z: 5.0,
                    rig: 0,
                    cap: Some(0),
                },
                View {
                    z: 20.0,
                    rig: 1,
                    cap: Some(1),
                },
            ],
        ),
    ];
    for (given, views) in cases {
        let Some((_gpu, mut r)) = renderer() else {
            return;
        };
        r.provide_asset(
            RIG,
            glb(
                &[node("Rig_LOD0", 3, [1.0; 3]), node("Rig_LOD1", 1, [1.0; 3])],
                Some(TOP),
            ),
        );
        r.provide_asset(
            CAP,
            glb(
                &[
                    node("Cap_LOD0", 2, [0.1; 3]),
                    node("Cap_LOD1", 1, [0.08; 3]),
                ],
                None,
            ),
        );
        let w = world(given.then(|| (vec![30.0], 120.0)));
        let base = baseline(&mut r, looking_from(views[0].z));
        assert_eq!(r.sync(&w, None), Vec::<String>::new(), "given {given}");
        // The rig's ends: its component's, else its rule's. The cap's: the rig's first (it
        // changes level with the rig), then its own draw distance, the nearer of its rule's
        // and the rig's.
        let rig_ends: Vec<f64> = if given {
            vec![30.0, 120.0]
        } else {
            rig_rule.ends_m()
        };
        let cap_ends: Vec<f64> = vec![rig_ends[0], cap_rule.draw_m.min(rig_ends[1])];
        for view in views {
            let View {
                z,
                rig: rig_level,
                cap: cap_level,
            } = *view;
            let p = picture(&mut r, looking_from(z));
            let (rig, cap) = (row(&p, RIG), row(&p, CAP));
            assert_eq!((rig.instances, cap.instances), (1, 1));
            assert_eq!(
                (rig.drawn, cap.drawn),
                (1, usize::from(cap_level.is_some())),
                "from {z} m, given {given}: {rig:?} {cap:?}"
            );
            assert!(
                near(&rig.own_until_m, &rig_ends),
                "from {z} m, given {given}: the rig's ends are {:?}, not {:?}",
                rig_ends,
                rig.own_until_m
            );
            assert_eq!(
                level(rig.levels.clone(), rig_level),
                lc(rig_level, 1, RIG_TRIANGLES[rig_level]),
                "from {z} m, given {given}: the rig"
            );
            assert_eq!(
                cap.levels,
                cap_rows(cap_level),
                "from {z} m, given {given}: the cap changes level where the rig does, at \
                 {:.1} m, not at its own rule's {:.1} m",
                rig_ends[0],
                cap_rule.switch_m[0]
            );
            assert!(
                near(&cap.own_until_m, &cap_ends),
                "from {z} m, given {given}: the cap's ends are {:?} (it changes level with \
                 the rig, and is drawn no farther than its own rule's {:.1} m nor its rig's), \
                 not {:?}",
                cap_ends,
                cap_rule.draw_m,
                cap.own_until_m
            );
            // A cell's merged mesh does not stretch an attachment towards its take-over: its
            // ends are its own, as an attachment without levels always was.
            assert_eq!(
                cap.until_m, cap.own_until_m,
                "from {z} m, given {given}: {cap:?}"
            );
            // Never beyond its root, the far levels' margins included.
            assert!(
                cap.until_m.last().copied() <= rig.until_m.last().copied(),
                "from {z} m, given {given}: {:?} {:?}",
                cap.until_m,
                rig.until_m
            );
            // What the renderer submitted in the view: the levels that drew, no more.
            let submitted = RIG_TRIANGLES[rig_level] + cap_level.map_or(0, |k| CAP_TRIANGLES[k]);
            assert_eq!(
                p.stats.forward_triangles,
                base + submitted + p.stats.hlod.triangles,
                "from {z} m, given {given}: {:?}",
                p.stats
            );
            assert!(
                p.problems.is_empty(),
                "from {z} m, given {given}: {:?}",
                p.problems
            );
        }
    }
}

#[test]
fn an_attachment_that_draws_as_far_as_its_root_is_drawn_where_its_own_distance_ended_it() {
    // What the rule says of the cap on its own, from its extent: it changes level at 0.85 m
    // and vanishes within sixty.
    let cap_rule: LodDistances = rule(size_across(CAP_BOX.0, CAP_BOX.1), 2);
    assert!(cap_rule.draw_m < 60.0, "{cap_rule:?}");
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(
        RIG,
        glb(
            &[node("Rig_LOD0", 3, [1.0; 3]), node("Rig_LOD1", 1, [1.0; 3])],
            Some(TOP),
        ),
    );
    r.provide_asset(
        CAP,
        glb(
            &[
                node("Cap_LOD0", 2, [0.1; 3]),
                node("Cap_LOD1", 1, [0.08; 3]),
            ],
            None,
        ),
    );
    // The rig of the other test, its distances given (30 m and 120 m), and the cap with
    // `draw_distance: "root"`: a vehicle's weapon, drawn as long as the vehicle.
    let rig: Component = serde_json::from_value(json!({
        "type": "model",
        "asset": RIG,
        "lod_distances_m": [30.0],
        "draw_distance_m": 120.0,
        "attachments": [{"socket": "top", "asset": CAP, "draw_distance": "root"}],
    }))
    .unwrap();
    let mut w = World::new("attachment-root-draw", 1);
    w.set_model_sockets(
        [(
            RIG.to_string(),
            [(
                "top".to_string(),
                Socket {
                    position: TOP,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        )]
        .into_iter()
        .collect(),
    );
    w.add_entity(EntityDraft {
        name: "Rig".into(),
        position: [0.0; 3],
        components: vec![rig],
        ..EntityDraft::default()
    })
    .unwrap();
    // From how far the camera looks, the level the rig draws at and the cap's (none: not
    // drawn). The cap goes where the rig does: at 100 m, where its own 57 m ended it before,
    // it is still drawn; at 130 m, past the rig's 120 m, neither is.
    let mut views = Vec::new();
    for (z, rig_level, cap_level) in [
        (10.0, Some(0), Some(0)),
        (50.0, Some(1), Some(1)),
        (100.0, Some(1), Some(1)),
        (130.0, None, None),
    ] {
        let sky = baseline(&mut r, looking_from(z));
        views.push((z, rig_level, cap_level, sky));
    }
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    for (z, rig_level, cap_level, sky) in views {
        let p = picture(&mut r, looking_from(z));
        let (rig, cap) = (row(&p, RIG), row(&p, CAP));
        assert_eq!(
            (rig.drawn, cap.drawn),
            (
                usize::from(rig_level.is_some()),
                usize::from(cap_level.is_some())
            ),
            "from {z} m: {rig:?} {cap:?}"
        );
        let rig_rows: Vec<LevelCount> = (0..2)
            .map(|k| match rig_level {
                Some(at) if at == k => lc(k, 1, RIG_TRIANGLES[k]),
                _ => lc(k, 0, 0),
            })
            .collect();
        assert_eq!(rig.levels, rig_rows, "from {z} m: the rig");
        assert_eq!(
            cap.levels,
            cap_rows(cap_level),
            "from {z} m: the cap changes level where the rig does"
        );
        // Its distances are the rig's: it changes level at 30 m and is drawn to 120 m.
        assert!(
            near(&cap.own_until_m, &[30.0, 120.0]),
            "from {z} m: the cap's ends are {:?}, the rig's expected",
            cap.own_until_m
        );
        assert!(
            near(&rig.own_until_m, &[30.0, 120.0]),
            "from {z} m: {rig:?}"
        );
        assert_eq!(cap.until_m, cap.own_until_m, "from {z} m: {cap:?}");
        assert!(
            cap.until_m.last().copied() <= rig.until_m.last().copied(),
            "from {z} m: never beyond its root: {:?} {:?}",
            cap.until_m,
            rig.until_m
        );
        // What the renderer submitted in the view: the levels that drew, no more.
        let submitted =
            rig_level.map_or(0, |k| RIG_TRIANGLES[k]) + cap_level.map_or(0, |k| CAP_TRIANGLES[k]);
        assert_eq!(
            p.stats.forward_triangles,
            sky + submitted + p.stats.hlod.triangles,
            "from {z} m: {:?}",
            p.stats
        );
        assert!(p.problems.is_empty(), "from {z} m: {:?}", p.problems);
    }
}

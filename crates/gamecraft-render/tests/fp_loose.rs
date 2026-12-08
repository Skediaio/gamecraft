//! A loose part of the held weapon in the first person (`docs/design/clips.md`, *Loose
//! parts*): the simulation throws a spent case out of the port of the weapon as the
//! character's body carries it, and a view through that character's eyes draws the weapon on
//! the eye's frame, somewhere else. For its first [`HANDOVER_S`] the case is drawn out of the
//! port of the weapon as the view holds it, and hands over to the simulated pose; from then on
//! it is where the simulation has it. A third-person view of the same shot, a part of another
//! character and a view that holds nothing draw every part as the simulation has it. What is
//! drawn is asked of the renderer ([`WorldRenderer::drawn_loose_parts`],
//! [`WorldRenderer::held_frame`]) and checked against the picture: the still is taken through
//! the eyes of a character whose body is left out, so the held weapon alone is in it
//! (`out/render-fp-loose-port.png`). The simulation's carried weapon follows the stance as
//! the picture does (`decisions.md`, 2026-12-08), so for a body crouched
//! (`out/render-fp-loose-crouched.png`) or lying (`out/render-fp-loose-lying.png`, 2.4 as wide
//! as high: beside the eye the weapon hides the case until it is at the edge of a picture 16
//! by 9) the two ports are a hand's width apart as well, and the case is handed over from the
//! drawn weapon as a standing body's is. The GPU test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`). The weapon is the engine's example weapon; the body is built
//! in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{DQuat, DVec3, Portable};
use gamecraft_render::held::carried as what_it_carries;
use gamecraft_render::{
    Camera, HANDOVER_MAX_M, HANDOVER_S, Held, LoosePart, Picture, PictureRequest, Shot, Thrown,
    WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_sim::{DT, Input, Sim, stance::Stance};
use gamecraft_world::attachments::Socket;
use gamecraft_world::held::HeldModels;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Model, NodeParts, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());
const BODY: &str = "models/body.glb";
const WEAPON: &str = "models/example-weapon.glb";
const W: u32 = 640;
const H: u32 = 360;
/// The width and height of a picture, in pixels.
type Size = [u32; 2];
/// The size of the standing, aimed and crouched pictures: [`W`] by [`H`], 16 by 9.
const SIZE: Size = [W, H];
/// The lying still's picture: [`H`] rows, 2.4 times as wide as high. A lying body rests its
/// weapon's sight line level with its eyes, beside them, so the case comes out of the port
/// behind the weapon: it is clear of it only five ticks after the shot, 51 degrees right of
/// the view's axis, where a picture 16 by 9 cuts it in half (on the GPU its centre on column
/// 639 of 640, so the centre of its pixels 15 px from where the case is drawn). The vertical
/// field is the same, so the weapon is drawn as in the crouched still and the picture shows
/// more to the right: the case's centre 319 px right of the middle whatever the width, its
/// far end at about column 795 of 864.
const LYING: Size = [864, H];
/// The eye of the character, level, looking north: where a view through its eyes is taken.
const EYE: [f64; 3] = [0.0, 1.65, 0.0];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn out_dir() -> PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(|| repo().join("out"), PathBuf::from)
}

fn weapon() -> Vec<u8> {
    let path = repo().join("examples/models/example-weapon.glb");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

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

/// A body of one box 1.8 m tall with `socket_rifle` at its chest, 1.5 m up and 10 cm ahead,
/// level: the weapon's frame is the body's. It is left out of every picture of this test.
fn body() -> Vec<u8> {
    let corners = |size: [f64; 3]| -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        for axis in 0..3 {
            for sign in [0.0, 1.0] {
                let (a, b) = match axis {
                    0 => (1, 2),
                    1 => (2, 0),
                    _ => (0, 1),
                };
                let corner = |u: f64, v: f64| {
                    let mut p = [0.0; 3];
                    p[axis] = sign * size[axis];
                    p[a] = (u - 0.5) * size[a];
                    p[b] = v * size[b];
                    p.map(|c| c as f32)
                };
                let (c00, c10, c11, c01) = (
                    corner(0.0, 0.0),
                    corner(1.0, 0.0),
                    corner(1.0, 1.0),
                    corner(0.0, 1.0),
                );
                let quad = if sign == 1.0 {
                    [c00, c10, c11, c00, c11, c01]
                } else {
                    [c00, c11, c10, c00, c01, c11]
                };
                out.extend(quad);
            }
        }
        out
    };
    let positions = corners([0.5, 1.8, 0.3]);
    let mut bin = Vec::new();
    for p in &positions {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"name": "body", "mesh": 0},
            {"name": "socket_rifle", "translation": [0.0, 1.5, -0.1]},
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"name": "cloth", "pbrMetallicRoughness": {
            "baseColorFactor": [0.3, 0.32, 0.28, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": positions.len(),
                       "type": "VEC3", "min": [-0.25, 0.0, -0.15], "max": [0.25, 1.8, 0.15]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// What the host measures of the two models, as it measures them: their sockets, what the
/// first person holds of them, and the weapon's named nodes (the case among them).
fn measured() -> (
    BTreeMap<String, BTreeMap<String, Socket>>,
    HeldModels,
    NodeParts,
) {
    let (mut sockets, mut held) = (BTreeMap::new(), HeldModels::new());
    for (path, bytes) in [(BODY, body()), (WEAPON, weapon())] {
        let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
        assert!(
            summary.warnings().is_empty(),
            "{path}: {:?}",
            summary.warnings()
        );
        sockets.insert(path.to_string(), summary.sockets.clone());
        if !summary.held.is_empty() {
            held.insert(path.to_string(), summary.held);
        }
    }
    let summary = gamecraft_project::inspect(&weapon(), &|_: &str| None).unwrap();
    assert!(
        summary.node_parts.contains_key("case"),
        "the case node is named"
    );
    (sockets, held, summary.node_parts)
}

/// A flat world with the ground under a character at the origin that carries the example
/// weapon on its chest socket, and a launcher that ejects the case out of `eject_port` at
/// 3 m/s on every shot; and a simulation of it.
fn scene() -> (World, gamecraft_world::HeightField, Sim, EntityId) {
    let mut world = World::new("port", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.cloud_cover = 0.0;
    let (sockets, held, nodes) = measured();
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    world.set_model_nodes([(WEAPON.to_string(), nodes)].into());
    let launcher = serde_json::from_value(serde_json::json!({
        "rate_s": 0.1, "magazine": 5, "reload_s": 1.5, "dispersion_mrad": 0,
        "ejects": {"node": "case", "socket": "eject_port", "speed_mps": 3, "spin_rps": 6,
                   "mass_kg": 0.01, "life_s": 10},
    }))
    .unwrap();
    let id = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character {
                    eye_height_m: EYE[1],
                    ..Default::default()
                }),
                Component::Launcher(launcher),
                Component::Model(Model {
                    attachments: vec![gamecraft_world::attachments::Attachment::new(
                        "rifle", WEAPON,
                    )],
                    ..Model::of(BODY)
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let sim = Sim::new(world).unwrap();
    let world = sim.world().clone();
    (world, hf, sim, id)
}

/// The loose parts of the simulation as the host hands them to the renderer
/// (`gamecraft_engine::parts_state`): the simulation's pose, and for each where it came out
/// of and how long ago.
fn loose(sim: &Sim) -> Vec<LoosePart> {
    sim.loose_parts()
        .iter()
        .map(|part| LoosePart {
            asset: part.asset.clone(),
            node: part.node.clone(),
            position: part.pose.position,
            rotation: part.pose.rotation,
            thrown: Some(Thrown {
                entity: part.entity,
                id: part.id,
                age_s: sim.tick().saturating_add(1).saturating_sub(part.born_tick) as f64 * DT,
                socket: part.outlet.socket.clone(),
                outlet: part.outlet.pose.position,
                outlet_rotation: part.outlet.pose.rotation,
            }),
        })
        .collect()
}

/// The camera of a view through the character's eyes, level.
fn eyes() -> Camera {
    Camera {
        position: EYE,
        target: [EYE[0], EYE[1], EYE[1] - 10.0],
        fov_y_deg: 70.0,
    }
}

/// The pixel (column, row from the top) a point of the world falls on in a picture of `size`
/// by `camera`.
fn pixel(size: Size, camera: &Camera, point: [f64; 3]) -> (f64, f64) {
    let [w, h] = size.map(f64::from);
    let [x, y] = camera.project(point, w / h).expect("in front");
    ((x + 1.0) * 0.5 * w, (1.0 - y) * 0.5 * h)
}

/// Whether a part drawn at `at`, turned as `rotation` says, is whole in a picture of `size` by
/// `camera`: both ends of each of the three axes of the box around it (`half`: half the box's
/// size in the part's own axes) fall inside the picture.
fn whole(size: Size, camera: &Camera, at: [f64; 3], rotation: [f64; 4], half: [f64; 3]) -> bool {
    let [w, h] = size.map(f64::from);
    let turn = DQuat::from_array(rotation);
    let [hx, hy, hz] = half;
    [[hx, 0.0, 0.0], [0.0, hy, 0.0], [0.0, 0.0, hz]]
        .into_iter()
        .all(|axis| {
            [-1.0, 1.0].into_iter().all(|sign| {
                let p = DVec3::from_array(at) + turn * DVec3::from_array(axis) * sign;
                camera.project(p.to_array(), w / h).is_some_and(|[x, y]| {
                    let (col, row) = ((x + 1.0) * 0.5 * w, (1.0 - y) * 0.5 * h);
                    (0.0..=w).contains(&col) && (0.0..=h).contains(&row)
                })
            })
        })
}

fn picture(r: &mut WorldRenderer, size: Size, camera: Camera, time_s: f64) -> Picture {
    let [w, h] = size;
    r.render(&PictureRequest {
        width: w,
        height: h,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The pixels of `a` that differ from `b` (two pictures of one size), as their count and
/// their centre (column, row).
fn differing(a: &Picture, b: &Picture) -> (u32, f64, f64) {
    let (w, h) = (a.width, a.height);
    let (mut n, mut sx, mut sy) = (0u32, 0.0, 0.0);
    for row in 0..h {
        for col in 0..w {
            let i = ((row * w + col) * 4) as usize;
            if (0..3).any(|c| a.rgba[i + c].abs_diff(b.rgba[i + c]) > 2) {
                n += 1;
                sx += f64::from(col);
                sy += f64::from(row);
            }
        }
    }
    (n, sx / f64::from(n.max(1)), sy / f64::from(n.max(1)))
}

fn save(name: &str, p: &Picture) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (DVec3::from_array(a) - DVec3::from_array(b)).length()
}

/// How far two pixels are apart.
fn apart(x: f64, y: f64, other: (f64, f64)) -> f64 {
    (x - other.0).phypot(y - other.1)
}

/// From `b` to `a`.
fn moved_by(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The first frame of the handover in which the case is clear of the weapon: the still.
struct Still {
    /// Ticks after the shot.
    step: usize,
    shot: Picture,
    /// Where the case is drawn, and where the simulation has it.
    drawn: [f64; 3],
    simulated: [f64; 3],
    /// The case's pixels, and their centre.
    n: u32,
    cx: f64,
    cy: f64,
    /// Where the drawn case projects.
    at: (f64, f64),
}

/// A shot fired in the first person: the case is drawn where the drawn weapon throws it (the
/// simulated case moved by the distance from the body's port to the drawn one), and that move
/// fades over [`HANDOVER_S`]; from then on the case is where the simulation has it, bit for
/// bit. Another view, another character's part and a view holding nothing draw it where the
/// simulation has it.
#[test]
fn a_case_leaves_the_port_of_the_held_weapon_and_hands_over_to_the_simulation() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(W, H);
    r.provide_asset(BODY, body());
    r.provide_asset(WEAPON, weapon());
    let (world, hf, mut sim, walker) = scene();
    let port: Socket = world
        .model_sockets(WEAPON)
        .unwrap()
        .get("eject_port")
        .expect("the example weapon has the port")
        .clone();
    // One shot: the simulation throws the case from the port of the weapon on the body; the
    // step it was thrown in flew it one tick (5 cm at 3 m/s).
    sim.set_input(
        walker,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(walker, Input::default()).unwrap();
    assert_eq!(sim.take_fired().len(), 1);
    assert_eq!(sim.loose_parts().len(), 1, "{:?}", sim.problems());
    assert_eq!(
        sim.out_nodes()[&walker],
        ["case"],
        "the model's own case is out"
    );
    let thrown = sim.loose_parts()[0].clone();
    assert_eq!(thrown.outlet.socket, "eject_port");
    // The port on the body: the socket of the body, 1.5 m up and 10 cm ahead, and the port
    // 2 cm right of the weapon's origin and 15.5 cm up.
    let outlet = thrown.outlet.pose.position;
    assert!(
        distance(outlet, [0.02, 1.655, -0.2]) < 1e-3,
        "where the simulation had the port: {outlet:?}"
    );

    // The first person, the weapon at the hip: the renderer set up as the window sets it up
    // after the tick, with the shot's kick and clip from the shot's time.
    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.set_held(Some(Held::settled(false)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let shot_s = 1.0 - DT;
    r.shot(walker, Shot::Fire, shot_s, [0.0, 1.62, -0.6], None);
    r.set_out_nodes(sim.out_nodes());
    r.set_loose_parts(Vec::new());
    let _ = picture(&mut r, SIZE, eyes(), 1.0);
    // Where the weapon is drawn, and its port there.
    let frame = r
        .held_frame()
        .expect("the weapon is drawn on the held frame");
    let drawn_port = frame
        .transform_point3(DVec3::from_array(port.position))
        .to_array();
    let carried = what_it_carries(&world, world.entity(walker).unwrap()).unwrap();
    assert_eq!(
        carried.weapon.path(),
        ["rifle"],
        "the weapon on the body is the one held"
    );
    // The two ports are 14 cm apart: at the hip the weapon's origin is 14 cm right, 20 cm low
    // and 10 cm ahead of where the chest socket carries it, and that is what the handover
    // has to hide.
    let offset = moved_by(drawn_port, outlet);
    let offset_m = DVec3::from_array(offset).length();
    println!("the port on the body {outlet:?}; the port as drawn {drawn_port:?}");
    assert!(
        offset_m > 0.1,
        "the drawn port is away from the body's: {offset_m} m"
    );

    // The handover, tick by tick from the shot. Each frame is compared with the same frame
    // without the case (the same kick, clip and flash): what differs is the case.
    let mut still: Option<Still> = None;
    let mut lines: Vec<String> = Vec::new();
    let mut handed_over = String::new();
    for step in 1..=9 {
        if step > 1 {
            sim.step(1);
        }
        let age_s = step as f64 * DT;
        let at_s = 1.0 + (step - 1) as f64 * DT;
        r.set_loose_parts(Vec::new());
        let without = picture(&mut r, SIZE, eyes(), at_s);
        r.set_loose_parts(loose(&sim));
        let with = picture(&mut r, SIZE, eyes(), at_s);
        let case = &r.drawn_loose_parts()[0];
        let simulated = sim.loose_parts()[0].pose.position;
        let (n, cx, cy) = differing(&with, &without);
        let drawn_at = pixel(SIZE, &eyes(), case.position);
        let simulated_at = pixel(SIZE, &eyes(), simulated);
        let moved = distance(case.position, drawn_port);
        // What is left of the move: the share of the handover times the ports' distance.
        let faded = (1.0 - case.handover) * offset_m;
        let off_by = (DVec3::from_array(moved_by(case.position, simulated))
            - DVec3::from_array(offset))
        .length();
        let line = format!(
            "{step} ticks after the shot (age {age_s:.4} s, handover {:.3}): drawn {:?}, {:.3} m from the drawn port; simulated {:?}, {:.3} m from it; the drawn is the simulated moved by the ports' offset, short of the whole move by {:.4} m; {n} pixels, centred ({cx:.1}, {cy:.1}); the drawn case projects to ({:.1}, {:.1}), the simulated one to ({:.1}, {:.1})",
            case.handover,
            case.position,
            moved,
            simulated,
            distance(simulated, drawn_port),
            off_by,
            drawn_at.0,
            drawn_at.1,
            simulated_at.0,
            simulated_at.1,
        );
        lines.push(line.clone());
        println!("{line}");
        if step == 1 {
            // The tick after the shot: the simulated case moved by the ports' offset, short
            // of the whole move by what has faded of it (5 %); that is one tick's flight from
            // a seat 2 cm inside the port, so under 4 cm beyond the drawn port, against the
            // 12 cm the simulation's place is away from it.
            assert_eq!(case.id, Some(thrown.id));
            assert!(case.handover > 0.9, "{}", case.handover);
            assert!(
                off_by <= faded + 1e-9,
                "{off_by} m, more than the {faded} m that faded"
            );
            assert!(
                moved <= 0.04,
                "{moved} m from the drawn port: {:?}",
                case.position
            );
            assert!(
                distance(simulated, drawn_port) > 0.1,
                "the simulation's place is away from the drawn port"
            );
        }
        if still.is_none() && n >= 20 {
            still = Some(Still {
                step,
                shot: with,
                drawn: case.position,
                simulated,
                n,
                cx,
                cy,
                at: drawn_at,
            });
        }
        if age_s >= HANDOVER_S {
            // Handed over: the simulated pose, bit for bit.
            handed_over = format!(
                "the handover over, {step} ticks after the shot ({age_s:.4} s): drawn {:?}, simulated {simulated:?}, handover {}",
                case.position, case.handover
            );
            assert_eq!(case.position, simulated, "handed over to the simulation");
            assert_eq!(case.handover, 0.0);
        }
    }

    // The still: the first frame the case is clear of the weapon (`out/render-fp-loose-port.png`,
    // the held weapon alone: the body is left out of a view through its eyes). The port is on
    // the weapon's right, away from the eye at the hip, so the case shows once it has left
    // the receiver's silhouette. Its pixels are about where the renderer says it draws it.
    let Still {
        step,
        shot,
        drawn,
        simulated,
        n,
        cx,
        cy,
        at: drawn_at,
    } = still.expect("the case leaves the weapon and shows in the picture within the handover");
    let simulated_at = pixel(SIZE, &eyes(), simulated);
    let port_at = pixel(SIZE, &eyes(), drawn_port);
    let still_line = format!(
        "the still, {step} ticks after the shot ({:.4} s): the port as drawn {drawn_port:?}, on the pixel ({:.1}, {:.1}); the case drawn {drawn:?}, on the pixel ({:.1}, {:.1}); the simulated case {simulated:?}, on the pixel ({:.1}, {:.1}); {n} pixels differ from the same frame without the case, centred on ({cx:.1}, {cy:.1})",
        step as f64 * DT,
        port_at.0,
        port_at.1,
        drawn_at.0,
        drawn_at.1,
        simulated_at.0,
        simulated_at.1,
    );
    println!("{still_line}");
    println!("{handed_over}");
    let mut text = format!(
        "the port on the body {outlet:?}; the port as drawn {drawn_port:?}\n{}\n{still_line}\n{handed_over}\n",
        lines.join("\n")
    );
    save("render-fp-loose-port.png", &shot);
    assert!(
        apart(cx, cy, drawn_at) <= 6.0,
        "({cx:.1}, {cy:.1}) against {drawn_at:?}"
    );

    // The third person of the same shot: the case is where the simulation has it now.
    let simulated = sim.loose_parts()[0].pose.position;
    r.set_hidden_character(None);
    r.set_held(None);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let from_the_side = Camera {
        position: [3.0, 2.0, 1.0],
        target: [0.0, 1.5, -0.2],
        fov_y_deg: 50.0,
    };
    let _ = picture(&mut r, SIZE, from_the_side, 1.0 + 9.0 * DT);
    let case = &r.drawn_loose_parts()[0];
    assert_eq!(
        case.position, simulated,
        "as the simulation has it from outside"
    );
    assert_eq!(case.handover, 0.0);
    assert!(
        r.held_frame().is_none(),
        "nothing is drawn on the held frame"
    );

    // Another character's part in the first person, and the first person holding nothing:
    // where the simulation has them.
    r.set_hidden_character(Some(walker));
    r.set_held(Some(Held::settled(false)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let mut other = loose(&sim);
    other[0].thrown.as_mut().unwrap().entity = EntityId(99);
    r.set_loose_parts(other);
    let _ = picture(&mut r, SIZE, eyes(), 1.0 + 10.0 * DT);
    assert_eq!(
        r.drawn_loose_parts()[0].position,
        simulated,
        "another character's"
    );
    assert_eq!(r.drawn_loose_parts()[0].handover, 0.0);
    r.set_held(None);
    r.set_loose_parts(loose(&sim));
    let _ = picture(&mut r, SIZE, eyes(), 1.0 + 11.0 * DT);
    assert_eq!(
        r.drawn_loose_parts()[0].position,
        simulated,
        "nothing held: as the simulation has it"
    );
    assert_eq!(r.drawn_loose_parts()[0].handover, 0.0);
    assert!(
        r.held_frame().is_none(),
        "nothing is drawn on the held frame"
    );
    text.push_str(&format!(
        "the third person, another character's part and a view holding nothing: the case drawn {simulated:?}, as the simulation has it\n"
    ));
    std::fs::create_dir_all(out_dir()).unwrap();
    std::fs::write(out_dir().join("render-fp-loose-port.txt"), text).unwrap();
    println!(
        "wrote {}",
        out_dir().join("render-fp-loose-port.txt").display()
    );
}

/// The handover is drawn from the port the view holds the weapon at, aimed as well as at the
/// hip: the same shot, aimed, has its case a tick's flight out of the aimed weapon's port,
/// 8 cm above and 10 cm ahead of the body's.
#[test]
fn aimed_the_case_leaves_the_port_of_the_weapon_as_aimed() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(W, H);
    r.provide_asset(BODY, body());
    r.provide_asset(WEAPON, weapon());
    let (world, hf, mut sim, walker) = scene();
    sim.set_input(
        walker,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(walker, Input::default()).unwrap();
    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.set_held(Some(Held::settled(true)));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    r.set_out_nodes(sim.out_nodes());
    r.set_loose_parts(loose(&sim));
    let camera = Camera {
        position: EYE,
        target: [EYE[0], EYE[1], EYE[1] - 10.0],
        fov_y_deg: gamecraft_render::held::fov_deg(70.0, gamecraft_render::held::AIM_FOV_SHARE),
    };
    let _ = picture(&mut r, SIZE, camera, 1.0);
    let frame = r.held_frame().expect("aimed, the weapon is drawn");
    let port = world
        .model_sockets(WEAPON)
        .unwrap()
        .get("eject_port")
        .unwrap();
    let drawn_port = frame
        .transform_point3(DVec3::from_array(port.position))
        .to_array();
    let case = &r.drawn_loose_parts()[0];
    let at = distance(case.position, drawn_port);
    let simulated = sim.loose_parts()[0].pose.position;
    let outlet = sim.loose_parts()[0].outlet.pose.position;
    let offset = moved_by(drawn_port, outlet);
    let faded = (1.0 - case.handover) * DVec3::from_array(offset).length();
    let off_by = (DVec3::from_array(moved_by(case.position, simulated))
        - DVec3::from_array(offset))
    .length();
    println!(
        "aimed: the port as drawn {drawn_port:?}; the case {:?}, {at:.3} m from it; the simulated {simulated:?}",
        case.position
    );
    assert!(case.handover > 0.9, "{}", case.handover);
    assert!(off_by <= faded + 1e-9, "{off_by} m against {faded} m faded");
    assert!(at <= 0.04, "{at} m from the aimed weapon's port");
    assert!(distance(simulated, drawn_port) > 0.05);
}

/// The same shot from a body the simulation has bent to the stance `stance` at
/// `stance_height` (80 ticks of it, enough for the longest way down), seen through its eyes
/// where [`Sim::eye`] puts them, holding the weapon as the view holds it for a body lying by
/// `lying`. The simulation's carried weapon follows the stance as the picture does
/// (`decisions.md`, 2026-12-08): the port where the simulation has it and the port of the
/// weapon as the view draws it are within [`HANDOVER_MAX_M`], so the case is handed over from
/// the drawn weapon's port as a standing body's is: the tick after the shot the drawn case is
/// the simulated pose moved by the distance between the two ports (short of the whole move by
/// what has faded of it), one tick's flight out of the drawn port, and once the handover is
/// over it is the simulated pose, bit for bit. The still of the first frame the case is clear
/// of the weapon is saved as `name`, with the frame by frame in a text file of that name: the
/// picture is `size`, and the case must be whole in it there, for the centre of its pixels to
/// be where the case is drawn.
fn bent(
    r: &mut WorldRenderer,
    stance: Stance,
    stance_height: f64,
    lying: f64,
    size: Size,
    name: &str,
) {
    let [w, h] = size;
    r.resize(w, h);
    let (world, hf, mut sim, walker) = scene();
    let half = world
        .model_nodes(WEAPON)
        .and_then(|nodes| nodes.get("case"))
        .and_then(|node| node.bounds)
        .map(|bounds| bounds.half())
        .expect("the host measured the box of the weapon's case node");
    let in_it = Input {
        stance,
        stance_height,
        ..Input::default()
    };
    sim.set_input(walker, in_it.clone()).unwrap();
    sim.step(80);
    sim.set_input(
        walker,
        Input {
            fire: true,
            ..in_it.clone()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(walker, in_it).unwrap();
    assert_eq!(sim.take_fired().len(), 1);
    assert_eq!(sim.loose_parts().len(), 1, "{:?}", sim.problems());
    let thrown = sim.loose_parts()[0].clone();
    assert_eq!(thrown.outlet.socket, "eject_port");
    let outlet = thrown.outlet.pose.position;
    let eye = sim
        .eye(walker)
        .expect("where the posture puts the character's eyes");
    let camera = Camera {
        position: eye,
        target: [eye[0], eye[1], eye[1] - 10.0],
        fov_y_deg: 70.0,
    };

    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.set_held(Some(Held::settled(false).lying(lying)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.shot(
        walker,
        Shot::Fire,
        1.0 - DT,
        [eye[0], eye[1], eye[2] - 0.9],
        None,
    );
    r.set_out_nodes(sim.out_nodes());
    r.set_loose_parts(Vec::new());
    let _ = picture(r, size, camera, 1.0);
    let frame = r
        .held_frame()
        .expect("the weapon is drawn on the held frame");
    let port = world
        .model_sockets(WEAPON)
        .unwrap()
        .get("eject_port")
        .expect("the example weapon has the port");
    let drawn_port = frame
        .transform_point3(DVec3::from_array(port.position))
        .to_array();
    // One weapon at two places a hand's width apart: at the hip the view draws the weapon
    // 14 cm right, 20 cm low and 10 cm ahead of where the body carries it (a lying body: not
    // low), and the simulation has the port where the body carries the weapon, bent.
    let offset = moved_by(drawn_port, outlet);
    let offset_m = DVec3::from_array(offset).length();
    println!(
        "{name}: the eye {eye:?}; the port on the body {outlet:?}; the port as drawn {drawn_port:?}, {offset_m:.3} m apart",
    );
    assert!(
        offset_m > 0.05,
        "the drawn port is away from the body's: {offset_m} m"
    );
    assert!(
        offset_m <= 0.3,
        "one weapon at two places a hand's width apart, not two weapons: {offset_m} m"
    );
    assert!(
        offset_m <= HANDOVER_MAX_M,
        "within the handover's reach, {HANDOVER_MAX_M} m: {offset_m} m"
    );

    let mut still: Option<Still> = None;
    let mut third: Option<Picture> = None;
    let mut lines: Vec<String> = Vec::new();
    let mut handed_over = String::new();
    for step in 1..=9 {
        if step > 1 {
            sim.step(1);
        }
        let age_s = step as f64 * DT;
        let at_s = 1.0 + (step - 1) as f64 * DT;
        r.set_loose_parts(Vec::new());
        let without = picture(r, size, camera, at_s);
        r.set_loose_parts(loose(&sim));
        let with = picture(r, size, camera, at_s);
        let case = &r.drawn_loose_parts()[0];
        let simulated = sim.loose_parts()[0].pose.position;
        let (n, cx, cy) = differing(&with, &without);
        let drawn_at = pixel(size, &camera, case.position);
        let in_picture = whole(size, &camera, case.position, case.rotation, half);
        let moved = distance(case.position, drawn_port);
        let faded = (1.0 - case.handover) * offset_m;
        let off_by = (DVec3::from_array(moved_by(case.position, simulated))
            - DVec3::from_array(offset))
        .length();
        let line = format!(
            "{step} ticks after the shot (age {age_s:.4} s, handover {:.3}): drawn {:?}, {:.3} m from the drawn port; simulated {:?}, {:.3} m from it; the drawn is the simulated moved by the ports' offset, short of the whole move by {:.4} m; {n} pixels, centred ({cx:.1}, {cy:.1}); the drawn case projects to ({:.1}, {:.1}); whole in the picture: {in_picture}",
            case.handover,
            case.position,
            moved,
            simulated,
            distance(simulated, drawn_port),
            off_by,
            drawn_at.0,
            drawn_at.1,
        );
        lines.push(line.clone());
        println!("{line}");
        if step == 1 {
            assert_eq!(case.id, Some(thrown.id));
            assert!(case.handover > 0.9, "{}", case.handover);
            assert!(
                off_by <= faded + 1e-9,
                "{off_by} m, more than the {faded} m that faded"
            );
            assert!(
                moved <= 0.04,
                "{moved} m from the drawn port: {:?}",
                case.position
            );
        }
        if still.is_none() && n >= 20 {
            // The still: the first frame the case is clear of the weapon. Cut by the edge of
            // the picture, the centre of its pixels is not where the case is drawn (the lying
            // case in a picture 16 by 9: 15 px from it), so there it must be whole.
            assert!(
                in_picture,
                "{name}, {step} ticks after the shot: the case is clear of the weapon but the picture, {w} by {h}, cuts it; its centre on the pixel ({:.1}, {:.1})",
                drawn_at.0, drawn_at.1
            );
            still = Some(Still {
                step,
                shot: with,
                drawn: case.position,
                simulated,
                n,
                cx,
                cy,
                at: drawn_at,
            });
        } else if step == 3 {
            third = Some(with);
        }
        if age_s >= HANDOVER_S {
            handed_over = format!(
                "the handover over, {step} ticks after the shot ({age_s:.4} s): drawn {:?}, simulated {simulated:?}, handover {}",
                case.position, case.handover
            );
            assert_eq!(case.position, simulated, "handed over to the simulation");
            assert_eq!(case.handover, 0.0);
        }
    }

    std::fs::create_dir_all(out_dir()).unwrap();
    let text = format!(
        "{name}: the eye {eye:?}; the port on the body {outlet:?}; the port as drawn {drawn_port:?}, {offset_m:.3} m apart; the picture {w} by {h}\n{}\n{handed_over}\n",
        lines.join("\n")
    );
    std::fs::write(out_dir().join(name).with_extension("txt"), text).unwrap();
    println!(
        "wrote {}",
        out_dir().join(name).with_extension("txt").display()
    );
    let Some(Still {
        step,
        shot,
        n,
        cx,
        cy,
        at: drawn_at,
        ..
    }) = still
    else {
        // The case did not show clear of the weapon in the first frames of this view: the
        // third tick's frame is the still, for whoever looks to tell why.
        println!(
            "{name}: no frame with the case clear of the weapon; the third tick's is the still"
        );
        save(
            name,
            &third.expect("the third tick after the shot was drawn"),
        );
        return;
    };
    println!("{handed_over}");
    println!(
        "{name}: the still, {step} ticks after the shot, {n} pixels centred on ({cx:.1}, {cy:.1}); the drawn case projects to ({:.1}, {:.1})",
        drawn_at.0, drawn_at.1
    );
    save(name, &shot);
    assert!(
        apart(cx, cy, drawn_at) <= 6.0,
        "({cx:.1}, {cy:.1}) against {drawn_at:?}"
    );
}

/// A body lying throws its case from the port level with its bore, where its eyes are, and
/// rests the weapon it draws at the height of its sight: the two ports are 16 cm apart (the
/// example weapon declares no sight, so the view rests its default sight line, 7 cm over its
/// origin, level with the eye, and draws its port 9 cm over the simulation's:
/// `docs/design/held-weapon.md`, *Open*), and the case leaves the weapon as the view holds it,
/// a tick's flight out of its port. Beside the eye the weapon hides the case for four ticks;
/// it comes clear 51 degrees right of the view's axis, where a picture 16 by 9 cuts it, so the
/// still is taken in [`LYING`], which holds it whole.
#[test]
fn lying_the_case_leaves_the_port_of_the_weapon_as_the_view_holds_it() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(BODY, body());
    r.provide_asset(WEAPON, weapon());
    bent(
        &mut r,
        Stance::Prone,
        1.0,
        1.0,
        LYING,
        "render-fp-loose-lying.png",
    );
}

/// A body crouched carries its port as far under its eyes as it did standing, and the view
/// draws the weapon at the hip of those eyes: 14 cm between the two ports, standing's 14, and
/// the same handover.
#[test]
fn crouched_the_case_leaves_the_port_of_the_weapon_as_the_view_holds_it() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(BODY, body());
    r.provide_asset(WEAPON, weapon());
    bent(
        &mut r,
        Stance::Crouch,
        0.5,
        0.0,
        SIZE,
        "render-fp-loose-crouched.png",
    );
}

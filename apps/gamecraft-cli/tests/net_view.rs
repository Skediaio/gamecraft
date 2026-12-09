//! A client's world on a GPU (`docs/design/networking.md`, step 3): a server's engine session
//! and a client over the loopback, the other player walking; the world the client shows (the
//! document it holds, every proxy placed at the render tick) drawn from the client's own
//! character. The picture shows the other player where the client shows it: drawn without
//! that proxy, the picture differs around the point it projects to, and nowhere else much.
//! Kept as `net-view-client.png` and `net-view-without.png` in `GAMECRAFT_OUT_DIR` (or `out/`
//! at the workspace root), to look at.
//!
//! Without an adapter the test prints one line and passes, unless `GAMECRAFT_REQUIRE_GPU=1`,
//! which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_engine::Session;
use gamecraft_net::{
    ClientId, ClientState, Hello, Link, Loopback, NetClient, NetServer, Profile, Role,
    ServerConfig, SessionConfig, capture,
};
use gamecraft_render::{
    Camera, Effects, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use serde_json::{Map, Value, json};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const FINGERPRINT: u64 = 0x000c_ea17;
const ENGINE: &str = "test-engine";

/// Flat land and two players eight metres apart, each a coloured block of a person's size.
fn world() -> (World, [EntityId; 2]) {
    let mut world = World::new("net-view", 3);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 13.0;
    let mut player = |name: &str, position: [f64; 3], color: [f32; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [0.6, 1.8, 0.6],
                        color,
                        solid: false,
                        ..Shape::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let ids = [
        player("ana", [60.0, 0.0, 60.0], [0.1, 0.2, 0.9]),
        player("ben", [60.0, 0.0, 52.0], [0.9, 0.1, 0.1]),
    ];
    (world, ids)
}

fn hello(name: &str) -> Hello {
    Hello {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        target: "native".to_string(),
        name: name.to_string(),
        role: Role::Player,
        token: 0,
    }
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The pixels whose channels differ by more than `threshold`: their count and the mean of
/// their positions.
fn difference(a: &Picture, b: &Picture, threshold: u8) -> (usize, [f64; 2]) {
    let w = a.width as usize;
    let (mut count, mut sum) = (0, [0.0, 0.0]);
    for (i, (pa, pb)) in a.rgba.chunks(4).zip(b.rgba.chunks(4)).enumerate() {
        if (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold) {
            count += 1;
            sum[0] += (i % w) as f64;
            sum[1] += (i / w) as f64;
        }
    }
    let n = count.max(1) as f64;
    (count, [sum[0] / n, sum[1] / n])
}

#[test]
fn a_picture_of_a_client_s_world_shows_the_other_player() {
    let (world, [ana, ben]) = world();
    // The server: an engine session that plays, and the network session over it.
    let mut session = Session::new(world.clone());
    session.run("sim.start", &json!({})).unwrap();
    let config = SessionConfig {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        ..SessionConfig::default()
    };
    let mut net = NetServer::new(config, ServerConfig::default(), session.document()).unwrap();
    let profile = Profile {
        latency_ticks: 2,
        jitter_ticks: 0,
        loss_per_mille: 0,
        duplicate_per_mille: 0,
    };
    let mut clients = Vec::new();
    for (conn, name) in [(1, "ana"), (2, "ben")] {
        net.connect(ClientId(conn)).unwrap();
        clients.push((
            ClientId(conn),
            NetClient::new(hello(name), world.clone()).unwrap(),
            Loopback::new(profile, u64::from(conn)),
            Loopback::new(profile, u64::from(conn) + 10),
        ));
    }
    for now in 1..=150_u64 {
        for (conn, _, _, up) in &mut clients {
            while let Some(frame) = up.receive(now) {
                net.receive(now, *conn, &frame, session.current_world())
                    .unwrap();
            }
        }
        let _ = net.take_events();
        for (_, entity, input) in net.take_inputs(now) {
            let mut params = input;
            params.insert("entity".to_string(), json!(entity.0));
            session.run("sim.input", &Value::Object(params)).unwrap();
        }
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
        let replicas = capture(session.live().unwrap());
        for (conn, frame) in net.send(now, session.current_world(), &replicas) {
            let (_, _, down, _) = clients.iter_mut().find(|c| c.0 == conn).unwrap();
            down.send(now, frame).unwrap();
        }
        for (index, (_, client, down, up)) in clients.iter_mut().enumerate() {
            while let Some(frame) = down.receive(now) {
                client.receive(&frame).unwrap();
            }
            // Ben walks, turned a quarter; Ana stands.
            let input = (index == 1 && client.state() == ClientState::Seated).then(|| {
                let mut input = Map::new();
                input.insert("forward".to_string(), json!(1.0));
                input.insert("yaw_deg".to_string(), json!(90.0));
                input
            });
            let stamped = input.as_ref().map(|input| (now + 6, input));
            for frame in client.send(now, stamped).unwrap() {
                up.send(now, frame).unwrap();
            }
        }
    }
    let client = &clients[0].1;
    let shown = client.shown_world();
    let at = shown.entity(ben).unwrap().position;
    let server = session.current_world().entity(ben).unwrap().position;
    println!(
        "ben shown at {at:?} (render tick {}), on the server {server:?}",
        client.render_tick()
    );
    // Ben walked: the client shows him moved, and behind the server by the delay.
    let start = [60.0, 0.0, 52.0];
    let dist = |a: [f64; 3], b: [f64; 3]| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    assert!(dist(at, start) > 0.5, "{at:?}");
    assert!(dist(server, start) > dist(at, start), "{at:?} {server:?}");

    let Ok((device, queue)) = headless_gpu().map_err(|e| {
        if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
            panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
        }
        println!("skipping GPU test: {e}");
    }) else {
        return;
    };
    let mut r = WorldRenderer::new_for_stills(device, queue);
    let heights = shown.terrain.as_ref().unwrap().build().unwrap();
    let eye = shown.entity(ana).unwrap().position;
    let camera = Camera {
        // Behind Ana and to her side, over her shoulder.
        position: [eye[0] + 2.5, 2.2, eye[2] + 4.0],
        target: [at[0], 0.9, at[2]],
        fov_y_deg: 60.0,
    };
    let request = PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    };
    r.set_effects(&Effects::default());
    r.sync(&shown, Some(&heights));
    let with = r.render(&request).unwrap();
    save("net-view-client.png", &with);
    let mut without_world = shown.clone();
    without_world.remove_entity(ben).unwrap();
    r.sync(&without_world, Some(&heights));
    let without = r.render(&request).unwrap();
    save("net-view-without.png", &without);

    let (count, centre) = difference(&with, &without, 16);
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    let [x, y] = camera.project([at[0], 0.9, at[2]], aspect).unwrap();
    let px = [
        (x * 0.5 + 0.5) * f64::from(WIDTH),
        (0.5 - y * 0.5) * f64::from(HEIGHT),
    ];
    println!("ben: {count} pixels around {centre:?}, projected at {px:?}");
    // A block of 0.6 by 1.8 metres a dozen metres away fills thousands of pixels, centred where
    // the shown pose projects (its shadow pulls the centre a little).
    assert!(count > 1500, "{count}");
    assert!(
        (centre[0] - px[0]).abs() < 60.0 && (centre[1] - px[1]).abs() < 80.0,
        "{centre:?} {px:?}"
    );
}

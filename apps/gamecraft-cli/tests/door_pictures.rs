//! A door that stands open is drawn where it stands while nothing plays. The document poses
//! the panel of a door at its closed pose, always, and says with `open` where it stands; a
//! simulation puts it there at its take-over. So the picture of a doorway while editing
//! (`view.render` before `sim.start`) is the picture of the same document once a simulation
//! runs, at its first tick: the same pixels. Until 2026-12-22 the picture of the document drew
//! the panel across the doorway, where the queries no longer met it
//! (`docs/decisions.md`, 2026-12-22). The picture follows the document through `door.close`,
//! `door.open`, undo and redo, and streamed cells draw the door where it stands too (the
//! window's picture and its streamed cells both start from the same world,
//! `Game::display_world`). They need a GPU. Without an adapter these tests print one line and pass, unless
//! `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a failure. With
//! `GAMECRAFT_EVIDENCE=1` the stills are written to `out/doordraw-evidence/` of the workspace.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::PathBuf;

/// Whether this machine can draw; prints why not, or fails when a GPU is required.
fn has_gpu(error: &str) -> bool {
    if error.contains("no GPU was found") {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"
        );
        println!("skipped: no GPU adapter on this machine");
        return false;
    }
    true
}

type Picture = (u32, u32, Vec<u8>);
type Rect = (u32, u32, u32, u32);

/// The camera of every still, in a 640 by 360 picture: north-east of the doorway and above
/// it, looking at it (west is on the right of the picture). The door stands in the wall along
/// x at the origin; hinged on its left (west) edge, it swings 90 degrees into its front, the
/// north: where it stands open it is the red panel that stands out of the wall to the right
/// of the doorway, in front of the west wall, and the doorway shows the ground behind it.
/// Closed, the red panel is across the doorway. Seen from the hinge's own side the panel
/// would stand before the doorway in the picture, so the camera is on the other side.
fn camera() -> Value {
    json!({
        "position": [2.6, 2.4, -3.6],
        "target": [-0.2, 0.9, 0.0],
        "fov_y_deg": 50
    })
}
/// Where the panel stands open: inside it, a little away from its hinge (the doorway's edge,
/// pixel x 335) and its free edge (pixel x 382), between its top (pixel y 92) and its foot
/// (pixel y 246): worked out from the camera above.
const OPEN: Rect = (345, 120, 370, 200);
/// The doorway: inside the gap between the walls (pixel x 278 to 334, pixel y 93 to 240).
const DOORWAY: Rect = (290, 120, 320, 220);

/// Decodes a PNG into (width, height, RGBA pixels).
fn decode_rgba(bytes: &[u8]) -> Picture {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let data = &buf[..info.buffer_size()];
    let step = info.color_type.samples();
    let rgba: Vec<u8> = data
        .chunks_exact(step)
        .flat_map(|p| {
            let mut px = vec![p[0], p[1], p[2], 255];
            if step == 4 {
                px[3] = p[3];
            }
            px
        })
        .collect();
    (info.width, info.height, rgba)
}

/// The pixels of two pictures of one size that differ in any channel, and the rectangle they
/// lie in (`None` when none does).
fn differing(a: &Picture, b: &Picture) -> (usize, Option<Rect>) {
    assert_eq!((a.0, a.1), (b.0, b.1), "the pictures are not the same size");
    let (mut n, mut box_): (usize, Option<Rect>) = (0, None);
    for (i, (p, q)) in
        a.2.as_chunks::<4>()
            .0
            .iter()
            .zip(b.2.as_chunks::<4>().0)
            .enumerate()
    {
        if p != q {
            let (x, y) = ((i % a.0 as usize) as u32, (i / a.0 as usize) as u32);
            box_ = Some(match box_ {
                None => (x, y, x + 1, y + 1),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)),
            });
            n += 1;
        }
    }
    (n, box_)
}

/// The pixels of a rectangle in the red of the door's panel, lit or in shadow: far redder
/// than the grey walls and the ground.
fn red(a: &Picture, (x0, y0, x1, y1): Rect) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let (r, g, b) = (
                i32::from(a.2[i]),
                i32::from(a.2[i + 1]),
                i32::from(a.2[i + 2]),
            );
            if r > g + 50 && r > b + 50 {
                n += 1;
            }
        }
    }
    n
}

fn area((x0, y0, x1, y1): Rect) -> usize {
    ((x1 - x0) * (y1 - y0)) as usize
}

/// One still of the doorway through `s`, 640 by 360: the whole reply.
fn still(s: &mut Server, file: &str) -> Value {
    s.reply(
        "view.render",
        json!({"camera": camera(), "width": 640, "height": 360, "path": file}),
    )
}

/// A still that must be drawn.
fn drawn(s: &mut Server, file: &str) -> Value {
    let reply = still(s, file);
    assert_eq!(reply["ok"], true, "{file}: {reply}");
    let result = reply["result"].clone();
    assert_eq!(result["problems"], json!([]), "{file}: {result}");
    result
}

/// With `GAMECRAFT_EVIDENCE=1`, the stills of `dir` where a person can look at them.
fn keep_evidence(dir: &Temp, files: &[&str]) {
    if std::env::var("GAMECRAFT_EVIDENCE").as_deref() != Ok("1") {
        return;
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("out/doordraw-evidence");
    std::fs::create_dir_all(&out).unwrap();
    for file in files {
        std::fs::copy(dir.path(file), out.join(file)).unwrap();
    }
}

/// Two pictures are the same picture: no pixel differs. The renderer's dither is not
/// expected here, both pictures are drawn from the same scene by the same code.
fn same_picture(what: &str, a: &Picture, b: &Picture) {
    let (n, box_) = differing(a, b);
    assert_eq!(
        n,
        0,
        "{what}: {n} pixels differ, in {box_:?} of {} pixels",
        a.0 * a.1
    );
}

#[test]
fn a_door_that_stands_open_is_drawn_where_it_stands_while_nothing_plays() {
    let dir = Temp::new("doordraw");
    let root = dir.0.display().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    s.ok("file.new", json!({"name": "Doorway", "seed": 3}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    // The doorway of the engine's door tests: a door 0.9 m wide across x in a wall on each
    // side of it, standing open from the start.
    s.ok(
        "entity.add",
        json!({"name": "Door", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04], "color": [0.85, 0.12, 0.1], "solid": true},
            {"type": "door", "open": true, "open_s": 0.5}]}),
    );
    for (name, x) in [("WallL", -3.45), ("WallR", 3.45)] {
        s.ok(
            "entity.add",
            json!({"name": name, "at": [x, 0], "components": [
                {"type": "shape", "kind": "box", "size": [6.0, 3.0, 0.3], "color": [0.55, 0.55, 0.58]}]}),
        );
    }
    // While nothing plays.
    let first = still(&mut s, "open-editing.png");
    if first["ok"] != true && !has_gpu(first["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(first["ok"], true, "{first}");
    let got = s.ok("entity.get", json!({"id": "Door"}));
    // The same document, once a simulation runs: before any step.
    s.ok("sim.start", json!({}));
    drawn(&mut s, "open-playing.png");
    let state = s.ok("sim.state", json!({"hash": false}));
    s.ok("sim.stop", json!({}));
    // Streamed cells round the doorway: nothing of this scene lies beyond the radius, so
    // the picture is the whole build of it, bit for bit (as `net_view.rs` holds). While
    // nothing plays, and once a simulation runs.
    let streaming = s.ok(
        "view.streaming",
        json!({"on": true, "radius_m": 1500, "eye": [0.0, 1.0, 0.0]}),
    );
    let streamed_reply = drawn(&mut s, "open-streamed-editing.png");
    s.ok("sim.start", json!({}));
    drawn(&mut s, "open-streamed-playing.png");
    s.ok("sim.stop", json!({}));
    s.ok("view.streaming", json!({"on": false}));
    // The picture follows the document: closed, open again, and back through undo and redo.
    s.ok("door.close", json!({"entity": "Door"}));
    drawn(&mut s, "closed.png");
    s.ok("door.open", json!({"entity": "Door"}));
    drawn(&mut s, "open-again.png");
    s.ok("edit.undo", json!({}));
    drawn(&mut s, "undo-closed.png");
    s.ok("edit.redo", json!({}));
    drawn(&mut s, "redo-open.png");
    assert!(s.finish());

    let files = [
        "open-editing.png",
        "open-playing.png",
        "open-streamed-editing.png",
        "open-streamed-playing.png",
        "closed.png",
        "open-again.png",
        "undo-closed.png",
        "redo-open.png",
    ];
    keep_evidence(&dir, &files);
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (editing, playing) = (pic("open-editing.png"), pic("open-playing.png"));
    let (streamed_editing, streamed_playing) = (
        pic("open-streamed-editing.png"),
        pic("open-streamed-playing.png"),
    );
    let (closed, again, undone, redone) = (
        pic("closed.png"),
        pic("open-again.png"),
        pic("undo-closed.png"),
        pic("redo-open.png"),
    );

    // The running world draws the panel where it stands open: in front of the west wall's
    // end, and the doorway clear. So the pictures compared below show a door that moved.
    let (open_playing, across_playing) = (red(&playing, OPEN), red(&playing, DOORWAY));
    let (open_editing, across_editing) = (red(&editing, OPEN), red(&editing, DOORWAY));
    let (open_closed, across_closed) = (red(&closed, OPEN), red(&closed, DOORWAY));
    let moved = differing(&editing, &playing);
    let open_against_closed = differing(&editing, &closed);
    let streamed_against_played = differing(&streamed_editing, &streamed_playing);
    let streamed_against_plain = differing(&streamed_editing, &editing);
    println!(
        "doorway stills of 640 by 360: red where the panel stands open {} of {} (open {} x {}), across \
         the doorway {} of {}; while editing {} and {}; closed {} and {}; editing against playing: \
         {} pixels differ in {:?}; open against closed: {} in {:?}; streamed while editing against \
         streamed playing: {} in {:?}, against the plain picture {} in {:?}",
        open_playing,
        area(OPEN),
        OPEN.2 - OPEN.0,
        OPEN.3 - OPEN.1,
        across_playing,
        area(DOORWAY),
        open_editing,
        across_editing,
        open_closed,
        across_closed,
        moved.0,
        moved.1,
        open_against_closed.0,
        open_against_closed.1,
        streamed_against_played.0,
        streamed_against_played.1,
        streamed_against_plain.0,
        streamed_against_plain.1
    );
    assert!(
        open_playing >= area(OPEN) / 4,
        "the running world's picture does not show the panel where it stands open: \
         {open_playing} red pixels of {}",
        area(OPEN)
    );
    assert!(
        across_playing <= area(DOORWAY) / 20,
        "the running world's picture still shows the panel across the doorway: \
         {across_playing} red pixels of {}",
        area(DOORWAY)
    );
    // Closed, the panel is across the doorway and not where it stands open.
    assert!(
        across_closed >= area(DOORWAY) / 4,
        "the closed door is not across the doorway: {across_closed} red pixels of {}",
        area(DOORWAY)
    );
    assert!(
        open_closed <= area(OPEN) / 20,
        "a closed door shows where it stands open: {open_closed} red pixels of {}",
        area(OPEN)
    );

    // While nothing plays, the doorway is drawn as the running world draws it at its first
    // tick: the same picture.
    same_picture(
        "the picture while editing against the running world's",
        &editing,
        &playing,
    );
    // So the streamed cells show it where it stands: the same picture as the streamed
    // running world's.
    assert_eq!(
        streamed_reply["stats"]["streaming"]["on"],
        json!(true),
        "{streamed_reply}"
    );
    assert_eq!(
        streamed_reply["stats"]["streaming"]["entities_left_out"],
        json!(0),
        "nothing of the scene lies beyond the radius: {streamed_reply}"
    );
    same_picture(
        "the streamed picture while editing against the streamed running world's",
        &streamed_editing,
        &streamed_playing,
    );
    // And the picture follows the document through every change of the door.
    same_picture("after door.open, while editing", &again, &editing);
    same_picture("after edit.undo, while editing", &undone, &closed);
    same_picture("after edit.redo, while editing", &redone, &editing);

    // The document itself keeps the closed pose and says with `open` where the panel stands.
    assert_eq!(got["position"], json!([0.0, 0.0, 0.0]), "{got}");
    assert_eq!(got["rotation_y_deg"], json!(0.0), "{got}");
    assert_eq!(streaming["on"], true, "{streaming}");
    println!("the running world while the playing stills were drawn: {state}");
}

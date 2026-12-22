//! `view.streaming`: its parameters, its errors and what it answers, up to the renderer's
//! streamer (the tests' fake pictures keep the real rule of `gamecraft-project`; the render
//! crate's GPU tests have the pictures that are drawn by it).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::*;
use gamecraft_math::Portable;
use gamecraft_project::DEFAULT_CELL_SIZE_M;
use gamecraft_project::streaming::{
    DEFAULT_BAND_M, DEFAULT_BUDGET_BYTES, DEFAULT_CELL_BYTES, DEFAULT_CELLS_PER_FRAME,
    MAX_BUDGET_BYTES, MAX_MEMORY_BYTES,
};
use serde_json::{Value, json};

/// Every cell of side `cell_m` whose nearest point is within `reach` of `(x, z)`, by the
/// test's own arithmetic: the closed form of a settled streamer's resident set.
fn within(reach: f64, cell_m: f64, x: f64, z: f64) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let span = (reach / cell_m).ceil() as i32 + 2;
    let (x0, z0) = ((x / cell_m).floor() as i32, (z / cell_m).floor() as i32);
    for cx in x0 - span..=x0 + span {
        for cz in z0 - span..=z0 + span {
            let (lo_x, hi_x) = (f64::from(cx) * cell_m, f64::from(cx + 1) * cell_m);
            let (lo_z, hi_z) = (f64::from(cz) * cell_m, f64::from(cz + 1) * cell_m);
            let dx = (lo_x - x).max(x - hi_x).max(0.0);
            let dz = (lo_z - z).max(z - hi_z).max(0.0);
            if (dx * dx + dz * dz).sqrt() <= reach {
                out.push((cx, cz));
            }
        }
    }
    out
}

fn cells(value: &Value) -> Vec<(i32, i32)> {
    value
        .as_array()
        .expect("an array of cells")
        .iter()
        .map(|c| {
            (
                c[0].as_i64().expect("x") as i32,
                c[1].as_i64().expect("z") as i32,
            )
        })
        .collect()
}

#[test]
fn nothing_asked_says_the_whole_world_is_resident() {
    let (mut h, _) = host_with_pictures(host());
    let out = ok(&mut h, "view.streaming", json!({}));
    assert_eq!(out["on"], false);
    assert_eq!(out["eye"], Value::Null);
    assert_eq!(out["resident"], json!([]));
    assert_eq!(out["pending"], json!([]));
    assert_eq!(out["entities"], json!({"kept": null, "left_out": 0}));
    assert_eq!(out["last_change"], Value::Null, "no change was built yet");
    // The command is a host's, and it is listed with its example.
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {}}),
    );
    let row = reply["result"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "view.streaming")
        .expect("listed");
    assert_eq!(row["scope"], "host");
    assert_eq!(row["undoable"], false);
    assert_eq!(row["example"], json!({"on": true, "radius_m": 1500}));
}

#[test]
fn it_streams_by_the_rule_and_says_what_is_resident() {
    let (mut h, _) = host_with_pictures(host());
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "radius_m": 1500}),
    );
    assert_eq!(out["on"], true);
    assert_eq!(out["radius_m"].as_f64(), Some(1500.0));
    assert_eq!(out["band_m"], json!(DEFAULT_BAND_M));
    assert_eq!(out["cells_per_frame"], DEFAULT_CELLS_PER_FRAME);
    assert_eq!(out["budget_bytes"], DEFAULT_BUDGET_BYTES);
    assert_eq!(out["cell_m"], json!(DEFAULT_CELL_SIZE_M));
    assert_eq!(out["eye"], Value::Null, "no view was given yet");
    // The view stands somewhere: every cell of 512 m within 1500 m of it is resident, by
    // the test's own arithmetic, and nothing waits.
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"eye": [300.0, 2.0, -200.0]}),
    );
    assert_eq!(out["eye"], json!([300.0, 2.0, -200.0]));
    let resident = cells(&out["resident"]);
    let want = within(1500.0, DEFAULT_CELL_SIZE_M, 300.0, -200.0);
    assert_eq!(resident.len(), want.len(), "{resident:?}");
    for cell in &want {
        assert!(resident.contains(cell), "{cell:?} is within the radius");
    }
    assert_eq!(out["pending"], json!([]));
    // A setting given alone keeps the others as they were, and the streamer keeps its place.
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"band_m": 50, "budget_bytes": 4096}),
    );
    assert_eq!(out["radius_m"].as_f64(), Some(1500.0));
    assert_eq!(out["band_m"].as_f64(), Some(50.0));
    assert_eq!(out["budget_bytes"], 4096);
    assert_eq!(out["eye"], json!([300.0, 2.0, -200.0]));
    // Off again: the whole world is resident.
    let out = ok(&mut h, "view.streaming", json!({"on": false}));
    assert_eq!(out["on"], false);
    assert_eq!(ok(&mut h, "view.streaming", json!({}))["on"], false);
    // On once more, with every setting: the view starts nowhere, and is placed by `eye`.
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "radius_m": 700, "band_m": 0, "cells_per_frame": 4, "cell_m": 128}),
    );
    assert_eq!(out["eye"], Value::Null);
    assert_eq!(out["radius_m"].as_f64(), Some(700.0));
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"eye": [-40.0, 0.0, 900.0]}),
    );
    let resident = cells(&out["resident"]);
    assert_eq!(
        resident,
        within(700.0, 128.0, -40.0, 900.0),
        "resident, in order"
    );
}

#[test]
fn bad_parameters_name_the_field() {
    let (mut h, _) = host_with_pictures(host());
    ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "radius_m": 1500}),
    );
    for (params, field) in [
        (json!({"radius_m": 5}), "radius_m"),
        (json!({"radius_m": 50000}), "radius_m"),
        (json!({"radius_m": "far"}), "radius_m"),
        (json!({"band_m": -1}), "band_m"),
        (json!({"band_m": 5000}), "band_m"),
        (json!({"cells_per_frame": 0}), "cells_per_frame"),
        (json!({"cells_per_frame": 2.5}), "cells_per_frame"),
        (json!({"budget_bytes": 0}), "budget_bytes"),
        (json!({"budget_bytes": -1}), "budget_bytes"),
        (json!({"budget_bytes": 4096.5}), "budget_bytes"),
        (json!({"budget_bytes": "8 MiB"}), "budget_bytes"),
        (json!({"budget_bytes": 1.5e20}), "budget_bytes"),
        (json!({"cell_m": 8}), "cell_m"),
        (json!({"frustum_far_m": 5}), "frustum_far_m"),
        (json!({"frustum_far_m": -100}), "frustum_far_m"),
        (json!({"frustum_far_m": 50000}), "frustum_far_m"),
        (json!({"frustum_far_m": "far"}), "frustum_far_m"),
        (
            json!({"frustum_far_m": 20000, "cell_m": 16, "radius_m": 100}),
            "frustum_far_m",
        ),
        (json!({"eye": [1, 2]}), "eye"),
        (json!({"eye": [1, "up", 3]}), "eye"),
        (json!({"on": "yes"}), "on"),
        (json!({"on": false, "radius_m": 5}), "on"),
        (
            json!({"radius_m": 20000, "band_m": 2000, "cell_m": 16}),
            "radius_m",
        ),
        (json!({"bogus": 1}), "bogus"),
    ] {
        let error = err(&mut h, "view.streaming", params.clone());
        assert!(error.starts_with("view.streaming:"), "{params}: {error}");
        assert!(error.contains(&format!("`{field}`")), "{params}: {error}");
    }
    // Nothing changed by a refused ask.
    let out = ok(&mut h, "view.streaming", json!({}));
    assert_eq!(out["on"], true);
    assert_eq!(out["radius_m"].as_f64(), Some(1500.0));
    // The largest budget a frame may have is accepted.
    ok(
        &mut h,
        "view.streaming",
        json!({"budget_bytes": MAX_BUDGET_BYTES}),
    );
}

/// The cells a camera's frustum meets: the setting is kept and reported, and the answer says
/// what the frustum adds. This host's renderer is a fake without a camera, so no look is
/// said and the round alone is resident (the rule itself is tested where it lives,
/// `gamecraft-project`); zero turns it off again.
#[test]
fn the_frustum_is_set_and_reported() {
    let (mut h, _) = host_with_pictures(host());
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"radius_m": 1000, "frustum_far_m": 4000, "eye": [100, 2, 100]}),
    );
    assert_eq!(out["on"], true, "a setting given turns streaming on");
    assert_eq!(out["frustum_far_m"].as_f64(), Some(4000.0));
    assert_eq!(
        out["frustum"],
        json!({"far_m": 4000.0, "form": null, "heading": null, "half_deg": null,
               "footprint": null, "resident_met": 0, "resident_beyond": 0})
    );
    let mut resident = cells(&out["resident"]);
    resident.sort_unstable();
    assert_eq!(resident, within(1000.0, 512.0, 100.0, 100.0));
    // A setting left out stays as it was.
    let out = ok(&mut h, "view.streaming", json!({"band_m": 100}));
    assert_eq!(out["frustum_far_m"].as_f64(), Some(4000.0));
    // Zero is the round alone.
    let out = ok(&mut h, "view.streaming", json!({"frustum_far_m": 0}));
    assert_eq!(out["frustum_far_m"], Value::Null);
    assert_eq!(out["frustum"], Value::Null);
    // And while nothing is streamed there is no frustum to report.
    let out = ok(&mut h, "view.streaming", json!({"on": false}));
    assert_eq!(out["frustum"], Value::Null);
}

/// What the answer says of a camera that looks steeply down: the streamer of the rule itself,
/// given the ground and the look a renderer would say, answers through the host's own JSON
/// which form was taken and the footprint's corners in metres of the world. This host's
/// renderer is a fake without a camera, so the streamer is driven by hand.
#[test]
fn the_answer_says_the_form_and_the_footprints_corners() {
    let mut streamer =
        gamecraft_project::streaming::Streamer::new(gamecraft_project::StreamingSettings {
            radius_m: 64.0,
            band_m: 0.0,
            cell_m: 64.0,
            frustum_far_m: Some(2000.0),
            ..gamecraft_project::StreamingSettings::default()
        })
        .unwrap();
    streamer.ground(Some(0.0)).unwrap();
    let (sin, cos) = gamecraft_math::deg_to_rad(75.0).psin_cos();
    streamer
        .look(Some(gamecraft_project::ViewLook {
            forward: [cos, -sin, 0.0],
            fov_deg: 90.0,
            fov_y_deg: 60.0,
        }))
        .unwrap();
    streamer.update([992.0, 300.0, 480.0], None);
    let out = gamecraft_automation::streaming_json(&streamer.report());
    let frustum = &out["frustum"];
    assert_eq!(frustum["far_m"], 2000.0);
    assert_eq!(frustum["form"], "footprint");
    assert_eq!(frustum["heading"], json!([1.0, 0.0]));
    assert_eq!(frustum["half_deg"], Value::Null);
    let corners = frustum["footprint"].as_array().unwrap();
    assert_eq!(corners.len(), 4, "{corners:?}");
    for want in [
        json!([1292.0, 112.58]),
        json!([1292.0, 847.42]),
        json!([911.62, 211.03]),
        json!([911.62, 748.97]),
    ] {
        let near =
            |c: &Value, i: usize| (c[i].as_f64().unwrap() - want[i].as_f64().unwrap()).abs() < 0.5;
        assert!(
            corners.iter().any(|c| near(c, 0) && near(c, 1)),
            "{want} in {corners:?}"
        );
    }
    assert!(frustum["resident_beyond"].as_u64().unwrap() > 0);
    // The cells of the picture's ground, 300 m ahead of the point under the camera, are
    // among the resident ones the answer lists.
    let resident = cells(&out["resident"]);
    assert!(resident.contains(&(20, 7)), "{resident:?}");
    assert!(!resident.contains(&(40, 7)));
}

/// A memory budget chooses the radius in force at every view: the largest whose round of
/// cells is taken to hold at most the budget, each cell by what the host was told of it and,
/// before any, 8 MiB. The answer says the budget, the radius in force and its round. Zero is
/// no budget: the setting's radius is in force again.
#[test]
fn a_memory_budget_chooses_the_radius_in_force_and_the_answer_says_so() {
    let (mut h, _) = host_with_pictures(host());
    let out = ok(&mut h, "view.streaming", json!({}));
    assert_eq!(out["memory_bytes"], Value::Null, "no budget by default");
    assert_eq!(out["memory"], Value::Null);
    assert_eq!(out["radius_in_force_m"], Value::Null);
    // 16 MiB holds two cells no host told of anything about yet, and the round of one cell of
    // 512 m, the band of 200 m included, holds more than two: one cell is in force, and of
    // the nine within it the view's own and the nearest more are resident, by the test's own
    // arithmetic; the other seven wait.
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "radius_m": 1500, "memory_bytes": 16 * 1024 * 1024}),
    );
    assert_eq!(out["memory_bytes"], json!(16 * 1024 * 1024));
    assert_eq!(
        out["radius_m"].as_f64(),
        Some(1500.0),
        "the setting is the cap"
    );
    // Before any view nothing is chosen: the setting's radius is in force, and the budget's
    // report is empty.
    assert_eq!(
        out["radius_in_force_m"], 1500.0,
        "no view yet: the setting's"
    );
    let memory = &out["memory"];
    assert_eq!(memory["bytes"], 16 * 1024 * 1024);
    assert_eq!(memory["radius_m"], 0.0);
    assert_eq!(memory["round_cells"], 0);
    assert_eq!(memory["round_bytes"], 0);
    assert_eq!(memory["fits"], true);
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"eye": [300.0, 2.0, -200.0]}),
    );
    let (radius, memory) = (out["radius_in_force_m"].as_f64().unwrap(), &out["memory"]);
    assert_eq!(
        radius, 512.0,
        "one cell: no round fits 16 MiB of 8 MiB cells"
    );
    assert_eq!(memory["radius_m"], radius);
    let round = within(512.0 + DEFAULT_BAND_M, DEFAULT_CELL_SIZE_M, 300.0, -200.0);
    assert_eq!(memory["round_cells"], round.len());
    assert_eq!(
        memory["round_bytes"],
        json!(round.len() as u64 * DEFAULT_CELL_BYTES)
    );
    assert_eq!(memory["fits"], false);
    assert_eq!(memory["largest_cell_bytes"], DEFAULT_CELL_BYTES);
    assert_eq!(
        memory["known_cells"], 0,
        "this host's pictures tell nothing"
    );
    assert_eq!(
        out["resident_bytes"], 0,
        "this host's pictures keep no scene"
    );
    let round = within(512.0, DEFAULT_CELL_SIZE_M, 300.0, -200.0);
    assert_eq!(round.len(), 9);
    let (resident, pending) = (cells(&out["resident"]), cells(&out["pending"]));
    assert_eq!(
        resident.len(),
        2,
        "the view's cell and the nearest more: {resident:?}"
    );
    assert_eq!(pending.len(), 7);
    assert!(round.contains(&resident[0]) && round.contains(&resident[1]));
    // 256 MiB holds thirty-two cells: the round of two cells fits it and that of three does
    // not, so two are in force and every cell within them is resident.
    // A new budget is chosen at the view at once.
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"memory_bytes": 256 * 1024 * 1024}),
    );
    assert_eq!(out["radius_in_force_m"], 1024.0);
    let fits = 256 * 1024 * 1024 / DEFAULT_CELL_BYTES;
    let round = |radius: f64| {
        within(radius + DEFAULT_BAND_M, DEFAULT_CELL_SIZE_M, 300.0, -200.0).len() as u64
    };
    assert!(
        round(1024.0) <= fits && round(1536.0) > fits,
        "the largest that fits"
    );
    assert_eq!(out["memory"]["round_cells"], round(1024.0));
    assert_eq!(out["memory"]["fits"], true);
    assert_eq!(
        out["memory"]["round_bytes"],
        json!(round(1024.0) * DEFAULT_CELL_BYTES)
    );
    let resident = cells(&out["resident"]);
    for cell in within(1024.0, DEFAULT_CELL_SIZE_M, 300.0, -200.0) {
        assert!(
            resident.contains(&cell),
            "{cell:?} within the radius in force"
        );
    }
    // The largest budget there is, and zero: no budget, the cap in force.
    ok(
        &mut h,
        "view.streaming",
        json!({"memory_bytes": MAX_MEMORY_BYTES}),
    );
    let out = ok(&mut h, "view.streaming", json!({"memory_bytes": 0}));
    assert_eq!(out["memory_bytes"], Value::Null);
    assert_eq!(out["memory"], Value::Null);
    assert_eq!(out["radius_in_force_m"], 1500.0);
    // A setting given alone keeps the budget.
    let out = ok(&mut h, "view.streaming", json!({"band_m": 100}));
    assert_eq!(out["band_m"], json!(100.0));
    assert_eq!(out["memory_bytes"], Value::Null);
    // Bad values name the parameter.
    for params in [
        json!({"memory_bytes": -1}),
        json!({"memory_bytes": "8 MiB"}),
        json!({"memory_bytes": 1.5e20}),
        json!({"memory_bytes": MAX_MEMORY_BYTES + 1}),
        json!({"on": false, "memory_bytes": 1}),
    ] {
        let error = err(&mut h, "view.streaming", params.clone());
        assert!(error.starts_with("view.streaming:"), "{params}: {error}");
        assert!(
            error.contains("`memory_bytes`") || error.contains("`on`"),
            "{params}: {error}"
        );
    }
    let error = err(
        &mut h,
        "view.streaming",
        json!({"memory_bytes": MAX_MEMORY_BYTES + 1}),
    );
    for part in ["bytes", "1 to", "1099511627776", "268435456"] {
        assert!(error.contains(part), "{error}");
    }
    let out = ok(&mut h, "view.streaming", json!({}));
    assert_eq!(
        out["memory_bytes"],
        Value::Null,
        "nothing changed by a refused ask"
    );
}

/// What the last change cost, as the renderer of a window or of the command line's pictures
/// says it: the cells that came in and went, and the bytes uploaded for them.
#[test]
fn the_report_says_what_the_last_change_cost() {
    let (mut h, _, cost) = host_with_pictures_cost(host());
    ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "radius_m": 700, "cell_m": 128}),
    );
    ok(&mut h, "view.streaming", json!({"eye": [0.0, 2.0, 0.0]}));
    // This host's fake pictures build nothing, so they count no change: null until a renderer
    // that keeps a scene says one.
    assert_eq!(
        ok(&mut h, "view.streaming", json!({}))["last_change"],
        Value::Null
    );
    *cost.borrow_mut() = Some(gamecraft_project::streaming::StreamCost {
        cells_added: 2,
        cells_dropped: 1,
        cells_bytes: 123_456,
        scene_bytes: 4_096,
        budgeted: true,
    });
    let out = ok(&mut h, "view.streaming", json!({}));
    assert_eq!(
        out["last_change"],
        json!({
            "cells_added": 2,
            "cells_dropped": 1,
            "cells_bytes": 123_456,
            "scene_bytes": 4_096,
            "bytes_uploaded": 127_552,
            "budgeted": true,
        })
    );
}

#[test]
fn it_needs_a_renderer() {
    let mut h = host();
    let error = err(&mut h, "view.streaming", json!({"on": true}));
    assert!(error.starts_with("view.streaming:"), "{error}");
    assert!(error.contains("no renderer"), "{error}");
    // A window's frame that was not asked for its streamer says so (the control asks it
    // before the line runs, as it does for the frame of `view.screenshot`).
    let mut h = host_with_frame(host(), json!({}));
    let error = err(&mut h, "view.streaming", json!({}));
    assert!(error.contains("was not asked for its streamer"), "{error}");
}

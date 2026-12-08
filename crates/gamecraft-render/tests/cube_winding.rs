//! The test models the render tests build in code show every side of their boxes as a full
//! square: each side is two triangles wound counter-clockwise to a viewer outside, which is the
//! front of a triangle to the renderer (it culls the back faces of a single-sided material).
//! Until 2026-12-08 those tests shared a table whose two triangles ran opposite ways and did
//! not turn with the side's sign, so every side showed as one triangle and a cube as three.
//! Checked without a GPU, for every side of a box: the cross product of each triangle's edges
//! points along the side's outward normal, a viewer outside sees it counter-clockwise, and the
//! two tile the side; and the box mesh of `common/glb.rs` (`box_mesh`, with its normals and its
//! indices) is wound and normalised the same way.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[allow(dead_code)]
#[path = "common/glb.rs"]
mod glb;

use glb::{
    SIDES, box_mesh, box_triangles, face_axis, face_normal, face_quad, face_triangles, side,
};
use serde_json::{Value, json};

type V3 = [f64; 3];

/// Boxes as the tests build them: the unit cube at the origin standing on y = 0 (the levels of
/// detail tests), one centred on the origin (the reticle's parts), one from -1 to 1 (the leaf
/// of the shadow test), and one off the origin.
const BOXES: [([f32; 3], [f32; 3]); 4] = [
    ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
    ([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]),
    ([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
    ([2.0, 0.0, -0.5], [3.0, 1.0, 0.5]),
];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    a.map(|c| c * s)
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn widened(p: [f32; 3]) -> V3 {
    p.map(f64::from)
}

/// Triangle `k` (0 or 1) of a side's six vertices.
fn triangle(side: &[[f32; 3]; 6], k: usize) -> [V3; 3] {
    [
        widened(side[3 * k]),
        widened(side[3 * k + 1]),
        widened(side[3 * k + 2]),
    ]
}

/// Where the front of a triangle faces, by the right-hand rule on its edges: towards a viewer
/// who sees its vertices counter-clockwise. Twice the triangle's area, in length.
fn facing(t: [V3; 3]) -> V3 {
    cross(sub(t[1], t[0]), sub(t[2], t[0]))
}

/// Whether the front of triangle `t` is the way the unit vector `normal` points.
fn faces(t: [V3; 3], normal: V3) -> bool {
    let f = facing(t);
    let len = length(f);
    len > 0.0 && (dot(f, normal) / len - 1.0).abs() < 1e-9
}

fn side_name(face: usize) -> String {
    let (axis, high) = face_axis(face);
    format!("{}{}", if high { "+" } else { "-" }, ['x', 'y', 'z'][axis])
}

#[test]
fn a_side_is_named_by_its_axis_and_its_sign() {
    for axis in 0..3 {
        for high in [false, true] {
            assert_eq!(face_axis(side(axis, high)), (axis, high));
        }
    }
    assert_eq!(
        (0..SIDES).map(side_name).collect::<Vec<_>>(),
        ["-x", "+x", "-y", "+y", "-z", "+z"]
    );
}

#[test]
fn the_two_triangles_of_every_side_of_a_box_face_outward() {
    for (lo, hi) in BOXES {
        for face in 0..SIDES {
            let outward = widened(face_normal(face));
            let side = face_triangles(lo, hi, face);
            for k in 0..2 {
                let t = triangle(&side, k);
                assert!(
                    faces(t, outward),
                    "side {} of the box {lo:?}..{hi:?}, triangle {k} {t:?}: its front faces \
                     {:?}, outward is {outward:?}",
                    side_name(face),
                    facing(t)
                );
            }
        }
    }
}

/// Where each vertex of `t` falls for an eye at `eye` that looks at `target` (the view's up
/// being world up), in a right-handed frame: x to the right, y up.
fn on_screen(t: [V3; 3], eye: V3, target: V3) -> [(f64, f64); 3] {
    let forward = {
        let f = sub(target, eye);
        scale(f, 1.0 / length(f))
    };
    let right = {
        let r = cross(forward, [0.0, 1.0, 0.0]);
        let r = if length(r) < 1e-6 {
            cross(forward, [1.0, 0.0, 0.0])
        } else {
            r
        };
        scale(r, 1.0 / length(r))
    };
    let up = cross(right, forward);
    t.map(|p| {
        let d = sub(p, eye);
        (dot(d, right), dot(d, up))
    })
}

/// Twice the signed area of a triangle on screen: positive when a viewer sees its vertices
/// counter-clockwise (a renderer's front face, `FrontFace::Ccw`).
fn twice_signed_area(p: [(f64, f64); 3]) -> f64 {
    (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1)
}

#[test]
fn a_viewer_outside_a_side_sees_both_its_triangles_counter_clockwise() {
    for (lo, hi) in BOXES {
        for face in 0..SIDES {
            let outward = widened(face_normal(face));
            let side = face_triangles(lo, hi, face);
            let centre = scale(add(widened(lo), widened(hi)), 0.5);
            let axis = {
                let mut a = [0.0; 3];
                a[glb::face_axis(face).0] = 1.0;
                a
            };
            // From right outside the side, and from three times the box's size away, off its
            // centre along the side's own plane: the way a camera sees a cube.
            for (far, off) in [(0.75, 0.0), (3.0, 0.0), (3.0, 0.4), (3.0, -0.4)] {
                let size = length(sub(widened(hi), widened(lo)));
                let eye = add(
                    add(centre, scale(outward, far * size)),
                    scale(axis, off * size),
                );
                for k in 0..2 {
                    let t = triangle(&side, k);
                    let area = twice_signed_area(on_screen(t, eye, centre));
                    assert!(
                        area > 0.0,
                        "side {} of the box {lo:?}..{hi:?}, triangle {k} seen from {eye:?}: \
                         twice its signed area is {area}",
                        side_name(face)
                    );
                }
            }
        }
    }
}

#[test]
fn box_triangles_lists_the_sides_in_order() {
    for (lo, hi) in BOXES {
        let all = box_triangles(lo, hi);
        assert_eq!(all.len(), 36);
        for face in 0..SIDES {
            assert_eq!(
                &all[6 * face..6 * face + 6],
                face_triangles(lo, hi, face).as_slice(),
                "side {} of the box {lo:?}..{hi:?}",
                side_name(face)
            );
        }
    }
}

#[test]
fn the_table_the_tests_had_shows_one_triangle_of_every_side() {
    // The corners as the tests had them until 2026-12-08, in the (u, v) frame of a side: two
    // triangles that run opposite ways, whichever side they are on. This oracle must say of it
    // what the pictures said: one triangle of each side faces outward, and it is the first on
    // the high side of an axis and the second on the low side.
    let mut shown = Vec::new();
    for face in 0..SIDES {
        let (axis, high) = face_axis(face);
        let (a, c) = ((axis + 1) % 3, (axis + 2) % 3);
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[axis] = if high { 1.0 } else { 0.0 };
            p[a] = u;
            p[c] = v;
            p
        };
        let old: [[f32; 3]; 6] = [
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 0.0),
            (0.0, 1.0),
            (1.0, 1.0),
        ]
        .map(|(u, v)| corner(u, v));
        let outward = widened(face_normal(face));
        let front: Vec<bool> = (0..2).map(|k| faces(triangle(&old, k), outward)).collect();
        assert_eq!(
            front,
            vec![high, !high],
            "the old table on side {}",
            side_name(face)
        );
        shown.push(usize::from(front[0]) + usize::from(front[1]));
    }
    assert_eq!(shown, vec![1; SIDES], "one triangle shown per side");
}

#[test]
fn the_two_triangles_tile_the_side() {
    for (lo, hi) in BOXES {
        for face in 0..SIDES {
            let quad = face_quad(lo, hi, face);
            assert_eq!(
                face_triangles(lo, hi, face),
                [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]],
                "the six vertices are the quad's corners, q0 q1 q2 q0 q2 q3"
            );
            let q: [V3; 4] = quad.map(widened);
            let (axis, high) = face_axis(face);
            let (a, c) = ((axis + 1) % 3, (axis + 2) % 3);
            // The four corners lie in the side's plane and go round it: from the first, one
            // step along a and one along c, and the far corner is both.
            let plane = f64::from(if high { hi[axis] } else { lo[axis] });
            assert!(q.iter().all(|p| p[axis] == plane), "{quad:?}");
            let (along_a, along_c) = (sub(q[1], q[0]), sub(q[3], q[0]));
            // One edge runs along a and the other along c (which is which turns with the
            // side's sign, as the corners do).
            let along = |d: V3, k: usize| d[k] != 0.0 && d[(k + 1) % 3] == 0.0 && d[axis] == 0.0;
            assert!(
                (along(along_a, a) && along(along_c, c))
                    || (along(along_a, c) && along(along_c, a)),
                "{quad:?}: from its first corner the steps are {along_a:?} and {along_c:?}, a is \
                 {a} and c {c}"
            );
            assert!(
                sub(add(q[0], add(along_a, along_c)), q[2])
                    .iter()
                    .all(|d| d.abs() < 1e-6),
                "the far corner of {quad:?}"
            );
            // The two triangles have the same area, and together the side's (`facing` is twice
            // a triangle's area, so the side counts twice).
            let side = face_triangles(lo, hi, face);
            let (t0, t1) = (triangle(&side, 0), triangle(&side, 1));
            let twice = |t: [V3; 3]| length(facing(t));
            let side_twice = 2.0 * length(cross(along_a, along_c));
            assert!(
                (twice(t0) - twice(t1)).abs() <= 1e-9 * side_twice
                    && (twice(t0) + twice(t1) - side_twice).abs() <= 1e-9 * side_twice,
                "side {} of the box {lo:?}..{hi:?}: twice {} and twice {} against the side's twice \
                 {side_twice}",
                side_name(face),
                twice(t0),
                twice(t1)
            );
        }
    }
}

/// A whole number the JSON holds, as an index.
fn index(v: &Value) -> usize {
    usize::try_from(v.as_u64().unwrap()).unwrap()
}

/// The values of accessor `at` of a GLB under construction: its floats or unsigned shorts.
fn accessor_values(doc: &Value, bin: &[u8], at: usize) -> Vec<f64> {
    let a = &doc["accessors"][at];
    let view = &doc["bufferViews"][index(&a["bufferView"])];
    let offset = index(&view["byteOffset"]);
    // The accessor's count is in elements: three numbers for a VEC3, one for a SCALAR.
    let per = match a["type"].as_str() {
        Some("VEC3") => 3,
        Some("SCALAR") => 1,
        other => panic!("accessor type {other:?}"),
    };
    let count = per * index(&a["count"]);
    (0..count)
        .map(|i| match a["componentType"].as_u64() {
            Some(5126) => {
                let from = offset + 4 * i;
                f64::from(f32::from_le_bytes(bin[from..from + 4].try_into().unwrap()))
            }
            Some(5123) => {
                let from = offset + 2 * i;
                f64::from(u16::from_le_bytes(bin[from..from + 2].try_into().unwrap()))
            }
            other => panic!("component type {other:?}"),
        })
        .collect()
}

fn vec3s(values: &[f64]) -> Vec<V3> {
    values.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

#[test]
fn box_mesh_winds_its_sides_outward_under_normals_that_point_out_of_the_box() {
    let (lo, hi, origin) = ([0.1, -0.2, 0.3], [1.4, 0.9, 1.1], [0.75, 0.35, 0.7]);
    let mut bin = Vec::new();
    let mut doc = json!({"bufferViews": [], "accessors": [], "materials": [], "meshes": []});
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "probe",
        (lo, hi, origin),
        (None, [0.5, 0.5, 0.5]),
    );
    assert_eq!(mesh, 0);
    let prim = &doc["meshes"][0]["primitives"][0];
    let at = |name: &str| index(&prim["attributes"][name]);
    let positions = vec3s(&accessor_values(&doc, &bin, at("POSITION")));
    let normals = vec3s(&accessor_values(&doc, &bin, at("NORMAL")));
    let indices = accessor_values(&doc, &bin, index(&prim["indices"]));
    // Four vertices a side, two triangles over them.
    assert_eq!(
        (positions.len(), normals.len(), indices.len()),
        (24, 24, 36)
    );
    // The origin is taken off the positions, and the accessor's bounds are the box's (it
    // subtracts in f32, so to within a millionth).
    let shift = |p: V3| sub(p, widened(origin));
    let (want_lo, want_hi) = (shift(widened(lo)), shift(widened(hi)));
    let bounds = |key: &str| -> V3 {
        let v = &doc["accessors"][at("POSITION")][key];
        [
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        ]
    };
    let near = |a: V3, b: V3| sub(a, b).iter().all(|d| d.abs() < 1e-6);
    let (got_lo, got_hi) = (bounds("min"), bounds("max"));
    assert!(
        near(got_lo, want_lo) && near(got_hi, want_hi),
        "the bounds are {got_lo:?} and {got_hi:?}, the box's {want_lo:?} and {want_hi:?}"
    );
    let centre = scale(add(want_lo, want_hi), 0.5);
    let mut sides = Vec::new();
    // An index as the file holds it: a small whole number.
    let index_of = |v: f64| usize::try_from(v as u64).unwrap();
    for tri in indices.chunks(3) {
        let ids = [index_of(tri[0]), index_of(tri[1]), index_of(tri[2])];
        let p: [V3; 3] = ids.map(|i| positions[i]);
        let n = normals[ids[0]];
        assert!(
            ids.iter().all(|&i| normals[i] == n),
            "the triangle {ids:?} has one normal: {:?}",
            ids.map(|i| normals[i])
        );
        assert!(
            n == [n[0].round(), n[1].round(), n[2].round()] && length(n) == 1.0,
            "a flat normal along one axis, not {n:?}"
        );
        assert!(
            faces(p, n),
            "triangle {ids:?} {p:?} of box_mesh faces {:?}, its normal is {n:?}",
            facing(p)
        );
        assert!(
            dot(n, sub(scale(add(add(p[0], p[1]), p[2]), 1.0 / 3.0), centre)) > 0.0,
            "the normal {n:?} of triangle {p:?} points into the box"
        );
        assert!(p.iter().all(|v| {
            (want_lo.iter().zip(want_hi).zip(*v))
                .all(|((l, h), c)| (c - l).abs() < 1e-6 || (c - h).abs() < 1e-6)
        }));
        sides.push(n);
    }
    // Both triangles of each of the six sides, and nothing else.
    let counted: Vec<usize> = (0..SIDES)
        .map(|face| {
            sides
                .iter()
                .filter(|n| **n == widened(face_normal(face)))
                .count()
        })
        .collect();
    assert_eq!(counted, vec![2; SIDES], "{sides:?}");
}

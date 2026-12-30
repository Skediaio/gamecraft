//! The door between our matrices and VisionCraft's instances and palettes.
//!
//! VisionCraft takes an instance matrix as affine: its last row exactly 0, 0, 0, 1, x's w
//! excepted, which it keeps spare for the wind's frequency (`vc::Renderer::set_instance`), and
//! asserts it (`set_instance`, `set_instances`, `move_instances`: a panic) or refuses it
//! (`set_skinned_instances`, `move_skinned_instances`, `set_instance_palette`: an error). A
//! palette matrix it wants finite and affine to the bit, x's w too. Our matrices are affine,
//! but made in f32: the inverse of a rigid transform (glam's `Mat4::inverse`, cofactors over
//! the determinant) comes out with 1.0000001 in its last place for some inputs (the
//! determinant times the reciprocal of its rounded self), and so does a product of it. Until
//! 2026-12-30 one of those ended the window: the fit of a clip's fall
//! (`crate::collapse_pose::of_clip`) on some ticks of some falls, written to an instance.
//!
//! So every matrix this crate hands the renderer goes through here, and nothing else in the
//! crate calls those entry points (a test reads the sources and fails on a call elsewhere:
//! `nothing_reaches_the_renderer_but_through_the_door`).
//!
//! - An instance whose last row is within [`SLACK`] of 0, 0, 0, 1 is handed over with that
//!   row written exactly so, x's w as it was ([`instance`]). A palette matrix the same, with
//!   x's w 0 too ([`palette`]). Nothing of the matrix's own meaning changes: a last row that
//!   far from affine is rounding, and the picture is the same to the pixel (the stills of
//!   `tests/collapse_picture.rs` before and after).
//! - A matrix that is not finite, or whose last row is further from affine than [`SLACK`],
//!   never reaches the renderer: the instance keeps what it had, a list or a palette the one
//!   it had, and the refusal is counted ([`ListCounts::refused`], said once by
//!   `WorldRenderer::problems`). No path panics.
//! - An item made with a list (there is nothing for its instances to keep) gets a refused
//!   matrix's instance shrunk to nothing where the origin is ([`OUT_SCALE`]), counted.
//! - Nothing is allocated for a list or a palette whose matrices are already exact: it is
//!   handed over as it is. One that needs its last rows written is copied into a list the
//!   thread keeps from one call to the next ([`SCRATCH`]), so a frame allocates nothing once
//!   that list is warm; the palettes this crate makes are written affine where they are made
//!   (`Skeleton::palette_with`), so the copy is for a path that forgot to.
//!
//! The palettes of a skinned list ([`set_skinned_instances`]) are handed with their
//! instances, as the renderer takes them.

use super::*;
use glam::Vec4;
use std::cell::RefCell;

/// How far each of the last row's three fixed places of a matrix meant affine may be from
/// 0, 0 and 1 for the door to write them as exactly that. The rounding of an f32 product or
/// inverse is a step of 1.2e-7 at 1 (what the sweep of
/// `collapse_pose::tests::the_fit_of_a_clip_is_affine_to_the_bit` saw), and a chain of a
/// dozen such steps stays under a hundredth of [`SLACK`]; a last row that means perspective
/// is of order 1 (a projection holds 1 or -1 there). So [`SLACK`] is far above the noise and
/// far below anything meant.
pub(crate) const SLACK: f32 = 1.0e-5;

thread_local! {
    /// The list the door writes a list's or a palette's last rows into, kept from one call to
    /// the next: a frame in which one is needed allocates nothing once it is as long as the
    /// longest list.
    static SCRATCH: RefCell<Vec<Mat4>> = const { RefCell::new(Vec::new()) };
}

/// Whether `v` is within [`SLACK`] of `to`.
fn near(v: f32, to: f32) -> bool {
    (v - to).abs() <= SLACK
}

/// `m` for the renderer as an instance: its last row written exactly 0, 0, 0, 1, x's w kept
/// (the wind's frequency rides there). `None` when `m` is not finite or its last row is
/// further than [`SLACK`] from affine: not given.
pub(crate) fn instance(m: Mat4) -> Option<Mat4> {
    if !m.is_finite() || !near(m.y_axis.w, 0.0) || !near(m.z_axis.w, 0.0) || !near(m.w_axis.w, 1.0)
    {
        return None;
    }
    Some(Mat4::from_cols(
        m.x_axis,
        Vec4::new(m.y_axis.x, m.y_axis.y, m.y_axis.z, 0.0),
        Vec4::new(m.z_axis.x, m.z_axis.y, m.z_axis.z, 0.0),
        Vec4::new(m.w_axis.x, m.w_axis.y, m.w_axis.z, 1.0),
    ))
}

/// `m` for the renderer as a palette matrix: [`instance`] with x's w 0 too, as the renderer
/// wants of a palette. `None` as [`instance`] gives it.
pub(crate) fn palette(m: Mat4) -> Option<Mat4> {
    if !near(m.x_axis.w, 0.0) {
        return None;
    }
    instance(m).map(|m| {
        Mat4::from_cols(
            Vec4::new(m.x_axis.x, m.x_axis.y, m.x_axis.z, 0.0),
            m.y_axis,
            m.z_axis,
            m.w_axis,
        )
    })
}

/// A palette as it is made, written affine where it is made: every row through [`palette`]
/// in place. A row refused (not finite, or not affine beyond [`SLACK`]) is left as it is for
/// the door to refuse and count when it is given: nothing here hides a bug, and nothing
/// panics.
pub(crate) fn palette_in_place(rows: &mut [Mat4]) {
    for row in rows {
        if let Some(affine) = palette(*row) {
            *row = affine;
        }
    }
}

/// An instance list as it is made, written affine where it is made ([`palette_in_place`] for
/// instances): every matrix through [`instance`] in place, a refused one left for the door.
/// What made the list then holds what the renderer will.
pub(crate) fn instances_in_place(list: &mut [Mat4]) {
    for m in list {
        if let Some(affine) = instance(*m) {
            *m = affine;
        }
    }
}

/// Whether [`instance`] hands `m` over as it is, bit for bit.
fn exact(m: &Mat4) -> bool {
    m.y_axis.w == 0.0 && m.z_axis.w == 0.0 && m.w_axis.w == 1.0
}

/// A refused count: one more in `counts`.
fn refused(counts: &ListCounts) {
    counts.refused.fetch_add(1, Ordering::Relaxed);
}

/// The sentence of a palette the door refused, as the renderer's own are.
const REFUSED_PALETTE: &str = "a palette matrix is not finite, or its last row is further from 0 0 0 1 than the door \
     writes (1e-5)";

/// Writes instance `index` of `item` where it is ([`vc::Renderer::set_instance`]), through
/// the door. `false`, and counted in [`ListCounts::refused`], when the matrix was not given:
/// the instance keeps what it had.
pub(crate) fn set_instance(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    item: vc::ItemId,
    index: usize,
    m: Mat4,
) -> bool {
    let Some(m) = instance(m) else {
        refused(counts);
        return false;
    };
    renderer.set_instance(item, index, m);
    true
}

/// Gives a list as it is (`moved`: as a move, [`vc::Renderer::move_instances`]; else whole,
/// [`vc::Renderer::set_instances`]).
fn give(renderer: &mut vc::Renderer, item: vc::ItemId, list: &[Mat4], moved: bool) {
    if moved {
        renderer.move_instances(item, list);
    } else {
        renderer.set_instances(item, list);
    }
}

/// An item's instance list, whole or as a move ([`vc::Renderer::set_instances`],
/// [`vc::Renderer::move_instances`]), every matrix through [`instance`]. `false`, and counted
/// once, when any matrix was refused: the list is not given and the item keeps the one it
/// had (the renderer sorts a list by ground cell, so which instance is which is its own).
pub(crate) fn set_instances(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    item: vc::ItemId,
    list: &[Mat4],
    moved: bool,
) -> bool {
    if list.iter().all(|m| m.is_finite() && exact(m)) {
        give(renderer, item, list, moved);
        return true;
    }
    let given = SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        scratch.reserve(list.len());
        for &m in list {
            let Some(m) = instance(m) else {
                return false;
            };
            scratch.push(m);
        }
        give(renderer, item, &scratch, moved);
        true
    });
    if !given {
        refused(counts);
    }
    given
}

/// A palette in its place ([`vc::Renderer::set_instance_palette`]), every row through
/// [`palette`]: the renderer's own error when it refuses what the door let through, and
/// [`REFUSED_PALETTE`] (counted) when the door did not.
pub(crate) fn set_instance_palette(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    item: vc::ItemId,
    index: usize,
    rows: &[Mat4],
) -> Result<(), String> {
    if rows.iter().all(|m| m.is_finite() && palette_exact(m)) {
        return renderer.set_instance_palette(item, index, rows);
    }
    let (given, answer) = SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        scratch.reserve(rows.len());
        for &m in rows {
            let Some(m) = palette(m) else {
                return (false, Err(REFUSED_PALETTE.to_string()));
            };
            scratch.push(m);
        }
        (true, renderer.set_instance_palette(item, index, &scratch))
    });
    if !given {
        refused(counts);
    }
    answer
}

/// Whether [`palette`] hands `m` over as it is.
fn palette_exact(m: &Mat4) -> bool {
    exact(m) && m.x_axis.w == 0.0
}

/// A skinned item's instances with their palettes, whole or as a move
/// ([`vc::Renderer::set_skinned_instances`], [`vc::Renderer::move_skinned_instances`]), every
/// matrix through the door. The renderer's own error when it refuses what the door let
/// through; the door's (counted) when it did not, and then nothing is given.
pub(crate) fn set_skinned_instances(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    item: vc::ItemId,
    list: &[Mat4],
    palettes: &[&[Mat4]],
    moved: bool,
) -> Result<(), String> {
    let instances_exact = list.iter().all(|m| m.is_finite() && exact(m));
    let palettes_exact = palettes
        .iter()
        .all(|rows| rows.iter().all(|m| m.is_finite() && palette_exact(m)));
    if instances_exact && palettes_exact {
        return if moved {
            renderer.move_skinned_instances(item, list, palettes)
        } else {
            renderer.set_skinned_instances(item, list, palettes)
        };
    }
    // Both lists in the one scratch: the instances first, then every palette in a row, and a
    // slice of slices over the palettes' part. Built only on this path, so a frame whose lists
    // are exact (every one this crate makes: `Skeleton::palette_with`) allocates nothing.
    let (given, answer) = SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        scratch.reserve(list.len() + palettes.iter().map(|p| p.len()).sum::<usize>());
        for &m in list {
            let Some(m) = instance(m) else {
                return (false, Err(REFUSED_PALETTE.to_string()));
            };
            scratch.push(m);
        }
        let at = scratch.len();
        for rows in palettes {
            for &m in *rows {
                let Some(m) = palette(m) else {
                    return (false, Err(REFUSED_PALETTE.to_string()));
                };
                scratch.push(m);
            }
        }
        let (instances, rest) = scratch.split_at(at);
        let mut slices = Vec::with_capacity(palettes.len());
        let mut from = 0;
        for rows in palettes {
            slices.push(rest.get(from..from + rows.len()).unwrap_or(&[]));
            from += rows.len();
        }
        let answer = if moved {
            renderer.move_skinned_instances(item, instances, &slices)
        } else {
            renderer.set_skinned_instances(item, instances, &slices)
        };
        (true, answer)
    });
    if !given {
        refused(counts);
    }
    answer
}

/// An item's instances when it is made: through the door, a refused matrix's place taken by
/// one shrunk to nothing at the origin (there is nothing for the instance to keep, and the
/// list keeps its length: where each instance is, `vc::Renderer::instance_order`). Counted
/// per refusal.
fn made(list: &[Mat4]) -> impl Iterator<Item = Mat4> + '_ {
    list.iter()
        .map(|&m| instance(m).unwrap_or_else(|| Mat4::from_scale(Vec3::splat(OUT_SCALE))))
}

/// An item of several parts sharing one instance list
/// ([`vc::Renderer::add_lod_item`]), through the door ([`made`]). Counted in `refused` per
/// matrix that was not given as it was.
pub(crate) fn add_lod_item(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    parts: &[(vc::MeshId, vc::MaterialId, f32)],
    list: &[Mat4],
) -> vc::ItemId {
    if list.iter().all(|m| m.is_finite() && exact(m)) {
        return renderer.add_lod_item(parts, list);
    }
    let refused_n = list.iter().filter(|m| instance(**m).is_none()).count();
    let id = SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        scratch.extend(made(list));
        renderer.add_lod_item(parts, &scratch)
    });
    for _ in 0..refused_n {
        refused(counts);
    }
    id
}

/// A draw item of one mesh and one material ([`vc::Renderer::add_item`]), through the door
/// ([`add_lod_item`]).
pub(crate) fn add_item(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    mesh: vc::MeshId,
    material: vc::MaterialId,
    list: &[Mat4],
) -> vc::ItemId {
    add_lod_item(renderer, counts, &[(mesh, material, f32::INFINITY)], list)
}

/// A skinned item ([`vc::Renderer::add_skinned_item`]), through the door ([`made`]): the
/// renderer's own error when the mesh has no skin or the palette pool has no room.
pub(crate) fn add_skinned_item(
    renderer: &mut vc::Renderer,
    counts: &ListCounts,
    mesh: vc::MeshId,
    material: vc::MaterialId,
    list: &[Mat4],
) -> Result<vc::ItemId, String> {
    if list.iter().all(|m| m.is_finite() && exact(m)) {
        return renderer.add_skinned_item(mesh, material, list);
    }
    let refused_n = list.iter().filter(|m| instance(**m).is_none()).count();
    let answer = SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        scratch.extend(made(list));
        renderer.add_skinned_item(mesh, material, &scratch)
    });
    for _ in 0..refused_n {
        refused(counts);
    }
    answer
}

/// What [`ListCounts::refused`] says once among the renderer's problems.
pub(super) const REFUSED_LINE: &str = "instance matrices that were not finite or not affine were not given to the renderer: \
     those instances keep what they had (WorldRenderer::instances_refused counts them)";

#[cfg(test)]
mod tests {
    use super::*;

    /// A matrix a product of rigid transforms and their inverses leaves behind: the last row
    /// a step or two off exact, the rest as meant.
    fn drifted(m: Mat4) -> Mat4 {
        Mat4::from_cols(
            m.x_axis,
            m.y_axis,
            m.z_axis,
            Vec4::new(m.w_axis.x, m.w_axis.y, m.w_axis.z, 1.0 + 2.0 * f32::EPSILON),
        )
    }

    #[test]
    fn an_instance_within_the_slack_is_written_affine_and_keeps_its_wind() {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, -3.0)) * Mat4::from_rotation_y(0.7);
        assert_eq!(
            instance(m),
            Some(m),
            "an exact matrix is handed over as it is"
        );
        let wind = Mat4::from_cols(
            Vec4::new(m.x_axis.x, m.x_axis.y, m.x_axis.z, 0.37),
            m.y_axis,
            m.z_axis,
            m.w_axis,
        );
        assert_eq!(instance(wind), Some(wind), "x's w is the wind's: kept");
        let d = drifted(m);
        assert!(!exact(&d));
        assert_eq!(instance(d), Some(m), "the last row written exactly");
        // Each of the three within the slack: written exactly; the wind's place untouched.
        let half = SLACK * 0.5;
        let d = Mat4::from_cols(
            wind.x_axis,
            Vec4::new(m.y_axis.x, m.y_axis.y, m.y_axis.z, -half),
            Vec4::new(m.z_axis.x, m.z_axis.y, m.z_axis.z, half),
            Vec4::new(m.w_axis.x, m.w_axis.y, m.w_axis.z, 1.0 - half),
        );
        assert_eq!(instance(d), Some(wind), "within the slack, written exactly");
    }

    #[test]
    fn an_instance_beyond_the_slack_or_not_finite_is_not_given() {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, -3.0));
        let beyond = |w: f32| {
            Mat4::from_cols(
                m.x_axis,
                Vec4::new(0.0, 1.0, 0.0, 0.0),
                Vec4::new(0.0, 0.0, 1.0, 0.0),
                Vec4::new(1.0, 2.0, -3.0, w),
            )
        };
        assert!(
            instance(beyond(1.0 + 2.0 * SLACK)).is_none(),
            "a last row that means something"
        );
        assert!(instance(beyond(f32::NAN)).is_none());
        assert!(instance(beyond(f32::INFINITY)).is_none());
        let nan = Mat4::from_cols(
            Vec4::new(f32::NAN, 0.0, 0.0, 0.0),
            m.y_axis,
            m.z_axis,
            m.w_axis,
        );
        assert!(instance(nan).is_none(), "not finite anywhere: not given");
        // A projection is not an instance.
        assert!(instance(Mat4::perspective_rh(1.0, 1.5, 0.1, 100.0)).is_none());
    }

    /// A palette has no spare place: x's w is written 0 as the other three when it is rounding,
    /// and one that means something (the wind's frequency, 0.37) is refused whole.
    #[test]
    fn a_palette_is_written_affine_in_all_four_and_refuses_what_is_not_rounding() {
        let m = Mat4::from_rotation_z(0.3);
        let wind = Mat4::from_cols(
            Vec4::new(m.x_axis.x, m.x_axis.y, m.x_axis.z, 0.37),
            m.y_axis,
            m.z_axis,
            m.w_axis,
        );
        assert_eq!(palette(wind), None, "x's w 0.37 is no rounding: refused");
        let rounding = Mat4::from_cols(
            Vec4::new(m.x_axis.x, m.x_axis.y, m.x_axis.z, SLACK * 0.5),
            m.y_axis,
            m.z_axis,
            m.w_axis,
        );
        assert_eq!(palette(rounding), Some(m), "x's w within the slack: 0");
        let mut rows = vec![drifted(m), rounding, wind];
        palette_in_place(&mut rows);
        assert_eq!(
            rows,
            vec![m, m, wind],
            "what is affine is written, the rest left"
        );
        assert!(palette_exact(&rows[0]) && !palette_exact(&rows[2]));
    }

    #[test]
    fn nothing_reaches_the_renderer_but_through_the_door() {
        // The entry points of VisionCraft that take instance or palette matrices, and where
        // they may be called: this module, and nowhere else in the crate's sources.
        const ENTRY: [&str; 9] = [
            "set_instance(",
            "set_instances(",
            "move_instances(",
            "set_skinned_instances(",
            "move_skinned_instances(",
            "set_instance_palette(",
            "add_lod_item(",
            "add_skinned_item(",
            "add_item(",
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![root.clone()];
        let mut offenders = Vec::new();
        while let Some(dir) = files.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    files.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let mine = path.ends_with("renderer/door.rs");
                for (n, line) in text.lines().enumerate() {
                    let line = line.trim_start();
                    // A comment, the definition, or the door's own function of the same name,
                    // is no call to the renderer's.
                    if line.starts_with("//") || line.starts_with("fn ") || line.contains("door::")
                    {
                        continue;
                    }
                    for name in ENTRY {
                        if !line.contains(name) {
                            continue;
                        }
                        // This crate's own `add_item` (a build's: parts and instances, through
                        // the door) is called on `self`; VisionCraft's on the renderer.
                        if name == "add_item(" && (mine || line.contains("self.add_item(")) {
                            continue;
                        }
                        if !mine {
                            offenders.push(format!(
                                "{}:{}: {line}",
                                path.strip_prefix(&root).unwrap_or(&path).display(),
                                n + 1
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "VisionCraft's instance and palette entry points are called outside the door:\n{}",
            offenders.join("\n")
        );
    }
}

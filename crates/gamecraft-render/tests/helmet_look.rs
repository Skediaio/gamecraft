//! A rigid helmet follows the head of a soldier with a weapon in his hands through a look or
//! an aim (`docs/design/characters.md`, *Gear on the wearer*): its origin is the body's
//! `socket_head` carried by the head's joint as the last picture posed it, and its crown turns
//! with the head, with the weapon at the hip and aimed, standing; looked 45 degrees down, level
//! and 45 degrees up; and the picture shows its box round that place. The stills are written to
//! `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`.
//!
//! Until 2026-12-07 this was a test of `tests/gear_worn.rs`, which took 4965 s on a hosted
//! runner: the floor of the gate, two thirds of it this helmet through a look. That file was
//! split by subject in three of about the same cost, with what they share in
//! `tests/common/gear.rs`: the bare soldier's helmet and the gear on the wearer are
//! `tests/gear_worn.rs`, the crouched soldier's, the squad and the gear with a rig of its own
//! are `tests/gear_poses.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::gear::{Helmeted, helmet_follows_the_head};
use common::soldier::gpu;

/// An armed soldier's rigid helmet follows the head through a look
/// ([`helmet_follows_the_head`]), standing: with the weapon at the hip, and aimed.
#[test]
fn an_armed_soldier_s_helmet_follows_the_head_through_a_look() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    helmet_follows_the_head(
        &adapter,
        &[Helmeted::armed(1.0, false), Helmeted::armed(1.0, true)],
    );
}

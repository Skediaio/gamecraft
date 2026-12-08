//! The picture never feeds the simulation: a run of a holding, aiming character ends on the
//! same state hash whether or not a renderer drew it on the way (with its body from the
//! simulation), and the weapon is held and raised in the picture all the same. The tests skip
//! without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. The pose over the switch,
//! which the same pictures show, is `tests/weapon_pose_switch.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::soldier::*;

use gamecraft_render::WorldRenderer;
use std::collections::BTreeMap;

/// The picture never feeds the simulation: a run of a holding, aiming character ends on the
/// same state hash whether or not a renderer drew it (with its body from the simulation) on
/// the way; the weapon is held and raised in the picture all the same.
#[test]
fn drawing_a_holding_soldier_leaves_the_state_hash_alone() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let run = |mut renderer: Option<&mut WorldRenderer>| -> (u64, bool) {
        let (world, hf, id) = soldier("hand_r");
        let mut sim = gamecraft_sim::Sim::new(world).unwrap();
        let input = gamecraft_sim::Input {
            forward: 0.5,
            aiming: true,
            pitch_deg: 6.0,
            lean: 0.4,
            ..gamecraft_sim::Input::default()
        };
        let camera = views(0.95, -0.15, 3.0)[0].1;
        let mut raised = false;
        for tick in 0..40u32 {
            sim.set_input(id, input.clone()).unwrap();
            sim.step(1);
            if let Some(r) = renderer.as_deref_mut() {
                r.sync(sim.world(), Some(&hf));
                r.set_bodies(BTreeMap::from([(id, body(1.0, input.aiming, 6.0))]));
                // The renderer follows the run tick by tick, and draws the last tick's
                // picture: the ticks before are run without drawing (`WorldRenderer::advance`),
                // which poses the soldier as a picture would. Until 2026-12-07 forty pictures
                // were drawn for the one reading of a pose.
                let at = f64::from(tick) * 0.05;
                if tick + 1 < 40 {
                    r.advance(camera, at).unwrap();
                } else {
                    picture(r, camera, at);
                }
                raised |= r.hold_of(id).is_some_and(|h| h.report.aim > 0.99);
            }
        }
        (sim.state_hash(), raised)
    };
    let (plain, _) = run(None);
    let mut r = adapter.renderer();
    let (drawn, raised) = run(Some(&mut r));
    assert!(raised, "the weapon was raised in the picture");
    assert_eq!(plain, drawn, "drawing changed the state hash");
}

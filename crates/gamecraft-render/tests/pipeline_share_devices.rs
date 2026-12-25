//! Two devices in one process share no pipelines. wgpu compares devices by a number that is
//! only unique within one wgpu instance, and every `headless_gpu` has an instance of its own:
//! the second device looks like the first. Pipelines of the one handed to a renderer on the
//! other are a panic inside wgpu ("non-existent resource"), which is what this test did
//! before a device was told to the renderer's crate at its making. The GPU test skips without
//! an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use gamecraft_render::{WorldRenderer, headless_gpu, pipeline_share_stats};

#[test]
fn a_second_device_ends_the_sharing_instead_of_taking_the_first_one_s_pipelines() {
    let (first, first_queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            return;
        }
    };
    // One device: its renderers share, and the second one compiles nothing.
    let a = WorldRenderer::new_for_stills(first.clone(), first_queue.clone());
    assert_eq!(a.pipeline_builds(), 1);
    let b = WorldRenderer::new_for_stills(first.clone(), first_queue.clone());
    assert_eq!(b.pipeline_builds(), 0, "found on the device");
    assert!(pipeline_share_stats(&first).compiled >= 2);
    drop((a, b));

    // A second device, of another wgpu instance: wgpu says it is the same device.
    let (second, second_queue) = headless_gpu().expect("a second device");
    assert_eq!(first, second, "the two devices compare equal");
    // A renderer on either compiles for itself now, and neither panics.
    let on_second = WorldRenderer::new_for_stills(second.clone(), second_queue.clone());
    assert_eq!(
        on_second.pipeline_builds(),
        1,
        "nothing of the first device"
    );
    drop(on_second);
    let on_first = WorldRenderer::new_for_stills(first.clone(), first_queue.clone());
    assert_eq!(
        on_first.pipeline_builds(),
        1,
        "and the first shares no more"
    );
    assert_eq!(
        pipeline_share_stats(&first),
        Default::default(),
        "no handle is left for either"
    );
}

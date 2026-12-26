//! The pipelines of a device, shared by every renderer made on it.
//!
//! A renderer costs its pipelines: the driver compiles each one's shader on the thread that
//! asks, 50 to 70 s of one core for a renderer on a loaded software adapter
//! (`docs/decisions.md`, 2026-12-23). VisionCraft keeps the shader modules and the pipelines
//! of a device in a handle that a host passes to every renderer, and a second renderer then
//! compiles nothing. This module is that host for every [`crate::WorldRenderer`]: a handle
//! per device, found by the device, so no place that makes a renderer can forget it: a
//! window's view and its picture renderer, the command line's renderers, and the renderers a
//! test file makes one after another on its device.
//!
//! **Which devices share.** Only a device that was told here when it was made
//! ([`adopt_device`]: [`crate::headless_gpu`] does it, and the window for its own). wgpu
//! compares two devices by a number that is only unique within one wgpu instance, so two
//! devices of two instances (two calls of `headless_gpu`) look the same device, and pipelines
//! of the one handed to the other are a panic inside wgpu. Told of every device at its making,
//! this module sees that: a device that looks like one it knows already makes both of them
//! renderers without sharing, for as long as the process lives. A device it was never told of
//! shares nothing either, unless it looks like one it knows: a host that makes devices of its
//! own on several wgpu instances in one process tells this module of each.
//!
//! The devices it was told of are kept for the comparison, up to [`KNOWN_DEVICES_MAX`]; a
//! process with more than that shares nothing from then on.

use visioncraft_render as vc;

/// Devices kept for the comparison at the most. A process has one device, a few after lost
/// ones; past this number nothing is shared any more (the list cannot forget a device without
/// forgetting that a later one may only look like it).
const KNOWN_DEVICES_MAX: usize = 8;

/// The devices this module was told of. `None` for the handle: another device looked like
/// this one, so neither shares.
#[derive(Default)]
struct Known {
    devices: Vec<(wgpu::Device, Option<vc::PipelineShare>)>,
    /// More devices were made than the list holds: nothing is shared any more.
    full: bool,
}

impl Known {
    fn adopt(&mut self, device: &wgpu::Device) {
        if self.full {
            return;
        }
        if let Some(entry) = self.devices.iter_mut().find(|(known, _)| known == device) {
            // Two devices that cannot be told apart: the handle goes, and its pipelines with
            // the last renderer that holds them.
            entry.1 = None;
        } else if self.devices.len() < KNOWN_DEVICES_MAX {
            self.devices
                .push((device.clone(), Some(vc::PipelineShare::new(device))));
        } else {
            self.full = true;
            self.devices.clear();
        }
    }

    fn share_of(&self, device: &wgpu::Device) -> Option<vc::PipelineShare> {
        let (_, share) = self.devices.iter().find(|(known, _)| known == device)?;
        share.clone()
    }
}

/// Runs `f` on the known devices. Natively they are the process's, under a lock: renderers
/// are made on many threads (every test of a file has its own). In the browser a device
/// cannot leave its thread, so they are the thread's.
#[cfg(not(target_arch = "wasm32"))]
fn with_known<R>(f: impl Fn(&mut Known) -> R) -> R {
    use std::sync::{Mutex, PoisonError};
    static KNOWN: Mutex<Known> = Mutex::new(Known {
        devices: Vec::new(),
        full: false,
    });
    // A panic under the lock leaves the list as it was: still good.
    f(&mut KNOWN.lock().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(target_arch = "wasm32")]
fn with_known<R>(f: impl Fn(&mut Known) -> R) -> R {
    use std::cell::RefCell;
    thread_local! {
        static KNOWN: RefCell<Known> = RefCell::new(Known::default());
    }
    // A list in use already (it cannot be: nothing here calls back) or a thread that is
    // ending gets an empty one: nothing is shared then, and a renderer compiles.
    KNOWN
        .try_with(|known| known.try_borrow_mut().ok().map(|mut known| f(&mut known)))
        .ok()
        .flatten()
        .unwrap_or_else(|| f(&mut Known::default()))
}

/// Tells this module of a device that was just made, so that the renderers made on it share
/// their pipelines. Call it once per device, where the device is made, and before its first
/// renderer: [`crate::headless_gpu`] does. A second call for the same device, or a call for
/// another device that wgpu cannot tell from it, ends the sharing for both.
pub fn adopt_device(device: &wgpu::Device) {
    with_known(|known| known.adopt(device));
}

/// The handle a renderer on `device` is made with: the device's own when this module was told
/// of it, else none, and the renderer compiles for itself as before.
pub(crate) fn of(device: &wgpu::Device) -> Option<vc::PipelineShare> {
    with_known(|known| known.share_of(device))
}

/// What the renderers of a device compiled and found so far ([`pipeline_share_stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PipelineShareStats {
    /// Sets of pipelines made on the device since its first renderer (each compiled when it is
    /// first used, or ahead: [`crate::WorldRenderer::pipelines_ahead`]): the scene's, the
    /// sampled ones, the skinned and the tangent twins, each counted once.
    pub compiled: u32,
    /// Sets a renderer asked for and found made.
    pub found: u32,
    /// Sets held now, by renderers or for the next one.
    pub held: usize,
}

/// The counts of `device`'s shared pipelines, for tests and measurements: all zero for a
/// device that shares nothing.
pub fn pipeline_share_stats(device: &wgpu::Device) -> PipelineShareStats {
    let Some(share) = of(device) else {
        return PipelineShareStats::default();
    };
    let stats = share.stats();
    PipelineShareStats {
        compiled: stats.made,
        found: stats.found,
        held: stats.scene + stats.sampled + stats.skinned + stats.tangent,
    }
}

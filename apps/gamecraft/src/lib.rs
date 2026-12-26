//! The GameCraft window (layer L5): a person walks a character through a world, natively and
//! in the browser on WebGPU, with plain winit on wgpu (no UI toolkit; the interface is M10).
//!
//! - [`game::Game`] is the game without a window: the engine's session (every change is a
//!   command: `sim.start`, `sim.input`, `sim.step`), a fixed simulation step with at most a
//!   few ticks per frame, the picture interpolated between the last two ticks, the cameras and
//!   what the scenario tells its player (the messages addressed to it, the objectives).
//! - [`view::GameView`] draws a game into a colour target with `gamecraft-render`: the
//!   window's surface, or a texture in the offscreen test.
//! - `app` is the winit window around them, natively and in the browser; natively it takes
//!   the JSON-lines control protocol on stdin (`--stdin`) and on a local socket (`--control`),
//!   so an agent drives the window a person is watching.
//! - `control` (native only) is where those lines come from and how each is answered between
//!   two frames, with the window's frame for `view.screenshot` and what the latest frame
//!   played for `graph.state`.
//! - `asset_reader` (native only) reads the files of the open project's models on threads the
//!   window owns while frames are drawn, and hands them over in the order asked.
//! - [`assets`] loads the model assets of a world shown without a project (the browser's
//!   `web` fetches them): the files each model needs, and its measurement for the simulation.
//! - [`late`] says which files a page still has to fetch while its game runs, each once, and
//!   hands over what came in the order asked ([`in_order`], as the native reader does).
//! - [`bundled`] (native) reads the marker of a game an export put beside the program, which
//!   the window opens when no world is given; the page in a browser reads the same marker
//!   itself (`web`), which the page's head names.
//! - [`heightmap`] loads the ground the same way (the tiles of the world's heightmap), and
//!   [`limited`] keeps a few futures in flight at a time for it, with plain `std`.
//! - [`stream_budget`] is the memory budget the page in a browser streams its cells within:
//!   an eighth of what the browser says the device has, `?memory=<MiB>` over it.
//! - [`diag`] says the window's diagnostics on standard error (`say!`), a write that fails let
//!   go, and on the browser's console on the web.
//! - [`profile`] is what the window's frames cost, stage by stage, and the work they did: kept
//!   by the view, answered by `view.stats` and said in the title while F3 has it on.
//!
//! - [`audio`] plays what the listener hears as the picture shows it reaching the ear: a
//!   pack's samples or the window's own, through Web Audio in the browser, a speaker behind
//!   the cargo feature `native-audio` (on in the release binaries), or nothing (`audio::NullBackend`).
//!
//! The pure parts ([`input`], [`pad`], [`clock`], [`pose`], [`rig`], [`notices`], [`args`],
//! [`assets`], [`heightmap`], [`keys`], [`limited`], [`audio`], [`stream_budget`]) are tested
//! without a GPU.

// The window is outside the deterministic core (layers L0 to L3): its camera and interpolation
// maths is for display only and never reaches a simulation result, so the platform's sines are
// fine here.
#![allow(clippy::disallowed_methods)]

pub mod app;
pub mod args;
#[cfg(not(target_arch = "wasm32"))]
pub mod asset_reader;
pub mod assets;
pub mod audio;
pub mod bundled;
pub mod clock;
#[cfg(not(target_arch = "wasm32"))]
pub mod control;
pub mod diag;
pub mod display;
pub mod files_bar;
pub mod game;
pub mod gamepads;
pub mod heightmap;
pub mod in_order;
pub mod input;
pub mod keys;
pub mod late;
pub mod limited;
pub mod loading;
pub mod notices;
/// A window that shows its loading screen while its game is read.
#[cfg(not(target_arch = "wasm32"))]
pub mod opening;
pub mod pad;
pub mod pipelines;
/// The grown plants of a page's world, kept in the browser from one visit to the next.
pub mod plant_shelf;
pub mod pose;
/// What the window's frames cost, stage by stage ([`view::GameView::stats`], `view.stats`).
pub mod profile;
pub mod rig;
pub mod stream_budget;
pub mod view;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_plants;

#[cfg(test)]
mod tests;

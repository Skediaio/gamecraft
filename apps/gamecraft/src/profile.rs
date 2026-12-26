//! What the window's frames cost, stage by stage: kept by the view ([`crate::view::GameView`]),
//! answered by `view.stats` and said in the window's title while the frame line is on (F3).
//! The profile itself is the renderer's ([`gamecraft_render::frame_profile`]), which a host
//! without a window keeps of its pictures under the same names.

pub use gamecraft_render::frame_profile::*;

//! A renderer made for pictures alone ([`WorldRenderer::new_for_stills`]) draws the pictures
//! a window's renderer does ([`WorldRenderer::new`]), to the byte: a third person of a dressed
//! soldier, and the same soldier's first person. The window's renderer compiles the live view's
//! pipelines first and the pictures' at its first picture; one made for pictures compiles one
//! set, which on a software adapter is half the work and 700 MB less (2026-12-07,
//! `docs/decisions.md`). The tests skip without a GPU adapter and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]
mod common;

use common::first_person::*;
use gamecraft_render::{Camera, PictureRequest};

#[test]
fn a_renderer_made_for_stills_draws_the_pictures_a_window_s_renderer_does() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (world, hf, id) = soldier(dressed());
    let third_person = Camera {
        position: [2.2, 1.5, -2.6],
        target: [0.0, 1.1, 0.0],
        fov_y_deg: 50.0,
    };
    let cameras = [third_person, eyes_at([0.0, 0.0, 0.0], 1.65, 0.0)];
    let mut all: Vec<Vec<Vec<u8>>> = Vec::new();
    for start in [Start::Window, Start::Stills] {
        let mut r = adapter.renderer_started(start);
        r.set_followed_character(Some(id));
        let problems = r.sync(&world, Some(&hf));
        assert!(problems.is_empty(), "{start:?}: {problems:?}");
        let mut mine = Vec::new();
        for camera in cameras {
            let p = r
                .render(&PictureRequest {
                    width: W,
                    height: H,
                    camera,
                    time_s: 0.0,
                    shadow_filter: None,
                    exposure: None,
                })
                .unwrap();
            mine.push(p.rgba);
        }
        all.push(mine);
    }
    for (which, (window, stills)) in all[0].iter().zip(&all[1]).enumerate() {
        assert_eq!(window.len(), stills.len(), "picture {which}: the same size");
        assert!(
            window == stills,
            "picture {which}: a renderer made for stills draws another picture than a \
             window's"
        );
    }
}

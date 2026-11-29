//! The frame path: a [`Game`] drawn into a colour target with `gamecraft-render`. A window
//! draws into its surface, the offscreen test into a texture; both take this path.

use crate::game::Game;
use crate::rig::ViewMode;
use gamecraft_render::{Quality, RenderError, ShadowFilter, WorldRenderer};
use web_time::Instant;

/// The renderer of a game's frames on one device.
pub struct GameView {
    renderer: WorldRenderer,
    /// The problems of the last sync, so new ones are told once.
    problems: Vec<String>,
    /// The last frame's scene (checked or built, and uploaded) and its draw, milliseconds.
    timings: (f64, f64),
}

impl GameView {
    /// A view on `device` with live frames of `quality` and, over the quality's own, the sun's
    /// shadow filter `shadow_filter` (`None`: the quality's), `width` x `height` pixels.
    /// Compiles the renderer's pipelines, so this takes a moment.
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        quality: Quality,
        shadow_filter: Option<ShadowFilter>,
        (width, height): (u32, u32),
    ) -> GameView {
        let mut renderer = WorldRenderer::new(device, queue);
        renderer.set_quality(quality);
        renderer.set_shadow_filter(shadow_filter);
        renderer.resize(width, height);
        GameView {
            renderer,
            problems: Vec::new(),
            timings: (0.0, 0.0),
        }
    }

    /// The last frame's scene sync (the scene checked against the world, built when something
    /// drawn changed, models read and uploaded) and its draw, milliseconds: what a frame cost,
    /// in two parts.
    pub fn last_timings(&self) -> (f64, f64) {
        self.timings
    }

    /// Hands asset files to the renderer ([`Game::take_assets`]).
    pub fn provide_assets(&mut self, files: Vec<(String, Vec<u8>)>) {
        for (path, bytes) in files {
            self.renderer.provide_asset(&path, bytes);
        }
    }

    /// The frames' size changed (the window was resized).
    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    /// Records a frame of `game` into `target` (a view in its texture's own format); submit
    /// `encoder` afterwards. Returns the renderer's problems that are new since the last frame
    /// (an unknown plant species, ...), as sentences to tell.
    pub fn draw(
        &mut self,
        game: &mut Game,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<Vec<String>, RenderError> {
        let world = game.display_world();
        let clock = Instant::now();
        self.renderer.set_hidden_character(game.hidden_character());
        self.renderer.set_followed_character(game.player());
        let problems = self.renderer.sync(&world, game.heights());
        let scene_ms = clock.elapsed().as_secs_f64() * 1000.0;
        let clock = Instant::now();
        let fresh: Vec<String> = problems
            .iter()
            .filter(|p| !self.problems.contains(p))
            .cloned()
            .collect();
        self.problems = problems;
        self.renderer.set_effects(&game.effects());
        // What the launchers did in the steps: clips, kicks and flashes, on the clock drawn with.
        for shot in game.take_shots() {
            self.renderer
                .shot(shot.entity, shot.kind, shot.at_s, shot.point);
        }
        self.renderer.set_crosshair(
            game.view() == ViewMode::FirstPerson && game.player().is_some() && game.crosshair(),
        );
        let (width, height) = self.renderer.size();
        // The player's latest shot kicks a first-person camera.
        let kick = game
            .player()
            .filter(|_| game.view() == ViewMode::FirstPerson)
            .map_or(0.0, |player| {
                self.renderer.recoil_deg(player, game.time_s())
            });
        let camera = game.camera_kicked(f64::from(width) / f64::from(height), kick);
        // What the player carries, held to the eye while the view is through them, kept out
        // of the walls and off the ground: a ray from the camera along the weapon.
        self.renderer.set_held(game.held_from(&camera));
        self.renderer
            .draw(&camera, game.time_s(), target, encoder)?;
        self.timings = (scene_ms, clock.elapsed().as_secs_f64() * 1000.0);
        Ok(fresh)
    }

    /// How many times the scene was built: a walk moves characters without a rebuild.
    pub fn rebuild_count(&self) -> u64 {
        self.renderer.rebuild_count()
    }
}

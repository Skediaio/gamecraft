//! The interface layer of the renderer: an egui context that builds a frame of interface, the
//! pack images it shows as textures, and egui-wgpu painting it over a frame, live or into a
//! picture (`docs/design/hud.md`). The HUD ([`crate::hud`]) uses it; so will the inventory
//! screen. egui builds and paints here, headless (no window, no input): the window's input
//! (egui-winit) belongs to `apps/gamecraft`.
//!
//! Fonts go through egui's font system (its default font now, pack fonts later). A frame is
//! laid out in points at one point to the pixel, so a size given as a share of the frame's
//! height is the same in a still and in the window.
//!
//! egui blends in gamma space: a still is painted through a non-sRGB view of its texture so
//! that it looks as it does in a window on a gamma surface; egui-wgpu also draws on an sRGB
//! target (the live frame's), converting in its shader.

use crate::model::Rgba;
use std::collections::BTreeMap;

/// A frame of interface built and tessellated, ready to paint.
pub(crate) struct UiFrame {
    textures_delta: egui::TexturesDelta,
    jobs: Vec<egui::ClippedPrimitive>,
    size_px: [u32; 2],
}

impl Drop for UiFrame {
    fn drop(&mut self) {
        // egui insists that texture changes are handled or cleared before they are dropped.
        self.textures_delta.clear();
    }
}

/// The egui context, its painters (one per target format met) and the pack images it shows.
pub(crate) struct Ui {
    ctx: egui::Context,
    painters: Vec<(wgpu::TextureFormat, egui_wgpu::Renderer)>,
    images: BTreeMap<String, egui::TextureHandle>,
}

impl Ui {
    pub(crate) fn new() -> Ui {
        Ui {
            ctx: egui::Context::default(),
            painters: Vec::new(),
            images: BTreeMap::new(),
        }
    }

    /// The egui texture and the pixel size of a pack image, loading it from `pixels` the
    /// first time it is asked for.
    pub(crate) fn image(&mut self, path: &str, pixels: &Rgba) -> (egui::TextureId, [f32; 2]) {
        let size = [pixels.width as usize, pixels.height as usize];
        let handle = self.images.entry(path.to_string()).or_insert_with(|| {
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels.pixels);
            self.ctx
                .load_texture(path, image, egui::TextureOptions::LINEAR)
        });
        (handle.id(), [pixels.width as f32, pixels.height as f32])
    }

    /// Forgets a pack image (its file changed).
    pub(crate) fn forget(&mut self, path: &str) {
        self.images.remove(path);
    }

    /// Builds one frame of interface on a surface of `size_px` pixels: `build` paints on it.
    pub(crate) fn run(
        &mut self,
        size_px: [u32; 2],
        mut build: impl FnMut(&egui::Context, &egui::Painter),
    ) -> UiFrame {
        let screen = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size_px[0] as f32, size_px[1] as f32),
        );
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        #[allow(deprecated)]
        let salt = egui::Id::new("gamecraft hud");
        let output = ctx.run_ui(input, |ui| {
            let painter = ui
                .ctx()
                .layer_painter(egui::LayerId::new(egui::Order::Foreground, salt))
                .with_clip_rect(screen);
            build(ui.ctx(), &painter);
        });
        let jobs = self.ctx.tessellate(output.shapes, 1.0);
        UiFrame {
            textures_delta: output.textures_delta,
            jobs,
            size_px,
        }
    }

    /// Paints `frame` over `target` (a view of `format`), on top of what is there. egui-wgpu
    /// handles a gamma or an sRGB target alike.
    pub(crate) fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        frame: UiFrame,
    ) -> Result<(), String> {
        let index = match self.painters.iter().position(|(f, _)| *f == format) {
            Some(i) => i,
            None => {
                self.painters.push((
                    format,
                    egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default()),
                ));
                self.painters.len() - 1
            }
        };
        let Some((_, painter)) = self.painters.get_mut(index) else {
            return Err("the interface painter is missing".to_string());
        };
        for (id, deltas) in &frame.textures_delta.set {
            for delta in deltas {
                painter.update_texture(device, queue, *id, delta);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: frame.size_px,
            pixels_per_point: 1.0,
        };
        let extra = painter.update_buffers(device, queue, encoder, &frame.jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("gamecraft interface"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            painter.render(&mut pass, &frame.jobs, &screen);
        }
        for id in &frame.textures_delta.free {
            painter.free_texture(id);
        }
        // Command buffers the painter's callbacks made (none here) go with the encoder's.
        drop(extra);
        Ok(())
    }
}

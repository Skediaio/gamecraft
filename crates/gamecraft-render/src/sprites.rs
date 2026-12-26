//! Sprites over the picture: images of a pack drawn as textured quads with their alpha, after
//! the world is drawn and before anything else of an interface. A held view's overlay and
//! compass face are made of them ([`crate::held_view`]: where each quad falls and what it
//! samples). The images are the pack's own, handed over like a decal's
//! ([`crate::WorldRenderer::provide_asset`]) and uploaded once ([`SpriteTextures`]).
//!
//! A live frame draws them on the target after the copy of the renderer's output ([`Blit`]);
//! a picture has them composited onto its pixels ([`composite_still`]), through the same
//! pipeline, so a still and a window show the same thing. An sRGB target blends in linear
//! light; a plain one gets the encoded colour, as the copy does.
//!
//! Two images are the engine's own, whatever the packs hold: [`WHITE`], one opaque white
//! pixel, for a quad in its tint alone (a backing, a dark table), and [`LINE`], one pixel wide
//! and four tall with the alpha 0, 1, 1, 0, for a line with a soft edge: a quad a core wide
//! and two pixels more shows a line of that core ([`crate::map`]). Their paths lie under
//! `gamecraft/` inside `assets/`, a folder the packs leave to the engine.

use crate::held_view::{Quad, Sampling};
use crate::images_ahead::ImagesAhead;
use crate::model::{self, Rgba};
use gamecraft_math::Portable;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

/// A quad to draw: its corners in normalised device coordinates (-1 to 1, y up), where each
/// samples its image (u right, v down), its opacity, and what the image is multiplied by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sprite {
    /// The image's top left, top right, bottom right and bottom left corners.
    pub corners: [[f32; 2]; 4],
    /// Where each corner samples the image (0 to 1 inside it; outside, the image's edge).
    pub uv: [[f32; 2]; 4],
    /// The opacity, 0 to 1, on top of the image's own alpha.
    pub alpha: f32,
    /// The image multiplied by this (red, green, blue, alpha), each 0 to 1.
    pub tint: [f32; 4],
}

/// The engine's own white pixel: one image, opaque white, for a quad in its tint alone.
pub(crate) const WHITE: &str = "gamecraft/white.png";
/// The engine's own line profile: one pixel wide and four tall, alpha 0, 1, 1, 0 top to
/// bottom, for a line with a soft edge.
pub(crate) const LINE: &str = "gamecraft/line.png";
/// The engine's own feather: one pixel wide and two tall, alpha 0 then 1, whose middle half
/// is a ramp: a quad two pixels tall straddling an edge gives its box-filtered coverage
/// ([`crate::map::vector`]).
pub(crate) const FEATHER: &str = "gamecraft/feather.png";
/// The engine's own tent: one pixel wide and three tall, alpha 0, 1, 0, for a stroke narrower
/// than a pixel at the width's opacity.
pub(crate) const TENT: &str = "gamecraft/tent.png";
/// The side of the engine's own disc ([`DISC`]), for the joins and the round caps of a stroke.
pub(crate) const DISC_SIDE: u32 = 64;
/// The engine's own disc: white with the analytic coverage of a circle filling it, for the
/// joins and the round caps of a stroke of the map's vector layer.
pub(crate) const DISC: &str = "gamecraft/disc.png";

const SHADER: &str = r"
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_clamp: sampler;

struct Vertex {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) alpha: f32,
    @location(3) tint: vec4<f32>,
};

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) tint: vec4<f32>,
};

@vertex
fn vs_main(v: Vertex) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(v.position, 0.0, 1.0);
    out.uv = v.uv;
    out.alpha = v.alpha;
    out.tint = v.tint;
    return out;
}

@fragment
fn fs_copy(in: Varyings) -> @location(0) vec4<f32> {
    let c = textureSample(source, linear_clamp, in.uv);
    return vec4<f32>(c.rgb * in.tint.rgb, c.a * in.alpha * in.tint.a);
}

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    let x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

@fragment
fn fs_encode(in: Varyings) -> @location(0) vec4<f32> {
    let c = textureSample(source, linear_clamp, in.uv);
    return vec4<f32>(srgb_encode(c.rgb * in.tint.rgb), c.a * in.alpha * in.tint.a);
}
";

/// The format of the sprites' images: sRGB RGBA8, as the renderer's output.
pub(crate) const IMAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Floats in a sprite's vertex: x, y, u, v, alpha, red, green, blue, tint alpha.
const VERTEX_FLOATS: usize = 9;
/// Bytes of a vertex.
const VERTEX_BYTES: usize = VERTEX_FLOATS * core::mem::size_of::<f32>();

/// The sprite shader, its layouts and sampler, and a pipeline per target format met so far.
pub(crate) struct Sprites {
    module: wgpu::ShaderModule,
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    mip_sampler: wgpu::Sampler,
    linear_sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    pipelines: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Sprites {
    /// The shader and layouts on `device`; pipelines are made on first use per format.
    pub(crate) fn new(device: &wgpu::Device) -> Sprites {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gamecraft sprites"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gamecraft sprites"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gamecraft sprites"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let mip_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gamecraft sprites"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // The address mode is the default, clamp to edge: an overlay's bars stretch the
            // image's edge over them.
            ..Default::default()
        });
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gamecraft bitmap text"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            lod_max_clamp: 0.0,
            ..Default::default()
        });
        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gamecraft pixel-aligned sprites"),
            lod_max_clamp: 0.0,
            ..Default::default()
        });
        Sprites {
            module,
            bind_group_layout,
            pipeline_layout,
            mip_sampler,
            linear_sampler,
            nearest_sampler,
            pipelines: Vec::new(),
        }
    }

    /// The layout a sprite's image binds its texture and this sampler with.
    pub(crate) fn bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.bind_group_layout
    }

    /// The sampler for a whole sprite image.
    pub(crate) fn sampler(&self) -> &wgpu::Sampler {
        &self.mip_sampler
    }

    /// Binds an image's `view` with `sampler`.
    fn bind(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gamecraft sprite"),
            layout: self.bind_group_layout(),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    /// Binds a whole image's `texture`, with all its mips, for a sprite that shows it.
    pub(crate) fn bind_whole(
        &self,
        device: &wgpu::Device,
        texture: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.bind(device, &view, self.sampler())
    }

    /// Records `batches` over `target` (a colour target of `format`, the one
    /// [`crate::blit::Blit::check_target`] returned), on top of what it holds, in the order
    /// given. Nothing for no quads.
    pub(crate) fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        batches: &[Arc<Batch>],
    ) {
        if batches.iter().all(|batch| batch.runs.is_empty()) {
            return;
        }
        let pipeline = match self.pipelines.iter().position(|(f, _)| *f == format) {
            Some(i) => match self.pipelines.get(i) {
                Some((_, pipeline)) => pipeline.clone(),
                None => return,
            },
            None => {
                let pipeline = self.pipeline(device, format);
                self.pipelines.push((format, pipeline.clone()));
                pipeline
            }
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gamecraft sprites"),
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
        });
        pass.set_pipeline(&pipeline);
        for batch in batches {
            let Some(vertices) = &batch.vertices else {
                continue;
            };
            pass.set_vertex_buffer(0, vertices.slice(..));
            for (bind_group, range) in &batch.runs {
                pass.set_bind_group(0, bind_group, &[]);
                pass.draw(range.clone(), 0..1);
            }
        }
    }

    /// The pipeline for a target of `format`: a plain sample when the target encodes sRGB
    /// itself, else one that encodes in the shader; alpha blended over what is there.
    fn pipeline(&self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let fragment = if format.is_srgb() {
            "fs_copy"
        } else {
            "fs_encode"
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gamecraft sprites"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32,
                            offset: 16,
                            shader_location: 2,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 20,
                            shader_location: 3,
                        },
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// Quads as [`Sprites`] draws them: their vertices on the GPU, and which of them show which
/// image. A batch can be drawn over any number of frames.
pub(crate) struct Batch {
    /// Six vertices a quad; `None` for no quads.
    vertices: Option<wgpu::Buffer>,
    /// Neighbours that show the same image the same way are one draw: the quads of a draw
    /// cover each other in their order, as those of one draw each did.
    runs: Vec<(wgpu::BindGroup, Range<u32>)>,
}

impl Batch {
    /// How many quads it draws.
    pub(crate) fn quads(&self) -> u64 {
        self.runs
            .iter()
            .map(|(_, range)| u64::from(range.end.saturating_sub(range.start) / QUAD_VERTICES))
            .sum()
    }
}

/// The vertices of a quad: two triangles.
const QUAD_VERTICES: u32 = 6;

/// A [`Batch`] being laid, quad after quad.
#[derive(Default)]
pub(crate) struct Laying {
    bytes: Vec<u8>,
    /// Neighbours that show the same image the same way, and their vertices.
    runs: Vec<(String, Sampling, Range<u32>)>,
}

impl Laying {
    /// Lays `sprite`, which shows `image`.
    pub(crate) fn lay(&mut self, image: &str, sampling: Sampling, sprite: &Sprite) {
        let first = u32::try_from(self.bytes.len() / VERTEX_BYTES).unwrap_or(u32::MAX);
        let Some(end) = first.checked_add(QUAD_VERTICES) else {
            return;
        };
        match self.runs.last_mut() {
            Some((path, how, range)) if path == image && *how == sampling => range.end = end,
            _ => self.runs.push((image.to_string(), sampling, first..end)),
        }
        // The image's top left, top right, bottom right, then top left, bottom right, bottom
        // left, in the order of [`Sprite::corners`].
        let [p0, p1, p2, p3] = sprite.corners;
        let [t0, t1, t2, t3] = sprite.uv;
        let [r, g, b, a] = sprite.tint;
        for ([x, y], [u, v]) in [(p0, t0), (p1, t1), (p2, t2), (p0, t0), (p2, t2), (p3, t3)] {
            let vertex: [f32; VERTEX_FLOATS] = [x, y, u, v, sprite.alpha, r, g, b, a];
            for value in vertex {
                self.bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }

    /// The quads laid, on the GPU. `bind` gives an image's bind group; the quads of an image
    /// it has none for are left out.
    pub(crate) fn batch(
        self,
        device: &wgpu::Device,
        bind: &mut dyn FnMut(&str, Sampling) -> Option<wgpu::BindGroup>,
    ) -> Batch {
        let runs: Vec<_> = self
            .runs
            .into_iter()
            .filter_map(|(image, sampling, range)| Some((bind(&image, sampling)?, range)))
            .collect();
        if runs.is_empty() {
            return Batch {
                vertices: None,
                runs,
            };
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gamecraft sprites"),
            size: self.bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        if let Ok(mut mapped) = buffer.slice(..).get_mapped_range_mut() {
            mapped.copy_from_slice(&self.bytes);
        }
        buffer.unmap();
        Batch {
            vertices: Some(buffer),
            runs,
        }
    }
}

/// The GPU and the files the sprites' images come from: the renderer's device and its queue,
/// and the handed-over files by their path inside a pack's `assets/` folder.
pub(crate) struct Gpu<'a> {
    pub(crate) device: &'a wgpu::Device,
    pub(crate) queue: &'a wgpu::Queue,
    pub(crate) files: &'a BTreeMap<String, Vec<u8>>,
}

/// A quad of a picture `width` x `height` pixels as a sprite: its corners in normalised device
/// coordinates. Numbers that are not finite fall to the picture's middle.
pub(crate) fn sprite_of(quad: &Quad, width: u32, height: u32) -> Sprite {
    sprite_at(quad, quad.corners, width, height)
}

/// [`sprite_of`] the quad with its corners at `corners`.
pub(crate) fn sprite_at(quad: &Quad, corners: [[f64; 2]; 4], width: u32, height: u32) -> Sprite {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let corners = corners.map(|[x, y]| {
        let (x, y) = if x.is_finite() && y.is_finite() {
            (x, y)
        } else {
            (w * 0.5, h * 0.5)
        };
        [(x / w * 2.0 - 1.0) as f32, (1.0 - y / h * 2.0) as f32]
    });
    let uv = quad.uv.map(|[u, v]| {
        [
            if u.is_finite() { u as f32 } else { 0.0 },
            if v.is_finite() { v as f32 } else { 0.0 },
        ]
    });
    let unit = |v: f64| {
        if v.is_finite() {
            v.clamp(0.0, 1.0) as f32
        } else {
            1.0
        }
    };
    let [r, g, b, a] = quad.tint;
    Sprite {
        corners,
        uv,
        alpha: if quad.alpha.is_finite() {
            quad.alpha.clamp(0.0, 1.0) as f32
        } else {
            1.0
        },
        tint: [unit(r), unit(g), unit(b), unit(a)],
    }
}

/// The images sprites show: decoded from the handed-over files, by their path inside a pack's
/// `assets/` folder, and uploaded once.
#[derive(Default)]
pub(crate) struct SpriteTextures {
    /// What became of decoding each image asked for so far: its pixels, or why not.
    images: BTreeMap<String, Result<Rgba, String>>,
    /// The decoded images on the GPU, with the bind group a sprite binds them with. Kept for
    /// as long as the image is shown (a texture is freed with its last handle).
    uploaded: BTreeMap<String, UploadedSprite>,
}

struct UploadedSprite {
    view: wgpu::TextureView,
    mipmapped: Option<wgpu::BindGroup>,
    linear: Option<wgpu::BindGroup>,
    nearest: Option<wgpu::BindGroup>,
}

impl SpriteTextures {
    /// The size of `path`'s image, decoding it from `files` the first time it is asked for
    /// (from a result decoded ahead when `decoded` holds its bytes, else here: the same
    /// pixels); `None` when its file was not handed over or cannot be read ([`Self::problem`]
    /// says which).
    pub(crate) fn size_of(
        &mut self,
        path: &str,
        files: &BTreeMap<String, Vec<u8>>,
        decoded: &mut ImagesAhead,
    ) -> Option<(u32, u32)> {
        if !self.images.contains_key(path) {
            let decoded = match path {
                WHITE => Ok(model::Rgba {
                    width: 1,
                    height: 1,
                    pixels: vec![255; 4],
                }),
                LINE => Ok(model::Rgba {
                    width: 1,
                    height: 4,
                    pixels: vec![
                        255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0,
                    ],
                }),
                FEATHER => Ok(model::Rgba {
                    width: 1,
                    height: 2,
                    pixels: vec![255, 255, 255, 0, 255, 255, 255, 255],
                }),
                TENT => Ok(model::Rgba {
                    width: 1,
                    height: 3,
                    pixels: vec![255, 255, 255, 0, 255, 255, 255, 255, 255, 255, 255, 0],
                }),
                DISC => Ok(disc(DISC_SIDE)),
                _ => files
                    .get(path)
                    .ok_or_else(|| {
                        "its file was not handed to the renderer (the host reads it from the open \
                         project's packs; asset.list shows what they hold)"
                            .to_string()
                    })
                    .and_then(|bytes| decoded.decode(bytes)),
            };
            self.images.insert(path.to_string(), decoded);
        }
        self.images
            .get(path)
            .and_then(|read| read.as_ref().ok())
            .map(|image| (image.width, image.height))
    }

    /// The decoded pixels of `path`, once [`Self::size_of`] has read it.
    pub(crate) fn pixels(&self, path: &str) -> Option<&Rgba> {
        self.images.get(path).and_then(|read| read.as_ref().ok())
    }

    /// Why `path`'s image cannot be drawn, when it cannot: a sentence for the renderer's
    /// problems.
    pub(crate) fn problem(&self, path: &str) -> Option<String> {
        self.images
            .get(path)
            .and_then(|read| read.as_ref().err())
            .map(|why| format!("The image `{path}` is not drawn: {why}."))
    }

    /// Forgets `path` (its file changed): it is read and uploaded again when asked for.
    pub(crate) fn forget(&mut self, path: &str) {
        self.images.remove(path);
        self.uploaded.remove(path);
    }

    /// Keeps the pixels of an image that is no pack's file (a picture the window drew: a
    /// tile of the game master's catalog, [`crate::panel::PanelRowKind::Tile`]) under
    /// `path`, as a file's decoded image is kept: asked for by that path from now on, and
    /// uploaded again.
    pub(crate) fn keep(&mut self, path: &str, pixels: Rgba) {
        self.forget(path);
        self.images.insert(path.to_string(), Ok(pixels));
    }

    /// The bind group a sprite showing `path` draws with, uploading the image the first time
    /// (it must have been decoded, by [`Self::size_of`]); `None` when there is none to show.
    pub(crate) fn bind_group(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sprites: &Sprites,
        path: &str,
        sampling: Sampling,
    ) -> Option<wgpu::BindGroup> {
        let image = self.images.get(path)?.as_ref().ok()?;
        let uploaded = self
            .uploaded
            .entry(path.to_string())
            .or_insert_with(|| UploadedSprite {
                view: upload(device, queue, image),
                mipmapped: None,
                linear: None,
                nearest: None,
            });
        let (group, sampler) = match sampling {
            Sampling::Mipmapped => (&mut uploaded.mipmapped, sprites.sampler()),
            Sampling::Linear => (&mut uploaded.linear, &sprites.linear_sampler),
            Sampling::Nearest => (&mut uploaded.nearest, &sprites.nearest_sampler),
        };
        Some(
            group
                .get_or_insert_with(|| sprites.bind(device, &uploaded.view, sampler))
                .clone(),
        )
    }
}

/// The engine's disc of `side` pixels: white everywhere (so that magnifying it keeps its
/// edge clean), and in each pixel the share of it that lies in the circle touching the
/// square's sides, counted on a 16 x 16 grid of samples.
fn disc(side: u32) -> Rgba {
    const SAMPLES: u32 = 16;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    let centre = f64::from(side) * 0.5;
    let radius_squared = centre * centre;
    for y in 0..side {
        for x in 0..side {
            let mut inside = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let px = f64::from(x) + (f64::from(sx) + 0.5) / f64::from(SAMPLES) - centre;
                    let py = f64::from(y) + (f64::from(sy) + 0.5) / f64::from(SAMPLES) - centre;
                    if px * px + py * py <= radius_squared {
                        inside += 1;
                    }
                }
            }
            let alpha = ((inside * 255 + (SAMPLES * SAMPLES) / 2) / (SAMPLES * SAMPLES)) as u8;
            pixels.extend([255, 255, 255, alpha]);
        }
    }
    Rgba {
        width: side,
        height: side,
        pixels,
    }
}

/// The levels of an image's mips: both axes halve up to the first level whose shorter axis is
/// one texel. Each level uses at most a quarter of the preceding level's bytes, including for
/// skinny images. 1D engine textures (solid and line profile) keep their original sampling.
pub(crate) fn mip_levels(width: u32, height: u32) -> u32 {
    width.min(height).max(1).ilog2() + 1
}

/// A texture for an image of `width` x `height` pixels and its mips, nothing in it yet.
pub(crate) fn image_texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gamecraft sprite"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_levels(width, height),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: IMAGE_FORMAT,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Writes the rows `rows` of `image` where they lie in level `mip_level` of `texture`; the
/// bytes written, 0 for rows the image does not have.
pub(crate) fn write_rows(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    mip_level: u32,
    image: &Rgba,
    rows: Range<u32>,
) -> u64 {
    let row = image.width as usize * 4;
    let bytes = image
        .pixels
        .get(rows.start as usize * row..rows.end as usize * row);
    let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) else {
        return 0;
    };
    let height = rows.end - rows.start;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level,
            origin: wgpu::Origin3d {
                x: 0,
                y: rows.start,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(image.width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width: image.width,
            height,
            depth_or_array_layers: 1,
        },
    );
    bytes.len() as u64
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, image: &Rgba) -> wgpu::TextureView {
    let texture = image_texture(
        device,
        (image.width, image.height),
        wgpu::TextureUsages::empty(),
    );
    write_rows(queue, &texture, 0, image, 0..image.height);
    let levels = mip_levels(image.width, image.height);
    if levels > 1 {
        let filter = BoxFilter::new();
        let mut mip = filter.downsample(image);
        write_rows(queue, &texture, 1, &mip, 0..mip.height);
        for level in 2..levels {
            mip = filter.downsample(&mip);
            write_rows(queue, &texture, level, &mip, 0..mip.height);
        }
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Exact box weights in the source image, including fractional edge texels at odd sizes.
fn taps(dst: u32, src_len: u32, dst_len: u32) -> impl Iterator<Item = (u32, f64)> {
    let low = dst * src_len;
    let high = low + src_len;
    (low / dst_len..high.div_ceil(dst_len)).map(move |src| {
        let left = low.max(src * dst_len);
        let right = high.min((src + 1) * dst_len);
        (src, f64::from(right - left) / f64::from(src_len))
    })
}

/// A separable box footprint with linear-light, alpha-weighted RGB. The lookup tables
/// keep the colour conversions cheap for the largest tiles, even on a headless adapter.
pub(crate) struct BoxFilter {
    linear: [f64; 256],
    thresholds: [f64; 255],
}

impl BoxFilter {
    pub(crate) fn new() -> Self {
        let decode = |srgb: f64| {
            if srgb <= 0.04045 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).ppowf(2.4)
            }
        };
        Self {
            linear: std::array::from_fn(|i| decode(i as f64 / 255.0)),
            thresholds: std::array::from_fn(|i| decode((i as f64 + 0.5) / 255.0)),
        }
    }

    fn downsample(&self, image: &Rgba) -> Rgba {
        let width = image.width / 2;
        let height = image.height / 2;
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        self.downsample_rows(image, 0..height, &mut pixels);
        Rgba {
            width,
            height,
            pixels,
        }
    }

    /// The rows `rows` of `image` at half its size, put behind `pixels`.
    pub(crate) fn downsample_rows(&self, image: &Rgba, rows: Range<u32>, pixels: &mut Vec<u8>) {
        let width = image.width / 2;
        let height = image.height / 2;
        let source = image.pixels.as_chunks::<4>().0;
        for y in rows {
            for x in 0..width {
                let mut rgb = [0.0; 3];
                let mut alpha = 0.0;
                for (sy, wy) in taps(y, image.height, height) {
                    for (sx, wx) in taps(x, image.width, width) {
                        let Some([r, g, b, a]) = source.get((sy * image.width + sx) as usize)
                        else {
                            continue;
                        };
                        let weight = f64::from(*a) * wx * wy;
                        for (sum, byte) in rgb.iter_mut().zip([r, g, b]) {
                            *sum += self.linear.get(usize::from(*byte)).copied().unwrap_or(0.0)
                                * weight;
                        }
                        alpha += weight;
                    }
                }
                let encoded = rgb.map(|sum| {
                    if alpha > 0.0 {
                        self.thresholds
                            .partition_point(|threshold| *threshold <= sum / alpha)
                            as u8
                    } else {
                        0
                    }
                });
                pixels.extend(encoded);
                pixels.push(alpha.round() as u8);
            }
        }
    }
}

/// `quads` on a picture of `width` x `height` pixels, in their order: one whose image is not
/// there (or cannot be read) is skipped. Its size is asked for, so it is decoded.
pub(crate) fn batch_of(
    quads: &[Quad],
    width: u32,
    height: u32,
    gpu: &Gpu<'_>,
    sprites: &Sprites,
    textures: &mut SpriteTextures,
) -> Batch {
    let mut laying = Laying::default();
    for quad in quads {
        laying.lay(&quad.image, quad.sampling, &sprite_of(quad, width, height));
    }
    let mut decoded = ImagesAhead::default();
    laying.batch(gpu.device, &mut |image, sampling| {
        textures.size_of(image, gpu.files, &mut decoded)?;
        textures.bind_group(gpu.device, gpu.queue, sprites, image, sampling)
    })
}

/// The rows of a picture of `width` pixels as a copy to a buffer needs them: four bytes a
/// pixel, padded to the alignment wgpu asks.
#[cfg(not(target_arch = "wasm32"))]
fn padded_row(width: u32) -> u32 {
    let row = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    row.div_ceil(align) * align
}

#[cfg(not(target_arch = "wasm32"))]
/// What is painted over a still after its sprites: given the encoder and a non-sRGB view of
/// the picture (and its format).
pub(crate) type OverPass<'a> =
    dyn FnMut(&mut wgpu::CommandEncoder, &wgpu::TextureView, wgpu::TextureFormat) + 'a;

/// Composites `batches` onto the pixels of a still: `rgba` (sRGB RGBA8, rows top to bottom, as
/// a picture reads back) goes to a texture, the quads are drawn on it through the live
/// frames' own pipeline, and it is read back into `rgba`. `width` x `height` must be the
/// picture's. An error says why nothing was composited (the pixels are then left as they
/// were).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn composite_still(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    sprites: &mut Sprites,
    (width, height): (u32, u32),
    rgba: &mut [u8],
    batches: &[Arc<Batch>],
    over: Option<&mut OverPass>,
) -> Result<(), String> {
    if batches.iter().all(|batch| batch.runs.is_empty()) && over.is_none() {
        return Ok(());
    }
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let usage = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
    let texture = |usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gamecraft still"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: IMAGE_FORMAT,
            usage,
            // The interface is painted in gamma space: through a view of the same bytes
            // that is not sRGB.
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        })
    };
    let base = texture(usage);
    let shown = texture(usage | wgpu::TextureUsages::RENDER_ATTACHMENT);
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &base,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        size,
    );
    let row = padded_row(width);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gamecraft still readback"),
        size: u64::from(row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_texture(base.as_image_copy(), shown.as_image_copy(), size);
    let view = shown.create_view(&wgpu::TextureViewDescriptor::default());
    sprites.record(device, &mut encoder, &view, IMAGE_FORMAT, batches);
    if let Some(over) = over {
        let plain = shown.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        over(&mut encoder, &plain, wgpu::TextureFormat::Rgba8Unorm);
    }
    encoder.copy_texture_to_buffer(
        shown.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| format!("the GPU did not answer: {e}"))?;
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| format!("the picture's pixels could not be read back: {e}"))?;
    let plain = width as usize * 4;
    let expected = plain * height as usize;
    if mapped.len() < expected || rgba.len() < expected {
        return Err(format!(
            "the GPU returned {} bytes for a {width} x {height} picture with rows of {row} bytes",
            mapped.len()
        ));
    }
    for (to, from) in rgba
        .chunks_exact_mut(plain)
        .zip(mapped.chunks(row as usize))
    {
        if let Some(src) = from.get(..plain) {
            to.copy_from_slice(src);
        }
    }
    Ok(())
}

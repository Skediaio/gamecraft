//! The interface layer of the renderer: an egui context that builds a frame of interface, the
//! pack images it shows as textures, and egui-wgpu painting it over a frame, live or into a
//! picture (`docs/design/hud.md`). The HUD ([`crate::hud`]) uses it; so will the inventory
//! screen. egui builds and paints here, headless (no window, no input): the window's input
//! (egui-winit) belongs to `apps/gamecraft`.
//!
//! Fonts go through egui's font system: its own bundled ones, and a pack's fonts in front of
//! them when a project names any ([`Ui::set_pack_fonts`]; `docs/design/ui.md`, *Fonts*). A
//! character the pack's font lacks falls back to egui's per glyph, and is noted once
//! ([`note_glyphs`]); a character no font has is noted as the box it is drawn as. A frame is
//! laid out in points at one point to the pixel, so a size given as a share of the frame's
//! height is the same in a still and in the window.
//!
//! egui blends in gamma space: a still is painted through a non-sRGB view of its texture so
//! that it looks as it does in a window on a gamma surface; egui-wgpu also draws on an sRGB
//! target (the live frame's), converting in its shader.

use crate::model::Rgba;
use egui::{FontData, FontDefinitions, FontFamily, FontId, Id};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The name of the family the titles of the screens are written in (a menu's title): the
/// pack's title font when it names one, else the body's, else egui's own; never
/// `Proportional` itself, so that a pack can give its titles a font of their own.
pub(crate) const TITLE_FAMILY: &str = "gamecraft_title";
/// The names of the families that hold a pack's fonts alone, one each: with them the renderer
/// asks whether the pack's font itself has a character ([`note_glyphs`]).
const PACK_BODY_FAMILY: &str = "gamecraft_pack_body";
const PACK_TITLE_FAMILY: &str = "gamecraft_pack_title";

/// Most characters of each font reported missing over a session; the rest are not told.
const MAX_GLYPH_NOTES: usize = 24;

/// Which words of a screen a text is: the body's or a title's; each has its font
/// ([`font_id`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    Body,
    Title,
}

/// The font of a screen's words in `face`: `caps` tall capitals.
pub(crate) fn font_id(face: Face, caps: f32) -> FontId {
    let family = match face {
        Face::Body => FontFamily::Proportional,
        Face::Title => FontFamily::Name(TITLE_FAMILY.into()),
    };
    FontId::new(caps * crate::inventory::EM_OVER_CAPS, family)
}

/// A pack's fonts as installed: the families that hold each alone, and their names.
#[derive(Clone)]
struct PackFonts {
    /// The family of the body's font alone, and that of the titles' font alone.
    alone: (FontFamily, FontFamily),
    /// How a sentence names each (`round`): the body's and the titles' (the body's again when
    /// the pack gives none of its own).
    names: (String, String),
}

/// What the interface remembers of its fonts between frames, in the egui context's memory
/// (the text helpers have the painter, not the renderer): the pack's fonts, and the
/// characters reported missing so far, once each.
#[derive(Clone, Default)]
struct GlyphState {
    pack: Option<PackFonts>,
    /// The characters reported so far: whether a title's, and the character.
    told: BTreeSet<(bool, char)>,
    /// How many characters were noted of each font so far (the body's, the titles').
    noted: [usize; 2],
    /// The notes of the frame being built.
    notes: Vec<String>,
}

impl GlyphState {
    /// The key of the state in the context's memory.
    fn id() -> Id {
        Id::unique("gamecraft glyphs")
    }
}

/// A frame of interface built and tessellated, ready to paint.
pub(crate) struct UiFrame {
    textures_delta: egui::TexturesDelta,
    jobs: Vec<egui::ClippedPrimitive>,
    size_px: [u32; 2],
    /// The characters of this frame the pack's fonts lacked, as sentences, each once.
    pub(crate) notes: Vec<String>,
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

/// An egui context with the engine's fonts, bound as the renderer binds them before a pack's
/// come: for measuring and for painting a screen's words outside a frame (the tests).
pub(crate) fn engine_context() -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_fonts(engine_definitions());
    ctx
}

impl Ui {
    pub(crate) fn new() -> Ui {
        Ui {
            ctx: engine_context(),
            painters: Vec::new(),
            images: BTreeMap::new(),
        }
    }

    /// The egui context, for measuring a screen's words with the fonts it is drawn with
    /// (`crate::menu::EguiMeasure`).
    pub(crate) fn context(&self) -> egui::Context {
        self.ctx.clone()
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

    /// The fonts of a pack's interface in front of egui's own, from now on: the body's and
    /// the titles', each the bytes of a TrueType or OpenType file and the name a sentence
    /// calls it by (the font's id). `title` may be `None` (the body's font is the titles');
    /// `body` `None` is egui's own fonts again. The file is checked as the project checks it
    /// (`gamecraft_project::fonts::check`) and then by egui itself, on a context of its own:
    /// egui panics when a configured font does not parse, so a file it cannot read is refused
    /// here, with the reason, and egui's fonts stay. A font is installed as the first of its
    /// family, egui's own after it, so that a character the pack's font lacks is drawn by
    /// egui's (and noted, [`note_glyphs`]).
    pub(crate) fn set_pack_fonts(
        &mut self,
        body: Option<(&str, &[u8])>,
        title: Option<(&str, &[u8])>,
    ) -> Result<(), String> {
        self.ctx.set_fonts(engine_definitions());
        self.ctx.data_mut(|data| {
            data.insert_temp(GlyphState::id(), GlyphState::default());
        });
        let Some((body_name, body_bytes)) = body else {
            return Ok(());
        };
        let checked = |name: &str, bytes: &[u8]| {
            gamecraft_project::fonts::check(bytes).map_err(|why| {
                format!("the font `{name}` is no font a screen can be written in: {why}")
            })
        };
        checked(body_name, body_bytes)?;
        let (title_name, title_bytes) = match title {
            Some((name, bytes)) => {
                checked(name, bytes)?;
                (name, bytes)
            }
            None => (body_name, body_bytes),
        };
        // The definitions: the pack's fonts first of every family, egui's own after them,
        // and alone in families of their own (to ask what the pack's font itself has).
        let mut definitions = engine_definitions();
        definitions.font_data.insert(
            PACK_BODY_FAMILY.to_owned(),
            Arc::new(FontData::from_owned(body_bytes.to_vec())),
        );
        definitions.font_data.insert(
            PACK_TITLE_FAMILY.to_owned(),
            Arc::new(FontData::from_owned(title_bytes.to_vec())),
        );
        let engine_body = definitions
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        let with_engine = |first: &str| -> Vec<String> {
            std::iter::once(first.to_owned())
                .chain(engine_body.iter().cloned())
                .collect()
        };
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            definitions
                .families
                .insert(family, with_engine(PACK_BODY_FAMILY));
        }
        definitions.families.insert(
            FontFamily::Name(TITLE_FAMILY.into()),
            with_engine(PACK_TITLE_FAMILY),
        );
        definitions.families.insert(
            FontFamily::Name(PACK_BODY_FAMILY.into()),
            vec![PACK_BODY_FAMILY.to_owned()],
        );
        definitions.families.insert(
            FontFamily::Name(PACK_TITLE_FAMILY.into()),
            vec![PACK_TITLE_FAMILY.to_owned()],
        );
        // egui's own reading of the files, on a context of its own: a file it cannot parse
        // would panic when its family is first used, so each family is used here, once, where
        // that panic is caught and becomes the sentence that refuses the font.
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let ctx = egui::Context::default();
            ctx.set_fonts(definitions.clone());
            ctx.fonts_mut(|fonts| {
                for name in [PACK_BODY_FAMILY, PACK_TITLE_FAMILY] {
                    fonts.has_glyph(&FontId::new(1.0, FontFamily::Name(name.into())), 'a');
                }
            })
        }));
        if let Err(panic) = parsed {
            let reason = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "its parser refused the file".to_string());
            return Err(format!(
                "the font `{body_name}` cannot be read by the engine's text system: {reason}"
            ));
        }
        self.ctx.set_fonts(definitions);
        self.ctx.data_mut(|data| {
            data.insert_temp(
                GlyphState::id(),
                GlyphState {
                    pack: Some(PackFonts {
                        alone: (
                            FontFamily::Name(PACK_BODY_FAMILY.into()),
                            FontFamily::Name(PACK_TITLE_FAMILY.into()),
                        ),
                        names: (body_name.to_string(), title_name.to_string()),
                    }),
                    ..GlyphState::default()
                },
            );
        });
        Ok(())
    }

    /// The notes of the frame just built, each character once.
    fn take_notes(&mut self) -> Vec<String> {
        self.ctx.data_mut(|data| {
            std::mem::take(
                &mut data
                    .get_temp_mut_or_default::<GlyphState>(GlyphState::id())
                    .notes,
            )
        })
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
        let notes = self.take_notes();
        UiFrame {
            textures_delta: output.textures_delta,
            jobs,
            size_px,
            notes,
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

/// egui's own fonts, as it bundles them (the engine's), with the families of a pack's fonts
/// and of the titles bound to egui's until a pack gives its own.
fn engine_definitions() -> FontDefinitions {
    let mut definitions = FontDefinitions::default();
    let body = definitions
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    definitions
        .families
        .insert(FontFamily::Name(TITLE_FAMILY.into()), body);
    definitions
        .families
        .insert(FontFamily::Name(PACK_BODY_FAMILY.into()), Vec::new());
    definitions
        .families
        .insert(FontFamily::Name(PACK_TITLE_FAMILY.into()), Vec::new());
    definitions
}

/// Notes the characters of `text` in `face` that the pack's font lacks, once each: egui's
/// own font draws them; when that lacks one too, the note says it is drawn as a box. Nothing
/// is noted without a pack font (every character is egui's own then).
pub(crate) fn note_glyphs(painter: &egui::Painter, text: &str, face: Face) {
    let ctx = painter.ctx();
    let Some((alone, full, name)) = ctx.data_mut(|data| {
        data.get_temp::<GlyphState>(GlyphState::id())
            .and_then(|state| {
                let pack = state.pack.as_ref()?;
                let (alone, name) = if face == Face::Title {
                    (&pack.alone.1, &pack.names.1)
                } else {
                    (&pack.alone.0, &pack.names.0)
                };
                Some((
                    FontId::new(1.0, alone.clone()),
                    font_id(face, 1.0),
                    name.clone(),
                ))
            })
    }) else {
        return;
    };
    let mut missing: Vec<(char, bool)> = Vec::new();
    ctx.fonts_mut(|fonts| {
        for c in text.chars() {
            if c.is_control() || c.is_whitespace() {
                continue;
            }
            if !fonts.has_glyph(&alone, c) {
                missing.push((c, !fonts.has_glyph(&full, c)));
            }
        }
    });
    if missing.is_empty() {
        return;
    }
    let is_title = face == Face::Title;
    ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<GlyphState>(GlyphState::id());
        for (c, boxed) in missing {
            if !state.told.insert((is_title, c)) {
                continue;
            }
            let Some(count) = state.noted.get_mut(usize::from(is_title)) else {
                continue;
            };
            *count += 1;
            if *count <= MAX_GLYPH_NOTES {
                state.notes.push(format!(
                    "The font `{name}` has no glyph for {c:?} (U+{:04X}): {}",
                    c as u32,
                    if boxed {
                        "neither has the engine's font, so it is drawn as a box; give the pack \
                         a font that has it"
                    } else {
                        "the engine's font is used for it"
                    }
                ));
            } else if *count == MAX_GLYPH_NOTES + 1 {
                state
                    .notes
                    .push(format!("The font `{name}` lacks more characters still."));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    /// A real font of the repository (the Skyllop example's, CC0) and its bold.
    const AILERON: &[u8] =
        include_bytes!("../../../examples/skyllop/project/assets/fonts/aileron-regular.ttf");
    const AILERON_BOLD: &[u8] =
        include_bytes!("../../../examples/skyllop/project/assets/fonts/aileron-bold.ttf");

    /// The width of `text` laid out with `ctx` in the body's font, or the titles'.
    fn width(ctx: &egui::Context, text: &str, face: Face) -> f32 {
        ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.to_owned(), font_id(face, 20.0), egui::Color32::WHITE)
                .size()
                .x
        })
    }

    /// Runs `body` as one frame on `ctx`, giving it the painter of the whole frame.
    fn painted(ctx: &egui::Context, body: impl Fn(&egui::Painter)) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 360.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| body(&ui.painter().clone()));
        output.textures_delta.clear();
    }

    /// One empty frame of `ui`: a frame's pass is where new fonts become active, and the
    /// frame carries the font atlas to the painter.
    fn one_frame(ui: &mut Ui) {
        let _ = ui.run([64, 64], |_, _| ());
    }

    #[test]
    fn without_a_pack_font_the_titles_are_egui_s_and_nothing_is_noted() {
        let mut ui = Ui::new();
        let ctx = ui.context();
        let body = width(&ctx, "Skyllop", Face::Body);
        let title = width(&ctx, "Skyllop", Face::Title);
        let plain = width(&engine_context(), "Skyllop", Face::Body);
        assert_eq!(body, plain, "egui's own font");
        assert_eq!(title, plain, "the titles are the body's");
        painted(&ctx, |painter| {
            note_glyphs(painter, "a Ġ Ж 中 →", Face::Body);
            note_glyphs(painter, "Ж", Face::Title);
        });
        assert!(ui.take_notes().is_empty(), "nothing without a pack font");
    }

    #[test]
    fn a_pack_font_goes_in_front_and_the_titles_get_their_own() {
        let mut ui = Ui::new();
        ui.set_pack_fonts(Some(("round", AILERON)), Some(("round-bold", AILERON_BOLD)))
            .unwrap();
        let ctx = ui.context();
        let plain = width(&engine_context(), "Skyllop", Face::Body);
        let body = width(&ctx, "Skyllop", Face::Body);
        let title = width(&ctx, "Skyllop", Face::Title);
        assert_ne!(body, plain, "the pack's font, not egui's");
        assert_ne!(title, body, "the titles have their own");
        // The bold file is not the regular one: the titles in Aileron Bold are wider.
        assert!(title > body, "{title} <= {body}");
        // One font only: the titles are the body's.
        let mut ui = Ui::new();
        ui.set_pack_fonts(Some(("round", AILERON)), None).unwrap();
        let ctx = ui.context();
        assert_eq!(
            width(&ctx, "Skyllop", Face::Title),
            width(&ctx, "Skyllop", Face::Body)
        );
        // Back to the engine's fonts, from the next frame on (a frame is where they change).
        ui.set_pack_fonts(None, None).unwrap();
        one_frame(&mut ui);
        assert_eq!(width(&ui.context(), "Skyllop", Face::Body), plain);
    }

    #[test]
    fn a_character_the_pack_font_lacks_is_noted_once_and_egui_s_draws_it() {
        let mut ui = Ui::new();
        ui.set_pack_fonts(Some(("round", AILERON)), Some(("round-bold", AILERON_BOLD)))
            .unwrap();
        let ctx = ui.context();
        // What the engine's own font has: it draws `Ж`, which Aileron lacks; nothing draws `中`.
        let (has_zhe, has_zhong) = ctx.fonts_mut(|fonts| {
            let id = egui::FontId::proportional(20.0);
            (fonts.has_glyph(&id, 'Ж'), fonts.has_glyph(&id, '中'))
        });
        assert!(has_zhe && !has_zhong, "{has_zhe} {has_zhong}");
        painted(&ctx, |painter| {
            note_glyphs(painter, "Skyllop Ж", Face::Body);
            note_glyphs(painter, "中 Ж", Face::Title);
            // Spaces, digits and the letters it has: nothing.
            note_glyphs(painter, " 12 aé", Face::Body);
        });
        let notes = ui.take_notes();
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(
            notes[0].contains(
                "The font `round` has no glyph for 'Ж' (U+0416): the engine's font is used for it"
            ),
            "{}",
            notes[0]
        );
        assert!(
            notes[1].starts_with("The font `round-bold` has no glyph for '中'"),
            "{}",
            notes[1]
        );
        assert!(notes[1].contains("drawn as a box"), "{}", notes[1]);
        assert!(
            notes[2].starts_with("The font `round-bold` has no glyph for 'Ж'"),
            "{}",
            notes[2]
        );
        assert!(
            notes[2].contains("the engine's font is used"),
            "{}",
            notes[2]
        );
        // Again, in a frame with the same words: each character is told once.
        painted(&ctx, |painter| {
            note_glyphs(painter, "Skyllop Ж", Face::Body);
            note_glyphs(painter, "中 Ж", Face::Title);
        });
        assert!(ui.take_notes().is_empty());
        // The same character in the body's words is another note (another font).
        painted(&ctx, |painter| note_glyphs(painter, "中", Face::Body));
        let notes = ui.take_notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("`round` has no glyph for '中'"),
            "{}",
            notes[0]
        );
        // The most that are told of a font: the rest is counted, in one sentence.
        painted(&ctx, |painter| {
            let others: String = (0..MAX_GLYPH_NOTES + 10)
                .map(|i| char::from_u32(0x4E00 + i as u32).unwrap_or('中'))
                .collect();
            note_glyphs(painter, &others, Face::Body);
        });
        let notes = ui.take_notes();
        // `Ж` and `中` were told: so 22 of these, then the one that counts the rest.
        assert_eq!(notes.len(), MAX_GLYPH_NOTES - 1, "{}", notes.len());
        assert!(
            notes[notes.len() - 1].contains("lacks more characters still"),
            "{notes:?}"
        );
        // Past the cap a new character is not told any more.
        painted(&ctx, |painter| note_glyphs(painter, "鸉", Face::Body));
        assert!(ui.take_notes().is_empty());
        // New fonts: told over.
        ui.set_pack_fonts(Some(("square", AILERON_BOLD)), None)
            .unwrap();
        one_frame(&mut ui);
        let ctx = ui.context();
        painted(&ctx, |painter| note_glyphs(painter, "Ж", Face::Body));
        let notes = ui.take_notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("`square`"), "{}", notes[0]);
    }

    #[test]
    fn a_frame_tells_the_characters_its_screens_lacked() {
        let mut ui = Ui::new();
        ui.set_pack_fonts(Some(("round", AILERON)), None).unwrap();
        let frame = ui.run([64, 64], |_, painter| {
            crate::inventory::text_at(
                painter,
                "Ж is not in Aileron",
                (2.0, 20.0),
                12.0,
                egui::Color32::WHITE,
                200.0,
            );
        });
        assert_eq!(frame.notes.len(), 1, "{:?}", frame.notes);
        assert!(
            frame.notes[0].contains("'Ж' (U+0416)"),
            "{}",
            frame.notes[0]
        );
        // A title too.
        let frame = ui.run([64, 64], |_, painter| {
            crate::inventory::title_at(
                painter,
                "中",
                (2.0, 20.0),
                12.0,
                egui::Color32::WHITE,
                200.0,
            );
        });
        assert_eq!(frame.notes.len(), 1, "{:?}", frame.notes);
        assert!(
            frame.notes[0].contains("drawn as a box"),
            "{}",
            frame.notes[0]
        );
    }

    #[test]
    fn a_file_that_is_no_font_is_refused_and_egui_s_fonts_stay() {
        let mut ui = Ui::new();
        let plain = width(&ui.context(), "Skyllop", Face::Body);
        let png = [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 0];
        let e = ui.set_pack_fonts(Some(("bad", &png)), None).unwrap_err();
        assert!(
            e.contains("the font `bad` is no font a screen can be written in"),
            "{e}"
        );
        assert!(e.contains("is not a TrueType or OpenType font"), "{e}");
        one_frame(&mut ui);
        assert_eq!(width(&ui.context(), "Skyllop", Face::Body), plain);
        // The titles' file too.
        let e = ui
            .set_pack_fonts(Some(("round", AILERON)), Some(("bad", &png)))
            .unwrap_err();
        assert!(e.contains("the font `bad`"), "{e}");
        one_frame(&mut ui);
        assert_eq!(width(&ui.context(), "Skyllop", Face::Body), plain);
        // A file that is a font, cut short: refused by the check, whole.
        let e = ui
            .set_pack_fonts(Some(("cut", &AILERON[..200])), None)
            .unwrap_err();
        assert!(e.contains("the font `cut`"), "{e}");
        // Nothing was installed: nothing is noted.
        let ctx = ui.context();
        painted(&ctx, |painter| note_glyphs(painter, "Ж", Face::Body));
        assert!(ui.take_notes().is_empty(), "no pack font is installed");
    }
}

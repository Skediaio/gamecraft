//! The pictures of the game master's catalog (`docs/design/game-master-ui.md`, §5): the
//! window draws every prefab of the catalog alone, as `prefab.picture` describes it, on a
//! renderer of its own for stills, at most **one a frame**, so opening the catalog never
//! waits; and keeps them by prefab id, content hash and size, so a tile is drawn again only
//! when what it shows changed. Until a tile's picture is there the tile shows the glyph of its
//! kind ([`gamecraft_render::panel::TileGlyph`]).
//!
//! The same cache is the window's [`Pictures`] for its host: `prefab.picture` asked over the
//! control channel is answered from it, and what is not there yet is asked for and refused
//! once, in so many words. A window draws no world on request (it shows its own frames), so
//! `view.render` and `attachment.posed` stay refused for it.

use gamecraft_automation::{Pictures, RenderRequest, Rendered};
use gamecraft_engine::PrefabShot;
use gamecraft_render::model::Rgba;
use gamecraft_world::{HeightField, World};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

/// The side of a tile's picture, pixels: `prefab.picture`'s default.
pub const TILE_PX: u32 = gamecraft_engine::PREFAB_PICTURE_PX;

/// A tile's picture: its pixels, and the path the interface knows it by.
#[derive(Debug)]
pub struct Tile {
    /// The path the panels name the picture by (not a file: the renderer keeps it).
    pub path: String,
    /// The pixels.
    pub rgba: Rgba,
}

impl Tile {
    /// The picture as a host answers `prefab.picture`.
    fn rendered(&self) -> Result<Rendered, String> {
        let png =
            gamecraft_render::encode_png(&self.rgba.pixels, self.rgba.width, self.rgba.height)
                .map_err(|e| e.to_string())?;
        Ok(Rendered {
            png,
            info: json!({
                "renderer": "gpu",
                "width": self.rgba.width,
                "height": self.rgba.height,
                "prefab": true,
            }),
        })
    }
}

/// What is asked for and what is drawn.
#[derive(Debug, Default)]
pub struct TilePictures {
    /// The shots asked for and not drawn yet, oldest first.
    asked: VecDeque<PrefabShot>,
    /// The keys of those (no shot is asked for twice).
    asking: BTreeSet<(String, u64, u32)>,
    /// The pictures, by prefab id, content hash and size.
    drawn: BTreeMap<(String, u64, u32), Rc<Tile>>,
}

/// The path a tile's picture is known by: what the panels name and the renderer keeps.
pub fn tile_path(prefab: &str, content: u64, size_px: u32) -> String {
    format!("gm-tile/{prefab}-{content:016x}-{size_px}.png")
}

impl TilePictures {
    /// Asks for `shot`'s picture, unless it is drawn or asked for already.
    pub fn ask(&mut self, shot: PrefabShot) {
        let key = (shot.prefab.clone(), shot.content, shot.size_px);
        if self.drawn.contains_key(&key) || !self.asking.insert(key) {
            return;
        }
        self.asked.push_back(shot);
    }

    /// The shot to draw next, oldest first: what the view takes, one a frame.
    pub fn take_asked(&mut self) -> Option<PrefabShot> {
        self.asked.pop_front()
    }

    /// What the view drew of `shot`: kept under its tile's path. An ask is dropped with it.
    pub fn keep(&mut self, shot: &PrefabShot, rgba: Rgba) -> Rc<Tile> {
        let key = (shot.prefab.clone(), shot.content, shot.size_px);
        self.asking.remove(&key);
        let tile = Rc::new(Tile {
            path: tile_path(&shot.prefab, shot.content, shot.size_px),
            rgba,
        });
        self.drawn.insert(key, Rc::clone(&tile));
        tile
    }

    /// A shot the view could not draw: it is not asked for again by itself.
    pub fn failed(&mut self, shot: &PrefabShot) {
        self.asking
            .remove(&(shot.prefab.clone(), shot.content, shot.size_px));
    }

    /// The picture of a prefab as it is (`content`: [`gamecraft_engine::prefab_content`]),
    /// when it is drawn.
    pub fn tile(&self, prefab: &str, content: u64, size_px: u32) -> Option<Rc<Tile>> {
        self.drawn
            .get(&(prefab.to_string(), content, size_px))
            .cloned()
    }

    /// The pictures drawn, with their keys: (prefab id, content hash, size).
    pub fn drawn(&self) -> impl Iterator<Item = (&(String, u64, u32), &Rc<Tile>)> {
        self.drawn.iter()
    }

    /// How many pictures are drawn, for a test.
    pub fn drawn_count(&self) -> usize {
        self.drawn.len()
    }

    /// How many are asked for and not drawn, for a test.
    #[cfg(test)]
    pub fn asked(&self) -> usize {
        self.asked.len()
    }
}

/// The window's [`Pictures`] for its host: the tiles' cache, shared with the game.
#[derive(Debug)]
pub struct Handle(pub Rc<RefCell<TilePictures>>);

impl Pictures for Handle {
    fn menu_problems(
        &mut self,
        views: &[gamecraft_project::menu::MenuView],
        ui_scale: f64,
        fonts: [Option<&[u8]>; 2],
    ) -> Vec<String> {
        let measure = gamecraft_render::menu::EguiMeasure::with_fonts(fonts[0], fonts[1]);
        gamecraft_render::menu::fit_problems(views, [1280.0, 720.0], ui_scale, &measure)
    }

    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Err("a window shows its own frames (view.screenshot) and draws no world on request".into())
    }

    fn draws_worlds(&self) -> bool {
        false
    }

    fn prefab(&mut self, shot: &PrefabShot) -> Result<Rendered, String> {
        let mut tiles = self.0.borrow_mut();
        if let Some(tile) = tiles.tile(&shot.prefab, shot.content, shot.size_px) {
            return tile.rendered();
        }
        tiles.ask(shot.clone());
        Err(format!(
            "the window is drawing the picture of `{}` now; ask for it again in a moment",
            shot.prefab
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_engine::Session;

    #[test]
    fn a_tile_is_asked_for_once_kept_by_what_it_is_and_answered_from_the_cache() {
        let session = Session::new(gamecraft_engine::example_world());
        let Some(prefab) = session
            .current_world()
            .prefabs
            .first()
            .map(|p| p.id.clone())
        else {
            return;
        };
        let first = session.prefab_shot(&prefab, TILE_PX, 0.0).unwrap();
        let mut tiles = TilePictures::default();
        tiles.ask(first.clone());
        tiles.ask(first.clone());
        assert_eq!(tiles.asked(), 1, "asked for once");
        assert!(tiles.tile(&prefab, first.content, TILE_PX).is_none());
        let taken = tiles.take_asked().expect("one to draw");
        assert!(tiles.take_asked().is_none());
        assert_eq!(
            (taken.prefab.as_str(), taken.content),
            (prefab.as_str(), first.content)
        );
        let rgba = Rgba {
            width: TILE_PX,
            height: TILE_PX,
            pixels: vec![7; (TILE_PX * TILE_PX * 4) as usize],
        };
        let tile = tiles.keep(&taken, rgba.clone());
        assert_eq!(tile.path, tile_path(&prefab, first.content, TILE_PX));
        assert_eq!(tile.rgba, rgba);
        assert_eq!(tiles.drawn_count(), 1);
        // Asked for again: not until it changes; another content is another tile.
        tiles.ask(first.clone());
        assert_eq!(tiles.asked(), 0, "drawn already");
        let other = PrefabShot {
            content: first.content ^ 1,
            ..first.clone()
        };
        tiles.ask(other.clone());
        assert_eq!(tiles.asked(), 1);
        let taken = tiles.take_asked().unwrap();
        tiles.failed(&taken);
        assert_eq!(tiles.asked(), 0);
        assert_eq!(tiles.drawn_count(), 1, "a failed picture draws nothing");
        // Through the host's trait: from the cache, or refused once in so many words; and no
        // world on request.
        let handle = Handle(Rc::new(RefCell::new(tiles)));
        let mut pictures = handle;
        let answer = Pictures::prefab(&mut pictures, &first).unwrap();
        assert!(answer.png.starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!(answer.info["width"], TILE_PX);
        assert!(!Pictures::draws_worlds(&pictures));
        let refused = Pictures::prefab(&mut pictures, &other).unwrap_err();
        assert!(refused.contains("ask for it again"), "{refused}");
        assert_eq!(pictures.0.borrow().asked(), 1);
        assert!(tile_path("crate", 0x12, 96).starts_with("gm-tile/crate-"));
        assert!(tile_path("crate", 0x12, 96).ends_with("-96.png"));
    }
}

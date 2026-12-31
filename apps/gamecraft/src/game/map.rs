//! The window's side of the map screen (`docs/design/map.md`): which sheet of the project's
//! packs is open, how the player pans and zooms it, the tool in the player's hand (the ruler,
//! the protractor, the pencil, the marker), where the held compass lies on the sheet, and the
//! notes drawn in private, kept per sheet outside the project. Hooks of [`Game`]; the layout
//! is `gamecraft_render::map`.
//!
//! **The keys.** `map` (M, the pad's east button) opens and closes the screen; `map_tool` (Tab)
//! cycles the tool; `map_erase` (Delete) undoes the last line or marker; Esc closes what is
//! open, the typing of a marker first. The mouse is free while the screen is open: the wheel
//! zooms about the cursor, a drag of the right button pans (the left one with no tool), and the
//! left button uses the tool: the ruler measures from the press to the release, the protractor
//! is set with a press and turned with the drag, the pencil draws while the button is held, a
//! marker is put with a press and typed until Enter. A press on the compass's card drags the
//! compass. While the screen is open the character walks and neither fires, nor aims, nor
//! runs; while a marker is typed it stands still.
//!
//! **Nothing says where the player is** (no own-position marker, ever): the notes hold what
//! the player drew and put, and only that. They are the player's state, not the project's:
//! natively a file in the config folder (`gamecraft/maps/<project>--<sheet>.json`), in the
//! browser the page's local storage. The document and the simulation never hear of them, so
//! the state hash does not move.
//!
//! **Readouts** (the grid reference under the cursor, the ruler's distance and bearing) are
//! written in the font of what the character carries (an attachment's `held_view`): without
//! one, nothing is written, and the compass on the sheet is the one carried.

use super::{Game, held_view::Raised};
use gamecraft_engine::controls::Input;
use gamecraft_project::{
    MAX_MARKER_TEXT_CHARS, MAX_MARKERS, MAX_STROKE_POINTS, MAX_STROKES, MapNotes, MapSheet, Marker,
    Stroke,
};
use gamecraft_render::COMPASS_SCALE;
use gamecraft_render::held_view::{Needle, Values};
use gamecraft_render::map::{CompassOnSheet, MapFrame, MapView, Protractor, Screen, Tool};
use gamecraft_render::map::{ZOOM_STEP, panned, resolve, zoomed};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::Arc;

/// What a drag of the left button does on the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dragging {
    Pan,
    Ruler,
    Protractor,
    Pencil,
    Compass,
}

/// A drag under way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    what: Dragging,
    /// Where the button was pressed, pixels of the picture and the world point under it.
    from_px: [f64; 2],
    from_m: [f64; 2],
    /// The view and its zoom when it was.
    from_view: MapView,
    from_zoom: f64,
}

/// What the erase key takes away, in the order it was put.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Undo {
    Stroke,
    Marker,
}

/// The window's state of the map screen.
#[derive(Debug)]
pub(super) struct MapScreen {
    /// Whether the pointer was the window's when the screen opened, so it is the window's
    /// again when the screen closes; a pointer that was already free stays free.
    pointer_taken: bool,
    /// The sheet shown, when the screen is open.
    sheet: Option<Arc<MapSheet>>,
    /// How much of it the picture shows.
    view: MapView,
    tool: Tool,
    /// The cursor, in the window's logical pixels, and the window's logical size.
    cursor: Option<([f64; 2], [f64; 2])>,
    /// The picture's size in pixels as the renderer last drew it.
    picture: [f64; 2],
    /// The sheet's image in pixels, as the renderer last told.
    pixels: Option<(u32, u32)>,
    /// The player's notes on the sheet, and in what order they were put.
    notes: MapNotes,
    undo: Vec<Undo>,
    /// The line being drawn.
    stroke_in_hand: Option<Vec<[f64; 2]>>,
    /// The marker being typed.
    marker_in_hand: Option<Marker>,
    ruler_m: Option<[[f64; 2]; 2]>,
    protractor: Option<Protractor>,
    drag: Option<Drag>,
    /// Where the player laid the compass, world metres; `None` until the sheet had one.
    compass_at_m: Option<[f64; 2]>,
    /// The compass card's follow of the heading.
    needle: Needle,
    /// The notes file's key (the project and the sheet), when the notes are kept.
    notes_key: Option<String>,
}

impl Default for MapScreen {
    /// The screen closed, nothing in hand.
    fn default() -> MapScreen {
        MapScreen {
            pointer_taken: false,
            sheet: None,
            view: MapView::WHOLE,
            tool: Tool::None,
            cursor: None,
            picture: [0.0; 2],
            pixels: None,
            notes: MapNotes::new(),
            undo: Vec::new(),
            stroke_in_hand: None,
            marker_in_hand: None,
            ruler_m: None,
            protractor: None,
            drag: None,
            compass_at_m: None,
            needle: Needle::default(),
            notes_key: None,
        }
    }
}

impl Game {
    /// Whether the map screen is open.
    pub fn map_open(&self) -> bool {
        self.map.sheet.is_some()
    }

    /// The tool in the player's hand on the map.
    pub fn map_tool(&self) -> Tool {
        self.map.tool
    }

    /// Whether a marker's text is typed into (the window's other actions wait, and the
    /// character stands still).
    pub fn map_typing(&self) -> bool {
        self.map.marker_in_hand.is_some()
    }

    /// Whether the mouse is dragging the sheet, a tool or the compass: the platform that can
    /// keeps the cursor inside the window meanwhile.
    pub(super) fn map_dragging(&self) -> bool {
        self.map.drag.is_some()
    }

    /// Whether the map screen gives the pointer back to the window at its closing: it took
    /// it when it opened (the pointer was the window's to turn a view with then), and only
    /// then.
    pub(super) fn map_gives_back_pointer(&self) -> bool {
        self.map_open() && self.map.pointer_taken
    }

    /// The player's notes on the open sheet, for a test or a tool.
    pub fn map_notes(&self) -> Option<&MapNotes> {
        self.map_open().then_some(&self.map.notes)
    }

    /// The sheet the `map` key opens: the first of the project's packs, by name
    /// (`docs/design/map.md`). The view has it read while the world loads.
    pub fn sheet_to_open(&self) -> Option<&MapSheet> {
        self.host.maps().values().next()
    }

    /// The key of the notes of `sheet`: the project's folder, or the world file's, and the
    /// sheet's name, as a plain file name.
    fn notes_key(&self, sheet: &MapSheet) -> String {
        let project = self
            .host
            .project()
            .and_then(|(_, dir)| dir.file_name().map(|n| n.to_string_lossy().into_owned()));
        let world = self
            .host
            .path()
            .and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()));
        let from = project.or(world).unwrap_or_else(|| "world".to_string());
        let plain = |s: &str| -> String {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(64)
                .collect()
        };
        format!("{}--{}", plain(&from), plain(&sheet.name))
    }

    /// The notes file of `key` natively: `<dir>/maps/<key>.json` under the config folder,
    /// or the whole of the folder given for that ([`Game::set_map_notes_dir`]).
    #[cfg(not(target_arch = "wasm32"))]
    fn notes_file(&self, key: &str) -> Option<PathBuf> {
        let dir = self.map_notes_dir.clone().or_else(|| {
            gamecraft_automation::controls::config_dir().map(|d| d.join("gamecraft"))
        })?;
        Some(dir.join("maps").join(format!("{key}.json")))
    }

    /// Takes the notes of `key` from where they are kept; a file that cannot be read is told
    /// once and the notes start empty.
    fn load_notes(&mut self, key: &str) -> MapNotes {
        #[cfg(not(target_arch = "wasm32"))]
        let read: Option<Result<String, String>> =
            self.notes_file(key)
                .map(|path| match std::fs::read_to_string(&path) {
                    Ok(text) => Ok(text),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
                    Err(e) => Err(format!("{}: {e}", path.display())),
                });
        #[cfg(target_arch = "wasm32")]
        let read: Option<Result<String, String>> =
            crate::web::local_storage_get(&format!("gamecraft.maps.{key}")).map(Ok);
        match read {
            None => MapNotes::new(),
            Some(Err(why)) => {
                self.error(format!(
                    "the notes of the map are not read from {why}, and start empty"
                ));
                MapNotes::new()
            }
            Some(Ok(text)) if text.trim().is_empty() => MapNotes::new(),
            Some(Ok(text)) => match MapNotes::parse(&text) {
                Ok(notes) => notes,
                Err(why) => {
                    self.error(format!(
                        "the notes of the map are not used, and start empty: {why}"
                    ));
                    MapNotes::new()
                }
            },
        }
    }

    /// Keeps the notes where they are kept. A stroke or marker that breaks a rule of the
    /// file is left out and named (`MapNotes::to_text`): one refused never takes the others
    /// with it. What cannot be written is told once.
    fn save_notes(&mut self) {
        let Some(key) = self.map.notes_key.clone() else {
            return;
        };
        let (text, left_out) = self.map.notes.to_text();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = self.notes_file(&key) {
            let written = std::fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|()| {
                let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
                std::fs::write(&tmp, &text)
                    .and_then(|()| std::fs::rename(&tmp, &path))
                    .inspect_err(|_| {
                        let _ = std::fs::remove_file(&tmp);
                    })
            });
            if let Err(e) = written {
                self.error(format!(
                    "the notes of the map are kept for this session only: {}: {e}",
                    path.display()
                ));
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(e) = crate::web::local_storage_set(&format!("gamecraft.maps.{key}"), &text) {
            self.error(format!(
                "the notes of the map are kept for this session only: {e}"
            ));
        }
        if !left_out.is_empty() {
            self.error(format!(
                "the notes of the map are kept without what the file refuses: {}",
                left_out.join("; ")
            ));
        }
    }

    /// The `map` key was pressed: the screen opens on the first sheet of the project's packs,
    /// or closes. Without a sheet it is said once per press. The game master's camera
    /// quietly takes precedence over the map.
    pub(super) fn map_pressed(&mut self) {
        // The start menu stays (`game/menu.rs`).
        if self.gm_camera().is_some() || self.start_menu_stays() {
            return;
        }
        if self.map_open() {
            self.map_close();
            return;
        }
        // Whoever is down or dead has no map to read (as the inventory screen refuses one
        // down: it acts on nothing); it would close at the next frame.
        if self.player().is_some() && self.player_down() {
            self.told.push(
                "The map does not open: the one who would read it is down or dead".to_string(),
            );
            return;
        }
        let Some(sheet) = self.sheet_to_open().cloned().map(Arc::new) else {
            self.told.push(
                "No map to open: no pack of this project declares a sheet (a `maps` list in \
                 its pack.json, `docs/design/map.md`)."
                    .to_string(),
            );
            return;
        };
        let key = self.notes_key(&sheet);
        let notes = self.load_notes(&key);
        let view = MapView::WHOLE;
        // The screen takes the pointer when it was the window's to turn a view with: the
        // window lets go of it ([`crate::app::App::release`]) and takes it back when the
        // screen closes, as a screen that never opened would have kept it.
        let pointer_taken = !self.pointer_is_free();
        self.map = MapScreen {
            pointer_taken,
            sheet: Some(sheet.clone()),
            view,
            notes,
            notes_key: Some(key),
            pixels: None,
            compass_at_m: None,
            ..MapScreen::default()
        };
        // The click that closed nothing must not leave the weapon aiming (the right button is
        // the pan on the sheet).
        self.controls.unlatch("aim");
        let count = self.host.maps().len();
        self.told.push(format!(
            "Map open: the sheet `{}`{} of this project's packs. M or Esc closes it, Tab \
             cycles the tools ({}), Delete erases the last line or marker, the wheel zooms, a \
             drag pans.",
            sheet.name,
            if count > 1 {
                format!(" (one of {count})")
            } else {
                String::new()
            },
            self.map.tool.label()
        ));
    }

    /// The one place the map closes, whoever closes it: the key, Esc, the sheet that is no
    /// more, the reader going down or dead ([`Game::map_motion`]), a new game
    /// ([`Game::started`]). Keeps the notes, and when the screen took the pointer at its
    /// opening it is given back to the window ([`Game::take_pointer_back`]): before (request
    /// 232) the mouse turned the view only after a click.
    pub(super) fn map_close(&mut self) {
        let give_back = self.map_gives_back_pointer();
        if self.map_open() {
            self.save_notes();
            self.told.push("Map closed".to_string());
        }
        self.map = MapScreen::default();
        self.map_pointer_back |= give_back;
    }

    /// Esc on the map: the typing of a marker ends without it, else the ruler and the
    /// protractor are put away, else the screen closes.
    pub(super) fn map_cancel(&mut self) {
        if !self.map_open() {
            return;
        }
        if self.map_typing() {
            self.map.marker_in_hand = None;
            self.told.push("The marker is not put".to_string());
        } else if self.map.ruler_m.is_some() || self.map.protractor.is_some() {
            self.map.ruler_m = None;
            self.map.protractor = None;
        } else {
            self.map_close();
        }
    }

    /// The `map_tool` key was pressed while the map is open: the next tool, and what it does.
    /// While the map is closed it does nothing and tells nothing: a pack may bind the key to
    /// one that is free in play, and a press in play must stay silent.
    pub(super) fn map_tool_pressed(&mut self) {
        if !self.map_open() {
            return;
        }
        self.map.tool = self.map.tool.next();
        self.told
            .push(format!("Map tool: {}", self.map.tool.label()));
    }

    /// The `map_erase` key was pressed while the map is open: the last line or marker put, in
    /// the order they were. While the map is closed it does nothing and tells nothing.
    pub(super) fn map_erase_pressed(&mut self) {
        if !self.map_open() {
            return;
        }
        if self.map_typing() {
            self.map_cancel();
            return;
        }
        match self.map.undo.pop() {
            Some(Undo::Stroke) => {
                self.map.notes.strokes.pop();
                self.save_notes();
                self.told.push("Erased the last line drawn".to_string());
            }
            Some(Undo::Marker) => {
                self.map.notes.markers.pop();
                self.save_notes();
                self.told.push("Erased the last marker put".to_string());
            }
            None => self.told.push("Nothing drawn to erase".to_string()),
        }
    }

    /// Brings the map to this frame ([`Game::frame`]): the sheet shown is still one of the
    /// project's (a project opened meanwhile may have others), the map closes when its reader
    /// can no longer read it ([`Game::map_reader_gone`]), and the compass card follows the
    /// character's heading.
    pub(super) fn map_motion(&mut self) {
        let Some(sheet) = self.map.sheet.clone() else {
            return;
        };
        if !self.host.maps().contains_key(&sheet.name) {
            self.told.push(format!(
                "Map closed: the sheet `{}` is no longer one of this project's packs",
                sheet.name
            ));
            self.map_close();
            return;
        }
        if self.map_reader_gone() {
            self.told
                .push("Map closed: the one who read it is down or dead".to_string());
            self.map_close();
            return;
        }
        let (world, player) = (self.session().current_world(), self.player());
        let view = Raised::view_of(world, player);
        let heading_deg = gamecraft_math::wrap_deg(-self.controls.yaw_deg()) + 0.0;
        match view.as_ref().and_then(|v| v.needle.as_ref()) {
            Some(card) => {
                self.map
                    .needle
                    .follow(heading_deg, self.clock_s, card.settle_s);
            }
            None => self.map.needle.reset(),
        }
    }

    /// Whether the player, whose map this is, is down or dead: a map nobody can read is
    /// closed over the end screen it covered (request 232). A world without a player keeps
    /// its map.
    fn map_reader_gone(&self) -> bool {
        self.player().is_some() && self.player_down()
    }

    /// The cursor is at (`x`, `y`) logical pixels of a window of `width` by `height` logical
    /// pixels, while the map is open: shown on the sheet, and a drag under way follows it.
    pub(super) fn map_cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if !self.map_open() || !(x.is_finite() && y.is_finite()) {
            return;
        }
        self.map.cursor = Some(([x, y], [width, height]));
        let Some(drag) = self.map.drag else {
            return;
        };
        let Some(at_px) = self.map_cursor_px() else {
            return;
        };
        let Some(sheet) = self.map.sheet.clone() else {
            return;
        };
        let Some(at_m) = self
            .map_screen()
            .map(|screen| screen.screen_to_world(at_px))
        else {
            return;
        };
        match drag.what {
            Dragging::Pan => {
                let by_px = [at_px[0] - drag.from_px[0], at_px[1] - drag.from_px[1]];
                self.map.view = panned(&sheet, drag.from_view, by_px, drag.from_zoom);
            }
            Dragging::Ruler => self.map.ruler_m = Some([drag.from_m, at_m]),
            Dragging::Protractor => {
                let centre = self.map.protractor.map_or(at_m, |p| p.centre_m);
                self.map.protractor = Some(Protractor {
                    centre_m: centre,
                    arm_m: Some(at_m),
                });
            }
            Dragging::Pencil => {
                if let Some(stroke) = self.map.stroke_in_hand.as_mut()
                    && stroke.len() < MAX_STROKE_POINTS
                    && stroke.last() != Some(&at_m)
                {
                    stroke.push(at_m);
                }
            }
            Dragging::Compass => self.map.compass_at_m = Some(at_m),
        }
    }

    /// One notch of the wheel while the map is open: the zoom about the cursor. Whether it was
    /// the map's.
    pub(super) fn map_wheel(&mut self, up: bool) -> bool {
        if !self.map_open() {
            return false;
        }
        let Some(sheet) = self.map.sheet.clone() else {
            return true;
        };
        // About the cursor; about the middle of the picture when it is not on the window (a
        // pad's, a script's notch).
        let picture = self.map.picture;
        let at_px = self
            .map_cursor_px()
            .unwrap_or([picture[0] * 0.5, picture[1] * 0.5]);
        // From the view as it stands (the whole sheet is its middle at the fit).
        let from = resolve(&sheet, self.map.view, picture, self.map.pixels);
        let zoom = from.zoom * if up { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
        self.map.view = zoomed(&sheet, from, from.zoom, at_px, picture, zoom);
        true
    }

    /// A mouse button went down or up while the map is open: the left one uses the tool, the
    /// right one pans. Whether it was the map's.
    pub(super) fn map_button(&mut self, input: Input, pressed: bool) -> bool {
        if !self.map_open() || self.map_typing() {
            return false;
        }
        if input != Input::MouseLeft && input != Input::MouseRight {
            return false;
        }
        if pressed {
            if self.map.drag.is_some() {
                return true;
            }
            let (Some(sheet), Some(at_px)) = (self.map.sheet.clone(), self.map_cursor_px()) else {
                return true;
            };
            let Some(screen) = self.map_screen() else {
                return true;
            };
            let at_m = screen.screen_to_world(at_px);
            let on_compass = self.map_on_compass(&screen, at_px);
            let (tool, zoom) = (self.map.tool, screen.zoom());
            // The right button pans; the left one uses the tool, the compass first.
            let what = if input == Input::MouseRight {
                Some(Dragging::Pan)
            } else if on_compass {
                Some(Dragging::Compass)
            } else {
                match tool {
                    Tool::None => Some(Dragging::Pan),
                    Tool::Ruler => Some(Dragging::Ruler),
                    Tool::Protractor => Some(Dragging::Protractor),
                    Tool::Pencil => Some(Dragging::Pencil),
                    Tool::Marker => None,
                }
            };
            match what {
                Some(Dragging::Ruler) => self.map.ruler_m = Some([at_m, at_m]),
                Some(Dragging::Protractor) => {
                    self.map.protractor = Some(Protractor {
                        centre_m: at_m,
                        arm_m: None,
                    })
                }
                Some(Dragging::Pencil) => self.map.stroke_in_hand = Some(vec![at_m]),
                None => {
                    self.map.marker_in_hand = Some(Marker {
                        at: at_m,
                        text: String::new(),
                    });
                    self.told
                        .push("Type the marker's text, Enter puts it, Esc drops it".to_string());
                }
                Some(Dragging::Pan) | Some(Dragging::Compass) => {}
            }
            if let Some(what) = what {
                self.map.drag = Some(Drag {
                    what,
                    from_px: at_px,
                    from_m: at_m,
                    from_view: resolve(&sheet, self.map.view, self.map.picture, self.map.pixels),
                    from_zoom: zoom,
                });
            }
            return true;
        }
        // Released.
        let Some(drag) = self.map.drag.take() else {
            return true;
        };
        if drag.what == Dragging::Pencil
            && let Some(stroke) = self.map.stroke_in_hand.take()
        {
            self.map_keep_stroke(stroke);
        }
        true
    }

    /// The pointer was released mid-drag: the drag ends as a release of its button does.
    pub(super) fn map_release(&mut self) {
        if let Some(drag) = self.map.drag.take()
            && drag.what == Dragging::Pencil
            && let Some(stroke) = self.map.stroke_in_hand.take()
        {
            self.map_keep_stroke(stroke);
        }
    }

    /// A key went down while a marker is typed: Enter puts the marker, Backspace erases its
    /// last character. The controls see the key all the same (Esc must still fire). A platform
    /// hands Enter over as text too, with its key event ([`crate::keys::key_event`]):
    /// the text comes first and is not text ([`map_text`](Self::map_text)), so Enter ends
    /// the typing and never goes into it.
    pub(super) fn map_key(&mut self, input: Input, pressed: bool) {
        if !self.map_typing() || !pressed {
            return;
        }
        match input {
            Input::Enter | Input::NumpadEnter => {
                if let Some(marker) = self.map.marker_in_hand.take() {
                    self.map_keep_marker(marker);
                }
            }
            Input::Backspace | Input::NumpadBackspace => {
                if let Some(marker) = self.map.marker_in_hand.as_mut() {
                    marker.text.pop();
                }
            }
            _ => {}
        }
    }

    /// Characters typed while a marker is typed: its text, up to the cap. A control character
    /// is not text ([`crate::keys::typed`]): Enter, handed over as `\r` with its key, ends the
    /// typing through the key and stays out of the text, as it does in a menu's field. Before
    /// (request 231) it went in, and the notes were refused whole at the close.
    pub(super) fn map_text(&mut self, text: &str) -> bool {
        let Some(marker) = self.map.marker_in_hand.as_mut() else {
            return false;
        };
        for c in crate::keys::typed(text) {
            if marker.text.chars().count() >= MAX_MARKER_TEXT_CHARS {
                break;
            }
            marker.text.push(c);
        }
        true
    }

    /// Keeps a stroke drawn, when it is one (two points at least): in the notes, and saved.
    fn map_keep_stroke(&mut self, stroke: Vec<[f64; 2]>) {
        if stroke.len() < 2 {
            self.told.push("A line needs a drag".to_string());
            return;
        }
        if self.map.notes.strokes.len() >= MAX_STROKES {
            self.told.push(format!(
                "The line is not kept: a sheet holds at most {MAX_STROKES} lines (Delete erases \
                 the last)"
            ));
            return;
        }
        self.map.notes.strokes.push(Stroke { points: stroke });
        self.map.undo.push(Undo::Stroke);
        self.save_notes();
    }

    /// Keeps a marker with text: in the notes, and saved.
    fn map_keep_marker(&mut self, marker: Marker) {
        if marker.text.trim().is_empty() {
            self.told
                .push("The marker is not put: it has no text".to_string());
            return;
        }
        if self.map.notes.markers.len() >= MAX_MARKERS {
            self.told.push(format!(
                "The marker is not kept: a sheet holds at most {MAX_MARKERS} markers (Delete \
                 erases the last)"
            ));
            return;
        }
        self.map.notes.markers.push(marker);
        self.map.undo.push(Undo::Marker);
        self.save_notes();
    }

    /// The cursor in pixels of the picture, from the window's logical pixels.
    fn map_cursor_px(&self) -> Option<[f64; 2]> {
        let (at, window) = self.map.cursor?;
        if !(window[0] > 0.0 && window[1] > 0.0) {
            return None;
        }
        Some([
            at[0] * self.map.picture[0] / window[0],
            at[1] * self.map.picture[1] / window[1],
        ])
    }

    /// The sheet on the picture as the renderer last drew it: with the picture's size and the
    /// image's pixels (without them the view stands as given, at its own zoom).
    fn map_screen(&self) -> Option<Screen<'_>> {
        let sheet = self.map.sheet.as_deref()?;
        let picture = self.map.picture;
        if !(picture[0] > 0.0 && picture[1] > 0.0) {
            return None;
        }
        Some(Screen::new(sheet, self.map.view, picture, self.map.pixels))
    }

    /// Whether `at_px` is on the compass's card.
    fn map_on_compass(&self, screen: &Screen<'_>, at_px: [f64; 2]) -> bool {
        let Some(at_m) = self.map.compass_at_m else {
            return false;
        };
        let Some(view) = Raised::view_of(self.session().current_world(), self.player()) else {
            return false;
        };
        let Some(card) = view.needle.as_ref() else {
            return false;
        };
        let centre = screen.world_to_screen(at_m);
        let radius = card.radius * self.map.picture[1] * COMPASS_SCALE;
        let [dx, dy] = [at_px[0] - centre[0], at_px[1] - centre[1]];
        dx * dx + dy * dy <= radius * radius
    }

    /// What the renderer draws of the map on a picture of `width` x `height` pixels
    /// ([`gamecraft_render::MapFrame`]); `None` while the screen is closed. `size_of` gives an
    /// image's pixels as the renderer knows them. A vector-only sheet uses its world extent.
    pub fn map_frame(
        &mut self,
        width: u32,
        height: u32,
        size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
    ) -> Option<MapFrame> {
        let sheet = self.map.sheet.clone()?;
        self.map.picture = [f64::from(width.max(1)), f64::from(height.max(1))];
        self.map.pixels = sheet
            .image
            .as_ref()
            .and_then(|image| image.layout(size_of).ok().map(|layout| layout.pixels));
        let cursor_px = self.map_cursor_px();
        // The compass lies in the middle of the picture until the player drags it.
        let middle_m = self.map_screen().map(|screen| {
            screen.screen_to_world([self.map.picture[0] * 0.5, self.map.picture[1] * 0.5])
        });
        let carried = Raised::view_of(self.session().current_world(), self.player());
        let compass_view = carried.as_ref().filter(|v| v.needle.is_some()).cloned();
        if compass_view.is_some() && self.map.compass_at_m.is_none() {
            self.map.compass_at_m = middle_m;
        }
        let position = self
            .player()
            .and_then(|id| self.session().current_world().entity(id))
            .map_or([0.0; 3], |e| e.position);
        let compass = compass_view
            .zip(self.map.compass_at_m)
            .map(|(view, at_m)| CompassOnSheet {
                view,
                card_deg: self.map.needle.card_deg(),
                values: Values {
                    heading_deg: gamecraft_math::wrap_deg(-self.controls.yaw_deg()) + 0.0,
                    position,
                },
                at_m,
            });
        Some(MapFrame {
            sheet,
            view: self.map.view,
            cursor_px,
            notes: Arc::new(self.map.notes.clone()),
            stroke_in_hand: self.map.stroke_in_hand.clone(),
            marker_in_hand: self.map.marker_in_hand.clone(),
            ruler_m: self.map.ruler_m,
            protractor: self.map.protractor,
            font: carried.and_then(|v| v.font.clone()).map(Arc::new),
            compass,
        })
    }
}

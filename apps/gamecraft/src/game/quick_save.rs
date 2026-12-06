//! The window's saves by slot (`docs/design/save.md`): the host keeps them where every save of
//! the world it shows lies, so that the quick save (F5, F9) is the slot `quick` and a menu's
//! Save and Load buttons, a pack's data, use the same slots. A window that keeps the files
//! (the app) uses the host's save root (a native host: the open project's `saves/<world>/`,
//! else a folder of the user's data for the world, an exported game's under its id, where the
//! command line and an agent find the same files) or the page's local storage (the browser);
//! one that does not (a test's, a game made headless) keeps them in memory. The host commands
//! encode and restore the simulation.

use super::Game;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_automation::saves::FolderSlots;
#[cfg(target_arch = "wasm32")]
use gamecraft_automation::saves::{MAX_SAVES, save_row};
use gamecraft_automation::saves::{MemorySlots, SaveSlots};
use gamecraft_math::StateHasher;
use gamecraft_project::menu::SaveRow;
use serde_json::{Value, json};

const NOTICE_SECONDS: f64 = 3.0;

/// The slot of the quick save among a world's saves.
pub(crate) const QUICK_SLOT: &str = "quick";

/// The line the window shows about the last quick save or quick load.
#[derive(Default)]
pub(super) struct QuickSave {
    persistent: bool,
    notice: Option<Notice>,
    /// The world key whose saves the host keeps and the folder it keeps them in, as they were
    /// when the store was last chosen: either may change from outside (the host names a data
    /// folder or a save root, a project is opened), and the store follows.
    keyed: Option<(String, Option<std::path::PathBuf>)>,
}

struct Notice {
    line: String,
    first_frame_s: Option<f64>,
}

impl Game {
    /// Keep saves when the window closes: the quick save's and a menu's, in the host's save
    /// root (the page's local storage in the browser). Headless games keep them in memory for
    /// the session.
    pub(crate) fn persist_quick_saves(&mut self) {
        self.quick_save.persistent = true;
        self.quick_save.keyed = None;
        self.sync_saves();
    }

    /// Keeps the host's saves where this window keeps them for the world it shows
    /// (`crate::game::quick_save`'s module): again when the world changes, and a cheap check
    /// when it did not.
    pub(super) fn sync_saves(&mut self) {
        let key = self.save_key();
        let root = self.window_save_root();
        if self.quick_save.keyed.as_ref() == Some(&(key.clone(), root.clone())) {
            return;
        }
        let slots: Box<dyn SaveSlots> = if self.quick_save.persistent {
            match WindowSlots::new(&key, root.clone()) {
                Ok(slots) => Box::new(slots),
                Err(why) => {
                    self.told.push(format!("Saves stay in this session: {why}"));
                    Box::new(MemorySlots::new())
                }
            }
        } else {
            Box::new(MemorySlots::new())
        };
        self.host.set_saves(slots);
        self.quick_save.keyed = Some((key, root));
    }

    /// The project id and world id when known, the source path/URL for a loose world, or
    /// the document's name and seed in a session without a source.
    fn save_key(&self) -> String {
        let mut key = StateHasher::new();
        if let Some((project, _)) = self.host.project() {
            key.write_str("project");
            key.write_str(project.root());
            key.write_str(project.world());
        } else if let Some(path) = self.host.path() {
            key.write_str("file");
            key.write_str(&path.to_string_lossy());
        } else {
            #[cfg(target_arch = "wasm32")]
            if let Some(source) = crate::web::query("world") {
                key.write_str("browser");
                key.write_str(&source);
                return format!("{:016x}", key.finish());
            }
            key.write_str("document");
            key.write_str(&self.session().document().name);
            key.write_u64(self.session().document().seed);
        }
        format!("{:016x}", key.finish())
    }

    /// F5: the slot `quick` of the world's saves, as a menu's Save button saves a slot.
    pub(super) fn quick_save(&mut self) {
        self.sync_saves();
        let result = self
            .host
            .execute("sim.save", &json!({"slot": QUICK_SLOT}))
            .map(|saved| saved.get("tick").and_then(Value::as_u64).unwrap_or(0));
        self.quick_notice(result, "Saved", "Quick save failed");
    }

    /// F9: the slot `quick` loaded, as a menu's Load button loads a slot.
    pub(super) fn quick_load(&mut self) {
        self.sync_saves();
        let result = self
            .host
            .execute("sim.load", &json!({"slot": QUICK_SLOT}))
            .map(|_| {
                self.present_loaded_game();
                // Keep the saved input visible at the loaded tick. The next frame synchronizes
                // physical controls so movement or a held button from the old run cannot stick.
                self.sent = None;
                self.session().live().map_or(0, gamecraft_sim::Sim::tick)
            })
            .map_err(|why| {
                if why.contains("holds no save") {
                    "No quick save for this world".to_string()
                } else {
                    why
                }
            });
        self.quick_notice(result, "Loaded", "Quick load failed");
    }

    pub(super) fn present_loaded_game(&mut self) {
        self.reset_presentation();
        self.ear = self.session().live().map(gamecraft_sim::Sim::ear);
        if let Some(input) = self
            .player()
            .and_then(|id| self.session().live()?.input(id))
        {
            let (yaw, pitch) = (input.yaw_deg, input.pitch_deg);
            self.controls.face_towards(yaw, pitch);
            // A control client can keep directing the restored character until its physical
            // controls change. F9 additionally asks those controls to take over.
            self.sent = self.player().map(|id| (id, self.controls.record()));
        }
    }

    fn quick_notice(&mut self, result: Result<u64, String>, success: &str, failure: &str) {
        let line = match result {
            Ok(tick) => {
                let text = format!("{success} at tick {tick}");
                self.told.push(text.clone());
                text
            }
            Err(why) => {
                self.told.push(format!("{failure}: {why}"));
                failure.to_string()
            }
        };
        self.quick_save.notice = Some(Notice {
            line,
            first_frame_s: None,
        });
    }

    pub(super) fn quick_save_notice(&mut self) -> Option<&str> {
        let notice = self.quick_save.notice.as_mut()?;
        // A slow load can delay the first redraw. Count the time the HUD has had the line.
        let first = *notice.first_frame_s.get_or_insert(self.clock_s);
        (self.clock_s - first < NOTICE_SECONDS).then_some(notice.line.as_str())
    }
}

impl Game {
    /// The folder this window keeps the world's saves in when it keeps the player's files: the
    /// host's save root ([`gamecraft_automation::Host::save_root`]), the folder of every
    /// relative `path` of `sim.save` too. `None` in the page, which has no files.
    #[cfg(not(target_arch = "wasm32"))]
    fn window_save_root(&self) -> Option<std::path::PathBuf> {
        self.host.save_root()
    }

    #[cfg(target_arch = "wasm32")]
    fn window_save_root(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// The saves of one world as a window that keeps the player's files keeps them: the host's
/// save root (a native host), or the page's local storage under keys of the world's key (the
/// browser), each save under its own key and an index of the slots with when they were
/// written.
struct WindowSlots {
    #[cfg(not(target_arch = "wasm32"))]
    inner: FolderSlots,
    #[cfg(target_arch = "wasm32")]
    key: String,
}

impl WindowSlots {
    /// A window that knows no folder of the user's data keeps none: the error says so (the
    /// saves then stay in the session).
    pub(crate) fn new(key: &str, root: Option<std::path::PathBuf>) -> Result<Self, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = key;
            Ok(WindowSlots {
                inner: FolderSlots::new(root.ok_or("no user data folder is known")?),
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = root;
            Ok(WindowSlots {
                key: key.to_string(),
            })
        }
    }

    /// The page's local storage key of the world's saves' index, and of the save in `slot`.
    #[cfg(target_arch = "wasm32")]
    fn keys(&self, slot: Option<&str>) -> String {
        match slot {
            Some(slot) => format!("gamecraft.saves.{}.{slot}", self.key),
            None => format!("gamecraft.saves.{}.slots", self.key),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn index(&self) -> Vec<(String, i64)> {
        crate::web::local_storage_get(&self.keys(None))
            .and_then(|text| serde_json::from_str::<Vec<(String, i64)>>(&text).ok())
            .unwrap_or_default()
    }
}

impl SaveSlots for WindowSlots {
    #[cfg(not(target_arch = "wasm32"))]
    fn folder(&self) -> Option<std::path::PathBuf> {
        self.inner.folder()
    }

    fn list(&self) -> Result<Vec<SaveRow>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.list()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut index = self.index();
            index.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            index.truncate(MAX_SAVES);
            Ok(index
                .into_iter()
                .filter_map(|(slot, saved_at)| {
                    let save = self.read(&slot).ok()??;
                    save_row(&slot, &save, Some(saved_at))
                })
                .collect())
        }
    }

    fn read(&self, slot: &str) -> Result<Option<Value>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.read(slot)
        }
        #[cfg(target_arch = "wasm32")]
        {
            gamecraft_automation::saves::check_slot(slot)?;
            let Some(text) = crate::web::local_storage_get(&self.keys(Some(slot))) else {
                return Ok(None);
            };
            serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| format!("invalid JSON: {e}; the save in slot `{slot}` is broken"))
        }
    }

    fn write(&self, slot: &str, save: &Value) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.write(slot, save)
        }
        #[cfg(target_arch = "wasm32")]
        {
            gamecraft_automation::saves::check_slot(slot)?;
            let text =
                serde_json::to_string(save).map_err(|e| format!("cannot encode save: {e}"))?;
            crate::web::local_storage_set(&self.keys(Some(slot)), &text)?;
            let now = i64::try_from(js_sys::Date::now() as u64 / 1000).unwrap_or(i64::MAX);
            let mut index: Vec<(String, i64)> = self
                .index()
                .into_iter()
                .filter(|(name, _)| name != slot)
                .collect();
            index.insert(0, (slot.to_string(), now));
            index.truncate(MAX_SAVES);
            let text = serde_json::to_string(&index)
                .map_err(|e| format!("cannot encode the saves' index: {e}"))?;
            crate::web::local_storage_set(&self.keys(None), &text)
        }
    }
}

/// Adds the brief notice to the window's HUD, even when the world has no HUD profile.
pub(super) fn with_notice(
    frame: Option<gamecraft_render::hud::HudFrame>,
    notice: &str,
) -> gamecraft_render::hud::HudFrame {
    use gamecraft_project::hud::{Anchor, Kind, Profile, Shown, Widget, Words};
    use gamecraft_render::hud::HudFrame;
    use std::sync::Arc;

    let mut frame = frame.unwrap_or_else(|| HudFrame {
        profile: Arc::new(Profile {
            id: "quick-save".into(),
            // The window's own words, as the notice's.
            name: Words::Literal("Quick save".into()),
            inventory_rounds: false,
            widgets: Vec::new(),
        }),
        shown: Vec::new(),
    });
    let profile = Arc::make_mut(&mut frame.profile);
    let index = profile.widgets.len();
    profile.widgets.push(Widget {
        kind: Kind::Text {
            format: None,
            bands: Vec::new(),
            color: [1.0; 4],
            // The window's own words, not a pack's: white under every palette.
            role: None,
            backing: Some([0.0, 0.0, 0.0, 0.7]),
        },
        anchor: Anchor::Top,
        offset: [0.0, 0.04],
        size: 0.022,
        bind: None,
        when: None,
        views: Vec::new(),
    });
    frame.shown.push(Shown {
        index,
        kind: "text",
        bind: None,
        value: Value::Null,
        text: Some(notice.into()),
        text_key: None,
        image: None,
        strength: None,
        key: None,
        points: Vec::new(),
        lines: Vec::new(),
        drawn: true,
    });
    frame
}

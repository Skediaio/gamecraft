//! The window's per-world quick save. The host commands encode and restore the simulation.

use super::Game;
use gamecraft_math::StateHasher;
use serde_json::{Value, json};

const NOTICE_SECONDS: f64 = 3.0;

/// The quick save and the line the window shows about the last operation.
#[derive(Default)]
pub(super) struct QuickSave {
    persistent: bool,
    memory: Option<(String, Value)>,
    notice: Option<Notice>,
}

struct Notice {
    line: String,
    first_frame_s: Option<f64>,
}

/// Where a quick save lies: a file `quick-save.json` in the save root (kept when the window
/// closes: the root of every `sim.save` with a path, so the command line and an agent find
/// the person's quick save too; in the browser local storage, which has no files), or a slot
/// of this session only (a game made headless for a test).
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Kept,
    Session,
}

/// The tick a save's answer names.
fn tick_of(answer: Value) -> Result<u64, String> {
    answer
        .get("tick")
        .and_then(Value::as_u64)
        .ok_or_else(|| "the save does not say its tick".to_owned())
}

impl Game {
    /// Keep quick saves when the window closes. Headless games use a session-local slot.
    pub(crate) fn persist_quick_saves(&mut self) {
        self.quick_save.persistent = true;
    }

    fn slot(&self) -> Slot {
        if self.quick_save.persistent {
            Slot::Kept
        } else {
            Slot::Session
        }
    }

    /// The project id and world id when known, the source path/URL for a loose world, or
    /// the document's name and seed in a session without a source: the browser's key for
    /// its local storage, and the session slot's.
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

    pub(super) fn quick_save(&mut self) {
        let result = match self.slot() {
            Slot::Kept => self.keep_quick_save(),
            Slot::Session => self.host.execute("sim.save", &json!({})).map(|save| {
                let tick = self.session().live().map_or(0, gamecraft_sim::Sim::tick);
                let key = self.save_key();
                self.quick_save.memory = Some((key, save));
                tick
            }),
        };
        self.quick_notice(result, "Saved", "Quick save failed");
    }

    /// `sim.save` into the quick save's file, or the browser's storage.
    fn keep_quick_save(&mut self) -> Result<u64, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.host
                .execute(
                    "sim.save",
                    &json!({"path": gamecraft_automation::QUICK_SAVE, "overwrite": true}),
                )
                .and_then(tick_of)
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.host.execute("sim.save", &json!({})).and_then(|save| {
                store(&self.save_key(), &save)?;
                tick_of(save)
            })
        }
    }

    pub(super) fn quick_load(&mut self) {
        let result = match self.slot() {
            Slot::Kept => self.load_quick_save(),
            Slot::Session => self
                .quick_save
                .memory
                .as_ref()
                .filter(|(id, _)| id == &self.save_key())
                .map(|(_, save)| save.clone())
                .ok_or_else(|| "No quick save for this world".to_owned())
                .and_then(|save| self.load_checkpoint(json!({"save": save}))),
        };
        self.quick_notice(result, "Loaded", "Quick load failed");
    }

    /// `sim.load` of the quick save's file, or of the browser's storage.
    fn load_quick_save(&mut self) -> Result<u64, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Whether there is one, as an agent asks (`sim.saves`), for the window's own words.
            let saves = self.host.execute("sim.saves", &json!({}))?;
            let kept = saves
                .get("saves")
                .and_then(Value::as_array)
                .is_some_and(|saves| {
                    saves.iter().any(|save| {
                        save.get("path").and_then(Value::as_str)
                            == Some(gamecraft_automation::QUICK_SAVE)
                    })
                });
            if !kept {
                return Err("No quick save for this world".to_owned());
            }
            self.load_checkpoint(json!({"path": gamecraft_automation::QUICK_SAVE}))
        }
        #[cfg(target_arch = "wasm32")]
        {
            read(&self.save_key()).and_then(|save| self.load_checkpoint(json!({"save": save})))
        }
    }

    /// `sim.load` of a checkpoint, then the window's presentation of the loaded game.
    fn load_checkpoint(&mut self, params: Value) -> Result<u64, String> {
        let tick = self.host.execute("sim.load", &params).and_then(tick_of)?;
        self.present_loaded_game();
        // Keep the saved input visible at the loaded tick. The next frame synchronizes
        // physical controls so movement or a held button from the old run cannot stick.
        self.sent = None;
        Ok(tick)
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

#[cfg(target_arch = "wasm32")]
fn store(key: &str, save: &Value) -> Result<(), String> {
    let text = serde_json::to_string(save).map_err(|e| format!("cannot encode save: {e}"))?;
    crate::web::local_storage_set(&format!("gamecraft.saves.{key}"), &text)
}

#[cfg(target_arch = "wasm32")]
fn read(key: &str) -> Result<Value, String> {
    let text = crate::web::local_storage_get(&format!("gamecraft.saves.{key}"))
        .ok_or("No quick save for this world")?;
    serde_json::from_str(&text).map_err(|e| format!("the quick save has invalid JSON: {e}"))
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

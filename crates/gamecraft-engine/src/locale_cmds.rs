//! Text by key, on the engine's side (`docs/design/locale.md`): the catalog (the engine's own
//! strings under the language files of the project's packs), the language in use, the
//! player's settings, and the commands `locale.list`, `locale.get`, `locale.check` and
//! `ui.setting`.
//!
//! Nothing here is in the world, the state hash or the journal: a language, a text size, a
//! palette and reduced motion are a person's own, as the controls' bindings are. A host hands
//! them over ([`Session::set_settings`], [`Session::set_system_language`]) and keeps them
//! where it keeps the bindings; `ui.setting` changes them while the world runs, as a pause
//! menu does. A key no language has is warned of once ([`Session::locale_missing`]) and shows
//! as the key itself: never a panic.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_project::locale::{self, Catalog, Fallback, Translate, is_language_tag};
use gamecraft_project::menu::SettingsView;
use gamecraft_project::{Settings, UI_SCALE_CHOICES, UI_SCALE_RANGE};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
    Registration {
        spec: get_spec,
        handler: Handler::Query(get),
    },
    Registration {
        spec: check_spec,
        handler: Handler::Query(check),
    },
    Registration {
        spec: setting_spec,
        handler: Handler::Play(setting),
    },
];

/// Most keys missing from the language in use that are remembered, each once.
pub const MAX_MISSING: usize = 256;

/// The locale of a session: the catalog, the language in use and the player's settings.
#[derive(Clone, Debug)]
pub(crate) struct Locale {
    catalog: Catalog,
    settings: Settings,
    /// The language of the system (the browser), as a host read it.
    system: Option<String>,
    /// The keys that fell back to `en` or to themselves in the language in use, each once.
    missing: std::cell::RefCell<BTreeSet<String>>,
}

impl Default for Locale {
    /// The engine's own strings, the default settings, no system language.
    fn default() -> Locale {
        Locale {
            catalog: Catalog::engine(),
            settings: Settings::default(),
            system: None,
            missing: std::cell::RefCell::new(BTreeSet::new()),
        }
    }
}

/// How a session resolves a key: in its language in use, through its catalog, remembering
/// what it lacked. What the HUD's evaluation and the screens' views are given.
pub struct Texts<'a> {
    session: &'a Session,
}

impl Translate for Texts<'_> {
    fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
        self.session.locale_text(key, args).0
    }
}

impl Session {
    /// Hands over the language files of the open project: each `pack` is the tables of one
    /// pack in load order (a language tag to its file), layered over the engine's own.
    pub fn set_locale_tables(&mut self, packs: &[BTreeMap<String, locale::Table>]) {
        self.locale.catalog = Catalog::of_packs(packs);
    }

    /// The catalog: the engine's strings under the packs'.
    pub fn locale_catalog(&self) -> &Catalog {
        &self.locale.catalog
    }

    /// Hands over the player's settings ([`gamecraft_project::Project::settings`] reads the
    /// file): the language, the text size, the palette and reduced motion.
    pub fn set_settings(&mut self, settings: Settings) {
        self.locale.settings = settings;
    }

    /// The player's settings.
    pub fn settings(&self) -> &Settings {
        &self.locale.settings
    }

    /// The player's settings, to change (a host applies what its command line says).
    pub fn locale_settings_mut(&mut self) -> &mut Settings {
        &mut self.locale.settings
    }

    /// What the host read of the system's language, as a tag (`nl-BE`) or as a locale names
    /// it (`nl_BE.UTF-8`); `None`: unknown or `C`.
    pub fn set_system_language(&mut self, tag: Option<&str>) {
        self.locale.system = tag.and_then(gamecraft_project::locale::tag_of_env);
    }

    /// The language in use: the chosen one, else the system's, else `en`.
    pub fn language(&self) -> String {
        self.locale
            .settings
            .lang
            .clone()
            .or_else(|| self.locale.system.clone())
            .unwrap_or_else(|| locale::REFERENCE.to_string())
    }

    /// How the language in use was chosen: `setting`, `system` or `default`.
    pub fn language_source(&self) -> &'static str {
        if self.locale.settings.lang.is_some() {
            "setting"
        } else if self.locale.system.is_some() {
            "system"
        } else {
            "default"
        }
    }

    /// The texts of the session, for the HUD's evaluation and the screens' views.
    pub fn texts(&self) -> Texts<'_> {
        Texts { session: self }
    }

    /// The session's catalog and language, owned: what a host hands a picture's frame (the
    /// renderer keeps it beyond the session's borrow).
    pub fn catalog_texts(&self) -> gamecraft_project::locale::CatalogTexts {
        gamecraft_project::locale::CatalogTexts {
            catalog: self.locale.catalog.clone(),
            lang: self.language(),
        }
    }

    /// The key's text in the language in use; a key the language lacks is remembered.
    pub(crate) fn locale_text(&self, key: &str, args: &[(&str, Value)]) -> (String, Fallback) {
        let lang = self.language();
        let found = self.locale.catalog.text(&lang, key, &|name| {
            args.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.clone())
        });
        if found.1.is_missing() {
            let mut missing = self.locale.missing.borrow_mut();
            if missing.len() < MAX_MISSING {
                missing.insert(key.to_string());
            }
        }
        found
    }

    /// The keys the project's files use: the HUD profiles' and the inventory layout's.
    pub fn locale_used_keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for entry in self.hud_all() {
            out.extend(entry.profile.keys());
        }
        if let Some(layout) = self.inventory_layout() {
            out.extend(layout.keys());
        }
        out.extend(self.menus.keys());
        out
    }

    /// How the language in use has `key` ([`Fallback`]); nothing is remembered.
    pub fn locale_found(&self, key: &str) -> Fallback {
        self.locale.catalog.text(&self.language(), key, &|_| None).1
    }

    /// The keys that fell back in the language in use, each once, in order.
    pub fn locale_missing(&self) -> Vec<String> {
        self.locale.missing.borrow().iter().cloned().collect()
    }

    /// The keys the engine's own screens show: the menus' and the palettes' names and the
    /// actions' (`menu.`, `palette.`, `action.`).
    fn menu_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .locale
            .catalog
            .table(locale::REFERENCE)
            .map(|t| {
                t.keys()
                    .filter(|k| {
                        k.starts_with("menu.")
                            || k.starts_with("palette.")
                            || k.starts_with(crate::menu::ACTION_KEY_PREFIX)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }

    /// The engine's own words for the menus, by key, in the language in use.
    pub fn menu_texts(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for key in self.menu_keys() {
            let (text, _) = self.locale_text(&key, &[]);
            out.insert(key, text);
        }
        out
    }

    /// The player's settings as a menu lists them.
    pub fn settings_view(&self) -> SettingsView {
        let settings = &self.locale.settings;
        SettingsView {
            lang: settings.lang.clone(),
            lang_in_use: self.language(),
            languages: self.locale.catalog.languages(),
            ui_scale: settings.ui_scale,
            ui_scale_choices: UI_SCALE_CHOICES.to_vec(),
            palette: settings.palette.name().to_string(),
            palettes: gamecraft_project::PALETTE_NAMES
                .iter()
                .map(|s| s.to_string())
                .collect(),
            reduce_motion: settings.reduce_motion,
        }
    }

    /// The engine's own screens' words in the language in use, by key, and the layout's
    /// refusals by reason: what a host draws the menus and the inventory screen with.
    pub fn ui_texts(&self) -> Value {
        let mut texts = Map::new();
        for key in self.menu_keys() {
            let (text, _) = self.locale_text(&key, &[]);
            texts.insert(key, json!(text));
        }
        let mut refusals = Map::new();
        if let Some(layout) = self.inventory_layout() {
            for (reason, words) in &layout.reasons {
                if let Some(key) = words.key() {
                    let (text, _) = self.locale_text(key, &[]);
                    refusals.insert(reason.clone(), json!(text));
                }
            }
        }
        json!({
            "lang": self.language(),
            "source": self.language_source(),
            "settings": self.locale.settings.to_json(),
            "texts": Value::Object(texts),
            "refusals": Value::Object(refusals),
        })
    }
}

fn list_spec() -> CommandSpec {
    spec(
        "locale.list",
        "List Languages",
        "Lists the languages the project's packs give (`lang/<bcp47>.json`, \
         docs/design/locale.md) and the engine's own, how complete each is against `en` (the \
         keys it lacks and the ones nothing uses), and the language in use and how it was \
         chosen: the player's setting, the system's, or the default. Not part of the world.",
        vec![],
        "{languages: [{lang, keys, of, missing, unused}], lang, source (setting, system or \
         default), system, reference: \"en\"}",
        json!({}),
    )
    .query()
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let report = session.locale_catalog().check(&session.locale_used_keys());
    let languages: Vec<Value> = report
        .languages
        .iter()
        .map(|lang| {
            let (keys, of) = report.counts.get(lang).copied().unwrap_or((0, 0));
            json!({
                "lang": lang,
                "keys": keys,
                "of": of,
                "missing": report.missing.iter().filter(|(l, _)| l == lang).count(),
                "unused": report.unused.iter().filter(|(l, _)| l == lang).count(),
            })
        })
        .collect();
    Ok(json!({
        "languages": languages,
        "lang": session.language(),
        "source": session.language_source(),
        "system": session.locale.system,
        "reference": report.reference,
    }))
}

fn get_spec() -> CommandSpec {
    spec(
        "locale.get",
        "Get Text",
        "Gives a key's text in a language (the one in use when `lang` is left out), with \
         its placeholders filled by `args`: the named ones, a plural by their number. A \
         language that lacks the key falls back to the language alone, then to `en`, then to \
         the key itself; `found` says which, and `missing` lists the keys that fell back \
         since the session began. Not part of the world.",
        vec![
            param(
                "key",
                T::String,
                "A key of the language files, like `hud.dead`.",
            )
            .required(),
            param(
                "lang",
                T::String,
                "A language tag (`nl-BE`); the one in use when left out.",
            ),
            param(
                "args",
                T::Object,
                "The placeholders' values by name: {\"count\": 3}.",
            ),
        ],
        "{lang, key, text, found (language, language_only, en or key), texts (the key in \
         every language), missing: [key]}",
        json!({"key": "hud.magazine.full", "lang": "nl-BE"}),
    )
    .query()
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let key = p
        .str("key")?
        .ok_or_else(|| bad("missing `key` (a key of the language files, like `hud.dead`)"))?;
    if !locale::is_key(key) {
        return Err(bad(format!(
            "`key` is {key:?}; it is a plain key: 1 to {} ASCII letters, digits, `.`, `_`, \
             `-` and `:`, like \"hud.dead\"",
            locale::MAX_KEY_CHARS
        )));
    }
    let lang = match p.str("lang")? {
        Some(tag) if is_language_tag(tag) => locale::canonical_tag(tag),
        Some(tag) => {
            return Err(bad(format!(
                "`lang` is {tag:?}; it is a language tag, like \"en\" or \"nl-BE\""
            )));
        }
        None => session.language(),
    };
    let args = args_of(&p)?;
    let catalog = session.locale_catalog();
    let (text, found) = catalog.text(&lang, key, &|name| {
        args.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
    });
    if found.is_missing() && lang == session.language() {
        let mut missing = session.locale.missing.borrow_mut();
        if missing.len() < MAX_MISSING {
            missing.insert(key.to_string());
        }
    }
    let lookup = |name: &str| {
        args.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
    };
    let mut texts = Map::new();
    for tag in catalog.languages() {
        let (text, found) = catalog.text(&tag, key, &lookup);
        texts.insert(tag, json!({"text": text, "found": found.name()}));
    }
    Ok(json!({
        "lang": lang,
        "key": key,
        "text": text,
        "found": found.name(),
        "texts": Value::Object(texts),
        "missing": session.locale_missing(),
    }))
}

/// The `args` of a command: a placeholder's name to its value.
fn args_of(p: &Params<'_>) -> Result<Vec<(String, Value)>, CommandError> {
    match p.value("args") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(map)) => {
            if map.len() > locale::MAX_ARGS {
                return Err(bad(format!(
                    "`args` names more than {} arguments",
                    locale::MAX_ARGS
                )));
            }
            for name in map.keys() {
                if !locale::is_placeholder_name(name) {
                    return Err(bad(format!(
                        "`args.{name}` is not a placeholder's name; it is 1 to {} ASCII \
                         letters, digits and `_`",
                        locale::MAX_NAME_CHARS
                    )));
                }
            }
            Ok(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        }
        Some(other) => Err(bad(format!(
            "`args` must be an object from a placeholder's name to its value, like \
             {{\"count\": 3}}, got {other}"
        ))),
    }
}

fn check_spec() -> CommandSpec {
    spec(
        "locale.check",
        "Check Languages",
        "Checks the language files of the project: the keys of `en` a language lacks, the \
         keys nothing uses (neither `en` nor a HUD profile or a layout), and placeholders \
         that differ from `en`'s for a key. `ok` is false when it finds something; \
         `sentences` says each finding as a line an agent can act on. A query: nothing is \
         changed.",
        vec![],
        "{ok, languages, reference, missing: [{lang, key}], unused: [{lang, key}], \
         placeholders: [{lang, key, expected, found}], counts: {lang: [keys, of]}, \
         sentences: [line]}",
        json!({}),
    )
    .query()
}

fn check(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let report = session.locale_catalog().check(&session.locale_used_keys());
    let mut out = report.to_json();
    if let Value::Object(map) = &mut out {
        map.insert("ok".into(), json!(report.is_clean()));
        map.insert("sentences".into(), json!(report.sentences()));
    }
    Ok(out)
}

fn setting_spec() -> CommandSpec {
    spec(
        "ui.setting",
        "Set Player Setting",
        "Sets the player's settings while the world runs, as a pause menu does: the \
         language of the interface (`lang`, a tag such as `nl-BE`, or null for the \
         system's), the text size (`ui_scale`, 0.75 to 2), the colour palette \
         (`palette`: default, deuteranopia, protanopia, tritanopia or high_contrast) and \
         reduced motion (`reduce_motion`). Only the settings given change. They are the \
         player's own, never in the world, the state hash or the journal: a host keeps them \
         where it keeps the controls' bindings. The answer is what `ui.state` reports of \
         them.",
        vec![
            param(
                "lang",
                T::Any,
                "A language tag (`nl-BE`), or null for the system's.",
            ),
            param(
                "ui_scale",
                T::Number,
                "The size of the HUD, the menus and their text: 0.75 to 2, 1 the pack's own.",
            ),
            param(
                "palette",
                T::String,
                "One of default, deuteranopia, protanopia, tritanopia, high_contrast.",
            ),
            param(
                "reduce_motion",
                T::Boolean,
                "No screen shake or camera kick for effect.",
            ),
        ],
        "{lang, ui_scale, palette, reduce_motion, changed: [name]}",
        json!({"lang": "nl-BE", "ui_scale": 1.25}),
    )
    .play()
}

fn setting(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let settings = &mut session.locale.settings;
    let mut changed: Vec<&str> = Vec::new();
    if p.has("lang") || p.is_null("lang") {
        let tag = match p.value("lang") {
            Some(Value::Null) | None => None,
            Some(Value::String(tag)) if is_language_tag(tag) => Some(locale::canonical_tag(tag)),
            Some(other) => {
                return Err(bad(format!(
                    "`lang` is {other}; it is a language tag, like \"en\" or \"nl-BE\", or \
                     null for the system's"
                )));
            }
        };
        settings.lang = tag;
        changed.push("lang");
    }
    if let Some(scale) = p.f64("ui_scale")? {
        if !(scale.is_finite() && (UI_SCALE_RANGE[0]..=UI_SCALE_RANGE[1]).contains(&scale)) {
            return Err(bad(format!(
                "`ui_scale` is {scale}; it must be from {} to {}; the menu lists {}",
                UI_SCALE_RANGE[0],
                UI_SCALE_RANGE[1],
                UI_SCALE_CHOICES
                    .iter()
                    .map(|s| format!("{s}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        settings.ui_scale = scale;
        changed.push("ui_scale");
    }
    if let Some(name) = p.str("palette")? {
        settings.set_palette(name).map_err(bad)?;
        changed.push("palette");
    }
    if let Some(on) = p.bool("reduce_motion")? {
        settings.reduce_motion = on;
        changed.push("reduce_motion");
    }
    if changed.is_empty() {
        return Err(bad(
            "nothing to set; give lang, ui_scale, palette or reduce_motion (all left out \
             changes nothing)",
        ));
    }
    let mut out = settings.to_json();
    if let Value::Object(map) = &mut out {
        map.insert("changed".into(), json!(changed));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use gamecraft_world::World;

    #[test]
    fn the_engine_speaks_every_language_it_ships_and_falls_back() {
        let mut session = Session::new(World::new("test", 1));
        assert_eq!(session.language(), "en");
        assert_eq!(session.language_source(), "default");
        session.set_system_language(Some("nl-be"));
        assert_eq!(session.language(), "nl-BE");
        assert_eq!(session.language_source(), "system");
        let texts = session.texts();
        assert_eq!(texts.text("hud.dead", &[]), "JE BENT DOOD");
        let (text, found) = session.locale_text("no.such_key", &[]);
        assert_eq!((text.as_str(), found), ("no.such_key", Fallback::Key));
        assert_eq!(session.locale_missing(), ["no.such_key"]);
        // Once, however often it is asked.
        let _ = session.locale_text("no.such_key", &[]);
        assert_eq!(session.locale_missing().len(), 1);
        session.set_settings(Settings {
            lang: Some("de".to_string()),
            ..Settings::default()
        });
        assert_eq!(session.language(), "de");
        assert_eq!(session.language_source(), "setting");
        // A language nothing has falls back to en, and is remembered as missing.
        let (text, found) = session.locale_text("hud.dead", &[]);
        assert_eq!((text.as_str(), found), ("YOU ARE DEAD", Fallback::English));
        assert!(session.locale_missing().contains(&"hud.dead".to_string()));
    }

    #[test]
    fn the_commands_answer() {
        let mut session = Session::new(World::new("test", 1));
        let run = |session: &mut Session, command: &str, params: Value| {
            session
                .run(command, &params)
                .unwrap_or_else(|e| panic!("{command}: {e}"))
        };
        let listed = run(&mut session, "locale.list", json!({}));
        assert_eq!(listed["lang"], "en");
        assert_eq!(listed["source"], "default");
        let languages = listed["languages"].as_array().unwrap();
        assert!(
            languages
                .iter()
                .any(|l| l["lang"] == "en" && l["missing"] == 0)
        );
        assert!(
            languages
                .iter()
                .any(|l| l["lang"] == "nl-BE" && l["missing"] == 0)
        );
        let got = run(
            &mut session,
            "locale.get",
            json!({"key": "hud.magazine.full"}),
        );
        assert_eq!(got["text"], "MAGAZINE FULL");
        assert_eq!(got["found"], "language");
        let got = run(
            &mut session,
            "locale.get",
            json!({"key": "hud.magazine.full", "lang": "nl-be"}),
        );
        assert_eq!(got["text"], "MAGAZIJN VOL");
        let got = run(
            &mut session,
            "locale.get",
            json!({"key": "inventory.more", "args": {"count": 3}}),
        );
        assert_eq!(got["text"], "+3 more");
        let got = run(
            &mut session,
            "locale.get",
            json!({"key": "inventory.more", "lang": "nl-BE", "args": {"count": 1}}),
        );
        assert_eq!(got["text"], "+1 meer");
        let got = run(
            &mut session,
            "locale.get",
            json!({"key": "no.such_key", "lang": "nl-BE"}),
        );
        assert_eq!(got["text"], "no.such_key");
        assert_eq!(got["found"], "key");
        for (params, expect) in [
            (
                json!({"lang": "dutch language"}),
                "`lang` is \"dutch language\"",
            ),
            (json!({"lang": 3}), "`lang` is 3"),
            (json!({"ui_scale": 3}), "`ui_scale` is 3"),
            (
                json!({"palette": "sepia"}),
                "`palette`: `sepia` is not a palette",
            ),
            (json!({}), "nothing to set"),
            (json!({"reduce_motion": 1}), "reduce_motion"),
        ] {
            let error = session.run("ui.setting", &params).unwrap_err().to_string();
            assert!(error.contains(expect), "{params}: {error}");
        }
        let set = run(
            &mut session,
            "ui.setting",
            json!({"lang": "nl-BE", "ui_scale": 1.5}),
        );
        assert_eq!(set["changed"], json!(["lang", "ui_scale"]));
        assert_eq!(set["ui_scale"], 1.5);
        let state = run(&mut session, "ui.state", json!({}));
        assert_eq!(state["lang"], "nl-BE");
        assert_eq!(state["settings"]["palette"], "default");
        assert_eq!(state["texts"]["menu.paused"], "Gepauzeerd");
        let check = run(&mut session, "locale.check", json!({}));
        assert_eq!(check["ok"], true, "{check}");
        assert_eq!(check["sentences"], json!([]));
    }
}

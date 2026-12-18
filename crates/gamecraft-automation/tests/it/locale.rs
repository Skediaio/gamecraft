//! Text by key, on the host's side (`docs/design/locale.md`): a pack's language files are
//! read with the project and layered over the engine's own; the fallback chain and its
//! report; `locale.list`, `locale.get` and `locale.check`; the settings changed in the pause
//! menu (`ui.act` is `ui.setting`) and kept in the user's file; a message by key; and what a
//! picture of the pause menu draws with.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{err, host_in, ok};
use gamecraft_automation::{Host, user_settings_file};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// A project `game/` with a HUD profile whose words are by key, two language files (`nl-BE`
/// complete, `fr` lacking a key and using one nothing else has) and a plain world.
fn project() -> (common::TempDir, Host) {
    let dir = common::TempDir::new("project-locale");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Sign", "position": [1, 0, 1]}),
    );
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    let manifest: &Path = &dir.join("game/pack.json");
    let mut pack: Value = serde_json::from_str(&fs::read_to_string(manifest).unwrap()).unwrap();
    pack["hud"] = json!({"profiles": ["hud/dutch.json"], "default": "dutch"});
    fs::write(manifest, serde_json::to_string_pretty(&pack).unwrap()).unwrap();
    fs::create_dir_all(dir.join("game/hud")).unwrap();
    fs::write(
        dir.join("game/hud/dutch.json"),
        json!({"gamecraft_hud": 1, "id": "dutch", "name": {"key": "pack.hud.dutch"}, "widgets": [
            {"kind": "text", "anchor": "top_left", "size": 0.03, "color": [1, 0, 0, 1],
             "role": "foe", "format": {"key": "hud.magazine.full"}},
            {"kind": "text", "anchor": "bottom_left", "size": 0.03, "format": "OWN WORDS"}
        ]})
        .to_string(),
    )
    .unwrap();
    fs::create_dir_all(dir.join("game/lang")).unwrap();
    fs::write(
        dir.join("game/lang/nl-BE.json"),
        json!({
            "gamecraft_lang": 1, "lang": "nl-BE",
            "messages": {
                "hud.magazine.full": "MAGAZIJN VOL (uit het pak)",
                "pack.hud.dutch": "Nederlands uit het pak"
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        dir.join("game/lang/fr.json"),
        json!({
            "gamecraft_lang": 1, "lang": "fr",
            "messages": {"pack.hud.dutch": "Néerlandais du pack"}
        })
        .to_string(),
    )
    .unwrap();
    (dir, h)
}

#[test]
fn a_packs_language_files_are_layered_over_the_engines_and_listed() {
    let (_dir, mut h) = project();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    let warnings: Vec<String> = opened["warnings"]
        .as_array()
        .map(|w| {
            w.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("locale: ") && w.contains("fr") && w.contains("hud")),
        "{warnings:?}"
    );
    let listed = ok(&mut h, "locale.list", json!({}));
    assert_eq!(listed["lang"], "en");
    assert_eq!(listed["source"], "default");
    let languages: Vec<&str> = listed["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["lang"].as_str().unwrap())
        .collect();
    assert_eq!(languages, ["en", "fr", "nl-BE"]);
    let of = |lang: &str| {
        listed["languages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["lang"] == lang)
            .unwrap()
            .clone()
    };
    assert_eq!(
        of("en")["missing"],
        0,
        "the engine's own keys are never unused"
    );
    assert_eq!(of("nl-BE")["missing"], 0);
    assert!(of("fr")["missing"].as_u64().unwrap() > 50, "{}", of("fr"));
    // A pack's key that en lacks is unused only when nothing uses it: the profile's name does.
    let check = ok(&mut h, "locale.check", json!({}));
    assert_eq!(check["ok"], false);
    assert!(
        check["unused"].as_array().unwrap().is_empty(),
        "{}",
        check["unused"]
    );
    let got = ok(
        &mut h,
        "locale.get",
        json!({"key": "hud.magazine.full", "lang": "nl-be"}),
    );
    assert_eq!(got["text"], "MAGAZIJN VOL (uit het pak)");
    assert_eq!(got["found"], "language");
    let got = ok(
        &mut h,
        "locale.get",
        json!({"key": "hud.dead", "lang": "fr"}),
    );
    assert_eq!(
        (got["text"].as_str(), got["found"].as_str()),
        (Some("YOU ARE DEAD"), Some("en"))
    );
    let got = ok(
        &mut h,
        "locale.get",
        json!({"key": "no.such.key", "lang": "nl-BE"}),
    );
    assert_eq!(
        (got["text"].as_str(), got["found"].as_str()),
        (Some("no.such.key"), Some("key"))
    );
    for (params, said) in [
        (json!({"key": "bad key"}), "it is a plain key"),
        (
            json!({"key": "hud.dead", "lang": "dutch language"}),
            "`lang` is \"dutch language\"",
        ),
        (
            json!({"key": "inventory.more", "args": {"bad name": 1}}),
            "`args.bad name`",
        ),
        (
            json!({"key": "inventory.more", "args": 3}),
            "`args` must be object",
        ),
    ] {
        let error = err(&mut h, "locale.get", params.clone());
        assert!(error.contains(said), "{params}: {error}");
    }
    // Plurals follow the language.
    let got = ok(
        &mut h,
        "locale.get",
        json!({"key": "inventory.more", "args": {"count": 1}}),
    );
    assert_eq!(got["text"], "+1 more");
}

#[test]
fn the_language_in_use_is_the_setting_then_the_system_then_en_and_the_hud_speaks_it() {
    let (_dir, mut h) = project();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let state = ok(&mut h, "ui.state", json!({}));
    assert_eq!(state["lang"], "en");
    assert_eq!(state["source"], "default");
    assert_eq!(state["texts"]["menu.paused"], "Paused");
    assert_eq!(state["settings"]["ui_scale"], 1.0);
    // The system's language, as a host read it.
    h.session_mut().set_system_language(Some("nl_BE.UTF-8"));
    let state = ok(&mut h, "ui.state", json!({}));
    assert_eq!(
        (state["lang"].as_str(), state["source"].as_str()),
        (Some("nl-BE"), Some("system"))
    );
    assert_eq!(state["texts"]["menu.paused"], "Gepauzeerd");
    // The HUD by key: the pack's words over the engine's, the key named, the profile's name too.
    let hud = ok(&mut h, "hud.state", json!({"profile": "dutch"}));
    assert_eq!(hud["lang"], "nl-BE");
    assert_eq!(hud["name"], "Nederlands uit het pak");
    let widgets = hud["widgets"].as_array().unwrap();
    assert_eq!(widgets[0]["text"], "MAGAZIJN VOL (uit het pak)");
    assert_eq!(widgets[0]["text_key"], "hud.magazine.full");
    assert_eq!(widgets[1]["text"], "OWN WORDS");
    assert!(widgets[1]["text_key"].is_null(), "a literal has no key");
    assert_eq!(hud["missing"], json!([]));
    let listed = ok(&mut h, "hud.list", json!({}));
    assert_eq!(listed["profiles"][0]["name"], "Nederlands uit het pak");
    // A language nothing has falls back to en, and says so.
    h.session_mut().set_settings(gamecraft_project::Settings {
        lang: Some("de".to_string()),
        ..gamecraft_project::Settings::default()
    });
    let state = ok(&mut h, "ui.state", json!({}));
    assert_eq!(
        (state["lang"].as_str(), state["source"].as_str()),
        (Some("de"), Some("setting"))
    );
    let hud = ok(&mut h, "hud.state", json!({"profile": "dutch"}));
    assert_eq!(hud["widgets"][0]["text"], "MAGAZINE FULL");
    assert_eq!(
        hud["missing"],
        json!(["hud.magazine.full", "pack.hud.dutch"]),
        "the profile's keys the language lacks"
    );
}

#[test]
fn the_pause_menu_changes_the_settings_as_ui_setting_does_and_the_host_keeps_them() {
    let (dir, mut h) = project();
    ok(&mut h, "project.open", json!({"path": "game"}));
    // The user's file, as a host reads it at its start: a language and a text size.
    let file = user_settings_file(dir.path());
    let kept = r#"{"gamecraft_settings": 1, "lang": "fr", "ui_scale": 1.25}"#;
    assert_eq!(h.take_settings_text(kept, "the test's file"), None);
    assert_eq!(h.session().settings().lang.as_deref(), Some("fr"));
    assert_eq!(
        h.take_settings_text("{\"gamecraft_settings\": 1, \"palette\": \"sepia\"}", "bad"),
        Some(
            "the settings file bad is not used, and the defaults are: palette must be one of \
             default, deuteranopia, protanopia, tritanopia, high_contrast"
                .to_string()
        )
    );
    assert_eq!(
        h.session().settings().lang.as_deref(),
        Some("fr"),
        "unchanged by a bad file"
    );
    let shown = ok(&mut h, "ui.open", json!({"screen": "pause"}));
    assert_eq!(shown["settings"]["lang"], "fr");
    assert_eq!(shown["settings"]["languages"], json!(["en", "fr", "nl-BE"]));
    assert_eq!(shown["settings"]["ui_scale"], 1.25);
    assert_eq!(
        shown["texts"]["menu.resume"], "Resume",
        "fr lacks the engine's menu words: en"
    );
    // A click on the language row is ui.setting; the answer says what was sent.
    let answer = ok(&mut h, "ui.act", json!({"op": "language", "lang": "nl-BE"}));
    assert_eq!(answer["sent"][0]["command"], "ui.setting");
    assert_eq!(answer["sent"][0]["ok"], true);
    assert_eq!(answer["sent"][0]["params"], json!({"lang": "nl-BE"}));
    assert_eq!(answer["settings"]["lang"], "nl-BE");
    assert_eq!(answer["texts"]["menu.resume"], "Verder spelen");
    ok(
        &mut h,
        "ui.act",
        json!({"op": "text_size", "ui_scale": 1.5}),
    );
    ok(
        &mut h,
        "ui.act",
        json!({"op": "palette", "palette": "high_contrast"}),
    );
    ok(&mut h, "ui.act", json!({"op": "reduce_motion", "on": true}));
    let state = ok(&mut h, "ui.state", json!({}));
    // Open, the menu's settings are the richer view: what it lists, and the choices.
    let settings = &state["settings"];
    assert_eq!(settings["lang"], "nl-BE");
    assert_eq!(settings["lang_in_use"], "nl-BE");
    assert_eq!(settings["ui_scale"], 1.5);
    assert_eq!(
        settings["ui_scale_choices"],
        json!([0.75, 1.0, 1.25, 1.5, 2.0])
    );
    assert_eq!(settings["palette"], "high_contrast");
    assert_eq!(
        settings["palettes"],
        json!([
            "default",
            "deuteranopia",
            "protanopia",
            "tritanopia",
            "high_contrast"
        ])
    );
    assert_eq!(settings["reduce_motion"], true);
    // A value that cannot be asked is an error naming the parameter, and nothing changed.
    let error = err(
        &mut h,
        "ui.act",
        json!({"op": "palette", "palette": "sepia"}),
    );
    assert!(error.contains("`palette` is \"sepia\""), "{error}");
    let state = ok(&mut h, "ui.state", json!({}));
    assert_eq!(state["settings"]["palette"], "high_contrast");
    assert_eq!(
        state["refusal"],
        Value::Null,
        "a bad value is not the menu's refusal"
    );
    // A profile the world does not allow is the menu's refusal, as before.
    let answer = ok(
        &mut h,
        "ui.act",
        json!({"op": "hud", "profile": "no_such_profile"}),
    );
    assert_eq!(answer["sent"][0]["ok"], false);
    assert!(answer["refusal"].is_string(), "{answer}");
    for (params, said) in [
        (
            json!({"op": "language", "lang": "dutch language"}),
            "`lang` is \"dutch language\"",
        ),
        (
            json!({"op": "text_size", "ui_scale": 3}),
            "`ui_scale` must be a number from 0.75 to 2",
        ),
        (json!({"op": "reduce_motion"}), "`on`"),
    ] {
        let error = err(&mut h, "ui.act", params.clone());
        assert!(error.contains(said), "{params}: {error}");
    }
    // The host keeps them where it keeps the bindings, and reads them back.
    h.write_user_settings(&file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("\"lang\": \"nl-BE\"") && text.contains("\"ui_scale\": 1.5"),
        "{text}"
    );
    let mut other = host_in(&dir);
    assert_eq!(other.read_user_settings(&file), None);
    assert_eq!(
        other.session().settings().palette,
        gamecraft_project::Palette::HighContrast
    );
    assert!(other.session().settings().reduce_motion);
    // The defaults remove the file.
    other
        .session_mut()
        .set_settings(gamecraft_project::Settings::default());
    other.write_user_settings(&file).unwrap();
    assert!(!file.exists());
    // `ui.setting` outside the menu too, as an agent sends it; nothing given is an error.
    let set = ok(&mut h, "ui.setting", json!({"lang": null}));
    assert_eq!(set["changed"], json!(["lang"]));
    assert_eq!(set["lang"], Value::Null);
    assert!(err(&mut h, "ui.setting", json!({})).contains("nothing to set"));
}

#[test]
fn a_message_by_key_speaks_the_language_in_use_when_it_is_listed() {
    let (_dir, mut h) = project();
    ok(&mut h, "project.open", json!({"path": "game"}));
    h.session_mut().set_system_language(Some("nl-BE"));
    ok(&mut h, "sim.start", json!({}));
    let shown = ok(
        &mut h,
        "message.show",
        json!({"text": {"key": "notice.message", "args": {"text": "een kist"}}, "seconds": 2}),
    );
    assert_eq!(shown["text"], "Bericht: een kist");
    assert_eq!(shown["key"], "notice.message");
    assert_eq!(shown["args"], json!({"text": "een kist"}));
    let listed = ok(&mut h, "sim.state", json!({}));
    let messages = listed["messages"].as_array().unwrap();
    assert_eq!(messages.last().unwrap()["text"], "Bericht: een kist");
    // The language changes while it shows: the words follow, the message stays.
    ok(&mut h, "ui.setting", json!({"lang": "en"}));
    let listed = ok(&mut h, "sim.state", json!({}));
    assert_eq!(
        listed["messages"].as_array().unwrap().last().unwrap()["text"],
        "Message: een kist"
    );
    for (params, said) in [
        (
            json!({"text": {"keys": "notice.message"}}),
            "`text`: `keys` is not a field of a text by key",
        ),
        (
            json!({"text": {"key": "notice.message", "args": {"text": {"bind": "x"}}}}),
            "`args.text` must be a value",
        ),
        (
            json!({"text": {"key": "notice.message", "args": {"bad name": "x"}}}),
            "`args.bad name` is not a placeholder's name",
        ),
        (json!({"text": 3}), "`text`: it must be text or"),
    ] {
        let error = err(&mut h, "message.show", params.clone());
        assert!(error.contains(said), "{params}: {error}");
    }
}

/// The rows of `locale.list` as `lang:keys/of`: what a project's languages count, to compare
/// them with what an exported world file finds.
fn counts(listed: &Value) -> Vec<String> {
    listed["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| format!("{}:{}/{}", l["lang"].as_str().unwrap(), l["keys"], l["of"]))
        .collect()
}

#[test]
fn an_export_with_its_assets_carries_the_project_s_languages_and_a_world_file_speaks_them() {
    let (dir, mut h) = project();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let listed = ok(&mut h, "locale.list", json!({}));
    // The project: the engine's languages and the pack's `fr`, with the pack's keys over the
    // engine's.
    let tags: Vec<&str> = listed["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["lang"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["en", "fr", "nl-BE"]);
    let of = |lang: &str| {
        listed["languages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["lang"] == lang)
            .unwrap()
            .clone()
    };
    // `fr` is the pack's alone: its one key is not one of the engine's that `locale.list`
    // counts (the pack gives no `en`, so `of` is the engine's set), so none is found; `nl-BE`
    // is the engine's with the pack's over it.
    assert_eq!(
        (of("fr")["keys"].as_u64(), of("fr")["of"].as_u64()),
        (Some(0), of("en")["of"].as_u64()),
        "{}",
        of("fr")
    );
    let project_rows = counts(&listed);

    // With its assets, the export writes the project's languages, layered, beside the file.
    fs::create_dir_all(dir.path().join("handover")).unwrap();
    let out = dir.path().join("handover/game.gamecraft");
    let exported = ok(
        &mut h,
        "project.export",
        json!({"path": out.display().to_string(), "with_assets": true}),
    );
    assert_eq!(
        exported["languages"]["files"],
        json!(["lang/fr.json", "lang/nl-BE.json"]),
        "{exported}"
    );
    assert_eq!(
        exported["languages"]["written"],
        json!(["lang/fr.json", "lang/nl-BE.json"])
    );
    assert_eq!(
        exported["languages"]["dir"],
        dir.path().join("handover/lang").display().to_string()
    );
    // Each is a language file of its tag with the pack's messages, as the engine reads one.
    let text = fs::read_to_string(dir.path().join("handover/lang/nl-BE.json")).unwrap();
    let file = gamecraft_project::locale::LangFile::parse(&text, "lang/nl-BE.json").unwrap();
    assert_eq!(file.lang, "nl-BE");
    assert_eq!(
        file.messages["hud.magazine.full"],
        "MAGAZIJN VOL (uit het pak)"
    );
    assert_eq!(file.messages["pack.hud.dutch"], "Nederlands uit het pak");
    assert_eq!(
        file.messages.len(),
        2,
        "the engine's own strings stay in the engine"
    );
    // Again: the same bytes are left alone, nothing written.
    let again = ok(
        &mut h,
        "project.export",
        json!({"path": out.display().to_string(), "with_assets": true, "overwrite": true}),
    );
    assert_eq!(again["languages"]["written"], json!([]), "{again}");
    // Without the flag the languages stay in the pack, as the models' files do.
    let plain = ok(
        &mut h,
        "project.export",
        json!({"path": dir.path().join("handover/plain.gamecraft").display().to_string()}),
    );
    assert!(plain["languages"].is_null(), "{plain}");

    // The exported file finds them beside it: a host that opens only the file lists what the
    // project lists, and speaks the pack's words.
    let mut other = host_in(&dir);
    let opened = ok(
        &mut other,
        "file.open",
        json!({"path": out.display().to_string()}),
    );
    // The project has a HUD profile, so the export wrote a manifest that names it beside the
    // file (`docs/design/hud.md`, *A bundle*): the file finds that pack above it, in its own
    // folder (a project without sounds or profiles is found `beside`, by its `assets/`).
    assert_eq!(opened["pack"]["found"], "above", "{opened}");
    assert_eq!(opened["pack"]["id"], "export", "{opened}");
    assert_eq!(opened["pack"]["languages"], json!(["fr", "nl-BE"]));
    let again = ok(&mut other, "locale.list", json!({}));
    assert_eq!(counts(&again), project_rows, "{again}");
    let got = ok(
        &mut other,
        "locale.get",
        json!({"key": "hud.magazine.full", "lang": "nl-BE"}),
    );
    assert_eq!(
        (got["text"].as_str(), got["found"].as_str()),
        (Some("MAGAZIJN VOL (uit het pak)"), Some("language")),
        "{got}"
    );
    let got = ok(
        &mut other,
        "locale.get",
        json!({"key": "pack.hud.dutch", "lang": "fr"}),
    );
    assert_eq!(got["text"], "Néerlandais du pack", "{got}");
    // A message by key speaks them too, in the language in use.
    other.session_mut().set_system_language(Some("fr"));
    ok(&mut other, "sim.start", json!({}));
    let shown = ok(
        &mut other,
        "message.show",
        json!({"text": {"key": "pack.hud.dutch"}, "seconds": 2}),
    );
    assert_eq!(shown["text"], "Néerlandais du pack", "{shown}");
    // Without the pack (`pack: null`): the engine's own languages only.
    let mut bare = host_in(&dir);
    ok(
        &mut bare,
        "file.open",
        json!({"path": out.display().to_string(), "pack": null}),
    );
    let listed = ok(&mut bare, "locale.list", json!({}));
    let tags: Vec<&str> = listed["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["lang"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["en", "nl-BE"], "the engine's own");

    // A pack above the file (a world file inside a pack, or an export's manifest beside the
    // file): its `lang/` is read the same way, found `above`.
    let above = dir.path().join("with-pack");
    fs::create_dir_all(above.join("lang")).unwrap();
    fs::write(
        above.join("pack.json"),
        r#"{"gamecraft_pack": 1, "id": "beside", "name": "Beside", "version": "0.1.0", "depends": [], "worlds": []}"#,
    )
    .unwrap();
    fs::write(
        above.join("lang/it.json"),
        r#"{"gamecraft_lang": 1, "lang": "it", "messages": {"pack.word": "Parola del pacco"}}"#,
    )
    .unwrap();
    let world = above.join("w.gamecraft");
    fs::copy(&out, &world).unwrap();
    let mut third = host_in(&dir);
    let opened = ok(
        &mut third,
        "file.open",
        json!({"path": world.display().to_string()}),
    );
    assert_eq!(opened["pack"]["found"], "above", "{opened}");
    assert_eq!(opened["pack"]["languages"], json!(["it"]));
    let got = ok(
        &mut third,
        "locale.get",
        json!({"key": "pack.word", "lang": "it"}),
    );
    assert_eq!(got["text"], "Parola del pacco", "{got}");
    // A broken language file of the pack the file finds is an error naming the file, and the
    // session stays as it was.
    let kept = ok(
        &mut third,
        "locale.get",
        json!({"key": "pack.word", "lang": "it"}),
    );
    fs::write(
        above.join("lang/it.json"),
        r#"{"gamecraft_lang": 1, "lang": "it", "messages": {"bad key": "x"}}"#,
    )
    .unwrap();
    let error = err(
        &mut third,
        "file.open",
        json!({"path": world.display().to_string()}),
    );
    assert!(error.contains("with-pack/lang/it.json"), "{error}");
    let still = ok(
        &mut third,
        "locale.get",
        json!({"key": "pack.word", "lang": "it"}),
    );
    assert_eq!(still, kept, "the session stays as it was");
}

/// The ids of `list` (`profiles` of `hud.list`, `menus` of `menu.list`), in its order.
fn ids(listed: &Value, list: &str) -> Vec<String> {
    listed[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn an_export_with_its_assets_carries_the_project_s_hud_and_menus_and_a_world_file_draws_them() {
    let (dir, mut h) = project();
    // A menu of the pack beside its HUD profile.
    fs::create_dir_all(dir.join("game/menus")).unwrap();
    let menu = json!({"gamecraft_menu": 1, "id": "won", "screens": [{"id": "won",
    "title": {"key": "pack.hud.dutch"}, "columns": [{"items": [
        {"kind": "button", "id": "quit", "text": {"key": "menu.quit"}, "act": {"op": "quit"}}
    ]}]}]})
    .to_string();
    fs::write(dir.join("game/menus/won.json"), &menu).unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let project_hud = ok(&mut h, "hud.list", json!({}));
    let project_menus = ok(&mut h, "menu.list", json!({}));
    assert_eq!(ids(&project_hud, "profiles"), ["dutch", "builtin"]);
    assert_eq!(project_hud["default"], "dutch");
    assert!(ids(&project_menus, "menus").contains(&"won".to_string()));

    // With its assets, the export writes the profiles and the menus beside the file, and a
    // manifest that names the profiles and the one a window starts with.
    fs::create_dir_all(dir.path().join("handover")).unwrap();
    let out = dir.path().join("handover/game.gamecraft");
    let exported = ok(
        &mut h,
        "project.export",
        json!({"path": out.display().to_string(), "with_assets": true}),
    );
    assert_eq!(
        exported["interface"],
        json!({
            "manifest": "pack.json",
            "profiles": ["hud/dutch.json"],
            "default": "dutch",
            "menus": ["menus/won.json"],
            "written": ["hud/dutch.json", "menus/won.json"],
        }),
        "{exported}"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("handover/hud/dutch.json")).unwrap(),
        fs::read_to_string(dir.join("game/hud/dutch.json")).unwrap(),
        "the profile's file as its pack has it"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("handover/menus/won.json")).unwrap(),
        menu
    );
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join("handover/pack.json")).unwrap())
            .unwrap();
    assert_eq!(
        manifest["hud"],
        json!({"profiles": ["hud/dutch.json"], "default": "dutch"}),
        "{manifest}"
    );
    // Without the flag they stay in the pack, as the languages do.
    let plain = ok(
        &mut h,
        "project.export",
        json!({"path": dir.path().join("handover2.gamecraft").display().to_string()}),
    );
    assert!(plain["interface"].is_null(), "{plain}");

    // A host that opens only the exported file draws the game's HUD and opens its menus.
    let mut other = host_in(&dir);
    let opened = ok(
        &mut other,
        "file.open",
        json!({"path": out.display().to_string()}),
    );
    assert_eq!(
        opened["pack"]["hud"],
        json!({"profiles": ["dutch"], "default": "dutch"}),
        "{opened}"
    );
    assert_eq!(opened["pack"]["menus"], json!(["won"]), "{opened}");
    let hud = ok(&mut other, "hud.list", json!({}));
    assert_eq!(
        ids(&hud, "profiles"),
        ids(&project_hud, "profiles"),
        "{hud}"
    );
    assert_eq!(hud["default"], project_hud["default"]);
    assert_eq!(hud["current"], project_hud["current"], "{hud}");
    let menus = ok(&mut other, "menu.list", json!({}));
    assert_eq!(
        ids(&menus, "menus"),
        ids(&project_menus, "menus"),
        "{menus}"
    );
    let shown = ok(&mut other, "ui.open", json!({"menu": "won"}));
    assert_eq!(shown["menu"], "won", "{shown}");
    // The profile's words by key speak the pack's language, as the project's do.
    let state = ok(&mut other, "hud.state", json!({"profile": "dutch"}));
    assert_eq!(
        state,
        ok(&mut h, "hud.state", json!({"profile": "dutch"})),
        "the HUD of the exported file is the project's"
    );

    // Without the pack (`pack: null`), and for a new world: the engine's own only.
    let mut bare = host_in(&dir);
    ok(
        &mut bare,
        "file.open",
        json!({"path": out.display().to_string(), "pack": null}),
    );
    assert_eq!(
        ids(&ok(&mut bare, "hud.list", json!({})), "profiles"),
        ["builtin"]
    );
    let error = err(&mut bare, "ui.open", json!({"menu": "won"}));
    assert!(error.contains("won"), "{error}");
    ok(&mut other, "file.new", json!({"name": "New", "seed": 1}));
    assert_eq!(
        ids(&ok(&mut other, "hud.list", json!({})), "profiles"),
        ["builtin"]
    );
    let error = err(&mut other, "ui.open", json!({"menu": "won"}));
    assert!(error.contains("won"), "{error}");

    // A broken profile the manifest beside the file names is an error naming the file.
    fs::write(dir.path().join("handover/hud/dutch.json"), "{").unwrap();
    let error = err(
        &mut bare,
        "file.open",
        json!({"path": out.display().to_string()}),
    );
    assert!(error.contains("hud/dutch.json"), "{error}");
}

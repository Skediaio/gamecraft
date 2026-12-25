//! The menus of the open project, asked for (`docs/design/ui.md`): `menu.list` names them,
//! `menu.get` gives one as its file writes it, and `menu.check` says what is wrong with one
//! of the project or with a menu as JSON (a file before it is written).

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, Scope, param, spec};
use gamecraft_project::locale::REFERENCE;
use gamecraft_project::menu::{Catalog, Menu};
use serde_json::{Value, json};
use std::sync::Arc;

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
];

fn list_spec() -> CommandSpec {
    spec(
        "menu.list",
        "List Menus",
        "Names the menus a screen can open (ui.open) and ui.state answers for: the engine's own \
         (`pause`, `settings`, `start`) with every pack's over them by id, in load order. Each \
         with its screens' ids and its first screen's title in the language in use, whether \
         the game waits while it is open (`pause`) and the condition that shows it by itself \
         (`opens`).",
        vec![param(
            "pack",
            T::String,
            "Only the menus of the pack with this id, or `engine` for the engine's own. Left \
             out: all of them.",
        )],
        "{menus: [{id, screens: [id], title, pack, pause, opens}], problems: [sentence]}; pack \
         is null for the engine's own, opens null for a menu nothing opens by itself; problems \
         name the file and the field of the packs' menu files that could not be read (the menu \
         before it is shown instead) and of the buttons that open or send what there is not",
        json!({}),
    )
    .query()
}

fn list(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let pack = p.str("pack")?;
    let mut menus = Vec::new();
    for entry in session.menus().menus.iter() {
        let owner = entry.pack.as_deref().unwrap_or("engine");
        if pack.is_some_and(|pack| pack != owner) {
            continue;
        }
        let Some(screen) = entry.menu.screen(None) else {
            continue;
        };
        let title = screen
            .title
            .resolve(&Value::Null, &|_| Value::Null, &session.texts());
        menus.push(json!({
            "id": entry.menu.id,
            "screens": entry.menu.screen_ids(),
            "title": title,
            "pack": entry.pack,
            "pause": entry.menu.pause,
            "opens": entry.menu.opens_json(),
        }));
    }
    Ok(json!({ "menus": menus, "problems": session.menus().problems }))
}

fn get_spec() -> CommandSpec {
    spec(
        "menu.get",
        "Get Menu",
        "Gives a menu as its file writes it: its screens with their title (by key), their \
         columns (a width, their items) and their foot, and whether the game waits while it \
         is open (`pause`) and what shows it by itself (`opens`). What a pack's \
         `menus/<id>.json` holds, with the pack it came from; a pack's menu of the engine's id \
         is the one given.",
        vec![param("id", T::String, "The menu's id, as menu.list gives them.").required()],
        "{id, pack, pause?, opens?, screens: [{id, title, columns: [{width?, items: [{kind, \
         id, text, act, setting, max_rows, min_rows, bus, heading, space}]}], foot: {refusal, \
         items}}]}; the last fields as the kinds have them, pause and opens as the file has \
         them",
        json!({"id": "pause"}),
    )
    .query()
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.str("id")?.unwrap_or_default();
    let Some(entry) = session.menus().get(id) else {
        return Err(missing_menu(id, session));
    };
    let mut out = match entry.menu.to_json() {
        Value::Object(map) => map,
        _ => return Ok(Value::Null),
    };
    out.insert("pack".into(), json!(entry.pack));
    Ok(Value::Object(out))
}

fn check_spec() -> CommandSpec {
    spec(
        "menu.check",
        "Check Menu",
        "Says what is wrong with a menu, as sentences naming the field: a button's `open` that \
         names no menu or screen, a `command` the engine does not have (a host's are not known \
         here), a key of its words that no language of the project has, an image it draws that \
         no pack of the project has, and what is wrong with its style (a field a style lacks, a colour that is none, a style the menus folder \
         lacks: the engine's look stands in). `id` checks a menu \
         of the project; `menu` checks a menu as JSON, as its file writes it, before it is \
         written (its `open` links are checked against the project's menus, with itself in \
         place of the menu of its id).",
        vec![
            param(
                "id",
                T::String,
                "The menu of the project to check, by its id as menu.list gives them.",
            ),
            param(
                "menu",
                T::Object,
                "The menu to check, as JSON: what `menus/<id>.json` holds.",
            ),
        ],
        "{ok, id, problems: [sentence]}; `problems` is empty when all is well",
        json!({"id": "pause"}),
    )
    .query()
}

fn check(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.str("id")?;
    let inline = p.value("menu").cloned();
    // The menu, its file as an error names it, and the catalog its links are checked against.
    let (menu, file, catalog, mut problems) = match (id, inline) {
        (Some(_), Some(_)) => {
            return Err(bad("`id` and `menu` are alternatives: give one of them"));
        }
        (Some(id), None) => {
            // A pack's file of this menu that could not be read: what is wrong with it is the
            // answer, whether another menu is shown instead or none.
            if let Some(why) = session.menus().unread(id) {
                return Ok(json!({"ok": false, "id": id, "problems": [why]}));
            }
            let Some(entry) = session.menus().get(id) else {
                return Err(missing_menu(id, session));
            };
            (
                entry.menu.clone(),
                entry.file(),
                session.menus().clone(),
                Vec::new(),
            )
        }
        (None, Some(value)) => {
            let text = value.to_string();
            let menu = match Menu::parse(&text, "`menu`") {
                Ok(menu) => menu,
                Err(e) => {
                    return Ok(
                        json!({"ok": false, "id": Value::Null, "problems": [e.to_string()]}),
                    );
                }
            };
            let menu: Arc<Menu> = Arc::new(menu);
            let mut catalog = session.menus().clone();
            catalog.add_pack("", &[Arc::clone(&menu)]);
            (menu, "`menu`".to_string(), catalog, Vec::new())
        }
        (None, None) => {
            return Err(bad(
                "missing `id`: a menu of the project, or `menu`: a menu as JSON",
            ));
        }
    };
    problems.extend(menu.link_problems(&catalog, &file));
    let alone = Catalog::alone(&menu);
    let commands = session.specs();
    let changing = commands
        .iter()
        .filter(|spec| spec.scope == Scope::World)
        .map(|spec| spec.name.as_str())
        .collect();
    let commands = commands.iter().map(|spec| spec.name.as_str()).collect();
    problems.extend(alone.restart_problems(&changing, &commands));
    for problem in alone.command_problems(&commands) {
        problems.push(format!(
            "{problem}; only the engine's commands are known here (a host checks its own when \
             the project is opened)"
        ));
    }
    // Its styles: a field a style does not have, a colour that is none, a style it names
    // that the menus folder lacks. Never a refusal: the engine's look stands in.
    for screen in &menu.screens {
        for problem in catalog.style_of(&menu.id, Some(&screen.id)).problems {
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    }
    problems.extend(catalog.missing_images(&menu.id));
    if let Some(table) = session.locale_catalog().table(REFERENCE) {
        for key in menu.keys() {
            if !table.contains_key(&key) {
                problems.push(format!(
                    "the key `{key}` is in no language of the project (its words are checked \
                     against `{}`)",
                    REFERENCE
                ));
            }
        }
    }
    Ok(json!({ "ok": problems.is_empty(), "id": menu.id, "problems": problems }))
}

/// The error of a menu the project lacks.
fn missing_menu(id: &str, session: &Session) -> CommandError {
    bad(format!(
        "`id` is {:?}; {}",
        crate::spec::excerpt(id),
        session.menus().missing(id)
    ))
}

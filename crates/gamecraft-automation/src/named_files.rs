//! The assets a world comes to name only while it is played (`docs/design/projects.md`, *An
//! export*): what its prefabs are made of before one is placed, what the commands of its
//! triggers and of its menus name, and the paths its scripts write out. An export copies them,
//! since a player's machine has nothing but the export. A name a script puts together from
//! pieces cannot be known here: that is said, naming the script, unless the packs list what
//! it may be (`named_in_play` in `pack.json`).

use crate::assets::Catalog;
use gamecraft_project::Project;
use gamecraft_world::World;
use gamecraft_world::named::{Named, visit_named, visit_prefabs};
use serde_json::Value;
use std::collections::BTreeSet;

/// The endings of the files a component, a command or a script names.
const ENDINGS: [&str; 7] = [".glb", ".gltf", ".png", ".jpg", ".jpeg", ".wav", ".ogg"];
/// Most code inside the texts of a script followed (`${...}` in one, a text in that, ...).
const MAX_NESTING: usize = 8;

/// What is named in play.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct NamedInPlay {
    /// The assets of the packs, by path inside `assets/`.
    pub assets: BTreeSet<String>,
    /// What is named and is in no pack, and what cannot be known: a sentence each.
    pub warnings: Vec<String>,
}

/// What `world`, a world of `project`, names in play of the packs' assets `catalog`.
pub(crate) fn named_in_play(world: &World, project: &Project, catalog: &Catalog) -> NamedInPlay {
    let mut out = NamedInPlay::default();
    for pack in project.packs() {
        for listed in &pack.manifest.named_in_play {
            let inside = inside(listed);
            let found = catalog.keys().filter(|path| match inside.ends_with('/') {
                true => path.starts_with(inside),
                false => path.as_str() == inside,
            });
            let found: Vec<String> = found.cloned().collect();
            if found.is_empty() {
                let id = &pack.manifest.id;
                out.warnings.push(format!(
                    "the pack `{id}` lists `{listed}` in `named_in_play`, and no pack has it"
                ));
            }
            out.assets.extend(found);
        }
    }
    // What the packs list is what an author knows of the names a script makes up.
    let listed = out.assets.clone();
    let add = |by: &dyn Fn() -> String, path: &str, out: &mut NamedInPlay| {
        let path = inside(path);
        if catalog.contains_key(path) {
            out.assets.insert(path.to_string());
        } else {
            let sentence = format!("{} names `{path}`, which no pack has", by());
            if !out.warnings.contains(&sentence) {
                out.warnings.push(sentence);
            }
        }
    };
    visit_prefabs(world, &mut |file| {
        add(&|| "a prefab".to_string(), file.inside(), &mut out);
    });
    for entity in world.entities() {
        // Everything else an entity names is asked of the entities themselves.
        visit_named(world, &entity.components, &mut |file| {
            if file.kind == Named::Icon {
                add(&|| "an item".to_string(), file.inside(), &mut out);
            }
        });
    }
    for trigger in world.triggers.iter() {
        for step in &trigger.actions {
            let by = || format!("the trigger `{}` ({})", trigger.id, step.command);
            texts(&step.params, &mut |text| {
                if is_file(text) || catalog.contains_key(inside(text)) {
                    add(&by, text, &mut out);
                }
            });
        }
    }
    for text in project.interface_files().menus.values() {
        let menu = serde_json::from_str(text).unwrap_or(Value::Null);
        // The images a menu shows are the interface's: only what is an asset counts here.
        texts(&menu, &mut |text| {
            if catalog.contains_key(inside(text)) {
                out.assets.insert(inside(text).to_string());
            }
        });
    }
    for script in world.scripts.iter() {
        let by = || format!("the script `{}`", script.id);
        let mut pieces = Vec::new();
        for literal in literals(&script.source) {
            let text = inside(&literal.text);
            if literal.whole && catalog.contains_key(text) {
                out.assets.insert(text.to_string());
            } else if literal.whole && is_file(text) && text.contains('/') {
                add(&by, text, &mut out);
            } else if is_piece(text, catalog) && !listed.iter().any(|path| fits(path, text)) {
                pieces.push(format!("`{text}`"));
            }
        }
        if !pieces.is_empty() {
            pieces.dedup();
            out.warnings.push(format!(
                "{} makes up the name of a file ({}): what it names cannot be known before it \
                 runs, so an export may lack it; list the files, or their folder, in \
                 `named_in_play` of the pack's pack.json",
                by(),
                pieces.join(", ")
            ));
        }
    }
    out
}

/// `path` inside `assets/`, whether it is written with that folder or without.
fn inside(path: &str) -> &str {
    path.strip_prefix("assets/").unwrap_or(path)
}

fn is_file(text: &str) -> bool {
    ENDINGS.iter().any(|ending| text.ends_with(ending))
}

/// Whether `text` begins or ends the name of a file: a folder some asset lies in, with what
/// may follow, or the ending of a file.
fn is_piece(text: &str, catalog: &Catalog) -> bool {
    is_file(text) || (text.contains('/') && catalog.keys().any(|path| path.starts_with(text)))
}

/// Whether `path` may be the name that `piece` begins or ends.
fn fits(path: &str, piece: &str) -> bool {
    path.starts_with(piece) || path.ends_with(piece)
}

/// Every text in `value`, the keys of its objects left out.
fn texts(value: &Value, visit: &mut impl FnMut(&str)) {
    let mut open = vec![value];
    while let Some(value) = open.pop() {
        match value {
            Value::String(text) => visit(text),
            Value::Array(items) => open.extend(items),
            Value::Object(map) => open.extend(map.values()),
            _ => {}
        }
    }
}

/// A text written in a script.
#[derive(Debug, PartialEq, Eq)]
struct Literal {
    text: String,
    /// Whether it is the whole text: `false` for a piece of one with code in it.
    whole: bool,
}

/// The texts written in `source`, a Rhai script: `"..."` and `` `...` ``, the pieces of the
/// latter around its `${...}` and the texts in that code; what is in a comment is not there.
fn literals(source: &str) -> Vec<Literal> {
    let mut out = Vec::new();
    code(&mut source.chars().peekable(), 0, &mut out);
    out
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// Reads code up to its end, or to the `}` that closes it when it is inside a text.
fn code(chars: &mut Chars<'_>, nesting: usize, out: &mut Vec<Literal>) {
    let mut braces = 0_usize;
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted(chars, out),
            '`' => template(chars, nesting, out),
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => comment(chars),
            '{' => braces += 1,
            '}' if braces == 0 && nesting > 0 => return,
            '}' => braces = braces.saturating_sub(1),
            _ => {}
        }
    }
}

/// The rest of a `/* */` comment, those inside it with it.
fn comment(chars: &mut Chars<'_>) {
    let mut depth = 0_usize;
    let mut before = '/';
    while let Some(c) = chars.next() {
        match (before, c) {
            ('/', '*') => {
                depth += 1;
                before = ' ';
            }
            ('*', '/') => {
                depth = depth.saturating_sub(1);
                before = ' ';
                if depth == 0 {
                    return;
                }
            }
            _ => before = c,
        }
    }
}

/// The rest of a `"..."`.
fn quoted(chars: &mut Chars<'_>, out: &mut Vec<Literal>) {
    let mut text = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            // An escape in a path is a quote or a backslash: the character it stands before.
            '\\' => text.extend(chars.next()),
            c => text.push(c),
        }
    }
    out.push(Literal { text, whole: true });
}

/// The rest of a `` `...` ``.
fn template(chars: &mut Chars<'_>, nesting: usize, out: &mut Vec<Literal>) {
    let mut text = String::new();
    let mut whole = true;
    while let Some(c) = chars.next() {
        match c {
            '`' => break,
            '$' if chars.peek() == Some(&'{') && nesting < MAX_NESTING => {
                chars.next();
                whole = false;
                let text = std::mem::take(&mut text);
                out.push(Literal { text, whole });
                code(chars, nesting + 1, out);
            }
            c => text.push(c),
        }
    }
    out.push(Literal { text, whole });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts_of_a_script_are_found_and_those_in_comments_are_not() {
        let source = "// \"no.glb\"\n/* `no` /* \"no\" */ \"no\" */ let a = \"m/a.glb\"; \
                      let b = `m/${if a == \"x\" { \"y\" } else { 1 }}.glb`; `whole`; \"q\\\"q\"";
        let found: Vec<(String, bool)> = literals(source)
            .into_iter()
            .map(|l| (l.text, l.whole))
            .collect();
        let expected = [
            ("m/a.glb", true),
            ("m/", false),
            ("x", true),
            ("y", true),
            (".glb", false),
            ("whole", true),
            ("q\"q", true),
        ];
        assert_eq!(found, expected.map(|(t, w)| (t.to_string(), w)));
    }

    #[test]
    fn a_script_that_does_not_end_its_texts_is_read_to_its_end() {
        for source in ["\"a", "`a${", "`a${`b${", "/* a", "\"a\\", "}}}", "`${}"] {
            literals(source);
        }
        literals(&"`${".repeat(10_000));
    }
}

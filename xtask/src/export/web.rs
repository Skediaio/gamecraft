//! The web export: a static folder that opens the game in a browser on WebGPU
//! (`docs/releasing.md`, *Exporting a game*). The window's page is built here as Trunk builds
//! it (`apps/gamecraft/README.md`): the window crate for `wasm32-unknown-unknown`, bound with
//! the wasm-bindgen CLI the workspace pins; the page is the window's own `index.html` with
//! Trunk's one link replaced by the module of this build and, under the game's title, the
//! `<meta>` that names the bundle's marker ([`GAME_META`]). The two files are named after the
//! hash of the wasm, so a new export is a new file for a browser's cache.
//!
//! [`page`] and [`named`] are pure; [`build`] runs cargo, wasm-bindgen and, when it is on
//! `PATH`, wasm-opt.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The window's page, Trunk's input (`apps/gamecraft/index.html`).
const PAGE: &str = include_str!("../../../apps/gamecraft/index.html");
/// The one line of the page Trunk replaces by the module it builds.
const TRUNK_LINK: &str = r#"<link data-trunk rel="rust" data-bin="gamecraft" data-wasm-opt="z" />"#;
/// The title of the window's own page, replaced by the game's name and the line under it that
/// says the page starts a bundled game.
const TITLE: &str = "<title>GameCraft</title>";
/// The `<meta>` of a page that starts a bundled game, the window's own page without it: its
/// content names the marker beside the page, and the window asks for it only when the page
/// names it (`gamecraft::bundled::page_marker`, `apps/gamecraft/src/bundled.rs`). The window's
/// own page asks for nothing, so a plain build has no request to answer with a 404.
pub const GAME_META: &str = "gamecraft-game";

/// The page of a game named `name` that starts the window from `js`, which loads `wasm`
/// (the names [`named`] gives): the window's page with Trunk's link replaced and, under the
/// game's title, the `<meta>` ([`GAME_META`]) that names the bundle's marker beside the page.
/// The error names what changed in the page.
pub fn page(name: &str, js: &str, wasm: &str) -> Result<String, String> {
    page_of(PAGE, name, js, wasm)
}

/// [`page`] over a page of one's own (the tests change the window's to see the refusal).
fn page_of(source: &str, name: &str, js: &str, wasm: &str) -> Result<String, String> {
    let mut page = source.to_string();
    let script = format!(
        "<link rel=\"modulepreload\" href=\"{js}\">\n  <script type=\"module\">import init from \
         './{js}'; init('./{wasm}').catch(e => console.error('GameCraft did not start:', \
         e));</script>"
    );
    for (what, from, to) in [
        ("Trunk's link", TRUNK_LINK, script.as_str()),
        (
            "the title",
            TITLE,
            &format!(
                "<title>{}</title>\n  <meta name=\"{GAME_META}\" content=\"{}\">",
                escaped(name),
                super::bundle::MARKER
            ),
        ),
    ] {
        match page.matches(from).count() {
            1 => page = page.replacen(from, to, 1),
            count => {
                return Err(format!(
                    "apps/gamecraft/index.html changed: a web export replaces {what} `{from}`, \
                     which is there {count} times, once expected; update xtask/src/export/web.rs"
                ));
            }
        }
    }
    Ok(page)
}

/// `text` as HTML text: `&`, `<`, `>`, `"` and `'` as entities.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// FNV-1a over `bytes`, 64 bits, as the workspace hashes a texture (`gamecraft_math`).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The names of the window's two files for the wasm's bytes: `gamecraft-<16 hex>.js` and
/// `gamecraft-<16 hex>_bg.wasm`, after the hash of the wasm.
pub fn named(wasm: &[u8]) -> (String, String) {
    let hash = format!("{:016x}", fnv1a(wasm));
    (
        format!("gamecraft-{hash}.js"),
        format!("gamecraft-{hash}_bg.wasm"),
    )
}

/// The page's files: the JS shim and the wasm under the names [`named`] gives, with what else
/// wasm-bindgen wrote (snippets), and those two names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub js: String,
    pub wasm: String,
    pub files: Vec<(String, Vec<u8>)>,
}

/// A file wasm-bindgen wrote, with its path relative to its output folder.
struct Written {
    relative: String,
    bytes: Vec<u8>,
}

/// Builds the window for the Web (`cargo build --release --target wasm32-unknown-unknown -p
/// gamecraft`), binds it with `bindgen` (the wasm-bindgen CLI of the workspace's version),
/// optimises the wasm with `wasm-opt -z` when it is on `PATH` (Trunk does the same; a
/// missing one is told, not an error), and gives the files of the page: the JS shim and the
/// wasm named by [`named`], with what else wasm-bindgen wrote (snippets). `scratch` is an
/// empty folder of its own (wasm-bindgen refuses one that holds files); `module` the wasm
/// cargo built.
pub fn bind(cargo: &str, target: &Path, bindgen: &Path, scratch: &Path) -> Result<Page, String> {
    println!("== export: the window for the Web");
    let status = Command::new(cargo)
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "gamecraft",
        ])
        .status()
        .map_err(|e| format!("Could not start `{cargo}`: {e}."))?;
    if !status.success() {
        return Err(format!(
            "`cargo build --release --target wasm32-unknown-unknown -p gamecraft` failed \
             ({status}); is the target installed (`rustup target add wasm32-unknown-unknown`)?"
        ));
    }
    let module = target
        .join("wasm32-unknown-unknown")
        .join("release")
        .join("gamecraft.wasm");
    if !module.is_file() {
        return Err(format!(
            "`{}` is not there after the build.",
            module.display()
        ));
    }
    let out = Command::new(bindgen)
        .args(["--target", "web", "--out-name", "gamecraft", "--out-dir"])
        .arg(scratch)
        .arg(&module)
        .status()
        .map_err(|e| format!("Could not start `{}`: {e}.", bindgen.display()))?;
    if !out.success() {
        return Err(format!(
            "`{} --target web` failed ({out}).",
            bindgen.display()
        ));
    }
    let mut written = read_all(scratch, "")?;
    let wasm_position = written
        .iter()
        .position(|file| file.relative == "gamecraft_bg.wasm")
        .ok_or_else(|| {
            format!(
                "wasm-bindgen wrote no `gamecraft_bg.wasm` into `{}`",
                scratch.display()
            )
        })?;
    let bound = written
        .get_mut(wasm_position)
        .ok_or_else(|| format!("wasm-bindgen wrote no wasm into `{}`", scratch.display()))?;
    if let Some(opt) = crate::appimage::find_program("wasm-opt") {
        let optimised = scratch.join("gamecraft_bg.opt.wasm");
        let out = Command::new(&opt)
            .arg("-z")
            .arg("-o")
            .arg(&optimised)
            .arg(scratch.join("gamecraft_bg.wasm"))
            .status()
            .map_err(|e| format!("Could not start `{}`: {e}.", opt.display()))?;
        if out.success() && optimised.is_file() {
            bound.bytes = std::fs::read(&optimised)
                .map_err(|e| format!("Could not read `{}`: {e}.", optimised.display()))?;
        } else {
            println!("export: wasm-opt -z failed ({out}); the wasm is bound as it was built");
        }
    } else {
        println!("export: wasm-opt is not on PATH; the wasm is bound as it was built");
    }
    let (js, wasm) = named(&bound.bytes);
    bound.relative = wasm.clone();
    for file in written.iter_mut() {
        if file.relative == "gamecraft.js" {
            file.relative = js.clone();
            // The shim's default wasm path is `new URL('gamecraft_bg.wasm', import.meta.url)`;
            // the page passes the path it wants, and the shim's own is renamed with the file.
            file.bytes = String::from_utf8_lossy(&file.bytes)
                .replacen("gamecraft_bg.wasm", &wasm, 1)
                .into_bytes();
        }
    }
    Ok(Page {
        js,
        wasm,
        files: written
            .into_iter()
            .map(|file| (file.relative, file.bytes))
            .collect(),
    })
}

/// Every file under `dir`, in path order, with `/` between the parts of its relative path.
fn read_all(dir: &Path, relative: &str) -> Result<Vec<Written>, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("the folder `{}` cannot be read: {e}", dir.display()))?;
    let mut entries: Vec<_> = entries
        .map(|entry| {
            entry.map_err(|e| format!("the folder `{}` cannot be read: {e}", dir.display()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    let mut out = Vec::new();
    for entry in entries {
        let path = entry.path();
        let name = entry
            .file_name()
            .to_str()
            .ok_or_else(|| format!("`{}` has a name that is not UTF-8 text", path.display()))?
            .to_string();
        let relative = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if path.is_dir() {
            out.extend(read_all(&path, &relative)?);
        } else if relative.ends_with(".d.ts") {
            // The TypeScript declarations of the shim: for editors, not for a page.
        } else {
            out.push(Written {
                relative,
                bytes: std::fs::read(&path)
                    .map_err(|e| format!("Could not read `{}`: {e}.", path.display()))?,
            });
        }
    }
    Ok(out)
}

/// The wasm-bindgen CLI: `GAMECRAFT_WASM_BINDGEN`, else `wasm-bindgen` on `PATH`, checked to
/// be the version the workspace pins (as `cargo xtask wasm-hash` does).
pub fn bindgen(cargo: &str) -> Result<PathBuf, String> {
    let bindgen = crate::wasm_hash::wasm_bindgen()?;
    let _ = cargo;
    Ok(bindgen)
}

/// What `project.export {with_assets: true}` wrote beside the world file (`assets.written`,
/// `heightmap.written`, `languages.written` and `interface.written` of its answer), for the
/// report.
pub fn exported_files(answer: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for part in ["assets", "heightmap", "languages", "interface"] {
        if let Some(written) = answer
            .get(part)
            .and_then(|part| part.get("written"))
            .and_then(Value::as_array)
        {
            out.extend(written.iter().filter_map(Value::as_str).map(str::to_string));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_the_window_s_own_with_the_module_of_this_build() {
        assert!(PAGE.contains(TRUNK_LINK), "the page lost Trunk's link");
        let html = page(
            "Skirmish & co <test>",
            "gamecraft-ab.js",
            "gamecraft-ab_bg.wasm",
        )
        .unwrap();
        assert!(!html.contains("data-trunk"), "{}", html);
        assert!(!html.contains(TRUNK_LINK), "{html}");
        assert!(
            html.contains("<link rel=\"modulepreload\" href=\"gamecraft-ab.js\">"),
            "{html}"
        );
        assert!(
            html.contains(
                "<script type=\"module\">import init from './gamecraft-ab.js'; \
                 init('./gamecraft-ab_bg.wasm').catch(e => console.error('GameCraft did not \
                 start:', e));</script>"
            ),
            "{html}"
        );
        assert!(
            html.contains("<title>Skirmish &amp; co &lt;test&gt;</title>"),
            "{html}"
        );
        // Under the title, the line that says the page starts a bundled game and names its
        // marker: the window asks for it only when the page names it.
        assert!(
            html.contains(&format!(
                "</title>\n  <meta name=\"{GAME_META}\" content=\"{}\">",
                super::super::bundle::MARKER
            )),
            "{html}"
        );
        assert_eq!(html.matches(GAME_META).count(), 1, "one meta, {html}");
        // Everything else is the window's page.
        assert_eq!(
            html.matches("gc-status").count(),
            PAGE.matches("gc-status").count()
        );
        assert!(html.contains("window.__gcReady"), "{html}");
    }

    #[test]
    fn a_page_that_changed_is_an_error_naming_what() {
        assert!(
            page("x", "a.js", "a_bg.wasm").is_ok(),
            "the page of the repository replaces both"
        );
        let twice = PAGE.replacen("</head>", &format!("{TRUNK_LINK}\n</head>"), 1);
        let e = page_of(&twice, "x", "a.js", "a_bg.wasm").unwrap_err();
        assert!(e.contains("apps/gamecraft/index.html changed"), "{e}");
        assert!(e.contains("Trunk's link"), "{e}");
        assert!(e.contains("2 times"), "{e}");
        let no_title = PAGE.replace(TITLE, "<title>Other</title>");
        let e = page_of(&no_title, "x", "a.js", "a_bg.wasm").unwrap_err();
        assert!(e.contains("the title"), "{e}");
        assert!(e.contains("0 times"), "{e}");
    }

    #[test]
    fn the_files_are_named_after_the_wasm() {
        let (js, wasm) = named(b"foobar");
        assert_eq!(
            (js.as_str(), wasm.as_str()),
            (
                "gamecraft-85944171f73967e8.js",
                "gamecraft-85944171f73967e8_bg.wasm"
            ),
            "FNV-1a 64 of `foobar` is 0x85944171f73967e8"
        );
        assert_ne!(named(b"foobaz"), (js.clone(), wasm.clone()));
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325, "the offset basis");
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn the_exported_files_are_read_from_the_answer() {
        let answer: Value = serde_json::from_str(
            r#"{"path": "/x/y.gamecraft",
                "assets": {"dir": "/x/assets", "files": ["assets/m.glb"], "written": ["assets/m.glb", "assets/m.glb.license.json"]},
                "heightmap": {"dir": "/x/terrain/heightmap", "files": ["terrain/heightmap/tile_0_0.bin"], "written": []},
                "languages": {"dir": "/x/lang", "files": ["lang/en.json", "lang/nl-BE.json"], "written": ["lang/nl-BE.json"]}}"#,
        )
        .unwrap();
        assert_eq!(
            exported_files(&answer),
            [
                "assets/m.glb",
                "assets/m.glb.license.json",
                "lang/nl-BE.json"
            ]
        );
        // Without assets asked for, the answer has neither part.
        let plain: Value =
            serde_json::from_str(r#"{"path": "/x/y.gamecraft", "needs": []}"#).unwrap();
        assert!(exported_files(&plain).is_empty());
        assert!(exported_files(&serde_json::json!({})).is_empty());
    }
}

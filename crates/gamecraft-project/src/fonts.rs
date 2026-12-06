//! The fonts a pack gives its interface (`docs/design/ui.md`, *Fonts*): TrueType or OpenType
//! files under its `assets/fonts/`, each an asset with its licence record like any other, and
//! the two its manifest names by id: the one the body of its screens is written in and the one
//! their titles are ([`FontSpec`]). A font's id is its file's name without its extension
//! (`assets/fonts/round.ttf` is `round`), as a menu's id is the name of its file.
//!
//! A font is checked here before anything draws with it ([`check`]): the file is a TrueType
//! or OpenType font whole (its table directory, the tables every such font has and what they
//! say of the glyph outlines and the character map), it is under [`MAX_FONT_BYTES`], and it has
//! its record (the asset gate of [`crate::assets`], for every asset). The check is pure and
//! needs no font library: it reads the file's structure the way any renderer's font parser
//! does, and refuses a little more (a file of another kind under a font's name, a table that
//! lies about where it is, a character map nothing reads), so that what passes is parsed by the
//! renderer's library and never fails there. The renderer (egui) draws with the font in front of
//! its own and falls back to its own per glyph for a character the pack's font lacks.

use crate::ProjectError;
use crate::assets::PackAsset;
use crate::paths::is_plain_name;
use gamecraft_world::is_asset_path;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The folder under a pack's `assets/` that holds its fonts.
pub const FONTS_DIR: &str = "fonts";
/// The file extensions of a font: TrueType (`.ttf`) and OpenType (`.otf`). A collection
/// (`.ttc`) or a web font (`.woff`) is not a font of a pack.
pub const FONT_EXTENSIONS: [&str; 2] = ["ttf", "otf"];
/// Largest font file a pack gives, bytes. A font for an interface is small (the engine's own
/// are under half a megabyte); a file of many megabytes is a whole family or a script the
/// interface does not need, and is refused rather than loaded for every picture.
pub const MAX_FONT_BYTES: u64 = 4 * 1024 * 1024;
/// Most tables a font lists: the known ones are under forty.
pub const MAX_FONT_TABLES: usize = 96;
/// Most glyphs a font declares.
pub const MAX_FONT_GLYPHS: u32 = 65535;

/// Whether `path` (inside a pack's `assets/`) names a font file: a plain asset path ending in
/// `.ttf` or `.otf`.
pub fn is_font_path(path: &str) -> bool {
    is_asset_path(path)
        && path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| FONT_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The two fonts a pack names for its interface, by id: the body's and the titles'.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontSpec {
    /// The font of the body of the pack's screens: the words of its HUD, its menus and its
    /// inventory screen.
    pub body: String,
    /// The font of the titles of its screens (a menu's title). Left out: the body's font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl FontSpec {
    /// Whether both ids are plain names (1 to 64 ASCII letters, digits, `-` and `_`), as a
    /// menu's id is; the caller says where the file is.
    pub fn validate(&self) -> Result<(), String> {
        let plain = "1 to 64 ASCII letters, digits, `-` and `_`";
        for (field, id) in [
            ("fonts.body", Some(&self.body)),
            ("fonts.title", self.title.as_ref()),
        ] {
            let Some(id) = id else { continue };
            if !is_plain_name(id) {
                return Err(format!(
                    "{field} is {id:?}: it is not a plain name: {plain}"
                ));
            }
        }
        Ok(())
    }

    /// The ids the spec names, the body's first, each once.
    pub fn ids(&self) -> Vec<&str> {
        let mut out = vec![self.body.as_str()];
        if let Some(title) = self.title.as_ref()
            && title != &self.body
        {
            out.push(title.as_str());
        }
        out
    }
}

/// A font of a pack, resolved: its id, its file and what the file says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    /// Its id: the name of its file under `assets/fonts/` without the extension.
    pub id: String,
    /// Its path inside `assets/` (`fonts/round.ttf`).
    pub path: String,
    /// The asset and its licence record.
    pub asset: PackAsset,
    /// What [`check`] read of the file.
    pub info: FontInfo,
}

/// The fonts the pack names, resolved to their files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fonts {
    /// The body's font.
    pub body: FontFile,
    /// The titles' font; `None` when it is the body's.
    pub title: Option<FontFile>,
}

impl Fonts {
    /// The font the words of a screen's title are written in: the titles' own, else the
    /// body's.
    pub fn title_or_body(&self) -> &FontFile {
        self.title.as_ref().unwrap_or(&self.body)
    }
}

/// What [`check`] read of a font file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FontInfo {
    /// The size the coordinates of the font are given in (`head.unitsPerEm`), 16 to 16384.
    pub units_per_em: u16,
    /// How many glyphs the font declares (`maxp.numGlyphs`).
    pub glyphs: u32,
    /// How many characters its character map covers (the Unicode subtables), at least 1.
    pub characters: u32,
    /// Whether its outlines are TrueType (`glyf`) or PostScript (`CFF `).
    pub outlines: Outlines,
    /// How many tables the file lists.
    pub tables: usize,
}

/// Where a font's glyph outlines come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outlines {
    /// Quadratic curves in the `glyf` table, placed by `loca` (a `.ttf`).
    Truetype,
    /// PostScript outlines in a `CFF ` table (an `.otf`).
    Postscript,
}

/// Finds the fonts a pack's manifest names among its assets ([`crate::assets::check_assets`]
/// gave `assets`), the file's bytes being in `binary` by their path relative to the pack
/// (`assets/fonts/round.ttf`); `location` names the pack in errors. Each id must name one
/// file under `assets/fonts/` (`.ttf` or `.otf`; two files of the same id are refused, as
/// neither can be meant), under [`MAX_FONT_BYTES`], whose bytes were read and pass [`check`].
pub fn resolve(
    spec: &FontSpec,
    assets: &[PackAsset],
    sizes: &BTreeMap<String, u64>,
    binary: &BTreeMap<String, Vec<u8>>,
    location: &str,
) -> Result<Fonts, ProjectError> {
    spec.validate()
        .map_err(|what| ProjectError::in_file(&format!("{location}/pack.json"), what))?;
    let file = |id: &str| -> Result<FontFile, ProjectError> {
        let manifest = format!("{location}/pack.json");
        let found: Vec<&PackAsset> = assets
            .iter()
            .filter(|a| is_font_path(&a.path) && font_id(&a.path) == Some(id))
            .collect();
        if found.is_empty() {
            let have: Vec<&str> = assets
                .iter()
                .filter(|a| is_font_path(&a.path))
                .map(|a| font_id(&a.path).unwrap_or(""))
                .collect();
            return Err(ProjectError::in_file(
                &manifest,
                format!(
                    "fonts: no file under assets/{FONTS_DIR}/ is named {id:?}; a font is \
                     assets/{FONTS_DIR}/<id>.ttf or .otf{}",
                    if have.is_empty() {
                        String::new()
                    } else {
                        format!(" (the pack has {})", list(&have))
                    }
                ),
            ));
        }
        if found.len() > 1 {
            let names: Vec<&str> = found.iter().map(|a| a.path.as_str()).collect();
            return Err(ProjectError::in_file(
                &manifest,
                format!(
                    "fonts: {id:?} names two files, {}; keep one, a .ttf or an .otf",
                    list(&names)
                ),
            ));
        }
        let Some(&asset) = found.first() else {
            return Err(ProjectError::in_file(&manifest, "fonts: no font was found"));
        };
        let asset = asset.clone();
        let path = format!("{}/{path}", crate::ASSETS_DIR, path = asset.path);
        let shown = format!("{location}/{path}");
        if let Some(size) = sizes.get(&path)
            && *size > MAX_FONT_BYTES
        {
            return Err(ProjectError::in_file(
                &shown,
                format!(
                    "is {} KB; a font of the interface may be at most {} KB",
                    size / 1024,
                    MAX_FONT_BYTES / 1024
                ),
            ));
        }
        let Some(bytes) = binary.get(&path) else {
            return Err(ProjectError::in_file(
                &shown,
                "was not read; the host reads every font file of a pack whole",
            ));
        };
        let info = check(bytes).map_err(|what| ProjectError::in_file(&shown, what))?;
        Ok(FontFile {
            id: id.to_string(),
            path: asset.path.clone(),
            asset,
            info,
        })
    };
    let body = file(&spec.body)?;
    let title = match spec.title.as_deref().filter(|t| *t != spec.body) {
        Some(id) => Some(file(id)?),
        None => None,
    };
    Ok(Fonts { body, title })
}

/// The id of the font file `path` (inside `assets/`): the name of its file without its
/// extension, when it is a font file.
pub fn font_id(path: &str) -> Option<&str> {
    if !is_font_path(path) {
        return None;
    }
    let (stem, _) = path.rsplit_once('.')?;
    let name = stem.rsplit_once('/').map_or(stem, |(_, name)| name);
    Some(name)
}

/// `items` as a sentence's list: `a`, `a and b`, `a, b and c`.
fn list(items: &[&str]) -> String {
    match items.split_last() {
        Some((last, [])) => format!("`{last}`"),
        Some((last, head)) => {
            let head: Vec<String> = head.iter().map(|i| format!("`{i}`")).collect();
            format!("{} and `{last}`", head.join(", "))
        }
        None => String::new(),
    }
}

// ----------------------------------------------------------------------------

/// A big-endian reader over a font file's bytes that never indexes out of bounds: every
/// read says whether the bytes are there.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl Reader<'_> {
    fn u8(&self, at: usize) -> Option<u8> {
        self.bytes.get(at).copied()
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let [a, b]: [u8; 2] = self.bytes.get(at..at.saturating_add(2))?.try_into().ok()?;
        Some(u16::from_be_bytes([a, b]))
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let [a, b, c, d]: [u8; 4] = self.bytes.get(at..at.saturating_add(4))?.try_into().ok()?;
        Some(u32::from_be_bytes([a, b, c, d]))
    }

    fn tag(&self, at: usize) -> Option<&str> {
        std::str::from_utf8(self.bytes.get(at..at.saturating_add(4))?).ok()
    }
}

/// One table of a font's directory (keyed by its tag): where it lies.
struct Table {
    offset: usize,
    len: usize,
}

/// Checks that `bytes` are a TrueType or OpenType font whole, and says what it read of it:
/// the signature, the table directory (every table inside the file, no tag twice), the tables
/// every font has (`head`, `hhea`, `maxp`, `hmtx`, `cmap`, `name` and the `glyf` and `loca`
/// of TrueType or the `CFF ` of OpenType), what they say (`head`'s magic number and its units
/// per em, the glyph count, the horizontal metrics), and a character map a Unicode text can
/// use (the subtables inside the table, one for a Unicode platform). An error is a sentence
/// saying what is wrong, for the caller to place (`<file>: <what>`).
pub fn check(bytes: &[u8]) -> Result<FontInfo, String> {
    let r = Reader { bytes };
    let version = r.u32(0).ok_or_else(|| {
        "is not a TrueType or OpenType font: the file is under 4 bytes".to_string()
    })?;
    let outlines = match version {
        0x0001_0000 => Outlines::Truetype,
        0x4F54_544F => Outlines::Postscript,
        0x7474_6366 => {
            return Err(
                "is a TrueType collection (its file starts with `ttcf`), which holds several \
                 fonts; give one font's .ttf or .otf file"
                    .to_string(),
            );
        }
        _ => {
            return Err(format!(
                "is not a TrueType or OpenType font: its first four bytes are {}, and a .ttf \
                 starts with 00 01 00 00 and an .otf with `OTTO`",
                head(bytes)
            ));
        }
    };
    let num_tables = r.u16(4).unwrap_or(0) as usize;
    if num_tables == 0 {
        return Err("is not a TrueType or OpenType font: it lists no table".to_string());
    }
    if num_tables > MAX_FONT_TABLES {
        return Err(format!(
            "lists {num_tables} tables; a font of the interface lists at most {MAX_FONT_TABLES}"
        ));
    }
    let mut tables: BTreeMap<&str, Table> = BTreeMap::new();
    for i in 0..num_tables {
        let at = 12 + 16 * i;
        let tag = r
            .tag(at)
            .ok_or_else(|| format!("is cut short: its table directory ends before table {i}"))?;
        let offset = r.u32(at + 8).unwrap_or(0) as usize;
        let len = r.u32(at + 12).unwrap_or(0) as usize;
        let Some(end) = offset.checked_add(len) else {
            return Err(format!("table `{tag}` lies beyond the end of the file"));
        };
        if end > bytes.len() {
            return Err(format!(
                "table `{tag}` says it lies from byte {offset} to {end}, and the file has {} \
                 bytes",
                bytes.len()
            ));
        }
        if tables.insert(tag, Table { offset, len }).is_some() {
            return Err(format!("lists table `{tag}` twice"));
        }
    }
    let table = |tag: &str| tables.get(tag).ok_or_else(|| missing_table(tag, outlines));
    for needed in ["head", "hhea", "maxp", "hmtx", "cmap", "name"] {
        table(needed)?;
    }
    match outlines {
        Outlines::Truetype => {
            table("glyf")?;
            table("loca")?;
        }
        Outlines::Postscript => {
            table("CFF ")?;
        }
    }
    // head: the magic number, the units per em and where the glyph offsets are short or long.
    let head = table("head")?;
    if head.len < 54 {
        return Err("table `head` is cut short".to_string());
    }
    if r.u32(head.offset + 12) != Some(0x5F0F_3CF5) {
        return Err("table `head` lacks its magic number (the file is damaged)".to_string());
    }
    let Some(units_per_em) = r.u16(head.offset + 18) else {
        return Err("table `head` is cut short".to_string());
    };
    if !(16..=16384).contains(&units_per_em) {
        return Err(format!(
            "table `head` gives {units_per_em} units per em; a font has 16 to 16384"
        ));
    }
    let long_loca = match r.u16(head.offset + 50) {
        Some(0) => false,
        Some(1) => true,
        _ => return Err("table `head` gives an indexToLocFormat that is not 0 or 1".to_string()),
    };
    // maxp: the glyph count.
    let maxp = table("maxp")?;
    if maxp.len < 6 {
        return Err("table `maxp` is cut short".to_string());
    }
    let Some(glyphs) = r.u16(maxp.offset + 4).map(u32::from) else {
        return Err("table `maxp` is cut short".to_string());
    };
    if glyphs == 0 || glyphs > MAX_FONT_GLYPHS {
        return Err(format!(
            "table `maxp` declares {glyphs} glyphs; a font has 1 to {MAX_FONT_GLYPHS}"
        ));
    }
    // hhea: how many glyphs have their own horizontal metrics, and hmtx: that they are there.
    let hhea = table("hhea")?;
    if hhea.len < 36 {
        return Err("table `hhea` is cut short".to_string());
    }
    let Some(metrics) = r.u16(hhea.offset + 34) else {
        return Err("table `hhea` is cut short".to_string());
    };
    let metrics = metrics as u32;
    if metrics == 0 || metrics > glyphs {
        return Err(format!(
            "table `hhea` gives {metrics} horizontal metrics for {glyphs} glyphs; a font gives \
             1 to as many as it has glyphs"
        ));
    }
    let hmtx = table("hmtx")?;
    let needed = 4 * metrics as usize + 2 * (glyphs - metrics) as usize;
    if hmtx.len < needed {
        return Err(format!(
            "table `hmtx` is {} bytes for {metrics} metrics and {glyphs} glyphs; it needs at \
             least {needed}",
            hmtx.len
        ));
    }
    // The outlines: TrueType glyph offsets that rise and stay inside `glyf`, or a CFF table.
    match outlines {
        Outlines::Truetype => {
            let loca = table("loca")?;
            let glyf = table("glyf")?;
            let needed = (glyphs as usize + 1) * if long_loca { 4 } else { 2 };
            if loca.len < needed {
                return Err(format!(
                    "table `loca` is {} bytes for {glyphs} glyphs; it needs at least {needed}",
                    loca.len
                ));
            }
            let mut last = 0usize;
            for i in 0..=glyphs as usize {
                let at = loca.offset + i * if long_loca { 4 } else { 2 };
                let offset = match if long_loca {
                    r.u32(at)
                } else {
                    r.u16(at).map(u32::from)
                } {
                    Some(offset) => offset as usize * if long_loca { 1 } else { 2 },
                    None => return Err("table `loca` is cut short".to_string()),
                };
                if offset < last {
                    return Err(format!(
                        "table `loca` gives glyph {i} at byte {offset}, before glyph {} at \
                         {last}",
                        i.saturating_sub(1)
                    ));
                }
                last = offset;
            }
            if last > glyf.len {
                return Err(format!(
                    "table `loca` places the last glyph's end at byte {last} of table `glyf`, \
                     which has {}",
                    glyf.len
                ));
            }
        }
        Outlines::Postscript => {
            let cff = table("CFF ")?;
            if cff.len < 4 || r.u8(cff.offset) != Some(1) {
                return Err("table `CFF ` is not a PostScript font program".to_string());
            }
        }
    }
    // cmap: its subtables, and how many characters a Unicode one covers.
    let cmap = table("cmap")?;
    let subtables = r.u16(cmap.offset + 2).unwrap_or(0) as usize;
    if subtables == 0 || subtables > MAX_FONT_TABLES {
        return Err(format!(
            "table `cmap` lists {subtables} subtables; a font lists 1 to {MAX_FONT_TABLES}"
        ));
    }
    let mut characters = 0u32;
    for i in 0..subtables {
        let at = cmap.offset + 4 + 8 * i;
        let (Some(platform), Some(_encoding), Some(offset)) =
            (r.u16(at), r.u16(at + 2), r.u32(at + 4))
        else {
            return Err("table `cmap` is cut short".to_string());
        };
        let start = cmap.offset + offset as usize;
        let Some(format) = r.u16(start) else {
            return Err(format!(
                "table `cmap` subtable {i} lies at byte {} of the table, which has {}",
                offset, cmap.len
            ));
        };
        // A Unicode subtable (platform 0, or Windows 3 with a Unicode encoding): what a
        // text of any language is looked up in. Formats 0, 4, 6, 10, 12 and 13 are the ones
        // read here; the others are left to the renderer.
        let unicode = platform == 0 || (platform == 3 && matches!(_encoding, 1 | 10));
        if !unicode {
            continue;
        }
        let covered = match format {
            // A byte encoding: the 256 codes of the first byte.
            0 => r.u16(start + 2).map(|_| 256u32),
            // Segment mapping: the characters of every segment that is not the final marker.
            4 => {
                let Some(seg_x2) = r.u16(start + 6) else {
                    return Err("table `cmap` subtable {i} (format 4) is cut short".to_string());
                };
                let seg = seg_x2 as usize / 2;
                let Some(end) = start
                    .checked_add(16 + 2 * seg)
                    .and_then(|at| at.checked_add(2 * seg))
                else {
                    return Err("table `cmap` subtable {i} (format 4) is cut short".to_string());
                };
                if end > cmap.offset + cmap.len {
                    return Err(format!(
                        "table `cmap` subtable {i} (format 4) runs past the end of the table"
                    ));
                }
                let mut count = 0u32;
                for s in 0..seg {
                    let last = r.u16(start + 14 + 2 * s).unwrap_or(0);
                    let first = r.u16(start + 16 + 2 * seg + 2 * s).unwrap_or(0);
                    if first == 0 || first > last || last == 0xFFFF {
                        continue;
                    }
                    count = count.saturating_add(u32::from(last - first) + 1);
                }
                Some(count)
            }
            // A trimmed table: `entryCount` characters from `firstCode`.
            6 => r.u16(start + 8).map(u32::from),
            // The whole of a 32-bit range: `numChars` from `startCharCode`.
            10 => r.u32(start + 12),
            // Groups of many characters: the characters of every group.
            12 | 13 => {
                let Some(groups) = r.u32(start + 12) else {
                    return Err(
                        "table `cmap` subtable {i} (format {format}) is cut short".to_string()
                    );
                };
                let Some(end) = (start + 16).checked_add(12 * groups as usize) else {
                    return Err(format!(
                        "table `cmap` subtable {i} (format {format}) runs past the end of the \
                         file"
                    ));
                };
                if end > cmap.offset + cmap.len {
                    return Err(format!(
                        "table `cmap` subtable {i} (format {format}) runs past the end of the \
                         table"
                    ));
                }
                let mut count = 0u32;
                for g in 0..groups as usize {
                    let at = start + 16 + 12 * g;
                    let (Some(first), Some(last)) = (r.u32(at), r.u32(at + 4)) else {
                        return Err(
                            "table `cmap` subtable {i} (format {format}) is cut short".to_string()
                        );
                    };
                    if first <= last {
                        count = count.saturating_add(last - first + 1);
                    }
                }
                Some(count)
            }
            _ => None,
        };
        characters = characters.max(covered.unwrap_or(0));
    }
    if characters == 0 {
        return Err(
            "table `cmap` has no character map a text is read from (a Unicode subtable of \
             format 0, 4, 6, 10, 12 or 13); nothing could be written in this font"
                .to_string(),
        );
    }
    Ok(FontInfo {
        units_per_em,
        glyphs,
        characters,
        outlines,
        tables: num_tables,
    })
}

/// The first bytes of a file that is not a font, as hex, for the error that says so.
fn head(bytes: &[u8]) -> String {
    let shown: Vec<String> = bytes.iter().take(8).map(|b| format!("{b:02x}")).collect();
    if shown.is_empty() {
        "empty".to_string()
    } else {
        shown.join(" ")
    }
}

/// The sentence of a font that lacks `tag`.
fn missing_table(tag: &str, outlines: Outlines) -> String {
    let why = match (tag, outlines) {
        ("glyf" | "loca", Outlines::Truetype) => {
            " (the TrueType outlines: a .ttf has `glyf` and `loca`)"
        }
        ("CFF ", Outlines::Postscript) => " (the PostScript outlines: an .otf has `CFF `)",
        _ => "",
    };
    format!("has no table `{tag}`{why}: every TrueType or OpenType font has it")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    /// A TrueType font of the smallest kind, made here: three tables' worth of structure
    /// around one glyph, so that the check has a whole file to read and every kind of damage
    /// to refuse. `glyphs` glyphs with empty outlines; `cmap` format 4 with one segment
    /// covering `a` to `a + chars - 1`.
    fn tiny_font(glyphs: u16, chars: u16) -> Vec<u8> {
        let upem: u16 = 1000;
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&upem.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        // head[50] indexToLocFormat = 0 (short)
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&glyphs.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&glyphs.to_be_bytes());
        let hmtx = vec![0u8; 4 * glyphs as usize];
        // loca: short offsets, all glyphs empty at 0.
        let loca = vec![0u8; 2 * (glyphs as usize + 1)];
        let glyf = Vec::new();
        // cmap: one subtable (3, 1), format 4 with two segments (the range and 0xFFFF).
        let last = chars.saturating_sub(1) + u16::from(b'a');
        let mut sub = Vec::new();
        sub.extend_from_slice(&4u16.to_be_bytes()); // format
        sub.extend_from_slice(&(32u16).to_be_bytes()); // length
        sub.extend_from_slice(&0u16.to_be_bytes()); // language
        sub.extend_from_slice(&4u16.to_be_bytes()); // segCountX2
        sub.extend_from_slice(&4u16.to_be_bytes()); // searchRange
        sub.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
        sub.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
        sub.extend_from_slice(&last.to_be_bytes()); // endCode[0]
        sub.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCode[1]
        sub.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
        sub.extend_from_slice(&u16::from(b'a').to_be_bytes()); // startCode[0]
        sub.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCode[1]
        sub.extend_from_slice(&(1i16).to_be_bytes()); // idDelta[0]
        sub.extend_from_slice(&1i16.to_be_bytes()); // idDelta[1]
        sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
        sub.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]
        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&3u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&12u32.to_be_bytes());
        assert_eq!(cmap.len(), 12);
        cmap.extend_from_slice(&sub);
        let name = vec![0u8; 6];
        let tables: Vec<(&str, &[u8])> = vec![
            ("cmap", &cmap),
            ("glyf", &glyf),
            ("head", &head),
            ("hhea", &hhea),
            ("hmtx", &hmtx),
            ("loca", &loca),
            ("maxp", &maxp),
            ("name", &name),
        ];
        let count = tables.len();
        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&(count as u16).to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // search fields
        let dir_len = 12 + 16 * count;
        let mut offset = dir_len;
        let mut records = Vec::new();
        let mut body = Vec::new();
        for (tag, bytes) in &tables {
            records.extend_from_slice(tag.as_bytes());
            records.extend_from_slice(&[0; 4]);
            records.extend_from_slice(&(offset as u32).to_be_bytes());
            records.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            body.extend_from_slice(bytes);
            // Pad to four bytes, as fonts are written.
            let pad = (4 - bytes.len() % 4) % 4;
            body.extend(std::iter::repeat_n(0, pad));
            offset += bytes.len() + pad;
        }
        out.extend_from_slice(&records);
        out.extend_from_slice(&body);
        out
    }

    /// Where the table of record `index` of `bytes` lies (the tables of [`tiny_font`], in
    /// the order it lists them: cmap, glyf, head, hhea, hmtx, loca, maxp, name).
    fn table_at(bytes: &[u8], index: usize) -> usize {
        let at = 12 + 16 * index + 8;
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
    }

    #[test]
    fn a_whole_truetype_font_passes_and_says_what_it_is() {
        let bytes = tiny_font(3, 26);
        let info = check(&bytes).unwrap();
        assert_eq!(info.units_per_em, 1000);
        assert_eq!(info.glyphs, 3);
        assert_eq!(info.characters, 26);
        assert_eq!(info.outlines, Outlines::Truetype);
        assert_eq!(info.tables, 8);
        // A font file of one byte, or none, is refused as no font.
        assert!(check(&[]).unwrap_err().contains("under 4 bytes"));
        assert!(check(&[0]).unwrap_err().contains("under 4 bytes"));
    }

    #[test]
    fn a_file_that_is_no_font_is_refused_saying_what_it_is() {
        // A PNG under a font's name.
        let mut png = vec![0x89, b'P', b'N', b'G'];
        png.extend_from_slice(&[0; 64]);
        let why = check(&png).unwrap_err();
        assert!(why.contains("is not a TrueType or OpenType font"), "{why}");
        assert!(why.contains("89 50 4e 47"), "{why}");
        // A collection, a WOFF and a gzip file are named as what they are.
        let mut ttc = b"ttcf".to_vec();
        ttc.extend_from_slice(&[0; 32]);
        assert!(check(&ttc).unwrap_err().contains("TrueType collection"));
        assert!(check(b"wOFF").unwrap_err().contains("77 4f 46 46"));
        // An OpenType file with CFF outlines but no CFF table: it says so, naming the table.
        let mut otf = tiny_font(3, 26);
        otf[0..4].copy_from_slice(b"OTTO");
        let why = check(&otf).unwrap_err();
        assert!(why.contains("`CFF `"), "{why}");
    }

    #[test]
    fn a_damaged_font_is_refused_naming_its_table() {
        let bytes = tiny_font(3, 26);
        // Cut short in its directory.
        assert!(check(&bytes[..20]).unwrap_err().contains("cut short"));
        // A table that lies about where it ends: push the `glyf` record's length up.
        let mut lying = bytes.clone();
        // glyf is the second record (sorted by tag as the list above gives it: cmap, glyf).
        let at = 12 + 16 + 12;
        lying[at..at + 4].copy_from_slice(&0xFFFF_0000u32.to_be_bytes());
        assert!(
            check(&lying)
                .unwrap_err()
                .contains("table `glyf` says it lies")
        );
        // The magic number of `head` gone.
        let head_offset = table_at(&bytes, 2);
        let mut magic = bytes.clone();
        magic[head_offset + 12..head_offset + 16].copy_from_slice(&[0; 4]);
        assert!(check(&magic).unwrap_err().contains("magic number"));
        // Units per em out of range.
        let mut upem = bytes.clone();
        upem[head_offset + 18..head_offset + 20].copy_from_slice(&8u16.to_be_bytes());
        assert!(check(&upem).unwrap_err().contains("8 units per em"));
        // A glyph count of 0.
        let maxp_offset = table_at(&bytes, 6);
        let mut none = bytes.clone();
        none[maxp_offset + 4..maxp_offset + 6].copy_from_slice(&0u16.to_be_bytes());
        assert!(check(&none).unwrap_err().contains("declares 0 glyphs"));
        // The horizontal metrics cut short (its record's length says 4 bytes).
        let hmtx_len_at = 12 + 16 * 4 + 12;
        let mut short = bytes.clone();
        short[hmtx_len_at..hmtx_len_at + 4].copy_from_slice(&4u32.to_be_bytes());
        assert!(check(&short).unwrap_err().contains("`hmtx` is 4 bytes"));
        // A character map with no subtable.
        let cmap_offset = table_at(&bytes, 0);
        let mut empty = bytes.clone();
        empty[cmap_offset + 2..cmap_offset + 4].copy_from_slice(&0u16.to_be_bytes());
        assert!(check(&empty).unwrap_err().contains("lists 0 subtables"));
        // A cmap whose only subtable is for a Symbol platform: nothing is read from it.
        let mut symbol = bytes.clone();
        symbol[cmap_offset + 4..cmap_offset + 6].copy_from_slice(&3u16.to_be_bytes());
        symbol[cmap_offset + 6..cmap_offset + 8].copy_from_slice(&0u16.to_be_bytes());
        assert!(check(&symbol).unwrap_err().contains("no character map"));
    }

    #[test]
    fn the_glyph_offsets_are_followed() {
        // loca that falls back: the second glyph before the first.
        let bytes = tiny_font(3, 26);
        let loca_offset = table_at(&bytes, 5);
        let mut back = bytes.clone();
        back[loca_offset..loca_offset + 2].copy_from_slice(&4u16.to_be_bytes());
        assert!(check(&back).unwrap_err().contains("before glyph"));
        // loca past the end of an empty glyf.
        let mut past = bytes.clone();
        let n = 3;
        past[loca_offset + 2 * n..loca_offset + 2 * n + 2].copy_from_slice(&4u16.to_be_bytes());
        assert!(check(&past).unwrap_err().contains("last glyph's end"));
    }

    #[test]
    fn the_paths_and_ids_of_fonts() {
        assert!(is_font_path("fonts/round.ttf"));
        assert!(is_font_path("fonts/round-bolder.OTF"));
        assert!(!is_font_path("fonts/round.ttc"));
        assert!(!is_font_path("fonts/round.woff"));
        assert!(!is_font_path("fonts/../round.ttf"));
        assert_eq!(font_id("fonts/round.ttf"), Some("round"));
        assert_eq!(font_id("fonts/nested/round.otf"), Some("round"));
        assert_eq!(font_id("fonts/round.ttc"), None);
        let spec = FontSpec {
            body: "round".into(),
            title: Some("round".into()),
        };
        assert_eq!(spec.ids(), vec!["round"]);
        assert!(spec.validate().is_ok());
        let bad = FontSpec {
            body: "round.ttf".into(),
            title: None,
        };
        assert!(
            bad.validate()
                .unwrap_err()
                .contains("fonts.body is \"round.ttf\"")
        );
    }
}

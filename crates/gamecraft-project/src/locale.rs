//! Text by key: the language files of a pack (`lang/<bcp47>.json`), the message format, the
//! plural rules and the layering and checking of the files (`docs/design/locale.md`).
//!
//! A **language file** is `lang/<tag>.json` of a pack, `tag` a BCP 47 language tag (`en`,
//! `nl-BE`): a flat map from a key to the text of that key in that language
//! ([`LangFile::parse`]). A text may hold **named placeholders** (`{count}`) and a **plural
//! form**, a small ICU-like subset ([`Message`]). A later pack's key overrides an earlier
//! one's, as every layer does ([`Catalog`]). The engine ships its own strings as `en` files
//! ([`Catalog::engine`]), the lowest layer of all. A key that a language lacks falls back
//! first to `en`, then to the key itself ([`Fallback`]): never a panic.
//!
//! The files are hostile input: every error names the file and the key, with what is allowed.
//!
//! An export carries a project's languages beside its world file, one `lang/<tag>.json` a
//! language with the packs' texts layered ([`packs_layered`], [`LangFile::to_text`]): the page
//! fetches them and a native host reads them as a pack's (`docs/design/locale.md`, *A bundle*).
//! [`Catalog::check`] finds missing keys, unused keys and placeholders that do not match
//! between languages: the checks a project runs when it opens and the command `locale.check`
//! answers. Pure: no files, no clock. The player's other settings (the text size, the colour
//! palette, reduced motion) are [`crate::settings`].

use crate::ProjectError;
use gamecraft_world::format::Format;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Where a pack keeps its language files.
pub const LANG_DIR: &str = "lang";
/// The key of a language file's version.
pub const LANG_KEY: &str = "gamecraft_lang";
/// The version of the language file format this crate reads.
pub const LANG_VERSION: u32 = 1;
/// The language file format: its version key and the version this engine reads. Every file
/// written is version 1; a file without the key is version 1 too.
pub const LANG_FORMAT: Format = Format {
    kind: "a language file",
    key: LANG_KEY,
    current: LANG_VERSION,
    steps: &[],
};
/// The language every key is written for first: the one a missing key falls back to.
pub const REFERENCE: &str = "en";
/// Largest language file, bytes.
pub const MAX_LANG_BYTES: usize = 256 * 1024;
/// Most messages in one language file.
pub const MAX_MESSAGES: usize = 4096;
/// Most characters of a key.
pub const MAX_KEY_CHARS: usize = 128;
/// Most characters of one message.
pub const MAX_MESSAGE_CHARS: usize = 2000;
/// Most languages a project gives, itself and its dependencies together.
pub const MAX_LANGS: usize = 32;
/// Most characters of a language tag.
pub const MAX_TAG_CHARS: usize = 35;
/// Deepest nesting of plurals in a message.
pub const MAX_PLURAL_DEPTH: usize = 3;
/// Most placeholders and plural options a message names, together.
pub const MAX_MESSAGE_PARTS: usize = 64;
/// Most characters of a placeholder's name.
pub const MAX_NAME_CHARS: usize = 64;

// ------------------------------------------------------------------------- language tags

/// Whether `tag` is a language tag as this engine reads one (a subset of BCP 47): a primary
/// language of 2 to 8 ASCII letters, then at most 3 more subtags of 1 to 8 ASCII letters and
/// digits, each after a `-`, the whole at most [`MAX_TAG_CHARS`] characters. So `en`, `nl-BE`,
/// `zh-Hans-CN` and `pt-BR` are tags; `nl_BE`, `en US`, `-en` and `english language` are not.
pub fn is_language_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= MAX_TAG_CHARS
        && tag.split('-').enumerate().all(|(i, subtag)| {
            let len = subtag.len();
            if len == 0 || len > 8 {
                return false;
            }
            if i == 0 {
                return (2..=8).contains(&len) && subtag.bytes().all(|b| b.is_ascii_alphabetic());
            }
            subtag.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        && tag.split('-').count() <= 4
}

/// The tag in its canonical form: the language in lower case, a script's first letter in
/// capitals and the region in capitals (`nl-be` and `NL_be` give `nl-BE`, `zh-hans-cn` gives
/// `zh-Hans-CN`). The tag must be valid ([`is_language_tag`]); another is given back as it is.
pub fn canonical_tag(tag: &str) -> String {
    if !is_language_tag(tag) {
        return tag.to_string();
    }
    tag.split('-')
        .enumerate()
        .map(|(i, subtag)| match i {
            0 => subtag.to_ascii_lowercase(),
            _ if subtag.len() == 4 && subtag.bytes().all(|b| b.is_ascii_alphabetic()) => {
                let mut chars = subtag.chars();
                let first = chars
                    .next()
                    .map(|c| c.to_ascii_uppercase())
                    .unwrap_or_default();
                format!("{first}{}", chars.as_str().to_ascii_lowercase())
            }
            _ => subtag.to_ascii_uppercase(),
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// The primary language of a tag, as written: `nl` of `nl-BE`, the whole tag without a `-`.
/// Compare it without regard to case ([`rule_of`], [`plural_category`]).
pub fn language_of(tag: &str) -> &str {
    tag.split('-').next().unwrap_or(tag)
}

/// The path of the language file of `tag` inside a pack: `lang/<tag>.json`.
pub fn language_file(tag: &str) -> String {
    format!("{LANG_DIR}/{tag}.json")
}

/// The language tag a language file's path names (`lang/nl-BE.json` gives `nl-BE`), or the
/// error saying what a language file is named.
pub fn tag_of_file(path: &str) -> Result<String, String> {
    let tag = path
        .strip_prefix(&format!("{LANG_DIR}/"))
        .and_then(|rest| rest.strip_suffix(".json"));
    match tag {
        Some(tag) if is_language_tag(tag) => Ok(canonical_tag(tag)),
        _ => Err(format!(
            "`{path}` is not a language file; it is `lang/<tag>.json`, the tag a language \
             such as \"en\" or \"nl-BE\""
        )),
    }
}

/// The system's language, as `LC_ALL`, `LC_MESSAGES` or `LANG` name it (`nl_BE.UTF-8`):
/// the part before the `.` with `_` for `-`, when it is a tag; `None` otherwise. A window
/// reads it; the engine never does (it has no environment).
pub fn system_language(getenv: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(tag) = getenv(name).and_then(|value| tag_of_env(&value)) {
            return Some(tag);
        }
    }
    None
}

/// The tag in what names a locale (`nl_BE.UTF-8`, `nl-BE`, `C`): the part before the `.` or
/// the `@` with `_` for `-`, canonical, when it is a tag; `None` for `C`, `POSIX` and the rest.
pub fn tag_of_env(value: &str) -> Option<String> {
    let tag = value
        .split('.')
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
        .trim()
        .replace(['_', '@'], "-");
    if tag != "C" && tag != "POSIX" && is_language_tag(&tag) {
        Some(canonical_tag(&tag))
    } else {
        None
    }
}

// ------------------------------------------------------------------------- plurals

/// A plural category, as CLDR names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    /// `zero`.
    Zero,
    /// `one`.
    One,
    /// `two`.
    Two,
    /// `few`.
    Few,
    /// `many`.
    Many,
    /// `other`: every language has it.
    Other,
}

impl Category {
    /// Every category, as a file names them.
    pub const NAMES: [&'static str; 6] = ["zero", "one", "two", "few", "many", "other"];

    /// The category of a name.
    pub fn parse(name: &str) -> Option<Category> {
        Some(match name {
            "zero" => Category::Zero,
            "one" => Category::One,
            "two" => Category::Two,
            "few" => Category::Few,
            "many" => Category::Many,
            "other" => Category::Other,
            _ => return None,
        })
    }

    /// The category's name.
    pub fn name(self) -> &'static str {
        match self {
            Category::Zero => "zero",
            Category::One => "one",
            Category::Two => "two",
            Category::Few => "few",
            Category::Many => "many",
            Category::Other => "other",
        }
    }
}

/// The plural categories a language has, in CLDR's order ([`categories`]).
fn rule_of(lang: &str) -> &'static [Category] {
    let is = |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(lang));
    if is(&["ar"]) {
        return &[
            Category::Zero,
            Category::One,
            Category::Two,
            Category::Few,
            Category::Many,
            Category::Other,
        ];
    }
    if is(&["he"]) {
        return &[Category::One, Category::Two, Category::Other];
    }
    if is(&["lv"]) {
        return &[Category::Zero, Category::One, Category::Other];
    }
    if is(&["ru", "uk", "be", "pl", "cs", "sk", "lt"]) {
        return &[
            Category::One,
            Category::Few,
            Category::Many,
            Category::Other,
        ];
    }
    if is(&[
        "ja", "ko", "zh", "th", "vi", "id", "ms", "my", "km", "lo", "bo",
    ]) {
        return &[Category::Other];
    }
    &[Category::One, Category::Other]
}

/// The plural categories a language has, in CLDR's order: a language file of that language
/// may use these and no others. A language not in the table has `one` and `other`, as English.
pub fn categories(lang: &str) -> &'static [Category] {
    rule_of(language_of(lang))
}

/// A whole number as i64 where it fits (`None` beyond 9e15, where a double has no unit).
fn whole_of(i: f64) -> Option<i64> {
    (i.abs() < 9.0e15).then_some(i as i64)
}

/// The category of `n` in `lang`, by CLDR's plural rules for the language families the
/// engine knows ([`categories`]); a language not in the table pluralises as English.
/// `n` is finite and not negative here; another number is `other`.
pub fn plural_category(lang: &str, n: f64) -> Category {
    let lang = language_of(lang).to_ascii_lowercase();
    let lang = lang.as_str();
    if !n.is_finite() {
        return Category::Other;
    }
    let n = n.abs();
    let i = n.trunc();
    let has_fraction = n.fract() != 0.0;
    // The whole number as i64 where it fits; a number too large for one has no special form.
    let whole = whole_of(i);
    let (i10, i100) = (whole.map(|v| v % 10), whole.map(|v| v % 100));
    let in10 = |range: std::ops::RangeInclusive<i64>| i10.is_some_and(|v| range.contains(&v));
    let not11to14 = i100.is_none_or(|v| !(11..=14).contains(&v));
    match lang {
        // Germanic and the rest: one for exactly 1, written whole.
        "fr" => {
            if !has_fraction && whole.is_some_and(|w| w == 0 || w == 1) {
                Category::One
            } else {
                Category::Other
            }
        }
        "ar" => {
            if n == 0.0 {
                Category::Zero
            } else if n == 1.0 {
                Category::One
            } else if n == 2.0 {
                Category::Two
            } else if i100.is_some_and(|v| (3..=10).contains(&v)) {
                Category::Few
            } else if i100.is_some_and(|v| (11..=99).contains(&v)) {
                Category::Many
            } else {
                Category::Other
            }
        }
        "he" => match (whole, has_fraction) {
            (Some(1), false) | (Some(0), true) => Category::One,
            (Some(2), false) => Category::Two,
            _ => Category::Other,
        },
        "lv" => match (whole, has_fraction) {
            (Some(0), false) => Category::Zero,
            (_, false) if in10(1..=1) && not11to14 => Category::One,
            _ => Category::Other,
        },
        "lt" => {
            if has_fraction {
                Category::Many
            } else if in10(1..=1) && not11to14 {
                Category::One
            } else if in10(2..=9) && not11to14 {
                Category::Few
            } else {
                Category::Other
            }
        }
        "pl" => match (has_fraction, whole) {
            (true, _) => Category::Other,
            (false, Some(1)) => Category::One,
            (false, _) if in10(2..=4) && not11to14 => Category::Few,
            (false, Some(_)) => Category::Many,
            (false, None) => Category::Other,
        },
        "cs" | "sk" => match (has_fraction, whole) {
            (true, _) => Category::Many,
            (false, Some(1)) => Category::One,
            (false, Some(2..=4)) => Category::Few,
            _ => Category::Other,
        },
        "ru" | "uk" | "be" => match (has_fraction, whole) {
            (true, _) | (false, None) => Category::Other,
            (false, Some(_)) if in10(1..=1) && not11to14 => Category::One,
            (false, Some(_)) if in10(2..=4) && not11to14 => Category::Few,
            (false, Some(_)) => Category::Many,
        },
        "ja" | "ko" | "zh" | "th" | "vi" | "id" | "ms" | "my" | "km" | "lo" | "bo" => {
            Category::Other
        }
        _ => {
            if !has_fraction && n == 1.0 {
                Category::One
            } else {
                Category::Other
            }
        }
    }
}

// ------------------------------------------------------------------------- the message format

/// One part of a message.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// Text as it is written.
    Text(String),
    /// `{name}`: the argument `name`, as it reads.
    Arg(String),
    /// `#` inside a plural: the number the plural is over.
    Number,
    /// `{name, plural, one {...} other {...}}`: the parts of the category `name` falls in.
    Plural {
        /// The argument the plural is over.
        arg: String,
        /// The options, in the order written, each once.
        options: Vec<(Category, Vec<Part>)>,
    },
}

/// A message: a text with placeholders and plurals, parsed ([`Message::parse`]) and
/// formatted with arguments ([`Message::format`]).
///
/// The format is a small ICU-like subset:
///
/// - `{name}` is the argument `name`: text as it is, a whole number without decimals, a
///   number with at most three, `true` or `false`, nothing for `null`. An argument not given
///   stays as written (`{name}`), as ICU leaves it.
/// - `{name, plural, one {...} other {...}}` picks the option of the number's plural category
///   in the message's language ([`plural_category`]): the categories a language has and no
///   others, `other` always. `#` inside an option is the number. A plural may be nested, at
///   most [`MAX_PLURAL_DEPTH`] deep. `select` is not in the subset.
/// - A `'` before `{`, `}` or `#` opens a quoted literal that the next `'` closes: `'{'` is
///   a brace, `'#'` a hash; `''` is an apostrophe, and so is any `'` before another
///   character (`It's`).
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    parts: Vec<Part>,
}

impl Message {
    /// Reads a message of `lang` (`lang` says which plural categories it may use). The error
    /// says what is wrong and what is allowed, without the file or the key (the caller names
    /// them).
    pub fn parse(text: &str, lang: &str) -> Result<Message, String> {
        if text.chars().count() > MAX_MESSAGE_CHARS {
            return Err(format!(
                "the message is longer than {MAX_MESSAGE_CHARS} characters"
            ));
        }
        let chars: Vec<char> = text.chars().collect();
        let mut at = 0;
        let parts = parse_parts(&chars, &mut at, lang, false, 1, &mut 0)?;
        if at != chars.len() {
            return Err(format!(
                "a `}}` at character {} closes nothing; write `'}}'` for a brace",
                at + 1
            ));
        }
        Ok(Message { parts })
    }

    /// The names of the arguments the message reads, each once, in a stable order.
    pub fn placeholders(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut BTreeSet<String>) {
        for part in &self.parts {
            match part {
                Part::Text(_) | Part::Number => {}
                Part::Arg(name) => {
                    out.insert(name.clone());
                }
                Part::Plural { arg, options } => {
                    out.insert(arg.clone());
                    for (_, parts) in options {
                        for part in parts {
                            match part {
                                Part::Text(_) | Part::Number => {}
                                Part::Arg(name) => {
                                    out.insert(name.clone());
                                }
                                Part::Plural { arg, options } => {
                                    out.insert(arg.clone());
                                    for (_, inner) in options {
                                        inner.iter().for_each(|p| collect_part(p, out));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The message with `args` put in: the text of the language in use, never a panic
    /// (an argument not given stays as written; a number that is not finite reads `0`).
    pub fn format(&self, lang: &str, args: &dyn Fn(&str) -> Option<Value>) -> String {
        let mut out = String::new();
        self.write(&mut out, lang, args);
        out
    }

    fn write(&self, out: &mut String, lang: &str, args: &dyn Fn(&str) -> Option<Value>) {
        write_parts(&self.parts, out, lang, args, None);
    }
}

fn collect_part(part: &Part, out: &mut BTreeSet<String>) {
    match part {
        Part::Text(_) | Part::Number => {}
        Part::Arg(name) => {
            out.insert(name.clone());
        }
        Part::Plural { arg, options } => {
            out.insert(arg.clone());
            for (_, inner) in options {
                inner.iter().for_each(|p| collect_part(p, out));
            }
        }
    }
}

/// A value as a message writes it.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.is_finite() => number_text(f),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// A number as a message writes it: whole without decimals, else with at most three,
/// without trailing zeros; a number that rounds to zero has no sign (`-0` is `0`); a number
/// that is not finite is `0`.
pub fn number_text(n: f64) -> String {
    if !n.is_finite() {
        return "0".to_string();
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return crate::hud::unsigned_zero(format!("{n:.0}"));
    }
    let text = format!("{n:.3}");
    crate::hud::unsigned_zero(text.trim_end_matches('0').trim_end_matches('.').to_string())
}

fn write_parts(
    parts: &[Part],
    out: &mut String,
    lang: &str,
    args: &dyn Fn(&str) -> Option<Value>,
    number: Option<&Value>,
) {
    for part in parts {
        match part {
            Part::Text(text) => out.push_str(text),
            Part::Arg(name) => match args(name) {
                Some(value) => out.push_str(&value_text(&value)),
                None => {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
            },
            Part::Number => out.push_str(&number.map_or_else(|| "0".to_string(), value_text)),
            Part::Plural { arg, options } => {
                let value = args(arg).unwrap_or(Value::Null);
                let n = value.as_f64().unwrap_or(0.0);
                let category = plural_category(lang, n);
                let chosen = options
                    .iter()
                    .find(|(c, _)| *c == category)
                    .or_else(|| options.iter().find(|(c, _)| *c == Category::Other));
                if let Some((_, inner)) = chosen {
                    write_parts(inner, out, lang, args, Some(&value));
                }
            }
        }
    }
}

/// The subset's one style.
const STYLE: &str = "plural";

/// Parses parts until the end of the text (`depth` 1) or the `}` that closes the plural
/// option this is in (`close` false means it must end at the end of the text).
#[allow(clippy::too_many_arguments)]
fn parse_parts(
    chars: &[char],
    at: &mut usize,
    lang: &str,
    in_plural: bool,
    depth: usize,
    parts_count: &mut usize,
) -> Result<Vec<Part>, String> {
    let mut parts: Vec<Part> = Vec::new();
    let mut text = String::new();
    let peek = |i: usize| chars.get(i).copied();
    while let Some(c) = peek(*at) {
        match c {
            '\'' => match peek(*at + 1) {
                // A quote before a brace or a hash opens a quoted literal, closed by the
                // next quote (`'{'`); doubled, it is an apostrophe (`''`); alone, it is one too.
                Some('{' | '}' | '#') => {
                    *at += 1;
                    loop {
                        match peek(*at) {
                            Some('\'') if peek(*at + 1) == Some('\'') => {
                                text.push('\'');
                                *at += 2;
                            }
                            Some('\'') => {
                                *at += 1;
                                break;
                            }
                            Some(c) => {
                                text.push(c);
                                *at += 1;
                            }
                            None => {
                                return Err(
                                    "a `'` before a brace opens a quote that is never closed"
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
                Some('\'') => {
                    text.push('\'');
                    *at += 2;
                }
                _ => {
                    text.push('\'');
                    *at += 1;
                }
            },
            '#' if in_plural => {
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                *parts_count += 1;
                parts.push(Part::Number);
                *at += 1;
            }
            '{' => {
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                let part = parse_argument(chars, at, lang, depth, parts_count)?;
                parts.push(part);
            }
            '}' if depth > 1 => break,
            '}' => {
                return Err(format!(
                    "a `}}` at character {} closes nothing; write `'}}'` for a brace",
                    *at + 1
                ));
            }
            c => {
                text.push(c);
                *at += 1;
            }
        }
        if *parts_count > MAX_MESSAGE_PARTS {
            return Err(format!(
                "the message has more than {MAX_MESSAGE_PARTS} placeholders and plural options"
            ));
        }
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    Ok(parts)
}

/// What is left of `chars` from `at`: a slice, or the error of a placeholder never closed.
fn rest(chars: &[char], at: usize) -> Result<&[char], String> {
    chars
        .get(at..)
        .ok_or_else(|| "a `{` is never closed".to_string())
}

/// Parses `{...}` from `at` (on its `{`).
fn parse_argument(
    chars: &[char],
    at: &mut usize,
    lang: &str,
    depth: usize,
    parts_count: &mut usize,
) -> Result<Part, String> {
    *at += 1; // the `{`
    let name_end = rest(chars, *at)?
        .iter()
        .position(|c| matches!(c, ',' | '}'))
        .ok_or("a `{` is never closed")?;
    let name: String = rest(chars, *at)?.iter().take(name_end).collect();
    let name = name.trim();
    check_name(name)?;
    *at += name_end;
    let Some(c) = chars.get(*at).copied() else {
        return Err("a `{` is never closed".to_string());
    };
    if c == '}' {
        *at += 1;
        *parts_count += 1;
        return Ok(Part::Arg(name.to_string()));
    }
    // `{name, style, ...}`
    *at += 1;
    let style_end = rest(chars, *at)?
        .iter()
        .position(|c| matches!(c, ',' | '}'))
        .ok_or("a `{` is never closed")?;
    let style: String = rest(chars, *at)?.iter().take(style_end).collect();
    *at += style_end;
    if style.trim() != STYLE {
        return Err(format!(
            "the style {:?} is not in the subset; a placeholder is {{name}} or {{name, plural, \
             one {{...}} other {{...}}}}",
            style.trim()
        ));
    }
    if chars.get(*at) != Some(&',') {
        return Err(format!(
            "`{name}, {STYLE}` is followed by the options: `{name}, plural, one {{...}} \
             other {{...}}`"
        ));
    }
    if depth > MAX_PLURAL_DEPTH {
        return Err(format!("plurals are nested deeper than {MAX_PLURAL_DEPTH}"));
    }
    *at += 1;
    let mut options: Vec<(Category, Vec<Part>)> = Vec::new();
    loop {
        skip_space(chars, at);
        let word_end = rest(chars, *at)?
            .iter()
            .position(|c| matches!(c, '{' | '}'))
            .ok_or("a plural's options never end; close them with `}`")?;
        let word: String = rest(chars, *at)?.iter().take(word_end).collect();
        let word = word.trim().to_string();
        if word.is_empty() && chars.get(*at) == Some(&'}') && options.is_empty() {
            return Err(format!(
                "`{name}, plural,` lists no options; give `other {{...}}` at least"
            ));
        }
        if word.starts_with('=') {
            return Err(format!(
                "`{word}` is an exact match, which is not in the subset; the options are the \
                 plural categories {}",
                categories(lang)
                    .iter()
                    .map(|c| c.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let Some(category) = Category::parse(&word) else {
            return Err(format!(
                "`{word}` is not a plural category; they are {}",
                Category::NAMES.join(", ")
            ));
        };
        if !categories(lang).contains(&category) {
            return Err(format!(
                "`{}` is not a category the language `{lang}` has; it has {}",
                category.name(),
                categories(lang)
                    .iter()
                    .map(|c| c.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if options.iter().any(|(c, _)| *c == category) {
            return Err(format!("the option `{}` is given twice", category.name()));
        }
        *at += word_end;
        if chars.get(*at) != Some(&'{') {
            return Err(format!(
                "the option `{}` is followed by its text in braces: `{} {{...}}`",
                category.name(),
                category.name()
            ));
        }
        *at += 1;
        *parts_count += 1;
        let inner = parse_parts(chars, at, lang, true, depth + 1, parts_count)?;
        if chars.get(*at) != Some(&'}') {
            return Err(format!(
                "the text of the option `{}` is never closed; end it with `}}`",
                category.name()
            ));
        }
        *at += 1;
        options.push((category, inner));
        skip_space(chars, at);
        if chars.get(*at) == Some(&'}') {
            *at += 1;
            break;
        }
    }
    if !options.iter().any(|(c, _)| *c == Category::Other) {
        return Err("a plural needs an `other` option: the one every number can fall in".into());
    }
    Ok(Part::Plural {
        arg: name.to_string(),
        options,
    })
}

fn skip_space(chars: &[char], at: &mut usize) {
    while chars.get(*at).is_some_and(|c| c.is_whitespace()) {
        *at += 1;
    }
}

/// Whether `name` is a placeholder's name: 1 to [`MAX_NAME_CHARS`] ASCII letters, digits
/// and `_`.
pub fn is_placeholder_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_CHARS
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A placeholder's name: 1 to [`MAX_NAME_CHARS`] ASCII letters, digits and `_`.
fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > MAX_NAME_CHARS {
        return Err("a placeholder's name is 1 to 64 characters".to_string());
    }
    if !is_placeholder_name(name) {
        return Err(format!(
            "`{name}` is not a placeholder's name; it is 1 to {MAX_NAME_CHARS} ASCII letters, \
             digits and `_`"
        ));
    }
    Ok(())
}

/// A text by key as a command's parameter gives it: `{"key": "...", "args": {...}}`, every
/// argument a plain value (a binding is the HUD's, not a command's). `Ok(None)` for a literal
/// string; the error says what is wrong and what is allowed.
pub fn keyed(value: &Value) -> Result<Option<(String, Args)>, String> {
    match value {
        Value::String(_) => Ok(None),
        Value::Object(map) => {
            if let Some(unknown) = map.keys().find(|k| *k != "key" && *k != "args") {
                return Err(format!(
                    "`{unknown}` is not a field of a text by key; the fields are key and args"
                ));
            }
            let key = map
                .get("key")
                .and_then(Value::as_str)
                .filter(|k| is_key(k))
                .ok_or_else(|| {
                    format!(
                        "`key` is {}; it is a plain key: 1 to {MAX_KEY_CHARS} ASCII letters, \
                         digits, `.`, `_`, `-` and `:`, like \"notice.message\"",
                        map.get("key")
                            .map_or("missing".to_string(), |v| { format!("{v:.0}") })
                    )
                })?
                .to_string();
            let mut args = Vec::new();
            if let Some(given) = map.get("args").filter(|v| !v.is_null()) {
                let Value::Object(given) = given else {
                    return Err(
                        "`args` must be an object from a placeholder's name to its value, like \
                         {\"count\": 3}"
                            .to_string(),
                    );
                };
                if given.len() > MAX_ARGS {
                    return Err(format!("`args` names more than {MAX_ARGS} arguments"));
                }
                for (name, v) in given {
                    if !is_placeholder_name(name) {
                        return Err(format!(
                            "`args.{name}` is not a placeholder's name; it is 1 to \
                             {MAX_NAME_CHARS} ASCII letters, digits and `_`"
                        ));
                    }
                    if v.is_object() || v.is_array() {
                        return Err(format!(
                            "`args.{name}` must be a value (text, a number or true or false), \
                             not {}",
                            if v.is_array() { "a list" } else { "an object" }
                        ));
                    }
                    args.push((name.clone(), v.clone()));
                }
            }
            Ok(Some((key, args)))
        }
        _ => Err(format!(
            "it must be text or {{\"key\": \"...\", \"args\": {{...}}}}, not {}",
            match value {
                Value::Null => "null".to_string(),
                Value::Bool(b) => format!("true or false ({b})"),
                Value::Number(n) => format!("a number ({n})"),
                Value::Array(_) => "a list".to_string(),
                _ => "that".to_string(),
            }
        )),
    }
}

/// Most arguments a keyed text names.
pub const MAX_ARGS: usize = 8;

/// The arguments of a text by key: a placeholder's name to its value.
pub type Args = Vec<(String, Value)>;

/// A translator over a catalog and one language, owned: what a host hands a picture's frame
/// (the renderer keeps it) and what a tool resolves with, where the session's own [`Translate`]
/// cannot go.
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogTexts {
    /// The catalog: the engine's strings under the packs'.
    pub catalog: Catalog,
    /// The language, a tag.
    pub lang: String,
}

impl Default for CatalogTexts {
    /// The engine's own strings, in `en`.
    fn default() -> CatalogTexts {
        CatalogTexts {
            catalog: Catalog::engine(),
            lang: REFERENCE.to_string(),
        }
    }
}

impl Translate for CatalogTexts {
    fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
        self.catalog
            .text(&self.lang, key, &|name| {
                args.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| v.clone())
            })
            .0
    }
}

/// How a key of the language files becomes text, in the language in use: what the engine
/// hands the HUD's evaluation and the screens' views ([`crate::hud::Words::resolve`]).
pub trait Translate {
    /// The text of `key` with `args`, in the language in use and through the fallback chain;
    /// never a panic, and the key itself when nothing has it.
    fn text(&self, key: &str, args: &[(&str, Value)]) -> String;
}

/// A translator over a catalog and one language, for a test or a tool.
impl Translate for (&Catalog, String) {
    fn text(&self, key: &str, args: &[(&str, Value)]) -> String {
        let (catalog, lang) = self;
        catalog
            .text(lang, key, &|name| {
                args.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| v.clone())
            })
            .0
    }
}

/// Formats the message `text` of `lang` with `args`: [`Message::parse`] then
/// [`Message::format`]. A message that does not read is given back as it is, so a text is
/// never lost; the file's parse reports it beforehand.
pub fn format_str(text: &str, lang: &str, args: &dyn Fn(&str) -> Option<Value>) -> String {
    match Message::parse(text, lang) {
        Ok(message) => message.format(lang, args),
        Err(_) => text.to_string(),
    }
}

// ------------------------------------------------------------------------- files and catalogs

/// The texts of one language, as a file gives them: a flat map from a key to its message.
#[derive(Clone, Debug, PartialEq)]
pub struct LangFile {
    /// The language tag, canonical (`nl-BE`).
    pub lang: String,
    /// The messages by key.
    pub messages: BTreeMap<String, String>,
}

/// The key under which a language file gives the language's own name (`Nederlands (België)`),
/// which a menu lists it by.
pub const OWN_NAME_KEY: &str = "language.name";

/// Whether `key` is a key as this engine reads one: 1 to [`MAX_KEY_CHARS`] ASCII letters,
/// digits, `.`, `_`, `-`, `:` and `[`/`]`, not starting with a dot or a colon.
pub fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_KEY_CHARS
        && !key.starts_with('.')
        && !key.contains("..")
        && key.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':' | b'[' | b']')
        })
}

impl LangFile {
    /// Reads and checks a language file (`file` names it in errors): its version, its `lang`
    /// (a language tag), and every message, checked to read in that language. An error names
    /// the file and, for a message, its key (`messages["hud.rounds"]`), with what is allowed.
    pub fn parse(text: &str, file: &str) -> Result<LangFile, ProjectError> {
        let mut value: Value = serde_json::from_str(text).map_err(|e| {
            ProjectError::in_file(
                file,
                format!("not valid JSON: {e}; a language file is an object"),
            )
        })?;
        let Value::Object(map) = &mut value else {
            return Err(ProjectError::in_file(
                file,
                "a language file is an object: {\"gamecraft_lang\": 1, \"lang\": \"nl-BE\", \
                 \"messages\": {\"key\": \"text\"}}",
            ));
        };
        LANG_FORMAT
            .read(map)
            .map_err(|e| ProjectError::in_file(file, e))?;
        if text.len() > MAX_LANG_BYTES {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "the file is {} bytes; a language file is at most {MAX_LANG_BYTES}",
                    text.len()
                ),
            ));
        }
        if let Some(unknown) = map
            .keys()
            .find(|k| ![LANG_KEY, "lang", "messages"].contains(&k.as_str()))
        {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "{unknown}: is not a field of a language file; the fields are \
                     {LANG_KEY}, lang and messages"
                ),
            ));
        }
        let tag = match map.get("lang").and_then(Value::as_str) {
            Some(tag) if is_language_tag(tag) => canonical_tag(tag),
            Some(tag) => {
                return Err(ProjectError::in_file(
                    file,
                    format!(
                        "lang is {tag:?}; it is a language tag: 2 to 8 letters for the \
                         language, then `en`, `nl-BE` or `zh-Hans-CN`"
                    ),
                ));
            }
            None => {
                return Err(ProjectError::in_file(
                    file,
                    "lang is missing; it is the language tag of the file, like \"nl-BE\"",
                ));
            }
        };
        let messages = match map.get("messages") {
            Some(Value::Object(messages)) => messages,
            Some(other) => {
                return Err(ProjectError::in_file(
                    file,
                    format!(
                        "messages must be an object from a key to its text, got {}",
                        crate::hud::shown(other)
                    ),
                ));
            }
            None => {
                return Err(ProjectError::in_file(
                    file,
                    "messages is missing; it is the object from a key to its text",
                ));
            }
        };
        if messages.len() > MAX_MESSAGES {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "messages lists {} keys; a language file has at most {MAX_MESSAGES}",
                    messages.len()
                ),
            ));
        }
        let mut out = BTreeMap::new();
        for (key, text) in messages {
            let at = format!("messages[{key:?}]");
            if !is_key(key) {
                return Err(ProjectError::in_file(
                    file,
                    format!(
                        "{at}: the key is not a plain key: 1 to {MAX_KEY_CHARS} ASCII letters, \
                         digits, `.`, `_`, `-` and `:`"
                    ),
                ));
            }
            let Some(text) = text.as_str() else {
                return Err(ProjectError::in_file(
                    file,
                    format!(
                        "{at}: must be text, got {}; a message is a string",
                        crate::hud::shown(text)
                    ),
                ));
            };
            if let Err(why) = Message::parse(text, &tag) {
                return Err(ProjectError::in_file(file, format!("{at}: {why}")));
            }
            out.insert(key.clone(), text.to_string());
        }
        Ok(LangFile {
            lang: tag,
            messages: out,
        })
    }

    /// The placeholders each message reads, by key.
    pub fn placeholders(&self) -> BTreeMap<&str, BTreeSet<String>> {
        self.messages
            .iter()
            .filter_map(|(key, text)| {
                Message::parse(text, &self.lang)
                    .ok()
                    .map(|m| (key.as_str(), m.placeholders()))
            })
            .collect()
    }

    /// The file as text, as an export writes one beside a world file (`docs/design/locale.md`,
    /// *A bundle*): pretty, the version key first, the messages by key, a newline at the end.
    /// `file` names it in the error when the texts are not a language file's: more than
    /// [`MAX_MESSAGES`] messages, or more than [`MAX_LANG_BYTES`] bytes (the layered texts of
    /// many packs can be); what is written is read back before it is given, so the engine
    /// reads what this wrote.
    pub fn to_text(&self, file: &str) -> Result<String, ProjectError> {
        if self.messages.len() > MAX_MESSAGES {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "messages list {} keys; a language file has at most {MAX_MESSAGES}",
                    self.messages.len()
                ),
            ));
        }
        #[derive(serde::Serialize)]
        struct Written<'a> {
            gamecraft_lang: u32,
            lang: &'a str,
            messages: &'a BTreeMap<String, String>,
        }
        let text = crate::text::pretty_typed(&Written {
            gamecraft_lang: LANG_VERSION,
            lang: &self.lang,
            messages: &self.messages,
        })?;
        if text.len() > MAX_LANG_BYTES {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "the file is {} bytes; a language file is at most {MAX_LANG_BYTES}",
                    text.len()
                ),
            ));
        }
        LangFile::parse(&text, file)?;
        Ok(text)
    }
}

/// The texts of one language as the layers give it together: a key to its message.
pub type Table = BTreeMap<String, String>;

/// The language files of the packs `packs` (each the tables of one pack, in load order)
/// layered: a language tag to its texts, a later pack's key overriding an earlier one's, as
/// [`Catalog::table`] layers them. The engine's own strings are not among them: they are the
/// engine's, not a file's. What an export writes beside a world file, one file a language.
pub fn packs_layered(packs: &[BTreeMap<String, Table>]) -> BTreeMap<String, Table> {
    let mut out: BTreeMap<String, Table> = BTreeMap::new();
    for pack in packs {
        for (tag, table) in pack {
            out.entry(tag.clone())
                .or_default()
                .extend(table.iter().map(|(key, text)| (key.clone(), text.clone())));
        }
    }
    out
}

/// The language files of a project: the engine's own and every pack's, layered. A later
/// layer's key overrides an earlier one's, as every layer does; the engine's files are the
/// lowest layer of all.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// The layers in load order: the engine's first, then each pack's.
    pub layers: Vec<BTreeMap<String, Table>>,
}

/// How a text was found for a language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// In the language asked for.
    Language,
    /// In the language without its region or script (`nl` for `nl-BE`).
    LanguageOnly,
    /// In `en`: the language lacks the key.
    English,
    /// The key itself: no language has it.
    Key,
}

impl Fallback {
    /// The name, as a warning and `locale.get` say it.
    pub fn name(self) -> &'static str {
        match self {
            Fallback::Language => "language",
            Fallback::LanguageOnly => "language_only",
            Fallback::English => "en",
            Fallback::Key => "key",
        }
    }

    /// Whether the language asked for lacked the key.
    pub fn is_missing(self) -> bool {
        matches!(self, Fallback::English | Fallback::Key)
    }
}

impl Catalog {
    /// The engine's own strings: its `en` file and every other language it ships, the lowest
    /// layer of every catalog.
    pub fn engine() -> Catalog {
        Catalog {
            layers: vec![engine_tables()],
        }
    }

    /// The layers of the packs of a project, over the engine's: each `pack` is the tables of
    /// one pack in load order (a language tag to its file).
    pub fn of_packs(packs: &[BTreeMap<String, Table>]) -> Catalog {
        let mut catalog = Catalog::engine();
        catalog.layers.extend(packs.iter().cloned());
        catalog
    }

    /// Adds the tables of a pack, over the layers there are.
    pub fn add_pack(&mut self, tables: BTreeMap<String, Table>) {
        self.layers.push(tables);
    }

    /// The texts of `lang` as the layers give it (a later layer's key overrides an earlier
    /// one's); `None` when no layer has that language.
    pub fn table(&self, tag: &str) -> Option<Table> {
        let tag = canonical_tag(tag);
        let mut out: Option<Table> = None;
        for layer in &self.layers {
            if let Some(table) = layer.get(&tag) {
                out.get_or_insert_with(Table::new).extend(table.clone());
            }
        }
        out
    }

    /// The message of `key` in the language `tag` as the layers give it: that of the last
    /// layer that has the key in that language, which is what [`Catalog::table`] holds under
    /// the key, found without making the table. A menu asks for every text it shows with
    /// every frame, and a table of every layer's keys per text cost a paused briefing more
    /// than the world behind it (2026-12-23).
    fn message(&self, tag: &str, key: &str) -> Option<&str> {
        let tag = canonical_tag(tag);
        self.layers
            .iter()
            .rev()
            .find_map(|layer| layer.get(&tag)?.get(key))
            .map(String::as_str)
    }

    /// The languages any layer has, canonical, sorted (`en` before `nl-BE`).
    pub fn languages(&self) -> Vec<String> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        for layer in &self.layers {
            out.extend(layer.keys().cloned());
        }
        out.into_iter().collect()
    }

    /// Each language's own name for itself ([`OWN_NAME_KEY`]), by tag: never another
    /// language's word for it, so one whose files give none is not there.
    pub fn own_names(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (tag, table) in self.layers.iter().flatten() {
            if let Some(name) = table.get(OWN_NAME_KEY) {
                out.insert(tag.clone(), name.clone());
            }
        }
        out
    }

    /// The key `key` for `lang`: the text and how it was found. A language no layer has, or
    /// a key it lacks, falls back to the language alone (`nl` for `nl-BE`), then to `en`,
    /// then to the key itself ([`Fallback`]).
    pub fn text(
        &self,
        lang: &str,
        key: &str,
        args: &dyn Fn(&str) -> Option<Value>,
    ) -> (String, Fallback) {
        let tag = canonical_tag(lang);
        let try_table = |tag: &str| -> Option<String> {
            self.message(tag, key)
                .map(|text| format_str(text, tag, args))
        };
        if let Some(text) = try_table(&tag) {
            return (text, Fallback::Language);
        }
        let language = language_of(&tag).to_string();
        if language != tag
            && let Some(text) = try_table(&language)
        {
            return (text, Fallback::LanguageOnly);
        }
        if tag != REFERENCE
            && let Some(text) = try_table(REFERENCE)
        {
            return (text, Fallback::English);
        }
        (key.to_string(), Fallback::Key)
    }

    /// The texts of `key` in every language, as [`Catalog::text`] finds them.
    pub fn texts(&self, key: &str) -> BTreeMap<String, (String, Fallback)> {
        self.languages()
            .into_iter()
            .map(|lang| {
                let found = self.text(&lang, key, &|_| None);
                (lang, found)
            })
            .collect()
    }

    /// Finds what is wrong with the languages: keys of `en` (the reference) a language
    /// lacks, keys no language's `en` has and nothing uses (`used` names the keys the
    /// project's files use: a HUD profile's, a layout's), and placeholders that differ
    /// between a language and `en` for the same key. `used` also names the engine's own keys,
    /// so that an engine key is never unused.
    pub fn check(&self, used: &BTreeSet<String>) -> Report {
        let reference = self.table(REFERENCE).unwrap_or_default();
        let mut report = Report {
            languages: self.languages(),
            reference: REFERENCE.to_string(),
            missing: Vec::new(),
            unused: Vec::new(),
            placeholders: Vec::new(),
            counts: BTreeMap::new(),
        };
        let reference_placeholders: BTreeMap<&str, BTreeSet<String>> = reference
            .iter()
            .filter_map(|(key, text)| {
                Message::parse(text, REFERENCE)
                    .ok()
                    .map(|m| (key.as_str(), m.placeholders()))
            })
            .collect();
        for lang in &report.languages {
            let Some(table) = self.table(lang) else {
                continue;
            };
            let mut translated = 0;
            for key in reference.keys() {
                if table.contains_key(key) {
                    translated += 1;
                } else {
                    report.missing.push((lang.clone(), key.clone()));
                }
            }
            report
                .counts
                .insert(lang.clone(), (translated, reference.len()));
            for (key, text) in &table {
                let engine_key = self
                    .layers
                    .first()
                    .is_some_and(|engine| engine.values().any(|t| t.contains_key(key)));
                if !reference.contains_key(key) && !used.contains(key) && !engine_key {
                    report.unused.push((lang.clone(), key.clone()));
                }
                if lang == REFERENCE || !reference.contains_key(key) {
                    continue;
                }
                let found = Message::parse(text, lang).map(|m| m.placeholders());
                let expected = reference_placeholders.get(key.as_str());
                if let (Ok(found), Some(expected)) = (found, expected)
                    && found != *expected
                {
                    report.placeholders.push(PlaceholderMismatch {
                        lang: lang.clone(),
                        key: key.clone(),
                        expected: expected.iter().cloned().collect(),
                        found: found.iter().cloned().collect(),
                    });
                }
            }
        }
        report
    }
}

/// The engine's own strings, as the files it ships give them: `en` and `nl-BE`.
pub fn engine_tables() -> BTreeMap<String, Table> {
    let mut out = BTreeMap::new();
    for (text, file) in [
        (include_str!("lang/en.json"), "the engine's en"),
        (include_str!("lang/nl-BE.json"), "the engine's nl-BE"),
    ] {
        // Infallible: the files are the engine's own, compiled in, and a unit test parses them.
        #[allow(clippy::expect_used)]
        let parsed = LangFile::parse(text, file)
            .expect("the engine's own language files are parsed by a unit test");
        out.insert(parsed.lang.clone(), parsed.messages);
    }
    out
}

/// What [`Catalog::check`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The languages the catalog has.
    pub languages: Vec<String>,
    /// The language every key is written for first: `en`.
    pub reference: String,
    /// `(lang, key)`: a key of the reference the language lacks.
    pub missing: Vec<(String, String)>,
    /// `(lang, key)`: a key of the language neither the reference nor a file of the project
    /// uses.
    pub unused: Vec<(String, String)>,
    /// A key whose placeholders differ from the reference's.
    pub placeholders: Vec<PlaceholderMismatch>,
    /// Per language: how many of the reference's keys it has, and how many there are.
    pub counts: BTreeMap<String, (usize, usize)>,
}

/// A key whose placeholders differ between a language and `en`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceholderMismatch {
    /// The language.
    pub lang: String,
    /// The key.
    pub key: String,
    /// The placeholders of `en`.
    pub expected: Vec<String>,
    /// The placeholders of the language.
    pub found: Vec<String>,
}

impl Report {
    /// Whether nothing is wrong.
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.unused.is_empty() && self.placeholders.is_empty()
    }

    /// The findings as sentences, one each, as `project.open` warns with them.
    pub fn sentences(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (lang, key) in &self.missing {
            out.push(format!(
                "locale: the language `{lang}` lacks the key `{key}`; it falls back to \
                 {REFERENCE}"
            ));
        }
        for (lang, key) in &self.unused {
            out.push(format!(
                "locale: the key `{key}` of the language `{lang}` is used by nothing"
            ));
        }
        for p in &self.placeholders {
            out.push(format!(
                "locale: the key `{}` of the language `{}` has the placeholders {} where \
                 {REFERENCE} has {}",
                p.key,
                p.lang,
                list(&p.found),
                list(&p.expected)
            ));
        }
        out
    }

    /// The report as `locale.check` answers it.
    pub fn to_json(&self) -> Value {
        let pair = |(lang, key): &(String, String)| json!({"lang": lang, "key": key});
        json!({
            "languages": self.languages,
            "reference": self.reference,
            "ok": self.is_clean(),
            "missing": self.missing.iter().map(pair).collect::<Vec<_>>(),
            "unused": self.unused.iter().map(pair).collect::<Vec<_>>(),
            "placeholders": self.placeholders.iter().map(|p| json!({
                "lang": p.lang, "key": p.key, "expected": p.expected, "found": p.found,
            })).collect::<Vec<_>>(),
            "complete": self.counts.iter().map(|(lang, (translated, total))| json!({
                "lang": lang, "translated": translated, "total": total,
                "share": if *total == 0 { 1.0 } else { *translated as f64 / *total as f64 },
            })).collect::<Vec<_>>(),
        })
    }
}

/// The names in a list, as a sentence says them.
fn list(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_string()
    } else {
        names
            .iter()
            .map(|n| format!("{{{n}}}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Parses the language files of one pack: `files` are its files by path (as the host read
/// them), and every `lang/<tag>.json` among them is read; an error names the file. The
/// tables by tag. More than [`MAX_LANGS`] files is an error.
pub fn pack_tables(
    files: &BTreeMap<String, String>,
    location: &str,
) -> Result<BTreeMap<String, Table>, ProjectError> {
    let mut paths: Vec<&str> = files
        .keys()
        .map(String::as_str)
        .filter(|p| p.starts_with(&format!("{LANG_DIR}/")) && p.ends_with(".json"))
        .collect();
    paths.sort();
    if paths.len() > MAX_LANGS {
        return Err(ProjectError::in_file(
            location,
            format!("a pack gives at most {MAX_LANGS} language files"),
        ));
    }
    let mut out = BTreeMap::new();
    for path in paths {
        let text = files.get(path).map_or("", String::as_str);
        let file = format!("{location}/{path}");
        let tag = tag_of_file(path).map_err(|what| ProjectError::in_file(&file, what))?;
        let parsed = LangFile::parse(text, &file)?;
        if out.contains_key(&tag) {
            return Err(ProjectError::in_file(
                &file,
                format!("the language `{tag}` is given twice in this pack; keep one file for it"),
            ));
        }
        out.insert(tag, parsed.messages);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    fn args<'a>(pairs: &'a [(&'a str, Value)]) -> impl Fn(&str) -> Option<Value> + 'a {
        move |name: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn language_tags_are_read_and_canonicalised() {
        for tag in [
            "en",
            "nl-BE",
            "zh-Hans-CN",
            "pt-BR",
            "sr-Latn",
            "NL-be",
            "nl_be",
        ] {
            let valid = is_language_tag(tag);
            assert_eq!(valid, !tag.contains('_'), "{tag}");
        }
        assert_eq!(canonical_tag("nl-be"), "nl-BE");
        assert_eq!(canonical_tag("NL_be".replace('_', "-").as_str()), "nl-BE");
        assert_eq!(canonical_tag("zh-hans-cn"), "zh-Hans-CN");
        assert_eq!(canonical_tag("EN"), "en");
        for bad in [
            "",
            "e",
            "en US",
            "-en",
            "english language",
            "en-".to_string().as_str(),
            "123456789",
        ] {
            assert!(!is_language_tag(bad), "{bad:?}");
        }
        assert_eq!(language_of("nl-BE"), "nl");
        assert_eq!(language_of("en"), "en");
        assert_eq!(language_file("nl-BE"), "lang/nl-BE.json");
        assert_eq!(tag_of_file("lang/nl-BE.json").unwrap(), "nl-BE");
        assert!(tag_of_file("hud/nl-BE.json").is_err());
        assert!(tag_of_file("lang/nl_BE.json").is_err());
    }

    #[test]
    fn a_language_file_is_written_as_it_is_read_and_refused_beyond_a_file_s_limits() {
        let file = LangFile::parse(
            r#"{"gamecraft_lang": 1, "lang": "nl-BE", "messages": {"hud.rounds": "Rondes", "pack.b": "B", "pack.a": "A"}}"#,
            "lang/nl-BE.json",
        )
        .unwrap();
        let text = file.to_text("lang/nl-BE.json").unwrap();
        assert_eq!(
            text,
            "{\n  \"gamecraft_lang\": 1,\n  \"lang\": \"nl-BE\",\n  \"messages\": {\n    \
             \"hud.rounds\": \"Rondes\",\n    \"pack.a\": \"A\",\n    \"pack.b\": \"B\"\n  }\n}\n"
        );
        // What is written is what is read: the version key first, the messages by key.
        assert_eq!(LangFile::parse(&text, "lang/nl-BE.json").unwrap(), file);
        // More messages than a file holds (the layered texts of many packs can be): an error
        // naming the file and the limit.
        let many = LangFile {
            lang: "en".into(),
            messages: (0..=MAX_MESSAGES)
                .map(|i| (format!("k{i}"), "x".to_string()))
                .collect(),
        };
        let e = many.to_text("lang/en.json").unwrap_err().to_string();
        assert!(e.contains("lang/en.json"), "{e}");
        assert!(e.contains(&format!("at most {MAX_MESSAGES}")), "{e}");
        // More bytes than a file holds.
        let big = LangFile {
            lang: "en".into(),
            messages: (0..200)
                .map(|i| (format!("k{i}"), "x".repeat(MAX_MESSAGE_CHARS)))
                .collect(),
        };
        let e = big.to_text("lang/en.json").unwrap_err().to_string();
        assert!(e.contains(&format!("at most {MAX_LANG_BYTES}")), "{e}");
        // A text the engine could not read back is refused too.
        let bad = LangFile {
            lang: "en".into(),
            messages: BTreeMap::from([("k".to_string(), "{plural, one {x}}".to_string())]),
        };
        assert!(bad.to_text("lang/en.json").is_err());
    }

    #[test]
    fn the_packs_tables_are_layered_a_later_pack_over_an_earlier_one() {
        let pack = |lang: &str, pairs: &[(&str, &str)]| {
            BTreeMap::from([(
                lang.to_string(),
                pairs
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect::<Table>(),
            )])
        };
        let layered = packs_layered(&[
            pack("en", &[("a", "1"), ("b", "1")]),
            pack("en", &[("b", "2")]),
            BTreeMap::new(),
            pack("en", &[("c", "3")]),
            pack("nl-BE", &[("a", "een")]),
        ]);
        assert_eq!(
            layered.keys().collect::<Vec<_>>(),
            ["en", "nl-BE"],
            "every language any pack gives"
        );
        assert_eq!(layered["en"]["a"], "1");
        assert_eq!(layered["en"]["b"], "2", "the later pack's");
        assert_eq!(layered["en"]["c"], "3");
        assert_eq!(layered["nl-BE"]["a"], "een");
        assert!(packs_layered(&[]).is_empty());
        // Over the engine's own, as a catalog layers them: the same texts as the packs in
        // layers.
        let layers = [
            pack("en", &[("a", "1"), ("hud.dead", "DOOD")]),
            pack("en", &[("a", "2")]),
        ];
        let as_layers = Catalog::of_packs(&layers).table("en").unwrap();
        let as_one = Catalog::of_packs(&[packs_layered(&layers)])
            .table("en")
            .unwrap();
        assert_eq!(as_layers, as_one);
        assert_eq!(as_one["hud.dead"], "DOOD");
        assert_eq!(as_one["a"], "2");
    }

    #[test]
    fn the_system_language_is_read_from_the_locale_variables() {
        let getenv = |name: &str| match name {
            "LANG" => Some("nl_BE.UTF-8".to_string()),
            _ => None,
        };
        assert_eq!(system_language(&getenv), Some("nl-BE".to_string()));
        let getenv = |name: &str| match name {
            "LC_ALL" => Some("C".to_string()),
            "LANG" => Some("fr_FR.UTF-8".to_string()),
            _ => None,
        };
        assert_eq!(system_language(&getenv), Some("fr-FR".to_string()));
        let none = |_: &str| None;
        assert_eq!(system_language(&none), None);
    }

    #[test]
    fn placeholders_format_every_value_and_a_missing_one_stays() {
        let m = Message::parse("{count} rounds for {who}", "en").unwrap();
        assert_eq!(
            m.format("en", &args(&[("count", json!(3)), ("who", json!("Scout"))])),
            "3 rounds for Scout"
        );
        assert_eq!(
            m.format("en", &args(&[("count", json!(2.5))])),
            "2.5 rounds for {who}"
        );
        assert_eq!(
            m.format(
                "en",
                &args(&[("count", json!(2.25)), ("who", json!(Value::Null))])
            ),
            "2.25 rounds for "
        );
        assert_eq!(
            m.format(
                "en",
                &args(&[("count", json!(true)), ("who", json!(false))])
            ),
            "true rounds for false"
        );
        assert_eq!(
            m.placeholders().into_iter().collect::<Vec<_>>(),
            ["count", "who"]
        );
        assert_eq!(number_text(3.0), "3");
        assert_eq!(number_text(-0.0), "0");
        // A number that rounds to zero (three decimals) has no sign either.
        assert_eq!(number_text(-0.0004), "0");
        assert_eq!(number_text(-1e-12), "0");
        assert_eq!(number_text(-0.001), "-0.001");
        assert_eq!(number_text(0.5), "0.5");
        assert_eq!(number_text(1.25), "1.25");
        assert_eq!(number_text(1000.0), "1000");
        assert_eq!(number_text(f64::NAN), "0");
    }

    #[test]
    fn plurals_follow_the_language_and_need_other() {
        let en = Message::parse("{count, plural, one {# round} other {# rounds}}", "en").unwrap();
        assert_eq!(en.format("en", &args(&[("count", json!(1))])), "1 round");
        assert_eq!(en.format("en", &args(&[("count", json!(2))])), "2 rounds");
        assert_eq!(
            en.format("en", &args(&[("count", json!(1.5))])),
            "1.5 rounds"
        );
        let ru = Message::parse(
            "{n, plural, one {# яблоко} few {# яблока} many {# яблок} other {# яблока}}",
            "ru",
        )
        .unwrap();
        for (n, text) in [
            (1.0, "1 яблоко"),
            (2.0, "2 яблока"),
            (5.0, "5 яблок"),
            (21.0, "21 яблоко"),
            (11.0, "11 яблок"),
            (1.5, "1.5 яблока"),
        ] {
            assert_eq!(ru.format("ru", &args(&[("n", json!(n))])), text);
        }
        assert_eq!(plural_category("fr", 0.0), Category::One);
        assert_eq!(plural_category("fr", 1.0), Category::One);
        assert_eq!(plural_category("fr", 2.0), Category::Other);
        assert_eq!(plural_category("ar", 0.0), Category::Zero);
        assert_eq!(plural_category("ar", 2.0), Category::Two);
        assert_eq!(plural_category("ar", 3.0), Category::Few);
        assert_eq!(plural_category("ar", 11.0), Category::Many);
        assert_eq!(plural_category("ar", 100.0), Category::Other);
        assert_eq!(plural_category("ja", 1.0), Category::Other);
        assert_eq!(plural_category("nl", 1.0), Category::One);
        // A category the language lacks, an exact match, a missing other and a lone brace.
        let error = Message::parse("{n, plural, few {x} other {y}}", "en").unwrap_err();
        assert!(
            error.contains("not a category the language `en` has"),
            "{error}"
        );
        let error = Message::parse("{n, plural, =1 {x} other {y}}", "en").unwrap_err();
        assert!(error.contains("exact match"), "{error}");
        let error = Message::parse("{n, plural, one {x}}", "en").unwrap_err();
        assert!(error.contains("needs an `other`"), "{error}");
        let error = Message::parse("{n, select, a {x} other {y}}", "en").unwrap_err();
        assert!(error.contains("select"), "{error}");
        let error = Message::parse("a } brace", "en").unwrap_err();
        assert!(error.contains("closes nothing"), "{error}");
        let error = Message::parse("{n, plural, one {x} other {y}", "en").unwrap_err();
        assert!(error.contains("never end"), "{error}");
    }

    #[test]
    fn quotes_and_hashes_are_icu() {
        let m = Message::parse("It's '{'{count}'}' ''", "en").unwrap();
        assert_eq!(m.format("en", &args(&[("count", json!(1))])), "It's {1} '");
        let m = Message::parse("{n, plural, other {'#' is #}}", "en").unwrap();
        assert_eq!(m.format("en", &args(&[("n", json!(4))])), "# is 4");
        let m = Message::parse("a # outside", "en").unwrap();
        assert_eq!(m.format("en", &args(&[])), "a # outside");
    }

    fn table(pairs: &[(&str, &str)]) -> Table {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// A text is found key by key through the layers, with no table of a language made for
    /// it: for every language and every key the engine and two packs have, it is the very
    /// message the layered table of that language holds.
    #[test]
    fn a_text_is_the_layered_tables_message_found_without_the_table() {
        let mut catalog = Catalog::engine();
        catalog.add_pack(BTreeMap::from([
            ("en".to_string(), table(&[("pack.a", "one"), ("b", "two")])),
            ("nl-BE".to_string(), table(&[("pack.a", "een")])),
        ]));
        catalog.add_pack(BTreeMap::from([
            ("en".to_string(), table(&[("pack.a", "ONE")])),
            ("fr".to_string(), table(&[("b", "deux")])),
        ]));
        let none = |_: &str| None;
        let mut looked = 0;
        for lang in catalog.languages() {
            let layered = catalog.table(&lang).unwrap();
            for (key, message) in &layered {
                assert_eq!(catalog.message(&lang, key), Some(message.as_str()));
                let (text, how) = catalog.text(&lang, key, &none);
                assert_eq!(how, Fallback::Language, "{lang} {key}");
                assert_eq!(text, format_str(message, &lang, &none), "{lang} {key}");
                looked += 1;
            }
            assert_eq!(catalog.message(&lang, "no.such.key"), None);
        }
        assert!(looked > 100, "{looked} texts");
        assert_eq!(catalog.message("tlh", "pack.a"), None);
        // The tag as a file or a setting writes it is the canonical one's.
        assert_eq!(catalog.message("NL-be", "pack.a"), Some("een"));
        assert_eq!(catalog.message("en", "pack.a"), Some("ONE"));
    }

    #[test]
    fn a_later_layer_overrides_an_earlier_key_and_the_engine_is_the_lowest() {
        let mut catalog = Catalog::default();
        catalog.layers.push(BTreeMap::from([(
            "en".to_string(),
            table(&[("a", "one"), ("b", "two")]),
        )]));
        catalog.layers.push(BTreeMap::from([
            ("en".to_string(), table(&[("a", "ONE"), ("c", "three")])),
            ("nl".to_string(), table(&[("a", "een")])),
            ("nl-BE".to_string(), table(&[("c", "drie")])),
        ]));
        assert_eq!(
            catalog.table("en").unwrap(),
            table(&[("a", "ONE"), ("b", "two"), ("c", "three")])
        );
        assert_eq!(catalog.languages(), ["en", "nl", "nl-BE"]);
        assert!(catalog.table("fr").is_none());
        // The fallback chain: the language, the language alone, en, the key itself.
        let none = |_: &str| None;
        assert_eq!(
            catalog.text("nl-BE", "c", &none),
            ("drie".into(), Fallback::Language)
        );
        assert_eq!(
            catalog.text("nl-BE", "a", &none),
            ("een".into(), Fallback::LanguageOnly)
        );
        assert_eq!(
            catalog.text("nl-BE", "b", &none),
            ("two".into(), Fallback::English)
        );
        assert_eq!(
            catalog.text("nl-be", "a", &none),
            ("een".into(), Fallback::LanguageOnly),
            "the tag's case does not matter"
        );
        assert_eq!(
            catalog.text("nl-BE", "zzz", &none),
            ("zzz".into(), Fallback::Key)
        );
        assert_eq!(
            catalog.text("fr", "b", &none),
            ("two".into(), Fallback::English)
        );
        assert_eq!(
            catalog.text("en", "zzz", &none),
            ("zzz".into(), Fallback::Key)
        );
        assert!(Fallback::English.is_missing() && Fallback::Key.is_missing());
        assert!(!Fallback::LanguageOnly.is_missing());
        // The engine's own strings: every language has every key of en.
        let engine = Catalog::engine();
        let en = engine.table("en").unwrap();
        for lang in engine.languages() {
            let table = engine.table(&lang).unwrap();
            assert_eq!(
                table.len(),
                en.len(),
                "{lang} lacks {:?}",
                en.keys()
                    .filter(|k| !table.contains_key(*k))
                    .collect::<Vec<_>>()
            );
        }
        let (text, found) = engine.text(
            "nl-BE",
            "hud.pouch.full_partly",
            &args(&[("value", json!(2)), ("partly", json!(1))]),
        );
        assert_eq!(
            (text, found),
            ("2 VOL, 1 DEELS GEBRUIKT".to_string(), Fallback::Language)
        );
        let (text, found) = engine.text("de", "menu.resume", &|_| None);
        assert_eq!((text, found), ("Resume".to_string(), Fallback::English));
    }

    #[test]
    fn a_language_file_is_checked_and_its_errors_name_the_file_and_the_key() {
        let file = LangFile::parse(
            r#"{"gamecraft_lang": 1, "lang": "nl-be", "messages": {"a.b": "Eén {n}", "c": "{n, plural, one {#} other {#}}"}}"#,
            "pack/lang/nl-be.json",
        )
        .unwrap();
        assert_eq!(file.lang, "nl-BE");
        assert_eq!(file.messages["a.b"], "Eén {n}");
        assert_eq!(
            file.placeholders()["a.b"],
            ["n"].into_iter().map(str::to_string).collect()
        );
        for (text, expect) in [
            (
                r#"{"lang": "nl-BE", "messages": {"k": "a }"}}"#,
                "messages[\"k\"]: a `}` at character 3 closes nothing",
            ),
            (
                r#"{"lang": "nl-BE", "messages": {"k": "{n, select, a {x} other {y}}"}}"#,
                "messages[\"k\"]: the style \"select\"",
            ),
            (
                r#"{"lang": "nl-BE", "messages": {"k": "{n, plural, few {x} other {y}}"}}"#,
                "is not a category the language `nl-BE` has",
            ),
            (r#"{"lang": "nl_BE", "messages": {}}"#, "lang is \"nl_BE\""),
            (r#"{"messages": {}}"#, "lang is missing"),
            (r#"{"lang": "en"}"#, "messages is missing"),
            (
                r#"{"lang": "en", "messages": []}"#,
                "messages must be an object",
            ),
            (
                r#"{"lang": "en", "messages": {"k": 3}}"#,
                "messages[\"k\"]: must be text",
            ),
            (
                r#"{"lang": "en", "messages": {"bad key": "x"}}"#,
                "messages[\"bad key\"]: the key is not a plain key",
            ),
            (
                r#"{"lang": "en", "messages": {}, "extra": 1}"#,
                "extra: is not a field of a language file",
            ),
            (
                r#"{"gamecraft_lang": 9, "lang": "en", "messages": {}}"#,
                "gamecraft_lang",
            ),
            ("[]", "a language file is an object"),
            ("{", "not valid JSON"),
        ] {
            let error = LangFile::parse(text, "pack/lang/x.json")
                .unwrap_err()
                .to_string();
            assert!(error.contains("pack/lang/x.json"), "{error}");
            assert!(error.contains(expect), "{text}: {error}");
        }
    }

    #[test]
    fn a_check_finds_missing_unused_and_mismatched_keys() {
        let mut catalog = Catalog::default();
        catalog.layers.push(BTreeMap::from([(
            "en".to_string(),
            table(&[("a", "A"), ("b", "{n} things"), ("dead", "DEAD")]),
        )]));
        catalog.layers.push(BTreeMap::from([
            (
                "nl".to_string(),
                table(&[("a", "een"), ("b", "{n} dingen")]),
            ),
            (
                "fr".to_string(),
                table(&[("b", "{m} choses"), ("only.fr", "seulement")]),
            ),
        ]));
        let mut used = BTreeSet::new();
        used.insert("a".to_string());
        used.insert("dead".to_string());
        let report = catalog.check(&used);
        assert_eq!(report.reference, "en");
        assert_eq!(
            report.missing,
            [
                ("fr".to_string(), "a".to_string()),
                ("fr".to_string(), "dead".to_string()),
                ("nl".to_string(), "dead".to_string()),
            ]
        );
        assert_eq!(report.unused, [("fr".to_string(), "only.fr".to_string())]);
        assert_eq!(
            report.placeholders,
            [PlaceholderMismatch {
                lang: "fr".to_string(),
                key: "b".to_string(),
                expected: vec!["n".to_string()],
                found: vec!["m".to_string()],
            }]
        );
        assert_eq!(report.counts["fr"], (1, 3));
        assert!(!report.is_clean());
        let sentences = report.sentences();
        assert_eq!(sentences.len(), 5, "{sentences:?}");
        assert!(
            sentences[0].contains("the language `fr` lacks the key `a`"),
            "{sentences:?}"
        );
        assert!(sentences[3].contains("is used by nothing"));
        assert!(
            sentences[4].contains("has the placeholders {m} where en has {n}"),
            "{sentences:?}"
        );
        let json = report.to_json();
        assert_eq!(json["ok"], json!(false));
        assert_eq!(json["complete"][1]["share"], json!(1.0 / 3.0));
        // The same files without the problems are clean.
        catalog.layers.pop();
        let clean = catalog.check(&BTreeSet::new());
        assert!(clean.is_clean(), "{clean:?}");
    }

    #[test]
    fn a_packs_language_files_are_read_by_their_names() {
        let files = BTreeMap::from([
            (
                "lang/en.json".to_string(),
                r#"{"lang": "en", "messages": {"a": "A"}}"#.to_string(),
            ),
            (
                "lang/nl-BE.json".to_string(),
                r#"{"lang": "nl-BE", "messages": {"a": "een"}}"#.to_string(),
            ),
            ("hud/x.json".to_string(), "{}".to_string()),
        ]);
        let tables = pack_tables(&files, "pack").unwrap();
        assert_eq!(tables.len(), 2);
        assert_eq!(tables["nl-BE"]["a"], "een");
        let bad = BTreeMap::from([("lang/nl_BE.json".to_string(), "{}".to_string())]);
        let error = pack_tables(&bad, "pack").unwrap_err().to_string();
        assert!(
            error.contains("pack/lang/nl_BE.json") && error.contains("not a language file"),
            "{error}"
        );
        let twice = BTreeMap::from([
            (
                "lang/nl-BE.json".to_string(),
                r#"{"lang": "nl-BE", "messages": {}}"#.to_string(),
            ),
            (
                "lang/nl-be.json".to_string(),
                r#"{"lang": "nl-BE", "messages": {}}"#.to_string(),
            ),
        ]);
        let error = pack_tables(&twice, "pack").unwrap_err().to_string();
        assert!(error.contains("given twice"), "{error}");
    }
}

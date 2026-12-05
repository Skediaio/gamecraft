//! The versions of the documents GameCraft reads and writes (`docs/design/formats.md`).
//!
//! Every text document names its kind and its format version in one key, written first:
//! `"gamecraft": 1` in a `.gamecraft` document, `"gamecraft_world": 1` in a project's
//! `world.json`, `"gamecraft_pack": 1` in a `pack.json`. A [`Format`] says which key, which
//! version this engine reads and writes, and how a document of an older version becomes one
//! of the current version: one pure function per step ([`Step`]), run in order when the
//! document is read and never when it is written, so a file is saved in the current version
//! only when the user saves it. A document of a newer version is refused whole, with a
//! sentence that names both versions and this engine's ([`VersionError`]): nothing of it is
//! read, so nothing of it is lost silently.
//!
//! A document without the key is version 1. A new optional key does not move the version: a
//! document that does not use it keeps its text and its state hash, and an earlier engine
//! refuses the file on the unknown key, which its error says may come from a newer engine
//! ([`with_unknown_key_hint`]). The version moves when a document of the old layout would be
//! misread: a key renamed, removed or given another meaning.

use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::fmt;

/// This engine's version: the workspace version in `Cargo.toml`. A file of a newer format
/// version is refused by naming it, so the sentence says which engine wrote the file.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the error on a key a document does not have adds: the key is a misspelling, or the
/// file was written by a newer engine, since version 1 is a family of layouts that differ
/// by optional keys.
pub const UNKNOWN_KEY_HINT: &str = concat!(
    "a key this engine does not know is a misspelling, or was written by a newer engine ",
    "(this is GameCraft ",
    env!("CARGO_PKG_VERSION"),
    ")"
);

/// Longest excerpt of a value that is not a version number, quoted in an error, in
/// characters.
pub const MAX_EXCERPT_CHARS: usize = 40;

/// One step: the document of version `n` as the document of version `n + 1`. It changes
/// only `doc`, and its error says what in the document cannot be brought up.
pub type Step = fn(&mut Map<String, Value>) -> Result<(), String>;

/// The value of a version key as a typed reader's probe holds it: `Some` of what the key holds
/// when the document has it, `null` included, which is not a version ([`Format::check`]);
/// `None` when it has not. A probe field is written
/// `#[serde(default, deserialize_with = "gamecraft_world::format::present")] key: Option<Value>`:
/// without `deserialize_with`, serde reads an explicit `null` as `None` too, and a document
/// that says `null` is not a document without the key.
pub fn present<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// The format of one kind of document: the key that holds its version, the version this
/// engine reads and writes, and the steps from older versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// What the document is, for errors: `the world document`.
    pub kind: &'static str,
    /// The key that holds the version, written first: `gamecraft`.
    pub key: &'static str,
    /// The version this engine reads and writes.
    pub current: u32,
    /// The steps from older versions, in order: `steps[i]` takes a document of version
    /// [`Format::oldest`] `+ i` to the next one. Empty while every document written is of
    /// the current version.
    pub steps: &'static [Step],
}

/// What a document's version is to this engine ([`Format::check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// The version this engine reads and writes: nothing to bring up.
    Current,
    /// An older version, which [`Format::migrate`] brings up when the document is read.
    Older(u32),
}

/// Why a document's version cannot be read, or its document brought up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionError {
    kind: &'static str,
    key: &'static str,
    current: u32,
    oldest: u32,
    problem: Problem,
}

/// Which problem [`VersionError`] reports.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Problem {
    /// A version above the one this engine reads: a newer engine wrote the file.
    Newer { found: u32 },
    /// A version below the first one a step starts from.
    TooOld { found: u32 },
    /// Not a version number: the value as JSON text, cut to [`MAX_EXCERPT_CHARS`].
    NotAVersion { excerpt: String },
    /// A step could not bring the document up.
    Step { from: u32, message: String },
}

impl Format {
    /// The oldest version [`Format::migrate`] brings up to [`Format::current`]: the version
    /// the first step starts from.
    pub fn oldest(&self) -> u32 {
        self.current
            .saturating_sub(u32::try_from(self.steps.len()).unwrap_or(u32::MAX))
    }

    /// What the version key of a document says to this engine: `found` is what the key
    /// holds, `None` when the document has no such key (version 1). The version is read
    /// before anything else of the document, so a document of another version is reported
    /// as such, never as a list of unknown keys.
    pub fn check(&self, found: Option<&Value>) -> Result<Read, VersionError> {
        let version = match found {
            None => 1,
            Some(value) => {
                let Some(n) = value.as_u64() else {
                    return Err(self.error(Problem::NotAVersion {
                        excerpt: excerpt(value),
                    }));
                };
                let Ok(version) = u32::try_from(n) else {
                    return Err(self.error(Problem::NotAVersion {
                        excerpt: excerpt(value),
                    }));
                };
                version
            }
        };
        match version.cmp(&self.current) {
            Ordering::Equal => Ok(Read::Current),
            Ordering::Greater => Err(self.error(Problem::Newer { found: version })),
            Ordering::Less if version < self.oldest() => {
                Err(self.error(Problem::TooOld { found: version }))
            }
            Ordering::Less => Ok(Read::Older(version)),
        }
    }

    /// Brings a document of version `from` to [`Format::current`]: the steps from `from`
    /// on, in order, then the version key set to the current version. `from` is what
    /// [`Format::check`] said of the document ([`Read::Older`]).
    pub fn migrate(&self, doc: &mut Map<String, Value>, from: u32) -> Result<(), VersionError> {
        if from > self.current {
            return Err(self.error(Problem::Newer { found: from }));
        }
        let oldest = self.oldest();
        if from < oldest {
            return Err(self.error(Problem::TooOld { found: from }));
        }
        let skip = usize::try_from(from - oldest).unwrap_or(usize::MAX);
        for (i, step) in self.steps.iter().enumerate().skip(skip) {
            let at = oldest.saturating_add(u32::try_from(i).unwrap_or(u32::MAX));
            step(doc).map_err(|message| self.error(Problem::Step { from: at, message }))?;
        }
        self.stamp(doc);
        Ok(())
    }

    /// [`Format::check`] of the version key of `doc`, then [`Format::migrate`] when the
    /// document is of an older version: after it `doc` is of the current version and its
    /// key says so.
    pub fn read(&self, doc: &mut Map<String, Value>) -> Result<Read, VersionError> {
        let read = self.check(doc.get(self.key))?;
        if let Read::Older(from) = read {
            self.migrate(doc, from)?;
        } else {
            self.stamp(doc);
        }
        Ok(read)
    }

    /// Sets the version key of `doc` to the version this engine writes.
    fn stamp(&self, doc: &mut Map<String, Value>) {
        doc.insert(self.key.to_string(), Value::from(self.current));
    }

    fn error(&self, problem: Problem) -> VersionError {
        VersionError {
            kind: self.kind,
            key: self.key,
            current: self.current,
            oldest: self.oldest(),
            problem,
        }
    }
}

/// `value` as JSON text, cut to [`MAX_EXCERPT_CHARS`].
fn excerpt(value: &Value) -> String {
    value.to_string().chars().take(MAX_EXCERPT_CHARS).collect()
}

/// A parser's message about a document, followed by [`UNKNOWN_KEY_HINT`] when it reports a
/// key the document does not have (serde: ``unknown field `x`, expected ...``), else as it
/// is.
pub fn with_unknown_key_hint(message: impl AsRef<str>) -> String {
    let message = message.as_ref();
    if message.contains("unknown field `") {
        format!("{message}; {UNKNOWN_KEY_HINT}")
    } else {
        message.to_string()
    }
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (key, kind) = (self.key, self.kind);
        match &self.problem {
            Problem::Newer { found } => write!(
                f,
                "{key} (the format version of {kind}) is {found}; this engine reads version {} \
                 only (GameCraft {ENGINE_VERSION}), so a newer engine wrote the file: update \
                 GameCraft to read it",
                self.current
            ),
            Problem::TooOld { found } => write!(
                f,
                "{key} (the format version of {kind}) is {found}; versions start at {}, and \
                 this engine reads version {} only",
                self.oldest, self.current
            ),
            Problem::NotAVersion { excerpt } => write!(
                f,
                "{key} (the format version of {kind}) is {excerpt}; it must be a whole number, \
                 1 to {}, and this engine reads version {} only",
                self.current, self.current
            ),
            Problem::Step { from, message } => write!(
                f,
                "a document cannot be brought from format version {from} to {}: {message}",
                from.saturating_add(1)
            ),
        }
    }
}

impl std::error::Error for VersionError {}

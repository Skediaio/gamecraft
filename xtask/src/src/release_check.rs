//! `cargo xtask release-check <tag> [--main-ref <ref>]`: checks a release tag against the
//! manifest of its commit and prints the release notes (docs/releasing.md).
//!
//! The tag, the manifest and the commits are read by functions of strings, so their unit tests
//! need no git; [`run`] reads a repository.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::process::{Command, Output};

use super::USAGE;

/// A semantic version as a release tag names it. Build metadata is refused: a release tag
/// carries none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// MAJOR.
    pub major: u64,
    /// MINOR.
    pub minor: u64,
    /// PATCH.
    pub patch: u64,
    /// The pre-release without its hyphen (`rc.1`); `None` for a release.
    pub pre: Option<String>,
}

impl Version {
    /// Parses a semantic version (`0.1.0`, `0.1.0-rc.1`).
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = |why: String| {
            format!(
                "`{text}` is not a semantic version (MAJOR.MINOR.PATCH, or with a pre-release as in 0.1.0-rc.1): {why}"
            )
        };
        if text.contains('+') {
            return Err(bad(
                "it carries build metadata (`+`), which a release tag never has".into(),
            ));
        }
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let numbers = core
            .split('.')
            .map(|part| {
                if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(bad(format!("`{part}` is not a number")));
                }
                if part.len() > 1 && part.starts_with('0') {
                    return Err(bad(format!("`{part}` has a leading zero")));
                }
                part.parse::<u64>()
                    .map_err(|_| bad(format!("`{part}` is too large a number")))
            })
            .collect::<Result<Vec<u64>, String>>()?;
        let [major, minor, patch] = match numbers.as_slice() {
            [major, minor, patch] => [*major, *minor, *patch],
            _ if numbers.len() > 3 => {
                return Err(bad(format!("`{core}` has more than three numbers")));
            }
            _ => {
                return Err(bad(format!(
                    "`{core}` is not MAJOR.MINOR.PATCH: {} number(s), three are needed",
                    numbers.len()
                )));
            }
        };
        let pre = match pre {
            None => None,
            Some(pre) => {
                for id in pre.split('.') {
                    if id.is_empty() {
                        return Err(bad(format!(
                            "the pre-release `{pre}` has an empty identifier"
                        )));
                    }
                    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                        return Err(bad(format!(
                            "`{id}` of the pre-release `{pre}` is not a letter, a digit or a hyphen"
                        )));
                    }
                    if id.len() > 1 && id.bytes().all(|b| b.is_ascii_digit()) && id.starts_with('0')
                    {
                        return Err(bad(format!(
                            "`{id}` of the pre-release `{pre}` has a leading zero"
                        )));
                    }
                }
                Some(pre.to_owned())
            }
        };
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// Parses a release tag: `v` and a version, as in `v0.1.0` or `v0.1.0-showcase.8`.
    pub fn parse_tag(tag: &str) -> Result<Self, String> {
        let what = "A release tag is `v` and a semantic version, as in `v0.1.0` or `v0.1.0-rc.1`.";
        let text = tag
            .strip_prefix('v')
            .ok_or_else(|| format!("tag `{tag}` does not start with `v`. {what}"))?;
        Self::parse(text).map_err(|e| format!("tag `{tag}`: {e} {what}"))
    }

    /// Whether the version is a pre-release (it has a suffix, as `0.1.0-rc.1`).
    pub fn is_pre_release(&self) -> bool {
        self.pre.is_some()
    }

    /// The version without its pre-release.
    fn without_pre(&self) -> Self {
        Self {
            pre: None,
            ..self.clone()
        }
    }

    /// The order of SemVer 2.0.0, section 11: a pre-release comes before the release.
    pub fn precedence(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_pre_release(a, b),
            })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

/// Compares two pre-releases identifier by identifier: numbers are lower than words and
/// compare by value, words by characters; the shorter one is lower.
fn compare_pre_release(a: &str, b: &str) -> Ordering {
    let mut a = a.split('.');
    let mut b = b.split('.');
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (numeric(x), numeric(y)) {
                    (true, true) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

fn numeric(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Checks a release tag against `[workspace.package] version`. The tag is that version
/// (`v0.1.0` for `0.1.0`) or a pre-release of it (`v0.1.0-showcase.8` for `0.1.0`); when the
/// manifest is itself a pre-release, the tag must be exactly it. `Err` names the tag to use
/// or the version to set.
pub fn check_tag(tag: &str, manifest: &str) -> Result<(Version, Version), String> {
    let tag_version = Version::parse_tag(tag)?;
    let manifest_version = Version::parse(manifest).map_err(|e| {
        format!("`[workspace.package] version` in Cargo.toml is not a release version: {e}")
    })?;
    let said = if manifest_version.is_pre_release() {
        format!("`[workspace.package] version` in Cargo.toml is the pre-release {manifest_version}")
    } else {
        format!("`[workspace.package] version` in Cargo.toml is {manifest_version}")
    };
    if tag_version.without_pre() != manifest_version.without_pre() {
        return Err(format!(
            "tag `{tag}` is version {tag_version}, but {said}. A tag must be that version: `v{manifest_version}` for the release, or `v{manifest_version}-<label>` for a pre-release of it; or set the manifest to {} and commit that before tagging.",
            tag_version.without_pre()
        ));
    }
    match (&tag_version.pre, &manifest_version.pre) {
        (None, Some(_)) => Err(format!(
            "tag `{tag}` is a release, but {said}. Set the manifest to {tag_version} and commit that before tagging a release, or tag `v{manifest_version}` for the pre-release."
        )),
        (Some(_), Some(_)) if tag_version.pre != manifest_version.pre => Err(format!(
            "tag `{tag}` is the pre-release {tag_version}, but {said}, another pre-release. A pre-release tag is the manifest's own (`v{manifest_version}`) or, when the manifest is a release, any pre-release of it: set the manifest to {} first.",
            tag_version.without_pre()
        )),
        _ => Ok((tag_version, manifest_version)),
    }
}

/// How the workspace pins VisionCraft, read from `[workspace.dependencies]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisioncraftPin {
    /// The `git` URL of the dependency, without a trailing `.git`.
    pub url: Option<String>,
    /// `rev = "..."`: the commit, when it is pinned by one.
    pub rev: Option<String>,
    /// `tag = "..."`: the tag, when it is pinned by one.
    pub tag: Option<String>,
}

impl fmt::Display for VisioncraftPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut said = false;
        if let Some(rev) = &self.rev {
            write!(f, "rev `{rev}`")?;
            said = true;
        }
        if let Some(tag) = &self.tag {
            if said {
                f.write_str(", ")?;
            }
            write!(f, "tag `{tag}`")?;
        }
        if let Some(url) = &self.url {
            write!(f, " in <{url}>")?;
        }
        Ok(())
    }
}

/// What the release notes take from the root manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// `[workspace.package] version`.
    pub version: String,
    /// The pin of the VisionCraft crates (`visioncraft-render`, `visioncraft-flora` and
    /// `visioncraft-core`), which must agree.
    pub visioncraft: VisioncraftPin,
}

/// The crates that pin VisionCraft, which must pin the same revision (AGENTS.md rule 13).
const VISIONCRAFT: [&str; 3] = [
    "visioncraft-render",
    "visioncraft-flora",
    "visioncraft-core",
];

/// The string after `key = "..."` at the start of `text`, or `None`.
fn value(text: &str, key: &str) -> Option<String> {
    let rest = text.trim().strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let value = rest.strip_prefix('"')?;
    let (value, _) = value.split_once('"')?;
    Some(value.to_owned())
}

/// What is between the braces of `name = { ... }` at the start of `line`, or `None`.
fn inline_table<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.trim().strip_prefix(name)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let inside = rest.strip_prefix('{')?;
    let (inside, _) = inside.split_once('}')?;
    Some(inside)
}

/// The table a line starts, as `[workspace.package]` gives `workspace.package`; `None` for
/// any other line.
fn header(line: &str) -> Option<&str> {
    let line = line.trim_start().strip_prefix('[')?;
    let (name, _) = line.split_once(']')?;
    Some(name.trim())
}

/// Reads the workspace's version and its VisionCraft pin from the text of the root
/// `Cargo.toml`. A line of the shape the workspace writes is read; nothing is computed.
pub fn manifest(text: &str) -> Result<Manifest, String> {
    let mut section = "";
    let mut version = None;
    let mut pins: Vec<Option<VisioncraftPin>> = VISIONCRAFT.iter().map(|_| None).collect();
    for line in text.lines() {
        if let Some(name) = header(line) {
            section = name;
        } else if section == "workspace.package" && version.is_none() {
            version = value(line, "version");
        } else if section == "workspace.dependencies" {
            for (pin, name) in pins.iter_mut().zip(VISIONCRAFT) {
                if pin.is_none()
                    && let Some(table) = inline_table(line, name)
                {
                    *pin = Some(pin_of(table, name)?);
                }
            }
        }
    }
    let version = version.ok_or_else(|| {
        "Cargo.toml has no `[workspace.package]` with `version = \"...\"`: a release tag is the workspace's version".to_owned()
    })?;
    Version::parse(&version).map_err(|e| {
        format!("`[workspace.package] version` in Cargo.toml is not a release version: {e}")
    })?;
    let mut pins = pins.into_iter().zip(VISIONCRAFT);
    let (first, first_name) = pins.next().unwrap_or((None, ""));
    let render = first.ok_or_else(|| missing_pin(first_name))?;
    for (pin, name) in pins {
        let pin = pin.ok_or_else(|| missing_pin(name))?;
        if pin != render {
            return Err(format!(
                "`{first_name}` and `{name}` in `[workspace.dependencies]` of Cargo.toml pin \
                 different revisions: {render}; and {pin}. One rev for every VisionCraft crate \
                 (AGENTS.md rule 13)."
            ));
        }
    }
    Ok(Manifest {
        version,
        visioncraft: render,
    })
}

fn missing_pin(name: &str) -> String {
    format!(
        "Cargo.toml has no line for `{name}` in `[workspace.dependencies]`: the release notes name the VisionCraft the binaries were built with"
    )
}

/// The pin in one `visioncraft-* = { .. }` line: by `rev` or by `tag`.
fn pin_of(table: &str, name: &str) -> Result<VisioncraftPin, String> {
    let part = |key: &str| table.split(',').find_map(|part| value(part, key));
    let url = part("git").map(|url| url.strip_suffix(".git").map(str::to_owned).unwrap_or(url));
    let pin = VisioncraftPin {
        url,
        rev: part("rev"),
        tag: part("tag"),
    };
    if pin.rev.is_none() && pin.tag.is_none() {
        return Err(format!(
            "`{name}` in `[workspace.dependencies]` of Cargo.toml pins neither `rev` nor `tag`: the release notes name the VisionCraft the binaries were built with"
        ));
    }
    Ok(pin)
}

/// One commit, as a Conventional Commit is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// The short hash.
    pub hash: String,
    /// The first line of the message.
    pub subject: String,
    /// The type (`feat`, `fix`, ...); `None` when the subject is not a Conventional Commit.
    pub r#type: Option<String>,
    /// The scope in parentheses, when there is one.
    pub scope: Option<String>,
    /// The description after the colon.
    pub description: String,
    /// `!` after the type or scope, or a `BREAKING CHANGE:` footer in the message.
    pub breaking: bool,
}

/// Reads a commit message as a Conventional Commit (`feat(scope)!: description`). A subject
/// that is not one, a merge's for example, gives a commit of no type.
pub fn commit(hash: &str, message: &str) -> Commit {
    let (header, body) = message.split_once('\n').unwrap_or((message, ""));
    let mut breaking = body.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("BREAKING CHANGE:") || line.starts_with("BREAKING-CHANGE:")
    });
    let mut kind = None;
    if let Some((head, description)) = header.split_once(':') {
        let (head, bang) = match head.strip_suffix('!') {
            Some(head) => (head, true),
            None => (head, false),
        };
        breaking |= bang;
        let (r#type, scope) = match head.split_once('(') {
            Some((r#type, rest)) => match rest.strip_suffix(')') {
                Some(scope) if !scope.is_empty() => (r#type, Some(scope)),
                _ => ("", None),
            },
            None => (head, None),
        };
        if !r#type.is_empty()
            && r#type
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            kind = Some((
                r#type.to_owned(),
                scope.map(str::to_owned),
                description.trim().to_owned(),
            ));
        }
    }
    let (r#type, scope, description) = kind.map_or(
        (None, None, String::new()),
        |(r#type, scope, description)| (Some(r#type), scope, description),
    );
    Commit {
        hash: hash.to_owned(),
        subject: header.trim_end().to_owned(),
        r#type,
        scope,
        description,
        breaking,
    }
}

/// The commits of what `git log -z --format=%h%x1f%B` prints: a record ends at a NUL, and
/// its hash comes before the unit separator. A record without a hash is not a commit.
pub fn commits_of(log: &str) -> Vec<Commit> {
    log.split('\0')
        .filter_map(|record| {
            let (hash, message) = record.split_once('\x1f')?;
            let hash = hash.trim();
            if hash.is_empty() {
                return None;
            }
            Some(commit(hash, message))
        })
        .collect()
}

fn count(commits: usize) -> String {
    if commits == 1 {
        "1 commit".to_owned()
    } else {
        format!("{commits} commits")
    }
}

/// `a, b and c`, with a comma before `and` from three on.
fn list(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!(
            "{}, and {last}",
            rest.iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// The release notes of a tag: what it is against the manifest, the commits since
/// `previous` with breaking changes first and features, fixes and performance changes
/// listed, the rest counted, and the VisionCraft pin.
pub fn notes(
    tag: &str,
    manifest: &Version,
    previous: Option<&str>,
    commits: &[Commit],
    pin: &VisioncraftPin,
) -> String {
    let mut out = String::new();
    let tag_version = Version::parse_tag(tag).ok();
    if tag_version.is_some_and(|v| v.is_pre_release()) && !manifest.is_pre_release() {
        out.push_str(&format!("A pre-release of {manifest}.\n\n"));
    }
    let since = match previous {
        Some(previous) => format!("since {previous}"),
        None => "so far".to_owned(),
    };
    if commits.is_empty() {
        out.push_str(&format!("No commits {since}.\n\n"));
    } else {
        out.push_str(&format!("Changes {since}: {}.\n\n", count(commits.len())));
    }
    let section = |out: &mut String, title: &str, entries: Vec<String>| {
        if entries.is_empty() {
            return;
        }
        out.push_str(&format!("### {title}\n"));
        for entry in entries {
            out.push_str("- ");
            out.push_str(&entry);
            out.push('\n');
        }
        out.push('\n');
    };
    let breaking = commits
        .iter()
        .filter(|c| c.breaking)
        .map(|c| format!("`{}` {}", c.hash, c.subject))
        .collect();
    section(&mut out, "Breaking changes", breaking);
    for (kind, title) in [
        ("feat", "Features"),
        ("fix", "Fixes"),
        ("perf", "Performance"),
    ] {
        let entries = commits
            .iter()
            .filter(|c| !c.breaking && c.r#type.as_deref() == Some(kind))
            .map(|c| {
                let text = match &c.scope {
                    Some(scope) => format!("**{scope}**: {}", c.description),
                    None => c.description.clone(),
                };
                format!("{text} (`{}`)", c.hash)
            })
            .collect();
        section(&mut out, title, entries);
    }
    let mut others: BTreeMap<&str, usize> = BTreeMap::new();
    let mut plain = 0;
    for c in commits {
        if c.breaking {
            continue;
        }
        match c.r#type.as_deref() {
            Some("feat" | "fix" | "perf") => {}
            Some(kind) => *others.entry(kind).or_default() += 1,
            None => plain += 1,
        }
    }
    if !others.is_empty() || plain > 0 {
        let mut counted: Vec<(&str, usize)> = others.into_iter().collect();
        counted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let mut parts: Vec<String> = counted
            .iter()
            .map(|(kind, n)| format!("{kind} {n}"))
            .collect();
        if plain > 0 {
            parts.push(format!(
                "{} whose subject is not a Conventional Commit",
                count(plain)
            ));
        }
        out.push_str(&format!("Not listed: {}.\n\n", list(&parts)));
    }
    out.push_str(&format!("### Pins\n- VisionCraft at {pin}\n"));
    out
}

/// The tag of the highest version among `tags`; `None` when none is a release tag.
pub fn latest(tags: impl IntoIterator<Item = String>) -> Option<String> {
    tags.into_iter()
        .filter_map(|tag| Version::parse_tag(&tag).ok().map(|version| (tag, version)))
        .max_by(|a, b| a.1.precedence(&b.1))
        .map(|(tag, _)| tag)
}

/// The ref a release must be on is given in full (`refs/remotes/origin/main`), never as a
/// short name: a tag named `origin/main` could stand in for the branch.
pub fn check_main_ref(main_ref: &str) -> Result<(), String> {
    if main_ref.starts_with("refs/") {
        Ok(())
    } else {
        Err(format!(
            "`--main-ref {main_ref}` is not a full ref: give `refs/heads/main` or `refs/remotes/origin/main`, never a short name, which a tag of the same name could stand in for"
        ))
    }
}

/// The command line of `release-check`: `<tag> [--main-ref <ref>]`. Prints the notes.
pub fn main<I: IntoIterator<Item = String>>(args: I) -> Result<(), String> {
    let mut args = args.into_iter();
    let mut tag = None;
    let mut main_ref = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--main-ref" => {
                let value = args.next().ok_or_else(|| {
                    format!(
                        "{USAGE}\n`--main-ref` needs a ref, as in `--main-ref refs/remotes/origin/main`"
                    )
                })?;
                main_ref = Some(value);
            }
            other if other.starts_with('-') => {
                return Err(format!("{USAGE}\nunknown option `{other}`"));
            }
            other => tag = Some(other.to_owned()),
        }
    }
    let tag =
        tag.ok_or_else(|| format!("{USAGE}\nthe tag is missing, as in `release-check v0.1.0`"))?;
    let notes = run(Path::new("."), &tag, main_ref.as_deref())?;
    print!("{notes}");
    Ok(())
}

/// Checks the tag in the repository at `dir` and returns its notes. Everything is read from
/// git: the manifest of the tagged commit, the tags before it and the commits between. A tag
/// that is not there yet is checked as the tag of `HEAD`, so the notes can be read before
/// tagging. With `main_ref`, a release tag's commit must be an ancestor of that ref; a
/// pre-release's may be on any branch.
pub fn run(dir: &Path, tag: &str, main_ref: Option<&str>) -> Result<String, String> {
    if git_opt(dir, &["rev-parse", "--git-dir"])?.is_none() {
        return Err(format!(
            "{} is not a git repository: release-check reads the tagged commit and its history from git.",
            dir.display()
        ));
    }
    if git_opt(dir, &["check-ref-format", &format!("refs/tags/{tag}")])?.is_none() {
        return Err(format!(
            "tag `{tag}` is not a name git accepts for a tag. A release tag is `v` and a semantic version, as in `v0.1.0` or `v0.1.0-rc.1`."
        ));
    }
    let tagged = git_opt(
        dir,
        &["rev-parse", "-q", "--verify", &format!("refs/tags/{tag}")],
    )?
    .is_some();
    let release_commit = if tagged {
        let kind = git(dir, &["cat-file", "-t", &format!("refs/tags/{tag}")])?;
        if kind.trim() != "tag" {
            return Err(format!(
                "tag `{tag}` is a lightweight tag. A release tag is annotated, with the release title as its message: `git tag -a -f {tag} -m \"GameCraft {tag}\" <commit>`."
            ));
        }
        git(
            dir,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/tags/{tag}^{{commit}}"),
            ],
        )?
        .trim()
        .to_owned()
    } else {
        git_opt(dir, &["rev-parse", "-q", "--verify", "HEAD"])?
            .ok_or_else(|| {
                "this repository has no commit yet: release-check reads the commit a tag names"
                    .to_owned()
            })?
            .trim()
            .to_owned()
    };
    let short = release_commit.get(..7).unwrap_or(&release_commit);
    let text = git(dir, &["show", &format!("{release_commit}:Cargo.toml")])?;
    let manifest = manifest(&text)?;
    let (tag_version, manifest_version) = check_tag(tag, &manifest.version)?;
    let mut on_main = None;
    if let Some(main_ref) = main_ref {
        check_main_ref(main_ref)?;
        if !tag_version.is_pre_release() {
            let main = git_opt(
                dir,
                &["rev-parse", "-q", "--verify", &format!("{main_ref}^{{commit}}")],
            )?
            .ok_or_else(|| {
                format!(
                    "`{main_ref}` is not a ref of this repository, so whether tag `{tag}` is on it cannot be checked: fetch it first (`git fetch origin`), or pass `--main-ref` a full ref that is here"
                )
            })?;
            if !is_ancestor(dir, &release_commit, main.trim())? {
                return Err(format!(
                    "tag `{tag}` is a release, but its commit {short} is not on `{main_ref}`. A release is on main: merge it there first, or tag a pre-release (with a hyphen, as in `v{}-rc.1`), which may be on any branch.",
                    tag_version.without_pre()
                ));
            }
            on_main = Some(main_ref);
        }
    }
    let mut ancestors = Vec::new();
    for name in git(dir, &["tag", "--list", "v*"])?
        .lines()
        .filter(|name| *name != tag)
        .map(str::to_owned)
    {
        if git_opt(
            dir,
            &[
                "merge-base",
                "--is-ancestor",
                &format!("refs/tags/{name}^{{commit}}"),
                &release_commit,
            ],
        )?
        .is_some()
        {
            ancestors.push(name);
        }
    }
    let previous = latest(ancestors);
    let range = match &previous {
        Some(previous) => format!("refs/tags/{previous}^{{commit}}..{release_commit}"),
        None => release_commit.clone(),
    };
    let log = git(
        dir,
        &["log", "--no-merges", "-z", "--format=%h%x1f%B", &range],
    )?;
    let commits = commits_of(&log);
    let commits_said = match &previous {
        Some(previous) => format!("{} since {previous}", count(commits.len())),
        None => format!("{} in all", count(commits.len())),
    };
    if tagged {
        let pre = if tag_version.is_pre_release() {
            format!(", a pre-release of {}", tag_version.without_pre())
        } else {
            String::new()
        };
        eprintln!(
            "release-check: tag `{tag}` is annotated, on commit {short}{pre}; {commits_said}."
        );
    } else {
        eprintln!(
            "release-check: no tag `{tag}` in this repository yet: checked as the tag of HEAD, commit {short}; {commits_said}."
        );
    }
    if let Some(main_ref) = on_main {
        eprintln!("release-check: it is on `{main_ref}`.");
    }
    Ok(notes(
        tag,
        &manifest_version,
        previous.as_deref(),
        &commits,
        &manifest.visioncraft,
    ))
}

/// Starts git in `dir` and waits for it.
fn git_output(dir: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("Could not start `git`: {e}. Is it installed and on PATH?"))
}

/// Runs git in `dir`; `None` when it exits non-zero, else its standard output.
fn git_opt(dir: &Path, args: &[&str]) -> Result<Option<String>, String> {
    let out = git_output(dir, args)?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Whether `commit` is an ancestor of `other`.
fn is_ancestor(dir: &Path, commit: &str, other: &str) -> Result<bool, String> {
    let out = git_output(dir, &["merge-base", "--is-ancestor", commit, other])?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "`git merge-base --is-ancestor {commit} {other}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

/// Runs git in `dir`; `Err` carries git's last line when it fails.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_output(dir, args)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let last = stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("it printed nothing");
        return Err(format!("`git {}` failed: {last}", args.join(" ")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workspace's manifest, as its text is read here.
    const MANIFEST: &str = r#"[workspace]
resolver = "3"
members = ["crates/*", "apps/*", "xtask"]

[workspace.package]
version = "0.1.0" # the release the next tag names
edition = "2024"

[workspace.dependencies]
gamecraft-math = { path = "crates/gamecraft-math" }
visioncraft-render = { git = "https://github.com/Skediaio/visioncraft", rev = "cf8993a3c167b3aaffbe0ad3ae2f68e8e9eaac55" }
visioncraft-flora = { git = "https://github.com/Skediaio/visioncraft", rev = "cf8993a3c167b3aaffbe0ad3ae2f68e8e9eaac55" }
visioncraft-core = { git = "https://github.com/Skediaio/visioncraft", rev = "cf8993a3c167b3aaffbe0ad3ae2f68e8e9eaac55" }
"#;

    /// Ten commits as a release range holds them, newest first.
    fn example() -> Vec<Commit> {
        [
            (
                "abc1234",
                "feat(nav): a navigation mesh of integer voxels in gamecraft-nav",
            ),
            (
                "def5678",
                "feat(engine)!: nav.build, nav.path and nav.info over the navigation mesh",
            ),
            (
                "9ab0c12",
                "fix(merge): the cable is a kind, not the last one; a road's image path is lowercase",
            ),
            (
                "0aa1b23",
                "perf(sim): a road is entered in the index by its segments",
            ),
            (
                "1bb2c34",
                "docs(roadmap): several water surfaces in one picture",
            ),
            (
                "2cc3d45",
                "test(wasmcheck): the navigation mesh of a built world, natively and in wasm",
            ),
            (
                "3dd4e56",
                "ci(release): ship the window binary next to the CLI",
            ),
            ("4ee5f67", "Initial commit"),
            ("5ff6a78", "feat: an entity can be given a name"),
            (
                "6aab7b9",
                "fix: something\n\nBREAKING CHANGE: the world file format",
            ),
        ]
        .iter()
        .map(|(hash, message)| commit(hash, message))
        .collect()
    }

    #[test]
    fn a_tag_is_v_and_a_version() {
        let version = Version::parse_tag("v0.1.0-showcase.8").unwrap();
        assert_eq!(version.to_string(), "0.1.0-showcase.8");
        assert!(version.is_pre_release());
        assert!(!Version::parse_tag("v0.1.0").unwrap().is_pre_release());
        for (tag, why) in [
            ("0.1.0", "does not start with `v`"),
            ("v1", "not MAJOR.MINOR.PATCH"),
            ("v1.2", "not MAJOR.MINOR.PATCH"),
            ("v1.2.3.4", "more than three numbers"),
            ("v01.2.3", "leading zero"),
            ("v1.2.3-", "empty identifier"),
            ("v1.2.3+linux", "build metadata"),
            ("v1.2.3-rc.01", "leading zero"),
            ("v1.2.3-rc..1", "empty identifier"),
            ("v1.2.3-rc_1", "not a letter, a digit or a hyphen"),
            ("v", "not a number"),
            ("vv1.2.3", "not a number"),
        ] {
            let e = Version::parse_tag(tag).unwrap_err();
            assert!(e.contains(&format!("tag `{tag}`")), "{tag}: {e}");
            assert!(e.contains(why), "{tag}: {e}");
            assert!(e.contains("v0.1.0-rc.1"), "{tag}: {e}");
        }
    }

    #[test]
    fn versions_order_as_semver_does() {
        // The order of SemVer 2.0.0, section 11.
        let order = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
        ];
        let versions: Vec<Version> = order.iter().map(|v| Version::parse(v).unwrap()).collect();
        for pair in versions.windows(2) {
            assert_eq!(pair[0].precedence(&pair[1]), Ordering::Less, "{pair:?}");
            assert_eq!(pair[1].precedence(&pair[0]), Ordering::Greater);
        }
        assert_eq!(versions[3].precedence(&versions[3]), Ordering::Equal);
    }

    #[test]
    fn the_tag_is_the_manifest_version_or_a_pre_release_of_it() {
        for (tag, manifest_version) in [
            ("v0.1.0", "0.1.0"),
            ("v0.1.0-showcase.8", "0.1.0"),
            ("v0.1.0-rc.1", "0.1.0-rc.1"),
        ] {
            assert!(
                check_tag(tag, manifest_version).is_ok(),
                "{tag} against {manifest_version}"
            );
        }
        let e = check_tag("v0.2.0", "0.1.0").unwrap_err();
        assert!(
            e.contains("tag `v0.2.0` is version 0.2.0") && e.contains("Cargo.toml is 0.1.0"),
            "{e}"
        );
        assert!(
            e.contains("`v0.1.0`") && e.contains("set the manifest to 0.2.0"),
            "{e}"
        );
        let e = check_tag("v0.1.0", "0.1.0-rc.1").unwrap_err();
        assert!(
            e.contains("is a release")
                && e.contains("pre-release 0.1.0-rc.1")
                && e.contains("tag `v0.1.0-rc.1`"),
            "{e}"
        );
        let e = check_tag("v0.1.0-rc.2", "0.1.0-rc.1").unwrap_err();
        assert!(
            e.contains("0.1.0-rc.2")
                && e.contains("0.1.0-rc.1")
                && e.contains("set the manifest to 0.1.0"),
            "{e}"
        );
        let e = check_tag("v0.1.0-showcase.8", "0.1.0-rc.1").unwrap_err();
        assert!(
            e.contains("`v0.1.0-rc.1`") && e.contains("set the manifest to 0.1.0"),
            "{e}"
        );
        let e = check_tag("v0.1.0", "0.0").unwrap_err();
        assert!(
            e.contains("[workspace.package] version") && e.contains("`0.0`"),
            "{e}"
        );
    }

    #[test]
    fn the_manifest_is_read_from_its_text() {
        let read = manifest(MANIFEST).unwrap();
        assert_eq!(read.version, "0.1.0");
        assert_eq!(
            read.visioncraft,
            VisioncraftPin {
                url: Some("https://github.com/Skediaio/visioncraft".into()),
                rev: Some("cf8993a3c167b3aaffbe0ad3ae2f68e8e9eaac55".into()),
                tag: None,
            }
        );
        let by_tag = MANIFEST.replace(
            "rev = \"cf8993a3c167b3aaffbe0ad3ae2f68e8e9eaac55\"",
            "tag = \"v0.2.0\"",
        );
        assert_eq!(
            manifest(&by_tag).unwrap().visioncraft.tag.as_deref(),
            Some("v0.2.0")
        );
        // A crate's own version is not the workspace's.
        let crate_version = format!("[package]\nversion = \"9.9.9\"\n\n{MANIFEST}");
        assert_eq!(manifest(&crate_version).unwrap().version, "0.1.0");
        for (text, why) in [
            ("", "has no `[workspace.package]`"),
            (
                "[workspace.package]\nversion = \"0.1\"\n",
                "is not a release version",
            ),
            (
                "[workspace.package]\nversion = \"0.1.0\"\n",
                "no line for `visioncraft-render`",
            ),
            (
                "[workspace.package]\nversion = \"0.1.0\"\n[workspace.dependencies]\n\
                 visioncraft-render = { git = \"https://example.com/v\", branch = \"main\" }\n\
                 visioncraft-flora = { git = \"https://example.com/v\", branch = \"main\" }\n\
                 visioncraft-core = { git = \"https://example.com/v\", branch = \"main\" }\n",
                "pins neither",
            ),
            (
                "[workspace.package]\nversion = \"0.1.0\"\n[workspace.dependencies]\n\
                 visioncraft-render = { git = \"https://example.com/v\", rev = \"aaaa\" }\n\
                 visioncraft-flora = { git = \"https://example.com/v\", rev = \"bbbb\" }\n\
                 visioncraft-core = { git = \"https://example.com/v\", rev = \"cccc\" }\n",
                "pin different",
            ),
        ] {
            let e = manifest(text).unwrap_err();
            assert!(e.contains(why), "{text:?}: {e}");
        }
    }

    #[test]
    fn a_commit_is_read_as_a_conventional_commit() {
        let c = commit(
            "abc1234",
            "feat(nav): a navigation mesh of integer voxels\n\nbody",
        );
        assert_eq!(
            (
                c.r#type.as_deref(),
                c.scope.as_deref(),
                c.description.as_str(),
                c.breaking
            ),
            (
                Some("feat"),
                Some("nav"),
                "a navigation mesh of integer voxels",
                false
            )
        );
        assert_eq!(c.hash, "abc1234");
        let c = commit("def5678", "feat(engine)!: nav.build and nav.path");
        assert!(c.breaking);
        assert_eq!(
            (
                c.r#type.as_deref(),
                c.scope.as_deref(),
                c.description.as_str()
            ),
            (Some("feat"), Some("engine"), "nav.build and nav.path")
        );
        let c = commit("5ff6a78", "feat: an entity can be given a name");
        assert_eq!((c.r#type.as_deref(), c.scope), (Some("feat"), None));
        let c = commit(
            "6aab7b9",
            "fix: something\n\nthe body\n\nBREAKING CHANGE: the world file format\n",
        );
        assert!(c.breaking);
        assert_eq!(c.subject, "fix: something");
        assert!(commit("1", "fix: x\nBREAKING-CHANGE: y").breaking);
        assert!(!commit("1", "fix: x\nbreaking change: y").breaking);
        assert!(!commit("1", "fix: x\nsaid BREAKING CHANGE: not at the start").breaking);
        for plain in [
            "Merge branch 'x' into y",
            "Initial commit",
            "nav.build, nav.path: over the mesh",
            "feat(broken: no closing paren",
            "feat (spaced): x",
        ] {
            let c = commit("1", plain);
            assert_eq!(c.r#type, None, "{plain}");
            assert_eq!(c.subject, plain);
        }
        let c = commit("1", "docs: ");
        assert_eq!(
            (c.r#type.as_deref(), c.description.as_str()),
            (Some("docs"), "")
        );
    }

    #[test]
    fn the_notes_lead_with_breaking_changes_and_count_the_rest() {
        let pin = manifest(MANIFEST).unwrap().visioncraft;
        let text = notes(
            "v0.1.0-showcase.8",
            &Version::parse("0.1.0").unwrap(),
            Some("v0.1.0-showcase.7"),
            &example(),
            &pin,
        );
        assert_eq!(
            text,
            "A pre-release of 0.1.0.\n\
             \n\
             Changes since v0.1.0-showcase.7: 10 commits.\n\
             \n\
             ### Breaking changes\n\
             - `def5678` feat(engine)!: nav.build, nav.path and nav.info over the navigation mesh\n\
             - `6aab7b9` fix: something\n\
             \n\
             ### Features\n\
             - **nav**: a navigation mesh of integer voxels in gamecraft-nav (`abc1234`)\n\
             - an entity can be given a name (`5ff6a78`)\n\
             \n\
             ### Fixes\n\
             - **merge**: the cable is a kind, not the last one; a road's image path is lowercase (`9ab0c12`)\n\
             \n\
             ### Performance\n\
             - **sim**: a road is entered in the index by its segments (`0aa1b23`)\n\
             \n\
             Not listed: ci 1, docs 1, test 1, and 1 commit whose subject is not a Conventional Commit.\n\
             \n\
             ### Pins\n\
             - VisionCraft at rev `cf8993a3c167b3aaffbe0ad3ae2f68e8e9eaac55` in <https://github.com/Skediaio/visioncraft>\n"
        );
    }

    #[test]
    fn notes_say_since_which_tag_and_what_a_release_is() {
        let pin = VisioncraftPin {
            url: Some("https://github.com/Skediaio/visioncraft".into()),
            rev: None,
            tag: Some("v0.2.0".into()),
        };
        let release = Version::parse("0.1.0").unwrap();
        let text = notes("v0.1.0", &release, Some("v0.1.0-rc.1"), &[], &pin);
        assert_eq!(
            text,
            "No commits since v0.1.0-rc.1.\n\
             \n\
             ### Pins\n\
             - VisionCraft at tag `v0.2.0` in <https://github.com/Skediaio/visioncraft>\n"
        );
        // A tag whose pre-release is the manifest's own is not announced as one of a release.
        let rc = Version::parse("0.1.0-rc.1").unwrap();
        let text = notes("v0.1.0-rc.1", &rc, None, &example()[8..9], &pin);
        assert!(
            text.starts_with("Changes so far: 1 commit.\n\n### Features\n- an entity"),
            "{text}"
        );
        assert!(!text.contains("pre-release of"), "{text}");
    }

    #[test]
    fn the_latest_tag_wins_and_the_main_ref_is_full() {
        let tags = [
            "v0.1.0-showcase.7",
            "v0.1.0-showcase.10",
            "v0.1.0-rc.1",
            "release-2",
            "v0.1.0",
        ]
        .map(String::from);
        assert_eq!(latest(tags), Some("v0.1.0".to_owned()));
        assert_eq!(
            latest(["v0.1.0-showcase.7", "v0.1.0-showcase.10", "v0.1.0-rc.1"].map(String::from)),
            Some("v0.1.0-showcase.10".to_owned())
        );
        assert_eq!(latest(["v0.2", "nightly"].map(String::from)), None);
        assert!(check_main_ref("refs/remotes/origin/main").is_ok());
        assert!(check_main_ref("refs/heads/main").is_ok());
        let e = check_main_ref("origin/main").unwrap_err();
        assert!(
            e.contains("origin/main") && e.contains("refs/remotes/origin/main"),
            "{e}"
        );
    }

    #[test]
    fn the_log_is_read_one_commit_per_record() {
        // What `git log -z --format=%h%x1f%B` prints: a record ends at a NUL, and a message
        // keeps its lines. A record without a hash is not a commit.
        let log = "abc1234\x1ffeat(nav): a mesh\n\nwith a body\n\0def5678\x1ffix!: something\n\nBREAKING CHANGE: x\n\0\n \0";
        let commits = commits_of(log);
        assert_eq!(commits.len(), 2, "{commits:?}");
        assert_eq!(
            (
                commits[0].hash.as_str(),
                commits[0].subject.as_str(),
                commits[0].breaking
            ),
            ("abc1234", "feat(nav): a mesh", false)
        );
        assert_eq!(
            (
                commits[1].hash.as_str(),
                commits[1].subject.as_str(),
                commits[1].breaking
            ),
            ("def5678", "fix!: something", true)
        );
        assert!(commits_of("").is_empty());
    }
}

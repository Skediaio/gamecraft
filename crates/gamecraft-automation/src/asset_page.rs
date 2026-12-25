//! `asset.list` in parts (`docs/control-protocol.md`): the filters, the pages and the short
//! form of a listing whose whole answer a large project's assets take over the reply limit.

use crate::assets::HostAsset;
use crate::fields::{Fields, shorten};
use gamecraft_engine::{ParamSpec, ParamType as T, param};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The kinds of asset a listing is asked for ([`gamecraft_project::PackAsset::kind`]).
const KINDS: [&str; 5] = ["model", "image", "texture", "font", "file"];
/// Most assets on a page.
const MAX_PAGE: u64 = 10_000;
/// What the short form keeps of an asset.
const SHORT: [&str; 13] = [
    "path",
    "pack",
    "kind",
    "license",
    "bytes",
    "triangles",
    "bounds",
    "draw_distance_m",
    "warnings",
    "problem",
    "used_by",
    "used_by_layers",
    "used_by_menus",
];
/// What the short form keeps of a texture of the store.
const SHORT_TEXTURE: [&str; 8] = [
    "path",
    "pack",
    "bytes",
    "license",
    "used_by",
    "used_by_roads",
    "used_by_layers",
    "used_by_menus",
];

/// What a call of `asset.list` asks of the listing.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Asked {
    pack: Option<String>,
    kind: Option<String>,
    path: Option<String>,
    unused: bool,
    limit: Option<usize>,
    after: Option<String>,
    short: bool,
}

/// The parameters of `asset.list`.
pub(crate) fn params() -> Vec<ParamSpec> {
    vec![
        param(
            "pack",
            T::String,
            "Only the assets of this pack, by its id.",
        ),
        param("kind", T::String, "Only the assets of this kind.").allowed(&KINDS),
        param(
            "path",
            T::String,
            "Only the assets whose path inside assets/ starts with this (`models/rocks/`).",
        ),
        param(
            "unused",
            T::Boolean,
            "Only the assets this answer counts no use of: `used_by` is 0 (or empty) and no road, \
             layer or menu names it. What it does not count (a prefab nobody placed, a sound of \
             pack.json, the interface's fonts, a name in a script) may still need one.",
        )
        .default(json!(false)),
        param(
            "limit",
            T::Integer,
            "Most assets and textures of the store on this page, together, in the order of \
             their paths: 1 to 10000. All of them when left out.",
        ),
        param(
            "after",
            T::String,
            "Only the assets after this path in that order: the `next` of the page before. The \
             path need not exist any more.",
        ),
        param(
            "short",
            T::Boolean,
            "Of each asset only what it is, how large it is, what is wrong with it and what \
             uses it: no colliders, animations, skeleton, nodes, sockets or levels.",
        )
        .default(json!(false)),
    ]
}

impl Asked {
    /// Reads the parameters, checked against their specs already; an error names the wrong one
    /// and what it takes.
    pub(crate) fn of(p: &Fields) -> Result<Asked, String> {
        let text = |key: &str| Ok::<_, String>(p.str(key)?.map(str::to_string));
        let limit = match p.get("limit") {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|n| (1..=MAX_PAGE).contains(n))
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| {
                        format!("`limit` must be a whole number from 1 to {MAX_PAGE}, got {value}")
                    })?,
            ),
        };
        Ok(Asked {
            pack: text("pack")?,
            kind: text("kind")?,
            path: text("path")?,
            unused: p.bool("unused")?.unwrap_or(false),
            limit,
            after: text("after")?,
            short: p.bool("short")?.unwrap_or(false),
        })
    }

    /// The pack asked for, when no open pack is it: an error naming the packs there are.
    pub(crate) fn check_pack<'a>(
        &self,
        packs: impl Iterator<Item = &'a str>,
    ) -> Result<(), String> {
        let Some(asked) = &self.pack else {
            return Ok(());
        };
        let packs: BTreeSet<&str> = packs.collect();
        if packs.contains(asked.as_str()) {
            return Ok(());
        }
        Err(format!(
            "`pack` is {:?}, and no asset is of that pack; the packs with assets are: {}",
            shorten(asked),
            packs.into_iter().collect::<Vec<_>>().join(", ")
        ))
    }

    /// Whether the asset at `path` is asked for, whatever the page; `used`: something counted
    /// uses it.
    pub(crate) fn takes(&self, path: &str, asset: &HostAsset, used: impl FnOnce() -> bool) -> bool {
        self.takes_path(path)
            && self.pack.as_ref().is_none_or(|pack| *pack == asset.pack)
            && self.kind.as_ref().is_none_or(|k| k == asset.asset.kind())
            && !(self.unused && used())
    }

    /// Whether `path` starts as asked.
    fn takes_path(&self, path: &str) -> bool {
        self.path
            .as_ref()
            .is_none_or(|start| path.starts_with(start))
    }

    /// Whether the asset the world names and no pack has is listed: on the first page, by its
    /// path. It is of no pack or known kind, and in use.
    pub(crate) fn takes_missing(&self, path: &str) -> bool {
        self.after.is_none()
            && !self.unused
            && self.pack.is_none()
            && self.kind.is_none()
            && self.takes_path(path)
    }

    /// The page of `paths`, in their order: its paths, and the one the next page is after
    /// (`None`: this is the last).
    pub(crate) fn page<'a>(&self, paths: &[&'a str]) -> (Vec<&'a str>, Option<&'a str>) {
        let after = |path: &&&str| {
            self.after
                .as_ref()
                .is_none_or(|after| **path > after.as_str())
        };
        let rest: Vec<&str> = paths.iter().filter(after).copied().collect();
        let limit = self.limit.unwrap_or(rest.len());
        let page: Vec<&str> = rest.iter().copied().take(limit).collect();
        let next = (rest.len() > page.len()).then(|| page.last().copied());
        (page, next.flatten())
    }

    /// An asset's entry as the answer has it: whole, or what the short form keeps.
    pub(crate) fn entry(&self, whole: Value) -> Value {
        self.cut(whole, &SHORT)
    }

    /// A texture's.
    pub(crate) fn texture(&self, whole: Value) -> Value {
        self.cut(whole, &SHORT_TEXTURE)
    }

    fn cut(&self, mut whole: Value, keep: &[&str]) -> Value {
        if self.short
            && let Some(fields) = whole.as_object_mut()
        {
            fields.retain(|name, _| keep.contains(&name.as_str()));
        }
        whole
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_pages_of_a_listing_are_all_of_it_once_whatever_is_gone_between_them() {
        let paths = ["a", "a/b", "b", "c", "d"];
        for limit in 1..=6 {
            let mut asked = Asked {
                limit: Some(limit),
                ..Asked::default()
            };
            let mut seen = Vec::new();
            for _ in 0..paths.len() {
                let (page, next) = asked.page(&paths);
                assert!(page.len() <= limit);
                seen.extend(page);
                match next {
                    Some(next) => asked.after = Some(next.to_string()),
                    None => break,
                }
            }
            assert_eq!(seen, paths, "{limit} a page");
        }
        // A path that was taken away is still a place in the order.
        let asked = Asked {
            after: Some("bb".to_string()),
            ..Asked::default()
        };
        assert_eq!(asked.page(&paths), (vec!["c", "d"], None));
        let past = Asked {
            after: Some("z".to_string()),
            limit: Some(3),
            ..Asked::default()
        };
        assert_eq!(past.page(&paths), (vec![], None));
    }
}

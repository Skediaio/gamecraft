//! The nearest valid name to a misspelt one: what a sentence about a wrong field, menu or
//! command proposes (golden rule 4: an error names the nearest valid value).

/// Longest word the edit distance is computed for; longer words are no misspelling of a name.
const MAX_COMPARED_CHARS: usize = 100;

/// The candidate closest to `key`, when it is close enough to be a misspelling or an
/// abbreviation of it: within a third of the longer word by edit distance (at least 2 edits),
/// or one holding the other (`cloud` for `cloud_cover`). Among the close ones the smallest
/// edit distance wins, the first on a tie. `None` when nothing is close (`lights` is not
/// `mist`).
///
/// Adapted from VisionCraft, which looked only at the candidate with the smallest distance, so
/// an abbreviation lost to a short unrelated word.
pub fn nearest<'a>(key: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let k = key.to_lowercase();
    if k.chars().count() > MAX_COMPARED_CHARS {
        return None;
    }
    candidates
        .filter_map(|c| {
            let b = c.to_lowercase();
            let d = edit_distance(&k, &b);
            let limit = (k.chars().count().max(b.chars().count()) / 3).max(2);
            let contains = k.len() >= 3 && (b.contains(&k) || k.contains(&b));
            (d <= limit || contains).then_some((d, c))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

/// The Levenshtein distance between two words, in characters.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut row = Vec::with_capacity(prev.len());
        row.push(i + 1);
        for (pair, cb) in prev.windows(2).zip(&b) {
            if let [diagonal, up] = pair {
                let left = row.last().copied().unwrap_or(usize::MAX - 1);
                let cost = diagonal + usize::from(ca != *cb);
                row.push(cost.min(up + 1).min(left + 1));
            }
        }
        prev = row;
    }
    prev.last().copied().unwrap_or(0)
}

/// `; the closest is "columns"` for the candidate [`nearest`] to `key`, or nothing when none is
/// close: the end of a sentence that lists what is allowed.
pub(crate) fn closest<'a>(key: &str, candidates: impl IntoIterator<Item = &'a str>) -> String {
    nearest(key, candidates.into_iter())
        .map(|name| format!("; the closest is {name:?}"))
        .unwrap_or_default()
}

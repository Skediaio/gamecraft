//! What the repository's documents must keep true, read as text: a batch of the work is dated
//! the day it was merged, and never the day of an older one it met.

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The text of a document of the repository.
    fn document(path: &str) -> String {
        let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
        std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
    }

    /// The lines of `text` that say `needle`.
    fn lines_saying<'a>(text: &'a str, needle: &str) -> Vec<&'a str> {
        text.lines().filter(|line| line.contains(needle)).collect()
    }

    /// The paragraph of `text` (lines up to a blank one) that says `needle`.
    fn paragraph_saying<'a>(text: &'a str, needle: &str) -> &'a str {
        text.split("\n\n")
            .find(|part| part.contains(needle))
            .unwrap_or_else(|| panic!("no paragraph says {needle:?}"))
    }

    /// The part of `text` from `from` up to `until` after it.
    fn part<'a>(text: &'a str, from: &str, until: &str) -> &'a str {
        let start = text.find(from).unwrap_or_else(|| panic!("no {from:?}"));
        let end = text[start..]
            .find(until)
            .map_or(text.len(), |at| start + at);
        &text[start..end]
    }

    /// Every date `2026-12-DD` a text says, as `2026-12-DD`.
    fn december_days(text: &str) -> Vec<String> {
        let mut days = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find("2026-12-") {
            let tail = &rest[at..];
            let day: String = tail
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            days.push(day);
            rest = &tail[8.min(tail.len())..];
        }
        days
    }

    #[test]
    fn the_days_the_documents_give_batch18_are_not_those_of_an_older_batch() {
        // batch18 merged on 2026-12-18 (its report); its documents first said 2026-12-11, the
        // day of the `edit.undo` decision it met (fixed in batch19).
        for path in ["docs/roadmap.md", "docs/design/game-master-ui.md"] {
            let text = document(path);
            let named = lines_saying(&text, "batch18");
            assert!(!named.is_empty(), "{path}: batch18 is not named");
            for line in named {
                assert!(
                    line.contains("2026-12-18") && !line.contains("2026-12-11"),
                    "{path}: a line that names batch18 dates it otherwise: {line}"
                );
            }
        }
        // The roadmap's paragraph of the meeting of the five cards and the header of the
        // design of the game master's screen date nothing before the day of the design
        // (2026-12-18): the orders were not built before they were designed.
        let roadmap = document("docs/roadmap.md");
        let met = paragraph_saying(&roadmap, "The five cards met in batch18");
        let design = document("docs/design/game-master-ui.md");
        let header = part(&design, "# The game master's screen", "\n## ");
        for (where_, text) in [
            ("the roadmap's batch18 paragraph", met),
            ("the design's header", header),
        ] {
            for day in december_days(text) {
                assert!(
                    day.as_str() >= "2026-12-18",
                    "{where_} dates something {day}"
                );
            }
        }
        // §6 of the design dates the words of the take-back during play with the batch that
        // gave them.
        let feedback = part(&design, "\n## 6. ", "\n## 7. ");
        for line in lines_saying(feedback, "gm.take_back.playing") {
            assert!(
                line.contains("2026-12-18") && !line.contains("2026-12-11"),
                "§6: {line}"
            );
        }
    }
}

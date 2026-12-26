//! The bar of the files a page fetches before its window opens (`docs/design/hud.md`, *Loading
//! screens*): the page's card shows it, since there is nothing to draw a loading screen with
//! yet. Its words are the loading screen's own for its `files` stage.
//!
//! Each fetch is one step ([`came`]), had or not. What is still to come is said as it is known
//! ([`expect`]): the world and the game's marker name most files at once, a model names its
//! textures only when it is there. A step moves the bar by an even share of what it has left,
//! so more files make it slower and never move it back.
//!
//! How it is shown is the caller's ([`begin`]), so it is tested natively. Nothing counts before
//! [`begin`] and after [`over`]: a running page fetches files too ([`crate::late`]).

use gamecraft_project::loading::Stage;
use gamecraft_project::locale::{engine_tables, language_of};
use std::cell::RefCell;

/// How much of the page's whole loading its files are: the card's bar ends here, and the loading
/// screen's goes on from it (`GameView::loading_goes_on_from`).
pub const SHARE: f64 = 0.5;

/// How far the fetching is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FilesBar {
    /// The files that came, or could not be had.
    pub done: usize,
    /// The files known to be fetched; never fewer than `done`.
    pub total: usize,
    /// The bar, 0 to 1.
    pub fraction: f64,
}

impl FilesBar {
    fn came(&mut self) {
        let left = self.total.saturating_sub(self.done).max(1);
        self.fraction += (1.0 - self.fraction) / left as f64;
        self.done = self.done.saturating_add(1);
        self.total = self.total.max(self.done);
    }
}

/// Shows a bar.
type Show = Box<dyn Fn(FilesBar)>;

thread_local! {
    static BAR: RefCell<Option<(FilesBar, Show)>> = const { RefCell::new(None) };
}

/// Begins a bar for `files` files, shown with `show` now and at each step.
pub fn begin(files: usize, show: impl Fn(FilesBar) + 'static) {
    let bar = FilesBar {
        total: files,
        ..FilesBar::default()
    };
    show(bar);
    BAR.set(Some((bar, Box::new(show))));
}

/// `files` more files will be fetched.
pub fn expect(files: usize) {
    if files > 0 {
        change(|bar| bar.total = bar.total.saturating_add(files));
    }
}

/// A file came, or could not be had.
pub fn came() {
    change(FilesBar::came);
}

/// The files are all there: nothing is counted any more.
pub fn over() {
    BAR.set(None);
}

fn change(by: impl FnOnce(&mut FilesBar)) {
    BAR.with_borrow_mut(|bar| {
        if let Some((bar, show)) = bar {
            by(bar);
            show(*bar);
        }
    });
}

/// The loading screen's words for its `files` stage, in the first of the languages `tags` the
/// engine speaks (a tag, or another of the same language), else in English.
pub fn words(tags: &[String]) -> String {
    let tables = engine_tables();
    let spoken = tags.iter().find_map(|tag| {
        tables.get(tag).or_else(|| {
            let mut same = tables.iter();
            same.find(|(known, _)| language_of(known) == language_of(tag))
                .map(|(_, table)| table)
        })
    });
    let key = Stage::Files.key();
    spoken
        .or_else(|| tables.get("en"))
        .and_then(|table| table.get(&key))
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");

    fn counts(steps: &[FilesBar]) -> Vec<(usize, usize)> {
        steps.iter().map(|bar| (bar.done, bar.total)).collect()
    }

    /// A page of two models, one of which names a texture only once it is there, and a file
    /// that cannot be had: every fetch is a step forward, and the last fills the bar.
    #[test]
    fn the_page_s_bar_moves_with_each_file_and_never_back() {
        let stored =
            gamecraft_project::textures::import(CRATE, &|_: &str| None, "models/b.glb").unwrap();
        let steps: Rc<RefCell<Vec<FilesBar>>> = Rc::default();
        let shown = steps.clone();
        begin(3, move |bar| shown.borrow_mut().push(bar));
        let models = ["models/a.glb", "models/b.glb", "models/gone.glb"];
        let loaded = pollster::block_on(crate::assets::load(
            models.map(String::from).into(),
            |path: String| {
                came();
                std::future::ready(match path.as_str() {
                    "models/a.glb" => Ok(CRATE.to_vec()),
                    "models/b.glb" => Ok(stored.model.clone()),
                    "models/gone.glb" => Err("answered 404 Not Found".to_string()),
                    _ => Ok(stored.textures[0].bytes.clone()),
                })
            },
        ));
        assert_eq!(loaded.failed.len(), 1);
        over();
        came();
        let steps = steps.borrow();
        let expected = [(0, 3), (1, 3), (2, 3), (2, 4), (3, 4), (4, 4)];
        assert_eq!(counts(&steps), expected);
        assert!(
            steps.is_sorted_by(|a, b| a.fraction <= b.fraction),
            "{steps:?}"
        );
        assert_eq!(steps.last().map(|bar| bar.fraction), Some(1.0));
    }

    #[test]
    fn files_named_later_make_the_bar_slower_and_never_stop_it() {
        let mut bar = FilesBar {
            total: 4,
            ..FilesBar::default()
        };
        bar.came();
        bar.came();
        assert!((bar.fraction - 0.5).abs() < 1e-12);
        bar.total += 8;
        for _ in 0..10 {
            let before = bar.fraction;
            bar.came();
            assert!(bar.fraction > before && bar.fraction <= 1.0, "{bar:?}");
        }
        assert_eq!((bar.done, bar.total, bar.fraction), (12, 12, 1.0));
        // A file nobody expected.
        bar.came();
        assert_eq!((bar.done, bar.total, bar.fraction), (13, 13, 1.0));
    }

    #[test]
    fn the_words_are_the_loading_screen_s_in_the_player_s_language() {
        let of = |tags: &[&str]| words(&tags.iter().map(|t| t.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&["nl-BE", "en"]), "Bestanden lezen");
        assert_eq!(of(&["nl"]), "Bestanden lezen");
        assert_eq!(of(&["fr", "en-GB"]), "Reading files");
        assert_eq!(of(&[]), "Reading files");
    }
}

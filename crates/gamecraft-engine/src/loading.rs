//! The loading screens of the open project (`docs/design/hud.md`, *Loading screens*): the
//! engine's own `default` under the packs', handed over by the host that opens a project, as
//! its menus are. What a loading screen shows is the window's: the session only keeps the
//! catalog, outside the world, the state hash and the journal.

use crate::Session;
use gamecraft_project::loading::{Catalog, LoadingScreen};
use std::sync::Arc;

impl Session {
    /// Hands over the loading screens of the open project
    /// (`gamecraft_project::Project::loading_catalog`): the engine's own under the packs'.
    /// Until then the engine's own is shown.
    pub fn set_loading_screens(&mut self, catalog: Catalog) {
        self.loading = catalog;
    }

    /// The loading screens a window shows and `view.render {loading}` draws.
    pub fn loading_screens(&self) -> &Catalog {
        &self.loading
    }

    /// Every image the loading screens draw, each once: what a host hands its renderer.
    pub fn loading_images(&self) -> Vec<String> {
        let mut out = std::collections::BTreeSet::new();
        for (screen, _) in &self.loading.screens {
            out.extend(screen.images());
        }
        out.into_iter().collect()
    }

    /// The loading screen of `id`, `None` for the default one: the pack's of that id, else
    /// the default one (a pack's `default`, else the engine's).
    pub fn loading_screen(&self, id: Option<&str>) -> Arc<LoadingScreen> {
        self.loading.chosen(id)
    }
}

#[cfg(test)]
mod tests {
    use crate::Session;
    use gamecraft_project::loading::{Catalog, DEFAULT_ID};

    #[test]
    fn a_session_shows_the_engines_screen_until_a_project_gives_its_own() {
        let mut session = Session::new(gamecraft_world::World::new("loading", 1));
        assert_eq!(session.loading_screen(None).id, DEFAULT_ID);
        let mine = r#"{"gamecraft_loading": 1, "id": "default", "tips": ["Mine."],
                       "widgets": [{"kind": "bar", "bind": "loading.fraction"}]}"#;
        let mut catalog = Catalog::engine();
        catalog.add_pack("mine", &[("loading/default.json".into(), mine.into())]);
        session.set_loading_screens(catalog);
        assert_eq!(session.loading_screen(None).tips.len(), 1);
        assert_eq!(session.loading_screen(Some("nope")).tips.len(), 1);
    }
}

//! A host on its way from the thread that opened its project to the thread that uses it. A
//! host holds what its window or its server handed it (a renderer, the window's frame, a
//! network session, where saves are kept), and those stay on their own thread; what a host
//! read is plain data and moves.

use crate::host::{Access, Host};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// What a [`Host`] read and nothing it was handed ([`Host::detach`]), for another thread to
/// make a host of ([`Detached::attach`]).
pub struct Detached {
    session: gamecraft_engine::Session,
    path: Option<PathBuf>,
    saved_revision: u64,
    access: Access,
    project: Option<crate::projects::OpenProject>,
    opening: Option<crate::projects::Opening>,
    assets: crate::assets::Catalog,
    sounds: Option<gamecraft_project::SoundCatalog>,
    catalogs: gamecraft_project::PackCatalogs,
    provided: BTreeSet<String>,
    looks: gamecraft_world::named::Looks,
    pack: Option<PathBuf>,
    menu_files: Option<crate::menu_files::MenuFiles>,
    default_pack: Option<PathBuf>,
    save_root: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    controls: gamecraft_engine::controls::ActionMap,
    saves_listed: Option<Vec<gamecraft_project::menu::SaveRow>>,
}

impl Host {
    /// The host without what it was handed (`with_pictures`, `set_frame`, `set_net`,
    /// `set_remote`, `with_indexer`, `set_saves`), which is dropped: so before any of it is.
    pub fn detach(self) -> Detached {
        let Host {
            session,
            path,
            saved_revision,
            access,
            pictures: _,
            frame: _,
            net: _,
            remote: _,
            project,
            opening,
            indexer: _,
            assets,
            sounds,
            catalogs,
            provided,
            looks,
            pack,
            menu_files,
            default_pack,
            save_root,
            data_dir,
            controls,
            saves: _,
            saves_listed,
        } = self;
        Detached {
            session,
            path,
            saved_revision,
            access,
            project,
            opening,
            assets,
            sounds,
            catalogs,
            provided,
            looks,
            pack,
            menu_files,
            default_pack,
            save_root,
            data_dir,
            controls,
            saves_listed,
        }
    }
}

impl Detached {
    /// The host again, on this thread, with nothing handed to it yet.
    pub fn attach(self) -> Host {
        Host {
            session: self.session,
            path: self.path,
            saved_revision: self.saved_revision,
            access: self.access,
            pictures: None,
            frame: None,
            net: None,
            remote: None,
            project: self.project,
            opening: self.opening,
            indexer: None,
            assets: self.assets,
            sounds: self.sounds,
            catalogs: self.catalogs,
            provided: self.provided,
            looks: self.looks,
            pack: self.pack,
            menu_files: self.menu_files,
            default_pack: self.default_pack,
            save_root: self.save_root,
            data_dir: self.data_dir,
            controls: self.controls,
            saves: None,
            saves_listed: self.saves_listed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_goes_to_another_thread_and_back_with_its_world() {
        let mut host = Host::new(gamecraft_world::World::new("Away", 7), Access::default());
        let add = serde_json::json!({"name": "Crate", "position": [1, 0, 2]});
        host.execute("entity.add", &add).unwrap();
        let before = host.session().current_world().clone();
        assert_eq!(before.entity_count(), 1);
        let away = host.detach();
        let there = std::thread::spawn(move || {
            let host = away.attach();
            (host.session().current_world().clone(), host.detach())
        });
        let (there, back) = there.join().unwrap();
        assert_eq!(there, before);
        assert_eq!(*back.attach().session().current_world(), before);
    }
}

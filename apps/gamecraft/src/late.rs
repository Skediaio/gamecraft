//! The files a page fetches while its game runs (`docs/design/streaming.md`, *Reading off the
//! frame*): what a world names that it did not name when the page loaded it, a weapon given in
//! play, a prefab a script made. The rule is the native window's
//! (`gamecraft_automation::Host::wanted_assets`): a frame looks at the entities that changed
//! ([`Looks`]) and asks for each file they name once; it neither fetches nor waits, and takes
//! what has arrived, ask by ask, in the order asked. A file that could not be had is told once
//! and not asked for again: the renderer draws its stand-in.
//!
//! What came late is for the picture alone. The simulation is not given its measurements
//! (bounds, collision parts, sockets): when it arrives depends on the network, and a run must
//! not. It has them from its first tick, since a web export carries those of every model it
//! knows the game to name in play (`gamecraft_world::ModelMeasurements`).
//!
//! How a file is fetched is the caller's (`web` fetches over HTTP); the rest is plain and is
//! tested natively.

use crate::in_order::InOrder;
use gamecraft_world::World;
use gamecraft_world::named::{Looks, Named, NamedFile, visit_prefabs};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::rc::Rc;

/// The files of one ask, by their paths inside `assets/`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    /// The models: each is handed over with the files it refers to.
    pub models: BTreeSet<String>,
    /// The images.
    pub images: BTreeSet<String>,
}

impl Wanted {
    /// Every file `world` names: what a page fetches when it loads.
    pub fn of_world(world: &World) -> Wanted {
        LateFiles::default()
            .ask(world)
            .map(|(_, wanted)| wanted)
            .unwrap_or_default()
    }

    /// The paths of all of them.
    pub fn paths(&self) -> BTreeSet<String> {
        self.models.union(&self.images).cloned().collect()
    }
}

/// What came of an ask.
#[derive(Debug, Default, PartialEq)]
pub struct Fetched {
    /// The files for the renderer: each model, the files the models refer to, the images.
    pub files: Vec<(String, Vec<u8>)>,
    /// What could not be had, with why.
    pub failed: Vec<(String, String)>,
}

/// What a page asked for and what is on its way.
#[derive(Default)]
pub struct LateFiles {
    /// Every path asked for, when the page loaded or since.
    asked: BTreeSet<String>,
    /// The entities looked at.
    looks: Looks,
    /// The asks whose files are not handed over yet.
    order: InOrder<Fetched>,
    /// How many files the asks named, all told.
    named: u64,
    /// How many files were fetched for them so far: the page's fetching counts here.
    came: Rc<Cell<u64>>,
}

impl LateFiles {
    /// For a page that asked for `asked` when it loaded its world, had or not.
    pub fn new(asked: BTreeSet<String>) -> LateFiles {
        LateFiles {
            asked,
            ..LateFiles::default()
        }
    }

    /// What `world` names that was never asked for, with the number of the ask; `None` when
    /// there is nothing to fetch. It counts as asked from now on.
    pub fn ask(&mut self, world: &World) -> Option<(u64, Wanted)> {
        let mut wanted = Wanted::default();
        let asked = &mut self.asked;
        let mut name = |file: NamedFile| {
            let list = match file.kind {
                Named::Model => &mut wanted.models,
                Named::Image | Named::Font | Named::Icon => &mut wanted.images,
                // The page's sounds are its bank's.
                Named::Sound => return,
            };
            if !asked.contains(file.path) {
                asked.insert(file.path.to_string());
                list.insert(file.path.to_string());
            }
        };
        let look = self.looks.look(world);
        look.visit(&mut name);
        if look.prefabs {
            visit_prefabs(world, &mut name);
        }
        // The terrain's layers are no entity.
        if look.whole || look.layers {
            let layers = world.terrain.iter().flat_map(|terrain| &terrain.layers);
            for path in layers
                .filter_map(|l| l.material.as_ref())
                .flat_map(|m| m.images())
            {
                name(NamedFile {
                    kind: Named::Image,
                    field: "terrain.layers[].material",
                    path,
                });
            }
        }
        if wanted == Wanted::default() {
            return None;
        }
        self.named = self.named.saturating_add(wanted.paths().len() as u64);
        Some((self.order.ask(), wanted))
    }

    /// The files of ask `number` came, or could not be had.
    pub fn arrive(&mut self, number: u64, fetched: Fetched) {
        self.order.arrive(number, fetched);
    }

    /// What can be handed over now: the asks up to the first that is still on its way.
    pub fn ready(&mut self) -> Fetched {
        let mut out = Fetched::default();
        for one in self.order.ready() {
            out.files.extend(one.files);
            out.failed.extend(one.failed);
        }
        out
    }

    /// Counts the files as they are fetched, for [`Self::progress`].
    pub fn counter(&self) -> Rc<Cell<u64>> {
        self.came.clone()
    }

    /// The files asked for since the page loaded: how many are in and how many are not. One is
    /// out while an ask is not handed over (a model may name textures nobody counted).
    pub fn progress(&self) -> (u64, u64) {
        if self.on_their_way() == 0 {
            return (self.named, 0);
        }
        let came = self.came.get().min(self.named.saturating_sub(1));
        (came, self.named - came)
    }

    /// How many asks are not handed over yet.
    pub fn on_their_way(&self) -> u64 {
        self.order.outstanding()
    }

    /// How many entities were looked at so far (a count of work, for a test).
    pub fn looks(&self) -> u64 {
        self.looks.count()
    }
}

/// Fetches what an ask wants through `fetch` (as [`crate::assets::load`] does, without
/// measuring the models: see the module's text).
pub async fn fetch<F, Fut>(wanted: Wanted, mut fetch: F) -> Fetched
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, String>>,
{
    let (models, mut failed) = crate::assets::fetch_models(wanted.models, &mut fetch).await;
    let mut files = models.into_files();
    for image in wanted.images {
        match fetch(image.clone()).await {
            Ok(bytes) => files.push((image, bytes)),
            Err(why) => failed.push((image, why)),
        }
    }
    Fetched { files, failed }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, EntityId};
    use serde_json::{Value, json};
    use std::cell::RefCell;

    const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");

    fn component(value: Value) -> Component {
        serde_json::from_value(value).unwrap()
    }

    fn model(asset: &str) -> Component {
        component(json!({"type": "model", "asset": asset}))
    }

    fn add(world: &mut World, name: &str, components: Vec<Component>) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// A page that loaded a world with one crate.
    fn page() -> (World, LateFiles) {
        let mut world = World::new("page", 1);
        add(&mut world, "Crate", vec![model("models/crate.glb")]);
        (world, LateFiles::new(set(&["models/crate.glb"])))
    }

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    fn file(path: &str) -> Fetched {
        Fetched {
            files: vec![(path.into(), vec![1])],
            failed: Vec::new(),
        }
    }

    #[test]
    fn the_images_of_the_terrain_s_layers_are_asked_for_with_the_world_and_when_they_change() {
        let mut world = World::new("page", 1);
        let terrain = |image: &str| {
            serde_json::from_value(json!({"size_m": 64, "cell_m": 2,
                "source": {"kind": "flat", "height_m": 0},
                "layers": [{"name": "grass", "color": [0.2, 0.4, 0.1], "roughness": 0.9,
                    "material": {"base": image}}]}))
            .unwrap()
        };
        world.terrain = Some(terrain("terrain/grass.png"));
        let wanted = Wanted::of_world(&world);
        assert_eq!(wanted.images, set(&["terrain/grass.png"]));
        let mut late = LateFiles::new(wanted.paths());
        assert_eq!(late.ask(&world), None, "the page loaded it");
        world.terrain = Some(terrain("terrain/moss.png"));
        let wanted = late.ask(&world).map(|(_, wanted)| wanted.images);
        assert_eq!(wanted, Some(set(&["terrain/moss.png"])));
    }

    #[test]
    fn what_comes_after_the_load_is_asked_for_once() {
        let (mut world, mut late) = page();
        assert_eq!(late.ask(&world), None, "the page loaded it");
        let soldier = add(
            &mut world,
            "Soldier",
            vec![
                component(
                    json!({"type": "weapons", "slots": [{"name": "rifle", "launcher": {},
                    "model": "models/rifle.glb",
                    "attachments": [{"socket": "top", "asset": "models/sight.glb"}]}]}),
                ),
                component(json!({"type": "decal", "image": "images/mark.png", "size_m": [1, 1]})),
            ],
        );
        let wanted = Wanted {
            models: set(&["models/rifle.glb", "models/sight.glb"]),
            images: set(&["images/mark.png"]),
        };
        assert_eq!(late.ask(&world), Some((0, wanted)));
        assert_eq!(late.ask(&world), None, "asked for");
        // Changed, and naming the same: nothing to ask, whether it came or not.
        world.entity_mut(soldier).unwrap().position = [1.0, 0.0, 0.0];
        assert_eq!(late.ask(&world), None);
        late.arrive(
            0,
            Fetched {
                files: Vec::new(),
                failed: vec![("models/rifle.glb".into(), "404".into())],
            },
        );
        assert_eq!(late.ready().failed.len(), 1, "told");
        world.entity_mut(soldier).unwrap().position = [2.0, 0.0, 0.0];
        assert_eq!(late.ask(&world), None, "never asked for again");
        assert_eq!(late.ready(), Fetched::default(), "told once");
    }

    #[test]
    fn a_prefab_that_comes_late_is_asked_for_before_it_is_placed() {
        let (mut world, mut late) = page();
        late.ask(&world);
        world.prefabs.push(
            serde_json::from_value(json!({"id": "guard",
                "components": [{"type": "model", "asset": "models/guard.glb"}],
                "children": [{"name": "Lamp",
                              "components": [{"type": "model", "asset": "models/lamp.glb"}]}]}))
            .unwrap(),
        );
        let (_, wanted) = late.ask(&world).unwrap();
        assert_eq!(wanted.models, set(&["models/guard.glb", "models/lamp.glb"]));
    }

    #[test]
    fn what_arrives_is_handed_over_in_the_order_asked() {
        let (mut world, mut late) = page();
        add(&mut world, "A", vec![model("models/a.glb")]);
        let (first, _) = late.ask(&world).unwrap();
        add(&mut world, "B", vec![model("models/b.glb")]);
        let (second, wanted) = late.ask(&world).unwrap();
        assert_eq!(wanted.models, set(&["models/b.glb"]));
        late.arrive(second, file("models/b.glb"));
        assert_eq!(late.ready(), Fetched::default(), "the first is on its way");
        assert_eq!(late.on_their_way(), 2);
        late.arrive(first, file("models/a.glb"));
        let paths: Vec<String> = late.ready().files.into_iter().map(|(p, _)| p).collect();
        assert_eq!(paths, ["models/a.glb", "models/b.glb"]);
        assert_eq!(late.on_their_way(), 0);
    }

    #[test]
    fn the_files_on_their_way_are_counted_until_they_are_handed_over() {
        let (mut world, mut late) = page();
        assert_eq!(late.progress(), (0, 0));
        add(&mut world, "A", vec![model("models/a.glb")]);
        add(&mut world, "B", vec![model("models/b.glb")]);
        let (ask, _) = late.ask(&world).unwrap();
        assert_eq!(late.progress(), (0, 2));
        let came = late.counter();
        came.set(1);
        assert_eq!(late.progress(), (1, 1));
        // A texture nobody named: still one out until the ask is handed over.
        came.set(3);
        assert_eq!(late.progress(), (1, 1));
        late.arrive(ask, file("models/a.glb"));
        late.ready();
        assert_eq!(late.progress(), (2, 0));
    }

    #[test]
    fn a_frame_looks_at_the_entities_that_changed_only() {
        let (mut world, mut late) = page();
        for i in 0..99 {
            add(&mut world, &format!("Rock {i}"), Vec::new());
        }
        let walker = add(
            &mut world,
            "Walker",
            vec![component(json!({"type": "character"}))],
        );
        late.ask(&world);
        assert_eq!(late.looks(), 101, "the first look is over the world");
        late.ask(&world);
        assert_eq!(late.looks(), 101, "nothing changed");
        for step in 1..=5 {
            world.entity_mut(walker).unwrap().position = [f64::from(step), 0.0, 0.0];
            late.ask(&world);
            assert_eq!(late.looks(), 101 + step as u64);
        }
    }

    #[test]
    fn a_model_is_fetched_with_the_files_it_refers_to_and_a_missing_one_is_said() {
        let stored =
            gamecraft_project::textures::import(CRATE, &|_: &str| None, "models/a.glb").unwrap();
        let texture = stored.textures.first().unwrap().clone();
        let asked = RefCell::new(Vec::new());
        let served = |path: String| {
            asked.borrow_mut().push(path.clone());
            let answer = match path.as_str() {
                "models/a.glb" => Ok(stored.model.clone()),
                "images/mark.png" => Ok(vec![7]),
                p if p == texture.path => Ok(texture.bytes.clone()),
                _ => Err(format!("{path} answered 404 Not Found")),
            };
            std::future::ready(answer)
        };
        let wanted = Wanted {
            models: set(&["models/a.glb", "models/gone.glb"]),
            images: set(&["images/mark.png"]),
        };
        let got = pollster::block_on(fetch(wanted, served));
        let paths: Vec<&str> = got.files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            ["models/a.glb", texture.path.as_str(), "images/mark.png"]
        );
        assert_eq!(got.failed.len(), 1, "{:?}", got.failed);
        assert!(got.failed[0].0 == "models/gone.glb" && got.failed[0].1.contains("404"));
        assert_eq!(asked.borrow().len(), 4, "each once: {asked:?}");
    }
}

//! What an entity names of a pack's `assets/` folder: every model, image and sound file its
//! components show or play ([`visit_named`]). The one place that says so. Whoever hands files
//! to a renderer, exports a world, checks what an asset may be used for or lists what uses it
//! asks here, over the whole world or over the entities that changed ([`Looks`]), so the two
//! looks cannot part.
//!
//! What the world names outside its entities and its prefabs ([`visit_prefabs`]) is not here:
//! the terrain's layers, the music, the interface.

use crate::attachments::{Attachment, visit_attached};
use crate::held_view::{HeldView, views_in};
use crate::{AmmoCase, AmmoRun, Component, Entity, Launcher, World};

/// What a named file is to the component that names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Named {
    /// A glTF model.
    Model,
    /// An image drawn in the world or in a held view.
    Image,
    /// The image of a held view's bitmap font.
    Font,
    /// An item's icon, an image of the inventory screen.
    Icon,
    /// A sound.
    Sound,
}

/// A file a component names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamedFile<'a> {
    /// What it is to the component.
    pub kind: Named,
    /// The field that names it, or that names what does (a sheet, a round, a marking kind):
    /// `weapons.slots[].model`.
    pub field: &'static str,
    /// Its path as the component writes it: a vehicle's sounds begin with `assets/`.
    pub path: &'a str,
}

impl<'a> NamedFile<'a> {
    /// Its path inside `assets/`, as a pack's catalog lists it.
    pub fn inside(&self) -> &'a str {
        match self.kind {
            Named::Sound => self.path.strip_prefix("assets/").unwrap_or(self.path),
            Named::Model | Named::Image | Named::Font | Named::Icon => self.path,
        }
    }
}

/// The images of a view of its own (`held_view`), by the field that names them wherever the
/// view is declared: an attachment's (`model.attachments[].held_view.overlay`), an item's
/// (`item.held_view.overlay`).
struct ViewFields {
    overlay: &'static str,
    needle: &'static str,
    font: &'static str,
}

/// The fields of a list of attachments: a model's or a weapon slot's.
struct MountFields {
    asset: &'static str,
    view: ViewFields,
}

const MODEL_MOUNTS: MountFields = MountFields {
    asset: "model.attachments[].asset",
    view: ViewFields {
        overlay: "model.attachments[].held_view.overlay",
        needle: "model.attachments[].held_view.needle.image",
        font: "model.attachments[].held_view.font.image",
    },
};

const SLOT_MOUNTS: MountFields = MountFields {
    asset: "weapons.slots[].attachments[].asset",
    view: ViewFields {
        overlay: "weapons.slots[].attachments[].held_view.overlay",
        needle: "weapons.slots[].attachments[].held_view.needle.image",
        font: "weapons.slots[].attachments[].held_view.font.image",
    },
};

/// The fields of an item's view of its own (`item.held_view`).
const ITEM_VIEW: ViewFields = ViewFields {
    overlay: "item.held_view.overlay",
    needle: "item.held_view.needle.image",
    font: "item.held_view.font.image",
};

/// Calls `visit` with every file of a pack's `assets/` folder that `components` (an entity's, a
/// prefab's) name, in the order they name them; one named twice is visited twice. `world` has
/// what a component refers to by name: the sheets, the road marking kinds and the rounds.
///
/// Every kind of component is listed, so that a new one cannot be forgotten here.
pub fn visit_named<'a>(
    world: &'a World,
    components: &'a [Component],
    visit: &mut impl FnMut(NamedFile<'a>),
) {
    let mut name = |kind: Named, field: &'static str, path: &'a str| {
        visit(NamedFile { kind, field, path });
    };
    for component in components {
        // The spent cases of the rounds it fires or holds.
        visit_cases(world, component, &mut |field, case, _| {
            name(Named::Model, field, &case.asset);
        });
        match component {
            // Its own model, what is mounted on it at any depth and the images of the views
            // that declares, and what it wears.
            Component::Model(m) => {
                name(Named::Model, "model.asset", &m.asset);
                visit_mounted(&m.attachments, &MODEL_MOUNTS, &mut name);
                for worn in &m.wears {
                    name(Named::Model, "model.wears[].mesh", &worn.mesh);
                    for mesh in worn.variants.values() {
                        name(Named::Model, "model.wears[].variants", mesh);
                    }
                }
            }
            // Each slot's model with what is mounted on it, in the hands and stowed.
            Component::Weapons(weapons) => {
                for slot in &weapons.slots {
                    if let Some(asset) = &slot.model {
                        name(Named::Model, "weapons.slots[].model", asset);
                        visit_mounted(&slot.attachments, &SLOT_MOUNTS, &mut name);
                    }
                }
            }
            Component::Item(item) => {
                if let Some(icon) = &item.icon {
                    name(Named::Icon, "item.icon", icon);
                }
                // Its view of its own: the same images an attachment's names.
                if let Some(view) = &item.held_view {
                    visit_view(view, &ITEM_VIEW, &mut name);
                }
            }
            Component::Road(road) => {
                let wall = road.flatten.as_ref().and_then(|f| f.wall.as_ref());
                let of_road = road.material.as_ref();
                let of_wall = wall.and_then(|w| w.material.as_ref());
                for (field, path) in [
                    ("road.material.base", of_road.and_then(|m| m.base.as_ref())),
                    (
                        "road.material.normal",
                        of_road.and_then(|m| m.normal.as_ref()),
                    ),
                    (
                        "road.flatten.wall.material.base",
                        of_wall.and_then(|m| m.base.as_ref()),
                    ),
                    (
                        "road.flatten.wall.material.normal",
                        of_wall.and_then(|m| m.normal.as_ref()),
                    ),
                ] {
                    if let Some(path) = path {
                        name(Named::Image, field, path);
                    }
                }
                for marking in &road.markings {
                    for image in world
                        .marking_kind(&marking.kind)
                        .into_iter()
                        .flat_map(|kind| kind.images())
                    {
                        name(Named::Image, "road.markings[].kind", image);
                    }
                }
            }
            Component::Decal(decal) => name(Named::Image, "decal.image", &decal.image),
            Component::Sprite(sprite) => {
                if let Some(sheet) = world.sheet(&sprite.sheet) {
                    name(Named::Image, "sprite.sheet", &sheet.image);
                }
            }
            Component::TileMap(map) => {
                if let Some(sheet) = world.sheet(&map.sheet) {
                    name(Named::Image, "tilemap.sheet", &sheet.image);
                }
            }
            // The engine's loops and one-shots, and the tyres'. A gunner's ring mount throws no
            // case, so its launcher names nothing.
            Component::Vehicle(vehicle) => {
                let Some(sound) = &vehicle.sound else {
                    continue;
                };
                if let Some(engine) = &sound.engine {
                    for one in &engine.loops {
                        for file in one.on_load.iter().chain(&one.off_load) {
                            name(Named::Sound, "vehicle.sound.engine.loops[]", file);
                        }
                    }
                    for (field, file) in [
                        ("vehicle.sound.engine.starter", &engine.starter),
                        ("vehicle.sound.engine.shutdown", &engine.shutdown),
                        ("vehicle.sound.engine.shift", &engine.shift),
                    ] {
                        if let Some(file) = file {
                            name(Named::Sound, field, file);
                        }
                    }
                }
                for tyre in &sound.tyres {
                    name(Named::Sound, "vehicle.sound.tyres[].file", &tyre.file);
                }
            }
            // Its cut loops and its one-shots.
            Component::Tool(tool) => {
                let Some(sound) = &tool.sound else {
                    continue;
                };
                for cut in &sound.cut {
                    name(Named::Sound, "tool.sound.cut[].file", &cut.file);
                }
                for (field, sample) in [
                    ("tool.sound.dump.file", &sound.dump),
                    ("tool.sound.spill.file", &sound.spill),
                    ("tool.sound.scrape.file", &sound.scrape),
                ] {
                    if let Some(sample) = sample {
                        name(Named::Sound, field, &sample.file);
                    }
                }
            }
            // Its flow loop, its strain layer and its end stop.
            Component::ActuatorSound(sound) => {
                if let Some(flow) = &sound.flow {
                    name(Named::Sound, "actuator_sound.loop.file", &flow.file);
                }
                if let Some(strain) = &sound.strain {
                    name(Named::Sound, "actuator_sound.strain.file", &strain.file);
                }
                if let Some(stop) = &sound.end_stop {
                    name(Named::Sound, "actuator_sound.end_stop.file", &stop.file);
                }
            }
            // The cases of their rounds alone (above).
            Component::Launcher(_) | Component::Magazine(_) => {}
            Component::Shape(_)
            | Component::Plant(_)
            | Component::Character(_)
            | Component::Zone(_)
            | Component::Interactable(_)
            | Component::Light(_)
            | Component::Tags(_)
            | Component::Health(_)
            | Component::Behaviour(_)
            | Component::Water(_)
            | Component::Camera(_)
            | Component::Cable(_)
            | Component::Material(_)
            | Component::HitZones(_)
            | Component::Plates(_)
            | Component::Body(_)
            | Component::AudioZone(_)
            | Component::Container(_)
            | Component::NavLink(_)
            | Component::Collision(_)
            | Component::Treatment(_)
            | Component::Team(_)
            | Component::Joint(_)
            | Component::Door(_)
            | Component::Glow(_)
            | Component::Effect(_)
            | Component::Task(_)
            | Component::Worker(_)
            | Component::Load(_)
            | Component::RunoffSource(_)
            | Component::Breakable(_) => {}
        }
    }
}

/// Calls `visit` with the spent case of every round `component` fires or holds that has a model
/// of its own: the field that names the round, the case, and the launcher's node it stands for
/// (`ejects.node`) when a launcher names the round. A launcher's parts, its own case and its
/// magazine are nodes of the model it is on.
pub fn visit_cases<'a>(
    world: &'a World,
    component: &'a Component,
    visit: &mut impl FnMut(&'static str, &'a AmmoCase, Option<&'a str>),
) {
    let mut round = |field: &'static str, id: &str, node: Option<&'a str>| {
        if let Some(case) = world.ammo(id).and_then(|ammo| ammo.case.as_ref()) {
            visit(field, case, node);
        }
    };
    let mut fired = |fields: [&'static str; 3], launcher: &'a Launcher| {
        let node = launcher.ejects.as_deref().map(|e| e.node.as_str());
        let [ammo, loadout, pattern] = fields;
        if let Some(id) = &launcher.ammo {
            round(ammo, id, node);
        }
        for (field, runs) in [(loadout, &launcher.loadout), (pattern, &launcher.pattern)] {
            for run in runs_of(runs.as_deref()) {
                round(field, &run.ammo, node);
            }
        }
    };
    match component {
        Component::Launcher(launcher) => fired(
            ["launcher.ammo", "launcher.loadout", "launcher.pattern"],
            launcher,
        ),
        Component::Weapons(weapons) => {
            for slot in &weapons.slots {
                fired(
                    [
                        "weapons.slots[].launcher.ammo",
                        "weapons.slots[].launcher.loadout",
                        "weapons.slots[].launcher.pattern",
                    ],
                    &slot.launcher,
                );
            }
        }
        Component::Magazine(magazine) => {
            for (field, runs) in [
                ("magazine.rounds", &magazine.rounds),
                ("magazine.pattern", &magazine.pattern),
            ] {
                for run in runs_of(runs.as_deref()) {
                    round(field, &run.ammo, None);
                }
            }
        }
        _ => {}
    }
}

fn runs_of(runs: Option<&[AmmoRun]>) -> &[AmmoRun] {
    runs.unwrap_or_default()
}

/// [`visit_named`] over the prefabs of `world`, placed or not: their components and their
/// children's.
pub fn visit_prefabs<'a>(world: &'a World, visit: &mut impl FnMut(NamedFile<'a>)) {
    for prefab in &world.prefabs {
        visit_named(world, &prefab.components, visit);
        for child in &prefab.children {
            visit_named(world, &child.components, visit);
        }
    }
}

/// The images of a view of its own: the overlay's, the card's and the font's.
fn visit_view<'a>(
    view: &'a HeldView,
    fields: &ViewFields,
    name: &mut impl FnMut(Named, &'static str, &'a str),
) {
    for (image, field, kind) in [
        (view.overlay.as_deref(), fields.overlay, Named::Image),
        (
            view.needle.as_ref().map(|n| n.image.as_str()),
            fields.needle,
            Named::Image,
        ),
        (
            view.font.as_ref().map(|f| f.image.as_str()),
            fields.font,
            Named::Font,
        ),
    ] {
        if let Some(image) = image {
            name(kind, field, image);
        }
    }
}

/// What a list of attachments names: their models at any depth and their views' images.
fn visit_mounted<'a>(
    mounted: &'a [Attachment],
    fields: &MountFields,
    name: &mut impl FnMut(Named, &'static str, &'a str),
) {
    visit_attached(mounted, &mut |asset| {
        name(Named::Model, fields.asset, asset)
    });
    for view in views_in(mounted) {
        visit_view(view, &fields.view, name);
    }
}

/// Looks at a world again and again for the files its entities name, each time at no more than
/// what may name a file it did not name before: the entities that changed since the last look,
/// or all of them at the first, when what changed cannot be listed, and when a catalog a
/// component refers to by name changed (the sheets, the rounds, the marking kinds: then an
/// entity that did not change names another file).
#[derive(Clone, Debug, Default)]
pub struct Looks {
    /// The world of the last look; `None` before the first.
    before: Option<World>,
    /// How many entities were looked at.
    count: u64,
}

/// What a look of [`Looks`] is over.
#[derive(Debug)]
pub struct Look<'a> {
    world: &'a World,
    entities: Vec<&'a Entity>,
    /// Whether it is over the whole world.
    pub whole: bool,
    /// Whether the terrain's layers may name another image: they are no entity.
    pub layers: bool,
    /// Whether a prefab may name another file ([`visit_prefabs`]): at the first look, when a
    /// prefab changed, and when a catalog did that its components refer to by name.
    pub prefabs: bool,
}

impl Looks {
    /// The next look, at `world`.
    pub fn look<'a>(&mut self, world: &'a World) -> Look<'a> {
        let before = self.before.as_ref();
        let same_names =
            before.filter(|before| world.sheets == before.sheets && world.same_catalogs(before));
        let changed = same_names.and_then(|before| world.changed_entities_since(before));
        let layers_before = before.map(|before| before.terrain.as_ref().map(|t| &t.layers));
        let look = Look {
            whole: changed.is_none(),
            layers: layers_before != Some(world.terrain.as_ref().map(|t| &t.layers)),
            prefabs: same_names.is_none_or(|before| world.prefabs != before.prefabs),
            entities: match changed {
                Some(changed) => changed
                    .into_iter()
                    .filter_map(|id| world.entity(id))
                    .collect(),
                None => world.entities().collect(),
            },
            world,
        };
        self.count = self.count.saturating_add(look.entities.len() as u64);
        self.before = Some(world.clone());
        look
    }

    /// Looks at everything again the next time.
    pub fn forget(&mut self) {
        self.before = None;
    }

    /// How many entities were looked at so far: a count of work.
    pub fn count(&self) -> u64 {
        self.count
    }
}

impl<'a> Look<'a> {
    /// Every file the entities it is over name ([`visit_named`]).
    pub fn visit(&self, visit: &mut impl FnMut(NamedFile<'a>)) {
        for entity in &self.entities {
            visit_named(self.world, &entity.components, visit);
        }
    }

    /// The entities the look is over: all of the world's, or those that changed since the
    /// one before. What a host reads from them besides their files (a road's material to
    /// bake ahead of the frames) is decided over these and no others.
    pub fn entities(&self) -> &[&'a Entity] {
        &self.entities
    }

    /// The world the look is over.
    pub fn world(&self) -> &'a World {
        self.world
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `components`, as a file writes them, name in a world without catalogs.
    fn named(components: &str) -> Vec<(Named, String)> {
        let world = World::new("Names", 1);
        let components: Vec<Component> = serde_json::from_str(components).unwrap();
        let mut out = Vec::new();
        visit_named(&world, &components, &mut |file| {
            out.push((file.kind, file.path.to_string()));
        });
        out
    }

    #[test]
    fn a_machine_names_its_sounds_and_a_weapon_slot_its_model_and_mounts() {
        let got = named(
            r#"[{"type": "vehicle", "wheels": [], "sound": {
                "engine": {"loops": [{"rpm": 900, "on_load": "assets/s/on.wav",
                                      "off_load": "assets/s/off.wav"}],
                           "starter": "assets/s/start.wav"},
                "tyres": [{"file": "assets/s/tyres.wav"}]}}]"#,
        );
        let sounds = ["on", "off", "start", "tyres"]
            .map(|name| (Named::Sound, format!("assets/s/{name}.wav")));
        assert_eq!(got, sounds);
        let got = named(
            r#"[{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "sound": {
                    "cut": [{"file": "assets/s/cut.wav"}],
                    "dump": {"file": "assets/s/dump.wav"},
                    "spill": {"file": "assets/s/spill.wav"},
                    "scrape": {"file": "assets/s/scrape.wav"}}},
                {"type": "actuator_sound", "loop": {"file": "assets/s/flow.wav"},
                 "strain": {"file": "assets/s/strain.wav"},
                 "end_stop": {"file": "assets/s/stop.wav"}}]"#,
        );
        let sounds = ["cut", "dump", "spill", "scrape", "flow", "strain", "stop"]
            .map(|name| (Named::Sound, format!("assets/s/{name}.wav")));
        assert_eq!(got, sounds);
        let got = named(
            r#"[{"type": "weapons", "slots": [{"name": "rifle", "launcher": {},
                "model": "rifle.glb", "attachments": [{"socket": "top", "asset": "sight.glb",
                    "held_view": {"zoom": 2, "overlay": "ring.png"}}]}]}]"#,
        );
        assert_eq!(
            got,
            [
                (Named::Model, "rifle.glb".to_string()),
                (Named::Model, "sight.glb".to_string()),
                (Named::Image, "ring.png".to_string()),
            ]
        );
    }

    /// An item's view of its own names its images where an attachment's do: the overlay, the
    /// card and the font, each under `item.held_view`, beside its icon.
    #[test]
    fn an_item_s_view_of_its_own_names_its_images() {
        let got = named(
            r#"[{"type": "item", "icon": "ui/i.png", "held_view": {"zoom": 1,
                "overlay": "ui/o.png",
                "needle": {"image": "ui/card.png", "centre": [0.5, 0.5], "radius": 0.4,
                           "turns_with": "heading"},
                "font": {"image": "ui/digits.png", "chars": "0123456789"}}}]"#,
        );
        assert_eq!(
            got,
            [
                (Named::Icon, "ui/i.png".to_string()),
                (Named::Image, "ui/o.png".to_string()),
                (Named::Image, "ui/card.png".to_string()),
                (Named::Font, "ui/digits.png".to_string()),
            ]
        );
        // The fields as the names of what uses an asset say them.
        let world = World::new("Names", 1);
        let components: Vec<Component> = serde_json::from_str(
            r#"[{"type": "item", "held_view": {"zoom": 2, "overlay": "ring.png"}}]"#,
        )
        .unwrap();
        let mut fields = Vec::new();
        visit_named(&world, &components, &mut |file| fields.push(file.field));
        assert_eq!(fields, ["item.held_view.overlay"]);
        assert!(named(r#"[{"type": "item", "mass_kg": 1}]"#).is_empty());
    }

    #[test]
    fn a_round_or_a_kind_the_world_has_not_names_nothing() {
        assert!(
            named(
                r#"[{"type": "launcher", "ammo": "gone", "loadout": [{"ammo": "gone", "n": 1}]},
                    {"type": "road", "points": [[0, 0], [1, 0]], "markings": [{"kind": "gone"}]},
                    {"type": "sprite", "sheet": "gone", "size_m": [1, 1]}]"#
            )
            .is_empty()
        );
    }
}

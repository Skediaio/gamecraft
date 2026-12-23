//! What an entity names of a pack's `assets/` folder: every model, image and sound file its
//! components show or play ([`visit_named`]). The one place that says so. Whoever hands files
//! to a renderer, exports a world or lists what uses an asset asks here, over the whole world or
//! over the entities that changed, so the two looks cannot part.
//!
//! What the world names outside its entities is not here: the terrain's layers, the prefabs
//! (their components go through this same function), the music, the interface.

use crate::attachments::{Attachment, visit_assets, visit_attached};
use crate::held_view::{HeldView, views_in, views_of};
use crate::{AmmoRun, Component, Launcher, World};

/// What a named file is to the component that names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Named {
    /// A glTF model.
    Model,
    /// An image drawn in the world or in a held view.
    Image,
    /// An item's icon, an image of the inventory screen.
    Icon,
    /// A sound file.
    Sound,
}

/// Calls `visit` with every file of a pack's `assets/` folder that `components` (an entity's, a
/// prefab's) name, in the order they name them; one named twice is visited twice. `world` has
/// what a component refers to by name: the sheets, the road marking kinds and the rounds.
///
/// Every kind of component is listed, so that a new one cannot be forgotten here. A path is
/// given as the component writes it (a vehicle's sounds begin with `assets/`).
pub fn visit_named<'a>(
    world: &'a World,
    components: &'a [Component],
    visit: &mut impl FnMut(Named, &'a str),
) {
    for component in components {
        match component {
            // Its own model, what is mounted on it at any depth, what it wears, and the images
            // of the views its attachments declare.
            Component::Model(m) => {
                visit(Named::Model, &m.asset);
                visit_assets(m, &mut |asset| visit(Named::Model, asset));
                visit_views(views_of(m), visit);
            }
            // Each slot's model with what is mounted on it, in the hands and stowed.
            Component::Weapons(weapons) => {
                for slot in &weapons.slots {
                    if let Some(asset) = &slot.model {
                        visit(Named::Model, asset);
                        visit_mounted(&slot.attachments, visit);
                    }
                    visit_launcher(world, &slot.launcher, visit);
                }
            }
            Component::Launcher(launcher) => visit_launcher(world, launcher, visit),
            Component::Magazine(magazine) => {
                for runs in [&magazine.rounds, &magazine.pattern].into_iter().flatten() {
                    visit_rounds(world, runs, visit);
                }
            }
            Component::Item(item) => {
                if let Some(icon) = &item.icon {
                    visit(Named::Icon, icon);
                }
            }
            Component::Road(road) => {
                let wall = road.flatten.as_ref().and_then(|f| f.wall.as_ref());
                for material in [
                    road.material.as_ref(),
                    wall.and_then(|w| w.material.as_ref()),
                ]
                .into_iter()
                .flatten()
                {
                    for image in material.images() {
                        visit(Named::Image, image);
                    }
                }
                for marking in &road.markings {
                    for image in world
                        .marking_kind(&marking.kind)
                        .into_iter()
                        .flat_map(|kind| kind.images())
                    {
                        visit(Named::Image, image);
                    }
                }
            }
            Component::Decal(decal) => visit(Named::Image, &decal.image),
            Component::Sprite(sprite) => visit_sheet(world, &sprite.sheet, visit),
            Component::TileMap(map) => visit_sheet(world, &map.sheet, visit),
            // The engine's loops and one-shots, and the tyres'. A gunner's ring mount throws no
            // case, so its launcher names nothing.
            Component::Vehicle(vehicle) => {
                let Some(sound) = &vehicle.sound else {
                    continue;
                };
                if let Some(engine) = &sound.engine {
                    for one in &engine.loops {
                        for file in one.on_load.iter().chain(&one.off_load) {
                            visit(Named::Sound, file);
                        }
                    }
                    for file in [&engine.starter, &engine.shutdown, &engine.shift]
                        .into_iter()
                        .flatten()
                    {
                        visit(Named::Sound, file);
                    }
                }
                for tyre in &sound.tyres {
                    visit(Named::Sound, &tyre.file);
                }
            }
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
            | Component::Breakable(_)
            | Component::Tool(_) => {}
        }
    }
}

/// What a list of attachments names: their models at any depth and their views' images.
fn visit_mounted<'a>(mounted: &'a [Attachment], visit: &mut impl FnMut(Named, &'a str)) {
    visit_attached(mounted, &mut |asset| visit(Named::Model, asset));
    visit_views(views_in(mounted), visit);
}

fn visit_views<'a>(views: Vec<&'a HeldView>, visit: &mut impl FnMut(Named, &'a str)) {
    for image in views.into_iter().flat_map(HeldView::images) {
        visit(Named::Image, image);
    }
}

fn visit_sheet<'a>(world: &'a World, sheet: &str, visit: &mut impl FnMut(Named, &'a str)) {
    if let Some(sheet) = world.sheet(sheet) {
        visit(Named::Image, &sheet.image);
    }
}

/// The spent cases of the rounds a launcher fires. Its parts, its own case and its magazine are
/// nodes of the model it is on.
fn visit_launcher<'a>(
    world: &'a World,
    launcher: &'a Launcher,
    visit: &mut impl FnMut(Named, &'a str),
) {
    if let Some(id) = &launcher.ammo {
        visit_case(world, id, visit);
    }
    for runs in [&launcher.loadout, &launcher.pattern].into_iter().flatten() {
        visit_rounds(world, runs, visit);
    }
}

fn visit_rounds<'a>(world: &'a World, runs: &'a [AmmoRun], visit: &mut impl FnMut(Named, &'a str)) {
    for run in runs {
        visit_case(world, &run.ammo, visit);
    }
}

fn visit_case<'a>(world: &'a World, round: &str, visit: &mut impl FnMut(Named, &'a str)) {
    if let Some(case) = world.ammo(round).and_then(|ammo| ammo.case.as_ref()) {
        visit(Named::Model, &case.asset);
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
        visit_named(&world, &components, &mut |named, path| {
            out.push((named, path.to_string()));
        });
        out
    }

    #[test]
    fn a_vehicle_names_its_sounds_and_a_weapon_slot_its_model_and_mounts() {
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

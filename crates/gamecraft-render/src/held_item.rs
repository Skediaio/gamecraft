//! The weapon a character holds, and how to draw it (`docs/design/held-weapon.md`, *Which
//! weapon*): one resolution step every picture of a held weapon goes through.
//!
//! **Sources, in order.** A character with its own `launcher` draws as it always did: the
//! first model mounted on its own model. A character with `weapons` holds the model of the
//! slot in its hands with what is mounted on it, and a slot without a model what the
//! character's own model mounts at [`HELD_SOCKET`] ([`crate::held::carried_in`]): the same
//! mount, so the same picture. Else a character with weapon slots
//! (`docs/design/inventory.md`, *Weapons*) holds the item in the slot its container's `held`
//! names: that item's own `model` component, with the item's `launcher` (its separable parts,
//! its top round, its muzzle) and what is mounted on the item's model. `held: null`, an empty
//! slot or an item without a visible model hold nothing.
//!
//! **How it is drawn.** The held item is mounted on its holder's model at [`HELD_SOCKET`], as
//! the first attachment, for the pictures alone ([`in_hands`]): from there the first person
//! holds it on the eye's frame and the third person shows it on the hand, as a weapon mounted
//! on a `launcher` character's model is held and shown. The item stays stowed in the world:
//! nothing of this reaches the simulation, the document or the state hash, and every other
//! stowed item stays undrawn.
//!
//! **Its view of its own.** The item may declare a `held_view` (`docs/design/held-weapon.md`,
//! *Held view*): [`HeldItem::mount`] carries it over onto the mount, so the window raises the
//! item with `raise_held` and lays its compass on the map as it does a mount's view, through
//! one resolution ([`view_of`]). A view on anything mounted on the item is not raised, as on
//! a launcher character (*Which weapon*: the first mount alone).
//!
//! **Over a switch** the hands hold what `held` names: the simulation moves `held` when the
//! switch ends, so the item put away stays in the hands until then and the item drawn
//! replaces it at the switch's end.
//!
//! **Cost.** The holders are found through the items in slots and the containers that list
//! them, by id ([`holders`]): no walk of the world, per sync.

use gamecraft_world::attachments::Attachment;
use gamecraft_world::held_view::HeldView;
use gamecraft_world::{Entity, EntityId, Launcher, Model, World};
use std::borrow::Cow;

/// The socket of a holder's model a held item is mounted on: the right hand of the base
/// body (`docs/design/held-weapon.md`). The socket a `weapons` slot without a `held_socket`
/// is held at too, and where a slot without a `model` finds its weapon
/// ([`crate::held::carried_in`]).
pub const HELD_SOCKET: &str = "hand_r";

/// The item a character with weapon slots holds, as it is drawn ([`held_item`]).
#[derive(Clone, Copy, Debug)]
pub struct HeldItem<'a> {
    /// The item entity.
    pub item: EntityId,
    /// The name of the weapon slot it is in (the container's `held`).
    pub slot: &'a str,
    /// The item's own model: its asset, its scale and what is mounted on it.
    pub model: &'a Model,
    /// The item's launcher, when it has one: its separable parts, its top round.
    pub launcher: Option<&'a Launcher>,
    /// The item's view of its own (`item.held_view`), when it declares one.
    pub held_view: Option<&'a HeldView>,
}

impl HeldItem<'_> {
    /// The item mounted on its holder's model at [`HELD_SOCKET`], with what is mounted on it
    /// and the item's view of its own ([`Self::held_view`]): the first mount, as a window and
    /// a picture look through it.
    pub fn mount(&self) -> Attachment {
        Attachment {
            scale: self.model.scale,
            attachments: self.model.attachments.clone(),
            held_view: self.held_view.cloned(),
            ..Attachment::new(HELD_SOCKET, &self.model.asset)
        }
    }
}

/// The view of its own that what `character` carries declares: the one `raise_held` raises and
/// a map's compass and readouts come from. The first model mounted on the character's model as
/// the pictures hold it ([`in_hands`]): the item in its hands with its own `held_view`
/// ([`HeldItem`]), else the first mount on its own model; `None` without one. A view on
/// anything mounted deeper is not raised.
pub fn view_of<'a>(world: &'a World, character: &'a Entity) -> Option<&'a HeldView> {
    // Nothing is mounted on a body without a model: a capsule holds nothing up to the eye.
    character.model()?;
    match held_item(world, character) {
        Some(held) => held.held_view,
        None => character
            .model()
            .and_then(|m| m.attachments.first())
            .and_then(|first| first.held_view.as_ref()),
    }
}

/// The item `character` holds in its hands, when it is a character with weapon slots that
/// holds one with a visible model ([`self`]); `None` for a character with its own `launcher`
/// or `weapons` (those draw as they always did), for empty hands (`held: null`, an empty
/// slot, a slot that is no weapon slot) and for an item `world` does not have (the scene's
/// view, in which a held item is already mounted on its holder).
pub fn held_item<'a>(world: &'a World, character: &'a Entity) -> Option<HeldItem<'a>> {
    if character.launcher().is_some() || character.weapons().is_some() {
        return None;
    }
    character.character()?;
    let container = character.container()?;
    let name = container.held.as_deref()?;
    let slot = container
        .slot(name)
        .filter(|slot| slot.weapon_key.is_some())?;
    let id = *slot.items.first()?;
    let item = world.entity(id)?;
    let held_view = item.item().and_then(|item| item.held_view.as_ref());
    Some(HeldItem {
        item: id,
        slot: name,
        model: item.visible_model()?,
        launcher: item.launcher(),
        held_view,
    })
}

/// The launcher that acts in `character`'s hands for a picture: its own, else that of the
/// item it holds ([`held_item`]). The slots of `weapons` are not looked at: their launcher
/// goes with the slot in the hands.
pub fn launcher_of<'a>(world: &'a World, character: &'a Entity) -> Option<&'a Launcher> {
    character
        .launcher()
        .or_else(|| held_item(world, character)?.launcher)
}

/// `character` as the pictures see it: with the item it holds mounted first on its model at
/// [`HELD_SOCKET`] ([`HeldItem::mount`]); the character as it is when it holds no item, or has
/// no model to mount one on (a capsule holds nothing that is drawn).
pub fn in_hands<'a>(world: &World, character: &'a Entity) -> Cow<'a, Entity> {
    let Some(mount) = held_item(world, character).map(|held| held.mount()) else {
        return Cow::Borrowed(character);
    };
    if character.model().is_none() {
        return Cow::Borrowed(character);
    }
    let mut shown = character.clone();
    if let Some(model) = shown.model_mut() {
        model.attachments.insert(0, mount);
    }
    Cow::Owned(shown)
}

/// The characters of `world` that hold an item with a model, in id order, with the item each
/// holds: found through the items in slots and the containers that list them, by id.
pub fn holders(world: &World) -> Vec<(EntityId, HeldItem<'_>)> {
    let mut out: Vec<(EntityId, HeldItem<'_>)> = world
        .stowed_ids()
        .into_iter()
        .filter_map(|id| {
            let holder = world.entity(world.container_of(id)?)?;
            let held = held_item(world, holder).filter(|held| held.item == id)?;
            holder.model()?;
            Some((holder.id, held))
        })
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

/// The scene's view of `world` (`view`: the world without the items in slots,
/// [`World::without_stowed`]) with every held item mounted on its holder ([`in_hands`]):
/// `view` as it is when nobody holds one.
pub(crate) fn mounted<'a>(world: &World, view: Cow<'a, World>) -> Cow<'a, World> {
    let mounts: Vec<(EntityId, Attachment)> = holders(world)
        .into_iter()
        .map(|(holder, held)| (holder, held.mount()))
        .collect();
    if mounts.is_empty() {
        return view;
    }
    let mut view = view.into_owned();
    for (holder, mount) in mounts {
        if let Some(model) = view.entity_mut(holder).and_then(Entity::model_mut) {
            model.attachments.insert(0, mount);
        }
    }
    Cow::Owned(view)
}

/// The separable nodes of the launchers of the held items of `world`, by the asset of the
/// item's model ([`gamecraft_world::Launcher::part_nodes`]): what the renderer reads those
/// models with, as it reads the model of an entity with a launcher.
pub(crate) fn separable(world: &World) -> Vec<(String, Vec<String>)> {
    holders(world)
        .into_iter()
        .filter_map(|(_, held)| {
            let launcher = held.launcher?;
            Some((
                held.model.asset.clone(),
                launcher
                    .part_nodes()
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;
    use gamecraft_world::attachments::Socket;
    use gamecraft_world::{Character, Component, Container, EntityDraft, Item, Slot};
    use std::collections::BTreeMap;

    const BODY: &str = "models/body.glb";
    const RIFLE: &str = "models/rifle.glb";
    const PISTOL: &str = "models/pistol.glb";

    fn weapon_slot(name: &str, key: u8) -> Slot {
        Slot {
            weapon_key: Some(key),
            max_count: Some(1),
            ..Slot::named(name)
        }
    }

    fn item(world: &mut World, asset: &str) -> EntityId {
        world
            .add_entity(EntityDraft {
                components: vec![
                    Component::Item(Item::default()),
                    Component::Launcher(Launcher::default()),
                    Component::Model(Model::of(asset)),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// A character with a rifle in `primary` (key 1) and a pistol in `sidearm` (key 3),
    /// holding `held`; the rifle and the pistol, by id.
    fn kit(held: Option<&str>) -> (World, EntityId, EntityId, EntityId) {
        let mut world = World::new("kit", 1);
        let character = world
            .add_entity(EntityDraft {
                name: "Rifleman".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Model(Model::of(BODY)),
                    Component::Container(Container {
                        held: held.map(str::to_string),
                        slots: vec![
                            Slot::named("pocket"),
                            weapon_slot("primary", 1),
                            weapon_slot("sidearm", 3),
                        ],
                        ..Container::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let rifle = item(&mut world, RIFLE);
        let pistol = item(&mut world, PISTOL);
        world.stow(rifle, character, "primary").unwrap();
        world.stow(pistol, character, "sidearm").unwrap();
        (world, character, rifle, pistol)
    }

    #[test]
    fn the_item_in_the_held_slot_is_held_and_nothing_else() {
        let (world, character, rifle, _) = kit(Some("primary"));
        let e = world.entity(character).unwrap();
        let held = held_item(&world, e).unwrap();
        assert_eq!(held.item, rifle);
        assert_eq!(held.slot, "primary");
        assert_eq!(held.model.asset, RIFLE);
        assert!(held.launcher.is_some());
        assert_eq!(launcher_of(&world, e), held.launcher);
        let (world, character, _, pistol) = kit(Some("sidearm"));
        let held = held_item(&world, world.entity(character).unwrap()).unwrap();
        assert_eq!((held.item, held.model.asset.as_str()), (pistol, PISTOL));
        let (world, character, _, _) = kit(None);
        assert!(held_item(&world, world.entity(character).unwrap()).is_none());
        // A slot that is no weapon slot holds nothing, whatever an unchecked `held` says (a
        // world refuses it; a picture of one is drawn all the same).
        let (mut world, character, _, _) = kit(None);
        let spare = item(&mut world, PISTOL);
        world.stow(spare, character, "pocket").unwrap();
        let e = world.entity_mut(character).unwrap();
        e.container_mut().unwrap().held = Some("pocket".into());
        assert!(held_item(&world, world.entity(character).unwrap()).is_none());
    }

    #[test]
    fn a_launcher_character_draws_as_it_did() {
        let (mut world, character, _, _) = kit(Some("primary"));
        world
            .entity_mut(character)
            .unwrap()
            .components
            .push(Component::Launcher(Launcher::default()));
        let e = world.entity(character).unwrap();
        assert!(held_item(&world, e).is_none());
        assert!(matches!(in_hands(&world, e), Cow::Borrowed(_)));
    }

    #[test]
    fn the_held_item_is_mounted_first_on_the_hand_for_the_pictures_alone() {
        let (world, character, rifle, _) = kit(Some("primary"));
        let e = world.entity(character).unwrap();
        let shown = in_hands(&world, e);
        let first = &shown.model().unwrap().attachments[0];
        assert_eq!(
            (first.socket.as_str(), first.asset.as_str()),
            (HELD_SOCKET, RIFLE)
        );
        // The world is untouched: the character has no attachment, the rifle stays stowed.
        assert!(e.model().unwrap().attachments.is_empty());
        assert!(world.is_stowed(rifle));
        // The scene's view: the stowed items gone, the held one mounted on its holder.
        let view = mounted(&world, world.without_stowed());
        assert!(view.entity(rifle).is_none());
        let model = view.entity(character).unwrap().model().unwrap();
        assert_eq!(model.attachments.len(), 1);
        assert_eq!(model.attachments[0].asset, RIFLE);
        // In the view the item is no longer there: nothing is mounted twice.
        let again = in_hands(&view, view.entity(character).unwrap());
        assert_eq!(again.model().unwrap().attachments.len(), 1);
        assert_eq!(holders(&world).len(), 1);
        assert!(holders(&view).is_empty());
    }

    /// A held view narrowing to `fov_deg`, as a file writes it.
    fn view(fov_deg: f64) -> HeldView {
        serde_json::from_value(serde_json::json!({"fov_deg": fov_deg})).unwrap()
    }

    /// The kit with a rifle whose item declares a view of its own and whose model carries a
    /// mount with one of its own, both held in `primary`.
    fn kit_with_views() -> (World, EntityId, EntityId) {
        let (mut world, character, rifle, _) = kit(Some("primary"));
        let e = world.entity_mut(rifle).unwrap();
        e.item_mut().unwrap().held_view = Some(view(8.0));
        e.model_mut().unwrap().attachments.push(Attachment {
            held_view: Some(view(5.0)),
            ..Attachment::new("top", "models/sight.glb")
        });
        (world, character, rifle)
    }

    #[test]
    fn the_item_s_view_of_its_own_is_carried_by_the_mount_and_wins_over_a_mount_s() {
        let (world, character, rifle) = kit_with_views();
        let e = world.entity(character).unwrap();
        let held = held_item(&world, e).unwrap();
        assert_eq!(
            held.held_view,
            world
                .entity(rifle)
                .unwrap()
                .item()
                .unwrap()
                .held_view
                .as_ref()
        );
        let mount = held.mount();
        assert_eq!(mount.held_view.as_ref().map(|v| v.fov_deg), Some(Some(8.0)));
        // Shown in the hands: the first mount carries the item's view, not the sight's.
        let shown = in_hands(&world, e);
        let first = shown.model().unwrap().attachments.first().unwrap();
        assert_eq!(first.held_view.as_ref().map(|v| v.fov_deg), Some(Some(8.0)));
        assert_eq!(
            first
                .attachments
                .first()
                .unwrap()
                .held_view
                .as_ref()
                .map(|v| v.fov_deg),
            Some(Some(5.0)),
            "the sight is mounted on the item with its own view, one deeper"
        );
        // One resolution for the window and a picture: the item's own.
        let view = view_of(&world, e).unwrap();
        assert_eq!(view.field_of_view_deg(70.0), 8.0);
        // The scene's view mounts the same.
        let scene = mounted(&world, world.without_stowed());
        assert_eq!(
            view_of(&scene, scene.entity(character).unwrap()).map(|v| v.field_of_view_deg(70.0)),
            Some(8.0)
        );
        // The world is untouched: the item keeps its view, the character has no mount.
        assert!(e.model().unwrap().attachments.is_empty());
        assert!(world.is_stowed(rifle));
    }

    #[test]
    fn without_a_view_of_its_own_a_held_item_mount_s_view_is_not_raised() {
        // Only the sight on the item declares one: a deeper mount's is not looked through, as
        // on a launcher character.
        let (mut world, character, rifle, _) = kit(Some("primary"));
        let e = world.entity_mut(rifle).unwrap();
        e.model_mut().unwrap().attachments.push(Attachment {
            held_view: Some(view(5.0)),
            ..Attachment::new("top", "models/sight.glb")
        });
        let e = world.entity(character).unwrap();
        assert!(held_item(&world, e).unwrap().held_view.is_none());
        assert!(held_item(&world, e).unwrap().mount().held_view.is_none());
        assert!(view_of(&world, e).is_none());
        // The item's own is the one.
        world
            .entity_mut(rifle)
            .unwrap()
            .item_mut()
            .unwrap()
            .held_view = Some(view(8.0));
        assert_eq!(
            view_of(&world, world.entity(character).unwrap()).map(|v| v.fov_deg),
            Some(Some(8.0))
        );
        // A launcher character looks through the first mount on its own model, as before.
        let (mut world, character, _, _) = kit(None);
        world
            .entity_mut(character)
            .unwrap()
            .components
            .push(Component::Launcher(Launcher::default()));
        world
            .entity_mut(character)
            .unwrap()
            .model_mut()
            .unwrap()
            .attachments
            .push(Attachment {
                held_view: Some(view(6.0)),
                ..Attachment::new(HELD_SOCKET, "models/binoculars.glb")
            });
        assert_eq!(
            view_of(&world, world.entity(character).unwrap()).map(|v| v.fov_deg),
            Some(Some(6.0))
        );
        // Without a model nothing is mounted and nothing is raised.
        let (world, character, _, _) = kit(Some("primary"));
        let mut bare = world.entity(character).unwrap().clone();
        let _ = bare.remove_component("model");
        assert!(view_of(&world, &bare).is_none());
    }

    #[test]
    fn empty_hands_mount_nothing_and_the_view_is_the_world_without_stowed_items() {
        let (world, character, _, _) = kit(None);
        let view = mounted(&world, world.without_stowed());
        assert!(
            view.entity(character)
                .unwrap()
                .model()
                .unwrap()
                .attachments
                .is_empty()
        );
        assert!(separable(&world).is_empty());
    }

    #[test]
    fn what_a_kit_carries_is_what_the_same_weapon_mounted_on_a_launcher_character_carries() {
        let (mut world, character, _, _) = kit(Some("primary"));
        let socket = |position: [f64; 3]| Socket {
            position,
            rotation: [0.0, 0.0, 0.0, 1.0],
            hides: Vec::new(),
            joint: None,
            local: Default::default(),
            covers: Vec::new(),
        };
        let (hand, muzzle) = (socket([0.2, 1.3, -0.25]), socket([0.0, 0.05, -0.5]));
        let sockets: BTreeMap<String, BTreeMap<String, Socket>> = [
            (BODY.to_string(), [(HELD_SOCKET.to_string(), hand)].into()),
            (RIFLE.to_string(), [("muzzle".to_string(), muzzle)].into()),
        ]
        .into();
        world.set_model_sockets(sockets);
        let launcher_character = world
            .add_entity(EntityDraft {
                components: vec![
                    Component::Character(Character::default()),
                    Component::Launcher(Launcher::default()),
                    Component::Model(Model {
                        attachments: vec![Attachment::new(HELD_SOCKET, RIFLE)],
                        ..Model::of(BODY)
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let kit = crate::held::carried(&world, world.entity(character).unwrap()).unwrap();
        let plain =
            crate::held::carried(&world, world.entity(launcher_character).unwrap()).unwrap();
        assert_eq!(kit, plain);
        assert_eq!(kit.muzzle_m, Some([0.0, 0.05, -0.5]));
    }
}

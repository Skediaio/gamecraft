//! Views of a world holding only some of its entities (`resident`): what a host that streams
//! cells draws. The view keeps what it is told, follows the world for what changed without
//! walking it again, and is made again when the world cannot be compared with what it was.

use crate::{Component, Entity, EntityDraft, EntityId, Shape, ShapeKind, World, entity_walks};

fn world(n: usize) -> World {
    let mut w = World::new("cells", 7);
    for i in 0..n {
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [i as f64 * 50.0, 0.0, 0.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [2.0, 2.0, 2.0],
                color: [0.5, 0.5, 0.5],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// The west half: the cells round a viewer at the origin keep what stands under 300 m.
fn west(e: &Entity) -> bool {
    e.position[0] < 300.0
}

fn ids(w: &World) -> Vec<EntityId> {
    w.entities().map(|e| e.id).collect()
}

/// The id of `Box i` ([`world`]): the first entity of a world is 1.
fn id(i: usize) -> EntityId {
    EntityId(u64::try_from(i).unwrap_or(u64::MAX) + 1)
}

#[test]
fn a_view_keeps_what_it_is_told_and_nothing_else() {
    let mut w = world(10);
    let walks = entity_walks();
    let view = w.view_keeping(&mut west);
    assert_eq!(entity_walks() - walks, 1, "one walk of the world");
    assert_eq!(view.entity_count(), 6, "{:?}", ids(&view));
    assert!(view.entities().all(|e| e.position[0] < 300.0));
    assert_eq!(view.entity(id(5)).map(|e| e.name.as_str()), Some("Box 5"));
    assert!(view.entity(id(6)).is_none(), "300 m is not under 300 m");
    // Everything else is the world's.
    assert_eq!(view.name, w.name);
    assert_eq!(view.seed, w.seed);
    assert_eq!(view.terrain, w.terrain);
    assert_eq!(view.environment, w.environment);
    assert_eq!(view.next_entity_id(), w.next_entity_id());
    // Nothing left out: the view is the world.
    let all = w.view_keeping(&mut |_: &Entity| true);
    assert_eq!(ids(&all), ids(&w));
    assert_eq!(all, w);
    // The world itself is not touched.
    assert_eq!(w.entity_count(), 10);
    w.remove_entity(id(0));
    assert_eq!(
        view.entity_count(),
        6,
        "the view shares entities, not the map"
    );
}

#[test]
fn a_view_is_brought_level_for_what_changed_without_a_walk() {
    let mut w = world(10);
    let source = w.clone();
    let mut view = w.view_keeping(&mut west);
    assert_eq!(view.entity_count(), 6);
    // A kept box moves: the view has it where it is now.
    if let Some(e) = w.entity_mut(id(1)) {
        e.position = [10.0, 0.0, 40.0];
    }
    // One that was left out moves into the west: it comes in.
    if let Some(e) = w.entity_mut(id(8)) {
        e.position = [120.0, 0.0, 0.0];
    }
    // One that was kept walks east, out of the cells: it goes.
    if let Some(e) = w.entity_mut(id(4)) {
        e.position = [900.0, 0.0, 0.0];
    }
    // One left out that changes there changes nothing in the view.
    if let Some(e) = w.entity_mut(id(9)) {
        e.name = "Far".into();
    }
    // A new entity in the west comes; one in the east does not.
    let near = w
        .add_entity(EntityDraft {
            name: "Near".into(),
            position: [5.0, 0.0, 5.0],
            ..EntityDraft::default()
        })
        .unwrap();
    let far = w
        .add_entity(EntityDraft {
            name: "Far new".into(),
            position: [905.0, 0.0, 0.0],
            ..EntityDraft::default()
        })
        .unwrap();
    let walks = entity_walks();
    let touched = w.refresh_view(&mut view, &source, &mut west);
    assert_eq!(
        entity_walks(),
        walks,
        "no walk of the world: the change list"
    );
    assert_eq!(
        touched,
        Some(vec![id(1), id(4), id(8), near]),
        "only these differ in the view"
    );
    assert_eq!(view.entity_count(), 7, "{:?}", ids(&view));
    assert_eq!(
        view.entity(id(1)).map(|e| e.position),
        Some([10.0, 0.0, 40.0])
    );
    assert_eq!(
        view.entity(id(8)).map(|e| e.position),
        Some([120.0, 0.0, 0.0])
    );
    assert!(view.entity(id(4)).is_none(), "it walked out of the cells");
    assert!(
        view.entity(id(9)).is_none(),
        "still left out, changed or not"
    );
    assert!(view.entity(near).is_some());
    assert!(view.entity(far).is_none(), "the far new one stays out");
    assert_eq!(view.next_entity_id(), w.next_entity_id());
    // The same again: nothing differs, and the view is as if made again.
    let again = w.refresh_view(&mut view, &w, &mut west);
    assert_eq!(again, Some(Vec::new()));
    assert_eq!(view, w.view_keeping(&mut west));
    // The world itself kept everything.
    assert_eq!(w.entity_count(), 12);
}

#[test]
fn a_view_is_made_again_when_the_world_cannot_be_compared() {
    let mut w = world(8);
    let source = w.clone();
    let mut view = w.view_keeping(&mut west);
    // An entity of the source is gone from the world: it goes from the view by the change
    // list, and is the change reported when the view held it.
    let gone = w.entities().last().map(|e| e.id).unwrap();
    assert!(!west(w.entity(gone).unwrap()), "it stood in the east");
    w.remove_entity(gone);
    assert_eq!(
        w.refresh_view(&mut view, &source, &mut west),
        Some(Vec::new())
    );
    assert_eq!(view, w.view_keeping(&mut west));
    let source = w.clone();
    w.remove_entity(id(2));
    assert_eq!(
        w.refresh_view(&mut view, &source, &mut west),
        Some(vec![id(2)])
    );
    assert_eq!(view, w.view_keeping(&mut west));
    // Another copy of an entity, the same: the map counts it changed, the view does not.
    let mut twin = w.clone();
    let same = w.entity(id(3)).cloned().unwrap();
    twin.entities.insert(id(3), same);
    assert_eq!(
        twin.changes_since(&w).map(|c| c.changed),
        Some(vec![id(3)]),
        "another copy for the map"
    );
    assert_eq!(
        twin.refresh_view(&mut view, &w, &mut west),
        Some(Vec::new()),
        "the same for the view"
    );
    // When the world went back in its ids the two cannot be compared: the view is left as
    // it is, and the caller makes it again.
    let mut back = w.clone();
    back.next_entity_id = EntityId(1);
    let before = view.clone();
    assert_eq!(
        back.refresh_view(&mut view, &w, &mut west),
        None,
        "the ids went down"
    );
    assert_eq!(view, before, "untouched");
    view = back.view_keeping(&mut west);
    assert_eq!(view.next_entity_id(), back.next_entity_id());
    assert_eq!(view.entity_count(), 5, "{:?}", ids(&view));
}

#[test]
fn a_view_of_a_world_with_nothing_left_out_is_the_world() {
    let mut w = world(4);
    let mut view = w.view_keeping(&mut |_: &Entity| true);
    assert_eq!(view.entity_count(), 4);
    let source = w.clone();
    if let Some(e) = w.entity_mut(id(0)) {
        e.position = [1.0, 2.0, 3.0];
    }
    let touched = w.refresh_view(&mut view, &source, &mut |_: &Entity| true);
    assert_eq!(touched, Some(vec![id(0)]));
    assert_eq!(view, w);
}

/// Every walk is told by the place that asked for it: two walks from one line count there,
/// a walk from another line beside them, and nothing else is named in between.
#[test]
fn a_walk_is_told_by_the_place_that_asked_for_it() {
    let w = world(10);
    let before = crate::entity_walk_places();
    for _ in 0..2 {
        assert_eq!(w.entities().count(), 10);
    }
    assert_eq!(w.entities().count(), 10);
    let since = crate::entity_walk_places_since(&before);
    let here: Vec<(&str, u64)> = since
        .iter()
        .map(|(place, count)| (place.as_str(), *count))
        .collect();
    assert_eq!(here.len(), 2, "{since:?}");
    assert!(
        here.iter().all(|(place, _)| place.contains("resident.rs:")),
        "{since:?}"
    );
    assert_eq!(here.iter().map(|(_, count)| *count).sum::<u64>(), 3);
    assert!(here.iter().any(|(_, count)| *count == 2), "{since:?}");
    assert!(crate::entity_walk_places_since(&crate::entity_walk_places()).is_empty());
}

//! A card's `meta`: kept as the pack wrote it, and the same object however it is written. A
//! card read typed (a pack's `ammo.json`, a journal file) keeps the text; a save is a JSON
//! value, where the object is compact with its keys sorted. The journal of a save is compared
//! with the journal of the run card by card, so both must be the same card (2026-12-07).

use crate::Ammo;

/// A card as a pack writes it by hand: the `meta` over several lines, its keys unsorted.
const CARD: &str = r#"{"id": "note", "name": "a noted round", "calibre": "standard",
  "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0,
  "meta": {
    "z": [1, 2],
    "a": "notes",
    "deep": {"y": 1, "x": [true, null]}
  }}"#;
const META: &str = r#"{
    "z": [1, 2],
    "a": "notes",
    "deep": {"y": 1, "x": [true, null]}
  }"#;
/// The same object as a JSON value writes it.
const META_COMPACT: &str = r#"{"a":"notes","deep":{"x":[true,null],"y":1},"z":[1,2]}"#;

fn typed(meta: &str) -> Ammo {
    serde_json::from_str(&CARD.replace(META, meta)).unwrap()
}

/// The card through a JSON value, as a save carries it.
fn valued(card: &Ammo) -> Ammo {
    serde_json::from_value(serde_json::to_value(card).unwrap()).unwrap()
}

#[test]
fn a_meta_is_kept_as_it_stands_and_is_the_same_object_however_it_is_written() {
    let card = typed(META);
    // Read typed, the text is the pack's, spacing and order included, and it is written
    // back as it stands.
    assert_eq!(card.meta.as_ref().unwrap().as_json(), META);
    assert!(serde_json::to_string(&card).unwrap().contains(META));
    // Through a value the text is another: compact, the keys sorted, at every depth.
    let save = valued(&card);
    assert_eq!(save.meta.as_ref().unwrap().as_json(), META_COMPACT);
    assert_ne!(
        card.meta.as_ref().unwrap().as_json(),
        save.meta.as_ref().unwrap().as_json()
    );
    // And it is the same card all the same, both ways, and with a card read from the value's
    // own text (a journal file written from a resumed run).
    assert_eq!(card, save);
    assert_eq!(save, card);
    let reread: Ammo = serde_json::from_str(&serde_json::to_string(&save).unwrap()).unwrap();
    assert_eq!(reread.meta.as_ref().unwrap().as_json(), META_COMPACT);
    assert_eq!(card, reread);
    assert_eq!(valued(&card), valued(&reread));
    // The same text is the same card.
    assert_eq!(card, typed(META));
    assert_eq!(save, valued(&card));
}

#[test]
fn another_meta_is_another_card_however_it_is_written() {
    let card = typed(META);
    for other in [
        // Another text for another object.
        r#"{"z": [1, 2], "a": "other notes", "deep": {"y": 1, "x": [true, null]}}"#,
        r#"{"z": [1, 3], "a": "notes", "deep": {"y": 1, "x": [true, null]}}"#,
        r#"{"z": [1, 2], "a": "notes", "deep": {"y": 2, "x": [true, null]}}"#,
        r#"{"z": [1, 2], "a": "notes", "deep": {"y": 1, "x": [true]}}"#,
        // A key more, even one that holds nothing, is another object.
        r#"{"z": [1, 2], "a": "notes", "deep": {"y": 1, "x": [true, null]}, "b": null}"#,
        r#"{"a": "notes", "deep": {"x": [true, null], "y": 1}}"#,
    ] {
        let other = typed(other);
        assert_ne!(
            card.meta,
            other.meta,
            "{}",
            other.meta.as_ref().unwrap().as_json()
        );
        assert_ne!(card, other);
        assert_ne!(valued(&card), valued(&other));
        assert_ne!(
            card,
            valued(&other),
            "the typed card and the other one's value"
        );
        assert_ne!(
            valued(&card),
            other,
            "the card's value and the other typed one"
        );
    }
    // A round without a `meta` is another card too.
    let bare: Ammo =
        serde_json::from_str(&CARD.replace(&format!(",\n  \"meta\": {META}"), "")).unwrap();
    assert!(bare.meta.is_none());
    assert_ne!(card, bare);
    assert_ne!(card, valued(&bare));
}

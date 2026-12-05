//! The format framework (`format.rs`): a document's version, the steps from an older one,
//! and the refusals.

use crate::format::{
    ENGINE_VERSION, Format, Read, UNKNOWN_KEY_HINT, VersionError, present, with_unknown_key_hint,
};
use serde_json::{Map, Value, json};

/// A test-only history of a document: version 1 called its name `title` and gave its count
/// as text; version 2 renamed the one; version 3 made the other a number.
fn title_to_name(doc: &mut Map<String, Value>) -> Result<(), String> {
    let Some(title) = doc.remove("title") else {
        return Err("the document has no `title`".into());
    };
    doc.insert("name".into(), title);
    Ok(())
}

fn count_as_number(doc: &mut Map<String, Value>) -> Result<(), String> {
    let Some(count) = doc.get("count").cloned() else {
        return Ok(());
    };
    let Some(text) = count.as_str() else {
        return Err("`count` is not text".into());
    };
    match text.parse::<u64>() {
        Ok(n) => {
            doc.insert("count".into(), Value::from(n));
            Ok(())
        }
        Err(_) => Err(format!("`count` is {text:?}, not a whole number")),
    }
}

const TEST: Format = Format {
    kind: "a test document",
    key: "test",
    current: 3,
    steps: &[title_to_name, count_as_number],
};

fn doc(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("an object")
}

#[test]
fn the_steps_run_in_order_and_the_key_says_the_current_version() {
    let mut d = doc(json!({"test": 1, "title": "A", "count": "7"}));
    assert_eq!(TEST.read(&mut d), Ok(Read::Older(1)));
    assert_eq!(d, doc(json!({"test": 3, "name": "A", "count": 7})));
    // From version 2 only the second step runs.
    let mut d = doc(json!({"test": 2, "name": "A", "count": "7", "extra": true}));
    assert_eq!(TEST.read(&mut d), Ok(Read::Older(2)));
    assert_eq!(
        d,
        doc(json!({"test": 3, "name": "A", "count": 7, "extra": true})),
        "a step changes what it names and nothing else"
    );
    // Of the current version: nothing runs.
    let mut d = doc(json!({"test": 3, "name": "A"}));
    assert_eq!(TEST.read(&mut d), Ok(Read::Current));
    assert_eq!(d, doc(json!({"test": 3, "name": "A"})));
    assert_eq!(TEST.oldest(), 1);
}

#[test]
fn a_file_without_the_key_is_version_1() {
    let mut d = doc(json!({"title": "A", "count": "7"}));
    assert_eq!(TEST.check(None), Ok(Read::Older(1)));
    assert_eq!(TEST.read(&mut d), Ok(Read::Older(1)));
    assert_eq!(d, doc(json!({"test": 3, "name": "A", "count": 7})));
    // Of a format at version 1: the current version, and the key is written all the same.
    let one = Format {
        kind: "a document",
        key: "test",
        current: 1,
        steps: &[],
    };
    let mut d = doc(json!({"name": "A"}));
    assert_eq!(one.check(None), Ok(Read::Current));
    assert_eq!(one.read(&mut d), Ok(Read::Current));
    assert_eq!(d, doc(json!({"test": 1, "name": "A"})));
}

#[test]
fn a_newer_file_is_refused_whole_naming_both_versions_and_the_engine() {
    for found in [4u32, 5, u32::MAX] {
        let mut d = doc(json!({"test": found, "title": "A", "count": "7"}));
        let before = d.clone();
        let e = TEST.read(&mut d).unwrap_err().to_string();
        assert!(
            e.contains(&format!(
                "test (the format version of a test document) is {found}"
            )),
            "{e}"
        );
        assert!(e.contains("reads version 3 only"), "{e}");
        assert!(e.contains(ENGINE_VERSION), "{e}");
        assert!(e.contains("newer engine wrote the file"), "{e}");
        assert_eq!(d, before, "nothing of a refused document is touched");
    }
    let mut d = doc(json!({"test": 4}));
    let e = TEST.migrate(&mut d, 4).unwrap_err();
    assert!(matches!(e, VersionError { .. }));
    assert!(e.to_string().contains("is 4"), "{e}");
}

#[test]
fn a_version_below_the_first_step_is_refused() {
    let mut d = doc(json!({"test": 0}));
    let e = TEST.read(&mut d).unwrap_err().to_string();
    assert!(e.contains("is 0; versions start at 1"), "{e}");
    assert!(e.contains("reads version 3 only"), "{e}");
    assert!(!e.contains("newer engine"), "{e}");
    // `migrate` refuses it too, called with a version of its own.
    assert!(TEST.migrate(&mut d, 0).is_err());
    assert_eq!(d, doc(json!({"test": 0})));
}

#[test]
fn a_value_that_is_not_a_version_is_refused_naming_it() {
    let long = "x".repeat(100);
    for (value, needle) in [
        (json!("1"), "\"1\""),
        (json!(1.0), "1.0"),
        (json!(-1), "-1"),
        (json!(u64::MAX), "18446744073709551615"),
        (json!(1.5e300), "1.5e+300"),
        (json!(null), "null"),
        (json!(true), "true"),
        (json!([1]), "[1]"),
        (json!({"a": 1}), "{\"a\":1}"),
        (json!(long), "xxxxxxxxxx"),
    ] {
        let e = TEST.check(Some(&value)).unwrap_err().to_string();
        assert!(
            e.starts_with("test (the format version of a test document) is "),
            "{e}"
        );
        assert!(e.contains(needle), "{value} -> {e}");
        assert!(e.contains("whole number, 1 to 3"), "{e}");
        assert!(e.contains("reads version 3 only"), "{e}");
        assert!(e.chars().count() < 240, "{e}");
    }
    // A number too large for a version.
    let e = TEST
        .check(Some(&json!(4294967296u64)))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("is 4294967296; it must be a whole number"),
        "{e}"
    );
}

#[test]
fn a_step_that_fails_names_the_version_it_comes_from() {
    let mut d = doc(json!({"test": 1, "count": "7"}));
    let e = TEST.read(&mut d).unwrap_err().to_string();
    assert!(
        e.contains(
            "a document cannot be brought from format version 1 to 2: the document has no \
             `title`"
        ),
        "{e}"
    );
    assert_eq!(d, doc(json!({"test": 1, "count": "7"})), "left as it was");
    let mut d = doc(json!({"test": 2, "name": "A", "count": "seven"}));
    let e = TEST.read(&mut d).unwrap_err().to_string();
    assert!(
        e.contains("cannot be brought from format version 2 to 3"),
        "{e}"
    );
    assert!(e.contains("`count` is \"seven\""), "{e}");
    // The same through `migrate`.
    let mut d = doc(json!({"test": 1, "count": "seven"}));
    assert!(TEST.migrate(&mut d, 1).is_err());
}

#[test]
fn the_hint_is_added_to_an_unknown_key_only() {
    assert!(
        with_unknown_key_hint("unknown field `bogus`, expected one of `a`")
            .ends_with(&format!("; {UNKNOWN_KEY_HINT}"))
    );
    assert!(
        with_unknown_key_hint("entities[0]: unknown field `bogus` at line 1 column 2")
            .contains(UNKNOWN_KEY_HINT)
    );
    assert_eq!(
        with_unknown_key_hint("missing field `id`"),
        "missing field `id`"
    );
    assert_eq!(
        with_unknown_key_hint("unknown variant `x`"),
        "unknown variant `x`"
    );
    assert!(UNKNOWN_KEY_HINT.contains(ENGINE_VERSION));
}

/// A typed reader's probe of its version key, as [`present`] is meant to be used.
#[derive(serde::Deserialize)]
struct Probe {
    #[serde(default, deserialize_with = "present")]
    test: Option<Value>,
}

#[test]
fn a_probe_tells_a_key_saying_null_from_no_key() {
    let probe = |text: &str| serde_json::from_str::<Probe>(text).unwrap().test;
    assert_eq!(probe(r#"{"name": "A"}"#), None);
    assert_eq!(probe(r#"{"test": null}"#), Some(json!(null)));
    assert_eq!(probe(r#"{"test": 2, "other": 1}"#), Some(json!(2)));
    assert_eq!(probe(r#"{"test": "1"}"#), Some(json!("1")));
    // So a typed reader refuses a document whose key says `null`, as the framework does of a
    // value, and reads one without the key as version 1.
    assert_eq!(
        TEST.check(probe(r#"{"test": null}"#).as_ref())
            .unwrap_err()
            .to_string(),
        "test (the format version of a test document) is null; it must be a whole number, 1 to \
         3, and this engine reads version 3 only"
    );
    assert_eq!(
        TEST.check(probe(r#"{"name": "A"}"#).as_ref()),
        Ok(Read::Older(1))
    );
}

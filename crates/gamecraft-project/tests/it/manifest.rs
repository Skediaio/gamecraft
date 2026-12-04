//! `pack.json`: its optional `icon`.

use gamecraft_project::Manifest;

#[test]
fn an_icon_is_a_png_inside_the_assets_and_is_written_only_when_set() {
    let text = r#"{"gamecraft_pack": 1, "id": "g", "name": "G", "icon": "assets/icon.png"}"#;
    let manifest = Manifest::parse(text, "pack.json").unwrap();
    assert_eq!(manifest.icon.as_deref(), Some("assets/icon.png"));
    assert_eq!(manifest.icon_path(), Some("icon.png"));
    let again = manifest.to_text().unwrap();
    assert!(again.contains("\"icon\": \"assets/icon.png\""), "{again}");
    // A pack without one writes the same text as before the key existed.
    let plain = Manifest::parse(r#"{"id": "g", "name": "G"}"#, "pack.json").unwrap();
    assert_eq!(plain.icon, None);
    assert_eq!(plain.icon_path(), None);
    let text = plain.to_text().unwrap();
    assert!(!text.contains("icon"), "{text}");
    assert_eq!(
        text,
        Manifest::new("g", "G", Vec::new()).to_text().unwrap(),
        "a new manifest is one without an icon"
    );
}

#[test]
fn an_icon_that_is_not_a_png_inside_the_assets_is_refused_naming_the_key() {
    for (icon, said) in [
        ("icon.png", "does not start with assets/"),
        ("assets/../icon.png", "climbs out of the pack"),
        ("assets/icon.jpg", "an icon is a PNG"),
        ("assets/", "a backslash, an empty part or a trailing slash"),
    ] {
        let text = format!(r#"{{"id": "g", "icon": "{icon}"}}"#);
        let e = Manifest::parse(&text, "pack.json")
            .err()
            .unwrap_or_else(|| panic!("{icon} was taken"));
        let e = e.to_string();
        assert!(e.contains("pack.json"), "{icon}: {e}");
        assert!(e.contains("icon"), "{icon}: {e}");
        assert!(e.contains(said), "{icon}: {e}");
    }
    let e = Manifest::parse(r#"{"id": "g", "icon": 3}"#, "pack.json")
        .err()
        .unwrap_or_else(|| panic!("a number was taken as the icon"));
    assert!(e.to_string().contains("invalid type: integer `3`"), "{e}");
}

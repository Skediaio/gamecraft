//! The map screen's commands (`docs/design/map.md`): `map.list`, the sheets the open
//! project's packs declare, and `view.render`'s `follow.map`, a picture of the screen over one
//! of them. In the browser the packs are a bundled game's, read by its page.

use crate::commands::{entity_of, host_spec, strip_owner};
use crate::fields::Fields;
use crate::host::{Host, MapRequest};
use gamecraft_engine::CommandSpec;
use gamecraft_project::{MapNotes, MapSheet, NOTES_FORMAT};
use gamecraft_world::World;
use serde_json::{Value, json};

/// The specs of this module.
pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![host_spec(
        "map.list",
        "List Maps",
        "Lists the map sheets the open packs declare: the project's, or those of the pack a \
         world file was opened with, an exported game's among them (a later pack's sheet of the \
         same name replaces an earlier one's, as its asset of the same path does): name, \
         image (an asset path or a mosaic {tiles, tile_px}), its world_to_image (two points, a and b, in world \
         metres and in whole-sheet pixels: the sheet's scale and turn; up the image is the world's \
         north unless the points turn it), its grid (origin_m or world_to_grid, square_m, figures), \
         and optional font, body, world zoom limit and vector layer counts and extent. \
         view.render {follow: {map: name}} draws one; the window's `map` key opens the first.",
        vec![],
        "{maps: [{name, image?, world_to_image: {a, a_px, b, b_px}, grid: {origin_m?, world_to_grid?, square_m, \
         figures}, font?, body?, max_zoom_px_per_m?, vector?, vector_extent_m?, vector_counts?}]}",
        json!({}),
    )]
}

impl Host {
    /// `map.list`: the sheets of the open packs, by name.
    pub(crate) fn map_list(&self) -> Result<Value, String> {
        self.check_maps()?;
        let mut maps = Vec::new();
        for sheet in self.maps().values() {
            let mut value = serde_json::to_value(sheet).map_err(|e| e.to_string())?;
            if let (Some(layer), Some(fields)) = (sheet.vector_layer(), value.as_object_mut()) {
                fields.insert("vector_extent_m".into(), json!(layer.extent_m));
                fields.insert("vector_counts".into(), json!(layer.counts()));
            }
            maps.push(value);
        }
        Ok(json!({ "maps": maps }))
    }

    /// Whether anything is open whose packs can declare sheets.
    fn check_maps(&self) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        let packs = self.pack.is_some();
        #[cfg(target_arch = "wasm32")]
        let packs = false;
        if packs || !self.maps().is_empty() {
            return Ok(());
        }
        Err(
            "no project is open; open one with project.open, or a world file that has a pack \
             (an exported game): map sheets are declared by a pack's pack.json (`maps`)"
                .into(),
        )
    }

    /// The sheet named `name` among the open packs' (`map.list` names them).
    fn sheet_named(&self, name: &str) -> Result<MapSheet, String> {
        self.check_maps()?;
        let maps = self.maps();
        if let Some(sheet) = maps.get(name) {
            return Ok(sheet.clone());
        }
        let known: Vec<String> = maps.keys().map(|k| format!("`{k}`")).collect();
        let known = match known.split_last() {
            Some((last, [])) => format!("the packs declare one sheet, {last}"),
            Some((last, head)) => {
                format!("the packs declare {} and {last}", head.join(", "))
            }
            None => "the packs declare no sheet (a `maps` list in a pack.json)".to_string(),
        };
        Err(format!(
            "`follow`: `map` names the sheet `{name}`, which is not one of them: {known}              (map.list)"
        ))
    }
}

/// `view.render`'s `follow` when it holds `map`: the sheet (by name, or an object naming it)
/// and what the picture draws on it. [`MapRequest`] for the renderer.
pub(crate) fn request(follow: &Value, host: &Host, world: &World) -> Result<MapRequest, String> {
    let f = Fields::new("`follow`", "key", Some(follow), &["map"])?;
    const NONE: Value = Value::Null;
    let value = f.get("map").unwrap_or(&NONE);
    let (sheet, fields) = match value {
        Value::String(name) => (host.sheet_named(name)?, None),
        Value::Object(_) => {
            let f = Fields::new(
                "`follow`",
                "key",
                Some(value),
                &[
                    "sheet",
                    "centre_m",
                    "zoom",
                    "cursor_px",
                    "entity",
                    "compass_at_m",
                    "notes",
                    "ruler_m",
                    "protractor_m",
                ],
            )?;
            let name = f.required_str("sheet").map_err(strip_owner)?;
            (host.sheet_named(name)?, Some(f))
        }
        other => {
            return Err(f.wrong(
                "map",
                "the name of a sheet (map.list) or an object {sheet: name, ...}",
                other,
            ));
        }
    };
    let mut request = MapRequest {
        sheet,
        centre_m: None,
        zoom: None,
        cursor_px: None,
        notes: MapNotes::new(),
        ruler_m: None,
        protractor_m: None,
        entity: None,
        compass_at_m: None,
    };
    let Some(f) = fields else {
        return Ok(request);
    };
    if let Some(v) = f.get("centre_m") {
        request.centre_m = Some(point(v, "centre_m")?);
    }
    match f.number("zoom").map_err(strip_owner)? {
        Some(zoom) if zoom.is_finite() && zoom > 0.0 => request.zoom = Some(zoom),
        Some(zoom) => {
            return Err(format!(
                "`follow`: `map.zoom` is {zoom}; it must be above 0 (1 is the sheet's own \
                 scale, subject to the sheet's zoom limit)"
            ));
        }
        None => {}
    }
    if let Some(v) = f.get("cursor_px") {
        request.cursor_px = Some(point(v, "cursor_px")?);
    }
    if let Some(v) = f.get("entity") {
        request.entity = Some(entity_of("`follow`", v, world)?);
    }
    if let Some(v) = f.get("compass_at_m") {
        request.compass_at_m = Some(point(v, "compass_at_m")?);
    }
    if let Some(v) = f.get("notes")
        && !v.is_null()
    {
        // A request's notes need no version key: a file without it is version 1, as everywhere.
        let mut notes = v.clone();
        if let Value::Object(map) = &mut notes {
            map.entry(NOTES_FORMAT.key.to_string())
                .or_insert_with(|| Value::from(NOTES_FORMAT.current));
        }
        request.notes = serde_json::from_value::<MapNotes>(notes).map_err(|e| {
            format!(
                "`follow`: `map.notes` is not a sheet's notes (strokes: lists of [x, z] \
                 points, markers: {{at: [x, z], text}}): {e}"
            )
        })?;
    }
    if let Some(v) = f.get("ruler_m") {
        request.ruler_m = Some(two_points(v, "ruler_m")?);
    }
    if let Some(v) = f.get("protractor_m") {
        request.protractor_m = Some(two_points(v, "protractor_m")?);
    }
    Ok(request)
}

/// `[x, z]`, two finite numbers, as `follow.map.<key>` names itself when it is not.
fn point(value: &Value, key: &str) -> Result<[f64; 2], String> {
    let read: [f64; 2] = serde_json::from_value(value.clone()).map_err(|_| {
        format!(
            "`follow`: `map.{key}` must be a point [x, z] of two numbers, got {}",
            shorten(value)
        )
    })?;
    if read[0].is_finite() && read[1].is_finite() {
        Ok(read)
    } else {
        Err(format!(
            "`follow`: `map.{key}` must be a point [x, z] of two finite numbers"
        ))
    }
}

/// `[[x, z], [x, z]]`: from and to.
fn two_points(value: &Value, key: &str) -> Result<[[f64; 2]; 2], String> {
    let list = value
        .as_array()
        .filter(|list| list.len() == 2)
        .ok_or_else(|| {
            format!(
                "`follow`: `map.{key}` must be two points [[x, z], [x, z]], got {}",
                shorten(value)
            )
        })?;
    let first = list.first().map(|v| point(v, key)).transpose()?;
    let second = list.get(1).map(|v| point(v, key)).transpose()?;
    match (first, second) {
        (Some(a), Some(b)) => Ok([a, b]),
        _ => Err(format!(
            "`follow`: `map.{key}` must be two points [[x, z], [x, z]]"
        )),
    }
}

/// `value` as text, cut short.
fn shorten(value: &Value) -> String {
    let text = value.to_string();
    text.chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_two_finite_numbers_and_names_itself() {
        assert_eq!(point(&json!([1.5, -2.0]), "centre_m").unwrap(), [1.5, -2.0]);
        let e = point(&json!([1.0]), "centre_m").unwrap_err();
        assert!(
            e.contains("`follow`: `map.centre_m` must be a point"),
            "{e}"
        );
        let e = point(&json!([1.0, f64::NAN.to_string()]), "at").unwrap_err();
        assert!(e.contains("map.at"), "{e}");
        assert_eq!(
            two_points(&json!([[0, 0], [1, 1]]), "ruler_m").unwrap(),
            [[0.0, 0.0], [1.0, 1.0]]
        );
        let e = two_points(&json!([[0, 0]]), "ruler_m").unwrap_err();
        assert!(e.contains("two points"), "{e}");
    }
}

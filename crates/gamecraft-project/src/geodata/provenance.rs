//! The record of where a world's geodata came from (`super`): one JSON document per source
//! file, kept in the pack as an asset beside its licence record (`assets/geodata/dem.json`
//! and `assets/geodata/osm.json`), so that `asset.credits` names the sources and a later
//! session finds the frame again ([`FrameRecord`]).

use crate::geotiff::GeoFrame;
use gamecraft_math::utm::UtmZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The version of the geodata record's documents (`gamecraft_geodata`).
pub const GEODATA_RECORD: u32 = 1;
/// The folder of the geodata sources in a pack's `assets/`.
pub const GEODATA_DIR: &str = "geodata";
/// The asset path of the DEM's record.
pub const DEM_RECORD: &str = "geodata/dem.json";
/// The asset path of the OpenStreetMap extract's record.
pub const OSM_RECORD: &str = "geodata/osm.json";

/// The frame of a world over the earth, as the DEM's record keeps it: what
/// [`FrameRecord::frame`] needs to project a longitude and latitude into the world again.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameRecord {
    /// The EPSG code of the raster's CRS (WGS 84 / UTM).
    pub epsg: u16,
    /// The UTM easting and northing of the world's origin.
    pub origin_easting_m: f64,
    pub origin_northing_m: f64,
    /// The UTM easting and northing of the window's north-west sample.
    pub first_easting_m: f64,
    pub first_northing_m: f64,
    /// The distance between two samples, metres.
    pub spacing_m: f64,
    /// Samples along x and along z of the window.
    pub cols: u32,
    pub rows: u32,
}

impl FrameRecord {
    /// The record of a frame.
    pub fn of(frame: &GeoFrame) -> FrameRecord {
        FrameRecord {
            epsg: frame.epsg(),
            origin_easting_m: frame.origin[0],
            origin_northing_m: frame.origin[1],
            first_easting_m: frame.first[0],
            first_northing_m: frame.first[1],
            spacing_m: frame.spacing_m,
            cols: frame.cols,
            rows: frame.rows,
        }
    }

    /// The frame, `None` when its EPSG code is not WGS 84 / UTM or its numbers are not
    /// finite.
    pub fn frame(&self) -> Option<GeoFrame> {
        let zone = UtmZone::from_epsg(self.epsg)?;
        let finite = [
            self.origin_easting_m,
            self.origin_northing_m,
            self.first_easting_m,
            self.first_northing_m,
            self.spacing_m,
        ]
        .iter()
        .all(|v| v.is_finite());
        if !finite || self.spacing_m <= 0.0 || self.cols < 2 || self.rows < 2 {
            return None;
        }
        Some(GeoFrame {
            zone,
            origin: [self.origin_easting_m, self.origin_northing_m],
            first: [self.first_easting_m, self.first_northing_m],
            spacing_m: self.spacing_m,
            cols: self.cols,
            rows: self.rows,
        })
    }
}

/// The record of one source file of a geodata import: what it was, and (for the DEM) the
/// frame it placed. `details` holds what is specific to its kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeoSource {
    /// [`GEODATA_RECORD`].
    pub gamecraft_geodata: u32,
    /// `dem` or `osm`.
    pub kind: String,
    /// The file as it was given to the importer.
    pub file: String,
    pub bytes: u64,
    /// The content hash of the file's bytes (FNV-1a, 64 bits, sixteen hexadecimal digits).
    pub content: String,
    /// The frame, in the DEM's record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameRecord>,
    /// What else the importer noted about it.
    #[serde(flatten)]
    pub details: BTreeMap<String, Value>,
}

impl GeoSource {
    /// The record of a file of `kind` (`dem`, `osm`).
    pub fn new(kind: &str, file: &str, bytes: u64, content: u64) -> GeoSource {
        GeoSource {
            gamecraft_geodata: GEODATA_RECORD,
            kind: kind.to_string(),
            file: file.to_string(),
            bytes,
            content: format!("{content:016x}"),
            frame: None,
            details: BTreeMap::new(),
        }
    }

    /// The document as it is written.
    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Reads a document; `file` names it in errors.
    pub fn parse(text: &str, file: &str) -> Result<GeoSource, String> {
        let source: GeoSource =
            serde_json::from_str(text).map_err(|e| format!("{file}: not a geodata record: {e}"))?;
        if source.gamecraft_geodata != GEODATA_RECORD {
            return Err(format!(
                "{file}: `gamecraft_geodata` is {}, not {GEODATA_RECORD}",
                source.gamecraft_geodata
            ));
        }
        Ok(source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_goes_into_a_record_and_back() {
        let frame = GeoFrame {
            zone: UtmZone::new(31, true).unwrap(),
            origin: [500_000.0, 6_681_214.647],
            first: [400_000.0, 6_700_000.0],
            spacing_m: 2.0,
            cols: 513,
            rows: 513,
        };
        let record = FrameRecord::of(&frame);
        assert_eq!(record.epsg, 32731);
        assert_eq!(record.frame(), Some(frame));
        let text = serde_json::to_string(&record).unwrap();
        let back: FrameRecord = serde_json::from_str(&text).unwrap();
        assert_eq!(back.frame(), Some(frame));
        let mut bad = record;
        bad.epsg = 4326;
        assert!(bad.frame().is_none());
        let mut bad = record;
        bad.spacing_m = f64::NAN;
        assert!(bad.frame().is_none());
    }

    #[test]
    fn a_source_is_written_and_read_with_its_details() {
        let mut source = GeoSource::new("dem", "hill.tif", 1234, 0xdead_beef);
        source
            .details
            .insert("sample_format".into(), Value::String("f32".into()));
        let text = source.to_text();
        assert!(text.contains("\"gamecraft_geodata\": 1"));
        assert!(text.contains("\"content\": \"00000000deadbeef\""));
        let back = GeoSource::parse(&text, "dem.json").unwrap();
        assert_eq!(back, source);
        let stale = text.replace("\"gamecraft_geodata\": 1", "\"gamecraft_geodata\": 2");
        assert!(GeoSource::parse(&stale, "dem.json").is_err());
        assert!(GeoSource::parse("{", "dem.json").is_err());
    }
}

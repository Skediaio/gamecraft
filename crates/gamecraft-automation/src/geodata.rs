//! The geodata importer, `geodata.import`: a digital elevation model (a projected GeoTIFF in
//! WGS 84 / UTM) and an OpenStreetMap extract (`.osm` in XML or `.osm.pbf`) to a new project of cells
//! (`docs/design/geodata.md`). The engine core touches no files: this reads them; the rules
//! and the plan are `gamecraft_project::geodata`, the raster `gamecraft_project::geotiff`,
//! and what they make is written into the document with the engine's own components (a road,
//! a building as a prism over its own outline or, where the engine refuses that outline, a
//! box, water), then saved as a project by `project.new`. The sources are recorded in the
//! pack with the licences the user gives (`assets/geodata/*.json`): the importer assumes
//! none. `geodata.to_world` projects longitude and latitude into the open world's frame.

use crate::assets::{HostAsset, read_pack_file, write_new};
use crate::commands::{host_spec, strip_owner};
use crate::fields::Fields;
use crate::files::{Direction, mb, resolve};
use crate::host::Access;
use crate::host::Host;
use crate::projects::{cell_size_param, resolve_dir, writable};
use gamecraft_engine::{CommandSpec, ParamType as T, Session, param};
use gamecraft_project::geodata::osm::{self, OsmData};
use gamecraft_project::geodata::provenance::{DEM_RECORD, FrameRecord, GeoSource, OSM_RECORD};
use gamecraft_project::geodata::{self, ImportLayers, ImportRules, Plan};
use gamecraft_project::geotiff::{self, GeoFrame, GeoTiff};
use gamecraft_project::{
    ASSETS_DIR, AssetRecord, DEFAULT_CELL_SIZE_M, License, PackAsset, RECORD_VERSION, content_hash,
    record_path,
};
use gamecraft_world::heightmap::HEIGHTMAP_SIDE_MAX;
use gamecraft_world::{
    Component, EntityDraft, EntityId, Heightmap, Road, Shape, ShapeKind, Terrain, TerrainSource,
    Water, World,
};
use serde_json::{Map, Value, json};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};

/// The most an extract may be, however high the host's cap is.
pub(crate) const MAX_OSM_BYTES: u64 = 2 << 30;
/// The most points `geodata.to_world` takes.
pub(crate) const MAX_TO_WORLD_POINTS: usize = 4096;

/// The specs of this module.
pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![
        host_spec(
            "geodata.import",
            "Import Geodata",
            "Makes a new project from a digital elevation model (a GeoTIFF in WGS 84 / UTM, \
             EPSG 32601 to 32660 or 32701 to 32760; any other CRS is refused) and, when \
             `osm` is given, an OpenStreetMap extract (.osm in XML, or .osm.pbf, the binary \
             format of real extracts, told apart by the file's first bytes): the \
             terrain from the DEM, roads (`highway=*` ways, a width by class from the \
             rules), buildings (`building=*` areas as prisms over their own outline, their \
             holes kept, standing on the lowest ground under them, a height from `height`, \
             `building:levels` (3 m a level) or a default; the least rectangle around the \
             footprint as a box where the engine refuses the outline, counted by reason and \
             said in a warning) and water (`natural=water`, `waterway=riverbank` or `water=*` \
             areas, at the median height of their shore) in the layers `roads`, `buildings` \
             and `water`. Everything else is skipped and counted by key. The world's origin \
             is the centre of the DEM, or of a `window_m` wide window of it around \
             `origin_lon_lat` or `origin_easting_northing`; x is east, z south, metres. A \
             record of each source goes into the pack (assets/geodata/dem.json and \
             osm.json) beside the licence record the user gives: the importer assumes no \
             licence. The rules of a place stay in the game. The project folder must not \
             exist or be empty; it is open afterwards, with nothing to save.",
            vec![
                param(
                    "dem",
                    T::String,
                    "The GeoTIFF of the elevation model, inside the read root.",
                )
                .required(),
                param(
                    "osm",
                    T::String,
                    "The OpenStreetMap extract, inside the read root: .osm (XML) or .osm.pbf \
                     (PBF, ten times smaller; the format is told by the file's first bytes). \
                     Left out: the terrain only.",
                ),
                param(
                    "path",
                    T::String,
                    "The new project folder, inside the write root.",
                )
                .required(),
                param(
                    "id",
                    T::String,
                    "The pack's id: 1 to 64 ASCII letters, digits, `-` and `_`.",
                )
                .required(),
                param("name", T::String, "The pack's name for people.").required(),
                param(
                    "world",
                    T::String,
                    "The world's folder name (a plain name).",
                )
                .default(json!("main")),
                param(
                    "cell_size_m",
                    T::Number,
                    "The side of a cell of the layers, 16 to 16384 (512 is usual), as \
                     project.new's.",
                )
                .unit("m"),
                param(
                    "window_m",
                    T::Number,
                    "The side of the window of the DEM to import, metres: a whole number of \
                     sample intervals, rounded down to an even one so that the centre is a \
                     sample. Left out: the whole DEM, which must then fit a terrain (2 to 2049 \
                     samples a side, 2 to 16384 m).",
                )
                .unit("m"),
                param(
                    "origin_lon_lat",
                    T::Point2,
                    "The centre of the window as WGS 84 [longitude, latitude] in degrees, \
                     instead of the DEM's centre.",
                )
                .unit("deg"),
                param(
                    "origin_easting_northing",
                    T::Point2,
                    "The centre of the window as a [easting, northing] in the DEM's UTM zone, \
                     instead of the DEM's centre.",
                )
                .unit("m"),
                param(
                    "building_height_m",
                    T::Number,
                    "The height of a building that says neither `height` nor \
                     `building:levels`, 1 to 1000.",
                )
                .default(json!(geodata::BUILDING_HEIGHT_DEFAULT_M))
                .unit("m"),
                param(
                    "road_widths_m",
                    T::Object,
                    "The width of a road by `highway` class, replacing the rules' for the \
                     classes named: {\"motorway\": 13.5, \"service\": 3.5}; a way's `width` tag \
                     still wins.",
                ),
                param(
                    "layers",
                    T::Object,
                    "The names of the layers written to: {roads?, buildings?, water?}; roads, \
                     buildings and water by default.",
                ),
                param(
                    "dem_license",
                    T::Object,
                    "The licence record of the DEM, written as assets/geodata/dem.json.license.json: \
                     {license, author, source_url, title?, changes?, copyright?} as \
                     asset.import's; the licence is any SPDX id, a `LicenseRef-<id>` or \
                     `proprietary`.",
                )
                .required(),
                param(
                    "osm_license",
                    T::Object,
                    "The licence record of the extract, written as \
                     assets/geodata/osm.json.license.json, in the same form (OpenStreetMap's is \
                     ODbL-1.0, credited to OpenStreetMap contributors). Required with `osm`.",
                ),
            ],
            "{path, id, world, cell_size_m, frame: {epsg, zone, origin_easting_m, \
             origin_northing_m, window_m, extent_m: [x_min, x_max, z_min, z_max]}, dem: {file, \
             cols, rows, spacing_m, sample_format, compression, raster_type, min_height_m, \
             max_height_m}, osm: null | {file, nodes, ways, relations, bounds, generator, \
             dropped}, counts: {roads, buildings, water, entities}, other_counts: {...}, \
             skipped: {key: count}, warnings: [sentences], files: [paths written], records: \
             [record files]}",
            json!({
                "dem": "maps/hill.tif",
                "osm": "maps/hill.osm",
                "path": "hill",
                "id": "hill",
                "name": "Hill",
                "cell_size_m": 512,
                "dem_license": {"license": "CC-BY-4.0", "author": "The survey", "source_url": "https://example.org/hill"},
                "osm_license": {"license": "ODbL-1.0", "author": "OpenStreetMap contributors", "source_url": "https://www.openstreetmap.org/copyright"},
            }),
        ),
        host_spec(
            "geodata.to_world",
            "Geodata to World",
            "Projects WGS 84 longitude and latitude into the world of the open project, when \
             it was made by geodata.import (its DEM's record holds the frame): [x, z] in \
             metres for each [lon, lat] in degrees, in order. Karney's series, as the import's.",
            vec![
                param(
                    "points",
                    T::Array,
                    "[[lon, lat], ...] in degrees, 1 to 4096 points, each within its range.",
                )
                .required()
                .unit("deg"),
            ],
            "{epsg, zone, points: [[x, z], ...]}",
            json!({"points": [[3.0, 51.0]]}),
        ),
    ]
}

/// The keys of the licence record parameters.
const LICENCE_KEYS: &[&str] = &[
    "license",
    "author",
    "source_url",
    "title",
    "changes",
    "copyright",
];

/// The DEM's file: a GeoTIFF, so `.tif` or `.tiff`; a name without the extension gets the
/// one that exists, `.tif` first.
fn dem_file(access: &Access, given: &str) -> Result<PathBuf, String> {
    let extension = Path::new(given)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if matches!(extension, "tif" | "tiff") {
        return resolve(access, given, Direction::Read, extension);
    }
    if !extension.is_empty() {
        return Err(format!(
            "`{given}`: a DEM is a GeoTIFF, a .tif or .tiff file"
        ));
    }
    let tif = resolve(access, &format!("{given}.tif"), Direction::Read, "tif");
    tif.or_else(|first| {
        resolve(access, &format!("{given}.tiff"), Direction::Read, "tiff").map_err(|_| {
            format!("`{given}`: neither {given}.tif nor {given}.tiff can be read: {first}")
        })
    })
}

/// The licence record of a `dem_license` or `osm_license` parameter.
fn licence(p: &Fields, key: &str) -> Result<AssetRecord, String> {
    let owner = format!("`{key}`");
    let wrong = |e: String| match e.strip_prefix("geodata.import: ") {
        Some(rest) => format!("{owner}: {rest}"),
        None => format!("{owner}: {e}"),
    };
    let fields = Fields::new(&owner, "field", p.get(key), LICENCE_KEYS).map_err(&wrong)?;
    let license = License::parse(fields.required_str("license").map_err(wrong)?)
        .map_err(|e| wrong(e.to_string()))?;
    let record = AssetRecord {
        gamecraft_asset_record: RECORD_VERSION,
        license,
        author: fields.required_str("author").map_err(wrong)?.to_string(),
        source_url: fields
            .required_str("source_url")
            .map_err(wrong)?
            .to_string(),
        title: fields.str("title").map_err(wrong)?.map(str::to_string),
        changes: fields.str("changes").map_err(wrong)?.map(str::to_string),
        copyright: fields.str("copyright").map_err(wrong)?.map(str::to_string),
    };
    record.validate().map_err(&wrong)?;
    if record.license == License::Ofl {
        return Err(wrong(format!(
            "{} is for bitmap font images only; a geodata source carries its own licence",
            License::Ofl.id()
        )));
    }
    Ok(record)
}

/// A `[a, b]` parameter of finite numbers.
fn pair(p: &Fields, key: &str) -> Result<Option<[f64; 2]>, String> {
    let Some(items) = p.array(key).map_err(strip_owner)? else {
        return Ok(None);
    };
    let numbers: Option<Vec<f64>> = items
        .iter()
        .map(|v| v.as_f64().filter(|f| f.is_finite()))
        .collect::<Option<Vec<f64>>>();
    match numbers.as_deref() {
        Some(&[a, b]) => Ok(Some([a, b])),
        _ => Err(format!(
            "`{key}` must be [a, b], two finite numbers; it holds {}",
            items
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// What was read of an extract.
struct Extract {
    data: OsmData,
    bytes: u64,
    content: u64,
}

impl Host {
    /// `geodata.import`: reads the DEM and the extract, makes the world and the project.
    pub(crate) fn geodata_import(&mut self, p: &Fields) -> Result<Value, String> {
        let dem_given = p.required_str("dem").map_err(strip_owner)?;
        let osm_given = p.str("osm").map_err(strip_owner)?;
        let path = p.required_str("path").map_err(strip_owner)?;
        let id = p.required_str("id").map_err(strip_owner)?;
        let name = p.required_str("name").map_err(strip_owner)?;
        let world_name = p.str("world").map_err(strip_owner)?.unwrap_or("main");
        let dem_licence = licence(p, "dem_license")?;
        let osm_licence = match osm_given {
            Some(_) => Some(licence(p, "osm_license")?),
            None => {
                if p.get("osm_license").is_some() {
                    return Err("`osm_license` is given without `osm`".into());
                }
                None
            }
        };
        let mut rules = rules_of(p)?;
        rules.layers = layers_of(p, &rules)?;
        let layers = rules.layers.clone();
        let cell_size = cell_size_param(p)?.flatten().unwrap_or(DEFAULT_CELL_SIZE_M);

        // The target must be new, and writable, before anything heavy is read.
        let dir = resolve_dir(&self.access, path, Direction::Write, false)?;
        if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("`{path}` is a link; give a plain folder"));
        }
        if dir.exists() && fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some()) {
            return Err(format!(
                "`{path}` exists and is not empty; geodata.import makes a new project in a new \
                 or empty folder"
            ));
        }
        if !dir
            .parent()
            .is_none_or(|parent| writable(&self.access, parent))
        {
            return Err(format!(
                "`{path}` is not inside the write root, so no project can be made there"
            ));
        }

        // The DEM: the raster, its zone, the window that becomes the terrain.
        let dem_path = dem_file(&self.access, dem_given)?;
        let dem_bytes = read_capped(&dem_path, dem_given, self.access.max_world_bytes())?;
        // The readers' errors are sentences (a CRS, a tag, a file); only `Fields` names its
        // owner, and that prefix `strip_owner` removes.
        let read =
            geotiff::read_geotiff(&dem_bytes, None, None).map_err(|e| format!("`dem`: {e}"))?;
        let geotiff: GeoTiff = read.geotiff;
        let zone = geotiff.utm_zone().map_err(|e| format!("`dem`: {e}"))?;
        let whole = geotiff.frame().map_err(|e| format!("`dem`: {e}"))?;
        let side = side_of(p, &geotiff, &whole)?;
        let centre = centre_of(p, &whole)?
            .unwrap_or_else(|| ((geotiff.cols - 1) / 2, (geotiff.rows - 1) / 2));
        let half = (side - 1) / 2;
        if centre.0 < half
            || centre.1 < half
            || centre.0 + half >= geotiff.cols
            || centre.1 + half >= geotiff.rows
        {
            return Err(format!(
                "the window of {side} by {side} samples around sample ({}, {}) does not fit in \
                 the DEM's {} by {} samples; move the origin towards the centre or make \
                 `window_m` smaller",
                centre.0, centre.1, geotiff.cols, geotiff.rows
            ));
        }
        let (column0, row0) = (centre.0 - half, centre.1 - half);
        let frame = geotiff
            .frame_of(zone, side, side, column0, row0)
            .map_err(|e| format!("`dem`: {e}"))?;
        let map =
            Heightmap::from_samples(side, side, |c, r| read.map.sample(column0 + c, row0 + r))
                .map_err(|e| format!("`dem`: {e}"))?;
        let (lo, hi) = map.height_range();
        let size_m = f64::from(side - 1) * frame.spacing_m;

        // The world: the terrain first, so that the plan can stand things on it.
        let content = Heightmap::content_text(map.content_hash());
        let mut terrain = Terrain::new(
            size_m,
            frame.spacing_m,
            TerrainSource::Heightmap {
                cols: side,
                rows: side,
                content: content.clone(),
                tiles: Heightmap::new(),
            },
        );
        terrain
            .set_heightmap(map)
            .map_err(|e| format!("`dem`: {e}"))?;
        let mut world = World::new(name, 0);
        world.terrain = Some(terrain);
        world.validate().map_err(|e| e.to_string())?;
        let heights = world
            .terrain
            .as_ref()
            .map(Terrain::build)
            .transpose()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "the world has no terrain (a bug)".to_string())?;
        self.session.replace_document_with_heights(world, heights);

        // The extract and the plan, the ground being the terrain just made.
        let extract = match osm_given {
            Some(given) => Some(self.read_extract(given)?),
            None => None,
        };
        let ground = |x: f64, z: f64| {
            self.session
                .document_heights()
                .and_then(|h| h.height_at(x, z))
        };
        let plan = match &extract {
            Some(extract) => geodata::plan(&extract.data, &frame, &rules, &ground),
            None => Plan::default(),
        };
        let entities = apply(&mut self.session, &plan, &rules)?;

        // The project, then the records of the sources beside their licences.
        let mut params = Map::new();
        for (key, value) in [
            ("path", json!(path)),
            ("id", json!(id)),
            ("name", json!(name)),
            ("world", json!(world_name)),
            ("cell_size_m", json!(cell_size)),
        ] {
            params.insert(key.into(), value);
        }
        let params = Value::Object(params);
        let fields = Fields::new(
            "geodata.import",
            "parameter",
            Some(&params),
            &["path", "id", "name", "world", "cell_size_m"],
        )
        .map_err(strip_owner)?;
        let created = self.project_new(&fields)?;
        let dir: PathBuf = created
            .get("path")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .ok_or_else(|| "project.new did not say `path` (a bug)".to_string())?;
        let mut dem_record = GeoSource::new(
            "dem",
            dem_given,
            dem_bytes.len() as u64,
            content_hash(&dem_bytes),
        );
        dem_record.frame = Some(FrameRecord::of(&frame));
        for (key, value) in [
            ("crs", json!(geotiff.crs.describe())),
            ("epsg", json!(frame.epsg())),
            ("zone", json!(frame.zone.name())),
            ("sample_format", json!(geotiff.sample.name())),
            ("compression", json!(geotiff.compression.name())),
            (
                "raster_type",
                json!(if geotiff.point_samples {
                    "point"
                } else {
                    "area"
                }),
            ),
            ("cols", json!(geotiff.cols)),
            ("rows", json!(geotiff.rows)),
            ("spacing_m", json!(frame.spacing_m)),
            (
                "window",
                json!({"column": column0, "row": row0, "cols": side, "rows": side, "size_m": size_m}),
            ),
            ("min_height_m", json!(lo)),
            ("max_height_m", json!(hi)),
            (
                "heights",
                json!("the file's numbers, in metres; the vertical datum is not read"),
            ),
        ] {
            dem_record.details.insert(key.into(), value);
        }
        let dem_asset = format!("{ASSETS_DIR}/{DEM_RECORD}");
        let dem_record_file = record_path(DEM_RECORD);
        let mut targets: Vec<(String, Vec<u8>)> = vec![
            (dem_asset.clone(), dem_record.to_text().into_bytes()),
            (dem_record_file.clone(), dem_licence.to_text().into_bytes()),
        ];
        let mut records = vec![dem_record_file.clone()];
        let mut osm_asset: Option<String> = None;
        if let (Some(extract), Some(licence)) = (&extract, osm_licence.clone()) {
            let mut record = GeoSource::new(
                "osm",
                osm_given.unwrap_or_default(),
                extract.bytes,
                extract.content,
            );
            let data = &extract.data;
            for (key, value) in [
                ("generator", json!(data.generator)),
                ("bounds", json!(data.bounds)),
                ("nodes", json!(data.nodes.len())),
                ("ways", json!(data.ways.len())),
                ("relations", json!(data.relations.len())),
                ("dropped", json!(data.dropped)),
                ("other_counts", json!(plan.counts)),
                ("skipped", json!(plan.skipped)),
                (
                    "rules",
                    json!({
                        "road_widths_m": rules.road_widths_m,
                        "default_road_width_m": rules.default_road_width_m,
                        "building_default_height_m": rules.building_default_height_m,
                        "building_level_height_m": rules.building_level_height_m,
                    }),
                ),
                ("layers", json!(layers)),
            ] {
                record.details.insert(key.into(), value);
            }
            let asset = format!("{ASSETS_DIR}/{OSM_RECORD}");
            let record_file = record_path(OSM_RECORD);
            targets.push((asset.clone(), record.to_text().into_bytes()));
            targets.push((record_file.clone(), licence.to_text().into_bytes()));
            records.push(record_file);
            osm_asset = Some(asset);
        }
        let written = write_new(&dir, &targets)?;
        let pack = id.to_string();
        self.remember_source(&dir, &pack, DEM_RECORD, dem_licence, dem_asset);
        if let (Some(asset), Some(licence)) = (osm_asset, osm_licence) {
            self.remember_source(&dir, &pack, OSM_RECORD, licence, asset);
        }

        let [x_min, x_max, z_min, z_max] = frame.extent();
        Ok(json!({
            "path": dir.display().to_string(),
            "id": id,
            "world": world_name,
            "cell_size_m": cell_size,
            "frame": {
                "epsg": frame.epsg(),
                "zone": frame.zone.name(),
                "origin_easting_m": frame.origin[0],
                "origin_northing_m": frame.origin[1],
                "window_m": size_m,
                "extent_m": [x_min, x_max, z_min, z_max],
            },
            "dem": {
                "file": dem_given,
                "cols": geotiff.cols,
                "rows": geotiff.rows,
                "spacing_m": frame.spacing_m,
                "sample_format": geotiff.sample.name(),
                "compression": geotiff.compression.name(),
                "raster_type": if geotiff.point_samples { "point" } else { "area" },
                "min_height_m": lo,
                "max_height_m": hi,
            },
            "osm": extract.as_ref().map(|extract| json!({
                "file": osm_given,
                "nodes": extract.data.nodes.len(),
                "ways": extract.data.ways.len(),
                "relations": extract.data.relations.len(),
                "bounds": extract.data.bounds,
                "generator": extract.data.generator,
                "dropped": extract.data.dropped,
            })),
            "counts": {
                "roads": plan.roads.len(),
                "buildings": plan.buildings.len(),
                "water": plan.water.len(),
                "entities": entities,
            },
            "other_counts": plan.counts,
            "skipped": plan.skipped,
            "warnings": plan.warnings,
            "files": created.get("files").cloned().unwrap_or(Value::Array(Vec::new())),
            "records": records,
            "record_files": written,
        }))
    }

    /// Reads an extract: streamed; the reader hashes and counts what it reads. The name ends
    /// in `.osm` (XML) or `.pbf` (`.osm.pbf`); which reader runs is decided by the file's
    /// first bytes.
    fn read_extract(&self, given: &str) -> Result<Extract, String> {
        let extension = Path::new(given)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        if !matches!(extension, "osm" | "pbf") {
            return Err(format!(
                "`{given}`: an OpenStreetMap extract is a .osm file (XML) or an .osm.pbf file"
            ));
        }
        let path = resolve(&self.access, given, Direction::Read, extension)?;
        let meta =
            fs::symlink_metadata(&path).map_err(|e| format!("cannot read `{given}`: {e}"))?;
        if !meta.file_type().is_file() {
            return Err(format!("`{given}` is not a plain file"));
        }
        let cap = self.access.max_world_bytes().clamp(1, MAX_OSM_BYTES);
        if meta.len() > cap {
            return Err(format!(
                "`{given}` is {}, more than the {} this host reads in one file; raise the cap \
                 with --max-world-mb",
                mb(meta.len()),
                mb(cap)
            ));
        }
        let file = fs::File::open(&path).map_err(|e| format!("cannot read `{given}`: {e}"))?;
        let mut reader = BufReader::with_capacity(1 << 20, file);
        let data = osm::read_extract(&mut reader, given, &Default::default())?;
        Ok(Extract {
            bytes: data.bytes,
            content: data.content,
            data,
        })
    }

    /// `geodata.to_world`: longitude and latitude to the world's metres.
    pub(crate) fn geodata_to_world(&mut self, p: &Fields) -> Result<Value, String> {
        let points = p
            .array("points")
            .map_err(strip_owner)?
            .ok_or_else(|| "`points` is missing".to_string())?;
        if points.is_empty() || points.len() > MAX_TO_WORLD_POINTS {
            return Err(format!(
                "`points` holds {} points; give 1 to {MAX_TO_WORLD_POINTS}",
                points.len()
            ));
        }
        let Some(open) = self.project.as_ref() else {
            return Err(
                "no project is open; geodata.to_world needs one made by geodata.import (its \
                 DEM's record holds the frame)"
                    .into(),
            );
        };
        let relative = format!("{ASSETS_DIR}/{DEM_RECORD}");
        let bytes = read_pack_file(&open.dir, &relative).map_err(|e| {
            format!(
                "{e}; geodata.to_world needs a project made by geodata.import, whose DEM's \
                 record holds the frame"
            )
        })?;
        let text = String::from_utf8(bytes).map_err(|_| format!("{relative} is not UTF-8"))?;
        let source = GeoSource::parse(&text, &relative)?;
        let frame: GeoFrame = source
            .frame
            .and_then(|record| record.frame())
            .ok_or_else(|| {
                format!(
                    "`{relative}` holds no usable frame (EPSG, origin, spacing); the project \
                     was not made by geodata.import as it is"
                )
            })?;
        let mut out = Vec::with_capacity(points.len());
        for (i, v) in points.iter().enumerate() {
            let numbers: Option<Vec<f64>> = v.as_array().and_then(|items| {
                items
                    .iter()
                    .map(|n| n.as_f64().filter(|f| f.is_finite()))
                    .collect()
            });
            let Some(&[lon, lat]) = numbers.as_deref() else {
                return Err(format!(
                    "`points` number {} is {v}, not [lon, lat] in degrees",
                    i + 1
                ));
            };
            let [x, z] = frame
                .lon_lat_to_world(lon, lat)
                .map_err(|e| format!("`points` number {}: {e}", i + 1))?;
            out.push(json!([x, z]));
        }
        Ok(json!({
            "epsg": frame.epsg(),
            "zone": frame.zone.name(),
            "points": out,
        }))
    }

    /// Keeps a source's record in the catalog, so `asset.credits` names it at once.
    fn remember_source(
        &mut self,
        dir: &Path,
        pack: &str,
        asset: &str,
        record: AssetRecord,
        relative: String,
    ) {
        let bytes = fs::metadata(dir.join(&relative)).map_or(0, |m| m.len());
        self.assets.insert(
            asset.to_string(),
            HostAsset {
                pack: pack.to_string(),
                dir: dir.to_path_buf(),
                asset: PackAsset {
                    path: asset.to_string(),
                    record,
                    files: vec![relative],
                    bytes,
                },
                summary: None,
                font: None,
            },
        );
    }
}

/// The rules of the import from the parameters, over the defaults.
fn rules_of(p: &Fields) -> Result<ImportRules, String> {
    let mut rules = ImportRules::default();
    if let Some(height) = p.number("building_height_m").map_err(strip_owner)?
        && !(geodata::BUILDING_HEIGHT_MIN_M..=geodata::BUILDING_HEIGHT_MAX_M).contains(&height)
    {
        return Err(format!(
            "`building_height_m` is {height}; give {} to {}",
            geodata::BUILDING_HEIGHT_MIN_M,
            geodata::BUILDING_HEIGHT_MAX_M
        ));
    } else if let Some(height) = p.number("building_height_m").map_err(strip_owner)? {
        rules.building_default_height_m = height;
    }
    if let Some(widths) = p.get("road_widths_m") {
        let Value::Object(map) = widths else {
            return Err(format!(
                "`road_widths_m` must be an object of a class to a width in metres, got \
                 {widths}"
            ));
        };
        for (class, width) in map {
            let width = width
                .as_f64()
                .filter(|w| w.is_finite() && *w > 0.0)
                .ok_or_else(|| {
                    format!("`road_widths_m` gives {width} for `{class}`, not a width in metres")
                })?;
            rules.road_widths_m.insert(class.clone(), width);
        }
    }
    Ok(rules)
}

/// The layer names of the import, as given or by default.
fn layers_of(p: &Fields, rules: &ImportRules) -> Result<ImportLayers, String> {
    let given = p.object("layers").map_err(strip_owner)?;
    let named = |key: &str, default: &str| -> Result<String, String> {
        match given.get(key) {
            None => Ok(default.to_string()),
            Some(value) => match value.as_str() {
                Some(text) if gamecraft_world::is_layer_name(text) => Ok(text.to_string()),
                Some(text) => Err(format!(
                    "`layers.{key}` is {text:?}, not a layer name (1 to 64 ASCII letters, \
                     digits, `-` and `_`)"
                )),
                None => Err(format!("`layers.{key}` must be a string, got {value}")),
            },
        }
    };
    let layers = ImportLayers {
        roads: named("roads", &rules.layers.roads)?,
        buildings: named("buildings", &rules.layers.buildings)?,
        water: named("water", &rules.layers.water)?,
    };
    if layers.roads == layers.buildings
        || layers.roads == layers.water
        || layers.buildings == layers.water
    {
        return Err(format!(
            "`layers` names the same layer twice: {}, {}, {}",
            layers.roads, layers.buildings, layers.water
        ));
    }
    Ok(layers)
}

/// The samples a side of the window of the DEM: the whole raster, or `window_m` of it.
fn side_of(p: &Fields, geotiff: &GeoTiff, whole: &GeoFrame) -> Result<u32, String> {
    let Some(metres) = p.number("window_m").map_err(strip_owner)? else {
        let side = geotiff.cols.min(geotiff.rows);
        if side > HEIGHTMAP_SIDE_MAX {
            return Err(format!(
                "the DEM is {} by {} samples, more than the {HEIGHTMAP_SIDE_MAX} a side of a \
                 terrain; resample the raster coarser (for example gdalwarp -tr) or import a \
                 window with `window_m`",
                geotiff.cols, geotiff.rows
            ));
        }
        return Ok(side);
    };
    let intervals = (metres / whole.spacing_m).round();
    // An even number of intervals, at least two, so that the centre is a sample with room
    // around it.
    let even = intervals - intervals.rem_euclid(2.0);
    if !even.is_finite() || even < 2.0 {
        return Err(format!(
            "`window_m` is {metres}: at {} m between samples that is no window; give at \
             least {}",
            whole.spacing_m,
            2.0 * whole.spacing_m
        ));
    }
    let side = even as u32 + 1;
    if side > HEIGHTMAP_SIDE_MAX {
        return Err(format!(
            "`window_m` is {metres}: at {} m between samples that is {side} samples a side, \
             more than the {HEIGHTMAP_SIDE_MAX} of a terrain; give at most {}",
            whole.spacing_m,
            f64::from(HEIGHTMAP_SIDE_MAX - 1) * whole.spacing_m
        ));
    }
    Ok(side)
}

/// The sample at the centre of the window: the origin parameter's, or `None` for the DEM's
/// centre.
fn centre_of(p: &Fields, whole: &GeoFrame) -> Result<Option<(u32, u32)>, String> {
    let utm = match (
        pair(p, "origin_lon_lat")?,
        pair(p, "origin_easting_northing")?,
    ) {
        (Some(_), Some(_)) => {
            return Err("give `origin_lon_lat` or `origin_easting_northing`, not both".into());
        }
        (Some([lon, lat]), None) => Some(
            whole
                .lon_lat_to_utm(lon, lat)
                .map_err(|e| format!("`origin_lon_lat`: {e}"))?,
        ),
        (None, Some(utm)) => Some(utm),
        (None, None) => None,
    };
    Ok(utm.map(|[easting, northing]| {
        let column = ((easting - whole.first[0]) / whole.spacing_m).round();
        let row = ((whole.first[1] - northing) / whole.spacing_m).round();
        (
            column.clamp(0.0, f64::from(whole.cols.saturating_sub(1))) as u32,
            row.clamp(0.0, f64::from(whole.rows.saturating_sub(1))) as u32,
        )
    }))
}

/// Reads a file of at most `cap` bytes.
fn read_capped(path: &Path, given: &str, cap: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("cannot read `{given}`: {e}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("`{given}` is not a plain file"));
    }
    if meta.len() > cap {
        return Err(format!(
            "`{given}` is {}, more than the {} this host reads in one file; raise the cap \
             with --max-world-mb",
            mb(meta.len()),
            mb(cap)
        ));
    }
    fs::read(path).map_err(|e| format!("cannot read `{given}`: {e}"))
}

/// Writes the plan into the document with the engine's components; the roads then get
/// their tiers, as `road.set` with `retier_all` gives them.
fn apply(session: &mut Session, plan: &Plan, rules: &ImportRules) -> Result<usize, String> {
    let mut world = session.document().clone();
    let mut first_road: Option<EntityId> = None;
    let mut added = 0usize;
    for road in &plan.roads {
        let mut component = Road::new(road.points.clone());
        component.width_m = road.width_m.clamp(
            gamecraft_world::limits::ROAD_WIDTH_MIN_M,
            gamecraft_world::limits::ROAD_WIDTH_MAX_M,
        );
        let entity = world
            .add_entity(EntityDraft {
                name: road.name.clone(),
                position: road.position,
                components: vec![Component::Road(component)],
                layer: Some(rules.layers.roads.clone()),
                ..EntityDraft::default()
            })
            .map_err(|e| format!("the world refuses an imported road: {e}"))?;
        first_road.get_or_insert(entity);
        added += 1;
    }
    for building in &plan.buildings {
        // A building keeps its footprint: a prism over its own outline, its courtyards as
        // holes. Where the plan has no outline for it, the box around it.
        let shape = match &building.outline {
            Some(outline) => Shape {
                kind: ShapeKind::Prism,
                outline: outline.clone(),
                holes: building.holes.clone(),
                height_m: Some(building.size_m[1]),
                ..Shape::default()
            },
            None => Shape {
                kind: ShapeKind::Box,
                size: building.size_m,
                ..Shape::default()
            },
        };
        world
            .add_entity(EntityDraft {
                name: building.name.clone(),
                position: building.position,
                rotation_y_deg: building.rotation_y_deg,
                components: vec![Component::Shape(shape)],
                layer: Some(rules.layers.buildings.clone()),
                ..EntityDraft::default()
            })
            .map_err(|e| format!("the world refuses an imported building: {e}"))?;
        added += 1;
    }
    for water in &plan.water {
        let component = Water::new(0.0, water.outline.clone());
        world
            .add_entity(EntityDraft {
                name: water.name.clone(),
                position: water.position,
                components: vec![Component::Water(component)],
                layer: Some(rules.layers.water.clone()),
                ..EntityDraft::default()
            })
            .map_err(|e| format!("the world refuses imported water: {e}"))?;
        added += 1;
    }
    world.validate().map_err(|e| e.to_string())?;
    session.replace_document(world);
    if let Some(id) = first_road {
        session
            .run("road.set", &json!({"id": id, "retier_all": true}))
            .map_err(|e| format!("the roads could not be tiered: {e}"))?;
    }
    Ok(added)
}

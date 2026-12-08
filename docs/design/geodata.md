# Geodata: a DEM and an OpenStreetMap extract to a project

How a world is made from real places: a digital elevation model (a projected GeoTIFF) and an
OpenStreetMap extract become a new project of cells with the terrain, roads, buildings and
water, and a record of where both came from under the licence the user gives.
Status: built 2026-12-05 (roadmap, *Open: found by building a large real-place map*, item 5);
buildings keep their footprint since 2026-12-06 (item 22); `.osm.pbf` extracts are read since
2026-12-07. Decisions in `decisions.md` (*A geodata importer reads WGS 84 / UTM only, its
rules are a table in data, and a building is a box until a shape carries a footprint*, then *A
prism keeps a building's footprint*, then *The PBF reader of extracts is our own, and the
format is told by the file's first bytes*).

The mechanism belongs in the engine because a game built an 8 km map from such data with
scripts of its own (roadmap, the same section). What a building *is* in a game (its prefab,
its material, whether it can be entered) stays in the game: the importer places solids that
keep the footprint, nothing more.

## The command

`geodata.import` is a command of the host (`gamecraft-automation`, `docs/control-protocol.md`):
the engine core touches no files, so a host reads them, plans the world with pure code
(`gamecraft_project::geodata`), writes the plan into a document with the engine's own
components, and saves it as a project with `project.new`. From the command line it is
`gamecraft-cli project import-geodata --dem FILE [--osm FILE] --into DIR --id ID --name NAME
...` (the same command; `gamecraft-cli project --help`). The extract is `.osm` (XML) or
`.osm.pbf` (the binary format real extracts come in, ten to twenty times smaller): either
imports to the same project. The window, the control channel and
MCP dispatch it as any command; it needs a read root and a write root, so it is native only.

```json
{
  "dem": "maps/hill.tif",
  "osm": "maps/hill.osm",
  "path": "hill",
  "id": "hill",
  "name": "Hill",
  "cell_size_m": 512,
  "dem_license": {"license": "CC-BY-4.0", "author": "The survey", "source_url": "https://example.org/hill"},
  "osm_license": {"license": "ODbL-1.0", "author": "OpenStreetMap contributors", "source_url": "https://www.openstreetmap.org/copyright"}
}
```

The answer: `{path, id, world, cell_size_m, frame: {epsg, zone, origin_easting_m,
origin_northing_m, window_m, extent_m}, dem: {file, cols, rows, spacing_m, sample_format,
compression, raster_type, min_height_m, max_height_m}, osm: null | {file, nodes, ways,
relations, bounds, generator, dropped}, counts: {roads, buildings, water, entities},
other_counts, skipped, warnings, files, records}`. `skipped` counts, by tag key, the
elements that are nothing of the three (`{"landuse": 1, "railway": 1}`); `other_counts`
counts what else happened (`roads_outside_frame`, `roads_split`, `buildings_too_small`,
`buildings_outside_frame`, `building_height_height`, `building_height_levels`,
`building_height_default`, `building_holes_dropped`, `relations_buildings`,
`relations_water`, `ways_in_relations`, `ways_unusable`, `open_ways`, `nodes_unprojected`,
`buildings_without_ground`, `water_without_ground`, ...); `warnings` holds the first twenty
sentences about single elements (a relation whose ways do not close, a `height` tag that is
not a number), the rest counted as `more_warnings`. Two runs over the same files give the
same answer: every count is in file order and every map sorted by name.

`geodata.to_world {points: [[lon, lat], ...]}` projects WGS 84 longitude and latitude into the
open world, when `geodata.import` made it: `[x, z]` in metres, the same series as the import.
An agent that knows a place by its coordinates (a shop, a stop) finds where it is in the world.

## The frame

- **The DEM is a projected GeoTIFF in WGS 84 / UTM**, EPSG 32601 to 32660 and 32701 to 32760,
  read from its GeoKeys: a `ProjectedCSTypeGeoKey` with one of those codes, or a user-defined
  CRS (`ProjectedCSTypeGeoKey` 32767) that says WGS 84 (`GeographicTypeGeoKey` 4326) and a
  transverse Mercator projection by `ProjectionGeoKey` 16001 to 16060 or 16101 to 16160. Any
  other CRS is an error that names the EPSG code and what is supported; a geographic CRS is
  an error that says the units are degrees and how to reproject; no CRS at all is an error.
- **The origin is a sample of the DEM**: its centre, or the centre of a window `window_m`
  metres wide around `origin_lon_lat` (`[lon, lat]`) or `origin_easting_northing` (`[easting,
  northing]` in the DEM's zone). `window_m` is rounded to a whole number of sample intervals,
  then down to an even one, so that the centre is a sample with the same room on every side;
  the whole DEM must then fit a terrain (2 to 2049 samples a side, 2 to 16384 m).
- **Axes**: x east, z south, y up, metres; UTM easting and northing are what the GeoTIFF's tie
  point and pixel scale say (PixelIsArea by default: a sample at the centre of its pixel;
  `RasterTypeGeoKey` 2 says PixelIsPoint). `GeoFrame` in `gamecraft_project::geotiff` holds
  the frame and its conversions.
- **The terrain** is the window's samples as a heightmap in tiles (`TerrainSource::Heightmap`),
  so the ground is the DEM at full resolution, in the project as
  `worlds/<world>/terrain/heightmap/`.
- **The extent** of the frame is the square from its first to its last sample: where the
  terrain gives ground. A feature whose centre lies outside it is counted
  `*_outside_frame`; a road is clipped to it.

## The projection

OpenStreetMap coordinates are WGS 84 longitude and latitude. `gamecraft_math::utm` projects
them with Krueger's series as Karney (2011) gives it, to the sixth order in the third
flattening, through `gamecraft_math::Portable` (deterministic on every platform; wasm
included). Its tests hold GeoConvert's points to a millimetre. The projection is written
from the paper; `ATTRIBUTION.md` names it.

## The extract

- **Format**: `.osm` in XML, version 0.6, read by a streamed pull parser of our own, or
  `.osm.pbf`, read by a reader of our own (`gamecraft_project::geodata::osm` and its `pbf`;
  no dependency). Which one runs is told by the file's first bytes (a PBF file starts with
  the length of a block header, so with a zero byte), whatever the name: a PBF named `.osm`
  and an XML file named `.osm.pbf` read too; another extension is refused by name.
- **The PBF reader** (`osm::pbf`, clean room from the OpenStreetMap wiki's *PBF format*, the
  reference `.proto` schema and the Protocol Buffers wire format): each block's header
  (`type`, `datasize`) and blob, raw or zlib-compressed through our own inflate (`geotiff`'s,
  its zlib header and Adler-32 checked); the `OSMHeader` (its bounding box as `bounds`, its
  writing program as `generator`, and the features it requires: `OsmSchema-V0.6` and
  `DenseNodes` are read, `HistoricalInformation` is refused as a file of the map's history,
  any other by name); each `OSMData` block's string table and its groups: dense nodes
  (delta-coded ids and coordinates, a granularity and lat/lon offsets in nanodegrees) or
  single nodes, ways (delta-coded references) and relations (member types, roles as string
  indices, delta-coded member ids), tags as pairs of string indices. A block of another type
  is skipped, as the format asks; metadata (`Info`) is not read. A blob compressed with LZMA,
  bzip2, LZ4 or Zstandard is refused with the command that rewrites it (`osmium cat
  --pbf-compression=none`). Both readers feed the same bookkeeping, so a PBF yields what the
  `.osm` of the same elements yields: the same counts, the same dropped ways, the same world.
- **Hostile input**: caps on everything (20 million nodes, 5 million ways, a million
  relations, 100 000 references in a way, 16 384 tags, 8 192 bytes a value, 8 deep in XML; a
  block header of at most 64 KiB and a blob of at most 32 MiB in PBF, as the format says,
  varints of at most ten bytes and 64 bits, every index into the string table checked), every
  number parsed and checked, and an error that names the file, the line (the block, in PBF)
  and the element: a coordinate that is not a number or out of range, a reference without its
  `ref`, a closing tag that matches nothing, a file that ends inside an element, a checksum
  that does not match, a blob that inflates to another size than it says, two parallel
  arrays that disagree. A way that refers to a node the file does not hold is skipped and
  counted (`ways_unusable`), as is a relation without its ways, so one gap in an extract does
  not stop a map.
- **What is imported**, by tag: the first rule that wins, in this order:
  1. `building=*` (not `no`) on a closed way or a multipolygon relation: a building.
  2. `natural=water`, `waterway=riverbank` or `water=*` on a closed way or a multipolygon:
     water.
  3. `highway=*` on a way that is not an area: a road of that class (a class that is not a
     road a vehicle or a person walks along, a platform, a stop, a `proposed` one, is
     skipped under `highway`).
  4. Anything else is skipped and counted under the key that best says what it is (not
     `name`, `source`, `addr:*`, ...).

## The rules, in data

`ImportRules` is a table with defaults; `geodata.import` takes what differs:

| Rule | Default | Parameter |
|---|---|---|
| The width of a road by `highway` class | motorway 13.5, trunk 12.5, primary 10.5, secondary 9.5, tertiary 8.5, residential 6.5, unclassified 5.5, service 3.5, track 3.0, footway 1.5, path 1.2, ... (one carriageway; a way's `width` tag in metres wins) | `road_widths_m: {"secondary": 12}` |
| The width of a class the table does not name | 5.0 | (the table) |
| The height of a storey (`building:levels`) | 3 m | (fixed, `BUILDING_LEVEL_M`) |
| The height of a building that says neither `height` nor `building:levels` | 7 m (1 to 1000) | `building_height_m` |
| The layers written to | `roads`, `buildings`, `water` | `layers: {roads?, buildings?, water?}` |

## What is placed

- **A road** is one entity with a `road` component: its centre line clipped to the frame,
  with its points at least 0.01 m apart, split where it is longer than 4096 points (the
  a long way is two entities), of the class's width, standing on the ground at its
  first point. The tiers are given as `road.set` `retier_all` gives them, so overlapping roads
  are never coplanar. The surface is draped on the terrain by the renderer as for any road.
- **A building** is a prism over its own outline (`shape` of kind `prism`): the closed way's
  or the multipolygon's outer ring thinned to at most 256 points (Douglas–Peucker,
  `geometry::thin_ring`), its points at least 0.01 m apart, the holes of a multipolygon kept
  (the 16 largest, each thinned to 64 points), as offsets from the mean of the outline's
  points, where the entity stands on the lowest ground under them, as high as `height` says (a
  number of metres, `12`, `12.5` or `12 m`), else `building:levels` times 3 m, else the
  default; a footprint with a side under 0.5 m is skipped. Its bottom stays flat (`base` is
  left out): standing on the lowest ground, it is buried where the ground rises and never
  floats. `base: "terrain"`, which takes the walls down to the ground under each corner
  (2026-12-08; `design/physics.md`), is for a prism an agent places at another height on a
  slope. The engine's own check
  (`gamecraft_world::prism::check`) decides: a hole it refuses is left out and counted
  (`building_holes_dropped`), and an outline it refuses (it crosses itself, is too thin, or
  holds no area) is no prism: the least rectangle around the convex hull of the footprint
  (rotating calipers over Andrew's monotone chain; `geometry::min_area_rect`) is placed as an
  oriented box instead, counted by the reason in `buildings_as_boxes_<reason>` (`crosses`,
  `points`, `gap`, `area`, ...; prisms in `buildings_as_prisms`) and said in a warning that
  names the building.
- **Water** is an entity with a `water` component: the outline thinned to 64 points
  (Douglas–Peucker), its surface at the median height of the ground under up to 256 samples
  of its shore.
- **A name**: an element's `name` tag names its entity (at most 200 characters), so
  `entity.find {name: "mill pond"}` finds the lake; no other tag is kept in the world.
- **Multipolygons**: a relation tagged `type=multipolygon` with `building`, `water` or
  `natural=water` is one building or one water over each outer ring its outer ways join into
  (`join_rings`); its member ways are not imported again on their own (`ways_in_relations`).
  A relation with no closed outer ring is a warning and is skipped (`relations_unusable`);
  one whose some ways do not close is imported over the rings that close, with a warning that
  says how many ways were left out. A relation with any other `type` is skipped.

## The records

A record of each source goes into the pack as an asset, beside the licence record the user
gives, as `asset.import` writes one (`assets/<path>.license.json`):

- `assets/geodata/dem.json`: the file, its bytes and content hash, and the frame
  (`epsg`, `origin_easting_m`, `origin_northing_m`, `spacing_m`, `cols`, `rows`, the window),
  with the CRS, the sample format and the height range.
- `assets/geodata/osm.json`: the file (as given, `.osm` or `.osm.pbf`), its bytes and hash,
  the generator, the bounds, the counts of nodes, ways and relations, what was dropped, the
  counts and skips of the plan and the rules it ran with.

The licence is a parameter the user gives (`dem_license` always, `osm_license` with `osm`; the
id, the author and the source; OpenStreetMap's is ODbL-1.0, credited to OpenStreetMap
contributors): the importer assumes none, and refuses `OFL-1.1`, which is for bitmap fonts.
`asset.credits` lists both: the DEM under CC BY in its credited assets, the extract, under a
licence the engine does not write the line of, in `other`, where a game shows what each
licence asks. `geodata.to_world` reads the frame back from the DEM's record.

## The limits, and what is open

- A whole DEM of at most 2049 samples a side; a bigger one needs a window.
- UTM only; a raster in Lambert, a state plane or Web Mercator is reprojected first
  (`gdalwarp -t_srs EPSG:32631`). The vertical datum is not read: the numbers are metres as
  the file holds them.
- Footprints are boxes until a shape carries a polygon (a decision for the developer).
- Nothing of the extract but roads, buildings and water: land use, natural features, places
  and addresses are counted and skipped. A second game's needs say whether a mechanism
  moves from a pack into the engine (`AGENTS.md`, rule 16).

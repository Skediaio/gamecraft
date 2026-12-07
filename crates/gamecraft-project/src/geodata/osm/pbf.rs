//! The OpenStreetMap PBF reader of the geodata importer: the binary format of real extracts
//! (`.osm.pbf`), read into the same [`OsmData`] as the XML reader of `super`, so the rest of
//! the import is unchanged. Written from the public description of the format alone: the
//! OpenStreetMap wiki's *PBF format*, the `.proto` schema of the reference implementation and
//! the Protocol Buffers wire format. No dependency, as the XML reader and the GeoTIFF decoder:
//! the wire format is a varint, a run of bytes and fixed 32 or 64 bits, and a file is blocks.
//!
//! A file is a sequence of blocks, each the length of its `BlobHeader`, that header (the
//! block's `type` and the `datasize` of its blob) and the blob, raw or zlib-compressed (our
//! own [`inflate`]: the zlib header and the Adler-32 are checked). The `OSMHeader` block holds
//! the bounding box, the writing program and the features the file requires: one this reader
//! does not support is refused by name. Each `OSMData` block holds a string table and groups
//! of one kind each: dense nodes (delta-coded ids and coordinates, a granularity and offsets
//! in nanodegrees) or single nodes, ways (delta-coded node references) and relations (member
//! types, roles as string indices, delta-coded member ids), with tags as pairs of string
//! indices. A block of another type is skipped, as the format asks; metadata (`Info`,
//! `DenseInfo`) is not read.
//!
//! Hostile input: every size has a cap (a block header of at most 64 KiB and a blob of at most
//! 32 MiB, as the format says; the counts of [`OsmLimits`]), varints are bounded (at most ten
//! bytes and 64 bits), every index goes through `get()`, nothing a block says about itself is
//! trusted (`datasize`, `raw_size`, the checksum, the lengths of parallel arrays), and an
//! error names the file, the block and what is wrong. The bookkeeping of the elements, and so
//! what is kept, dropped and counted, is the XML reader's (`super::State`).

use super::{MemberKind, NodeRef, OsmData, OsmLimits, OsmMember, OsmTag, State};
use crate::geotiff::inflate;
use gamecraft_math::StateHasher;
use std::io::BufRead;

/// The most bytes a block header may take; the format says it must be less than 64 KiB.
pub const MAX_BLOB_HEADER_BYTES: usize = 64 * 1024;
/// The most bytes a blob may take, compressed or not; the format says its data must be less
/// than 32 MiB once decompressed, and a compressed blob is held to the same.
pub const MAX_BLOB_BYTES: usize = 32 * 1024 * 1024;
/// The most strings one block's string table may hold: a table of a million empty strings
/// would cost more memory than the block it came from.
pub const MAX_STRING_TABLE: usize = 1 << 20;
/// The features a file may require and still be read.
const SUPPORTED_FEATURES: &[&str] = &["OsmSchema-V0.6", "DenseNodes"];
/// Nanodegrees in a degree.
const NANOS_PER_DEGREE: f64 = 1e9;

/// Reads an OpenStreetMap PBF file (`.osm.pbf`) from `input` (buffered) into what the XML
/// reader yields; `file` names it in errors, which name the block (`block 3 (OSMData)`) and
/// what is wrong.
pub fn read_osm_pbf<R: BufRead>(
    input: R,
    file: &str,
    limits: &OsmLimits,
) -> Result<OsmData, String> {
    read(input, limits).map_err(|e| format!("{file}: {e}"))
}

fn read<R: BufRead>(input: R, limits: &OsmLimits) -> Result<OsmData, String> {
    let mut input = Input {
        reader: input,
        hasher: StateHasher::new(),
        bytes: 0,
    };
    let mut state = State::default();
    let mut block = 0usize;
    let mut header_seen = false;
    while input.more()? {
        block += 1;
        let where_ = format!("block {block}");
        let length = input.uint32(&format!("the length of {where_}"))? as usize;
        if length > MAX_BLOB_HEADER_BYTES {
            return Err(format!(
                "{where_}: its block header says {length} bytes, more than the \
                 {MAX_BLOB_HEADER_BYTES} the format allows"
            ));
        }
        if length == 0 {
            return Err(format!(
                "{where_}: its block header has no length (0 bytes)"
            ));
        }
        let header = read_blob_header(
            &input.take(length, &format!("the header of {where_}"))?,
            &where_,
        )?;
        let place = format!("{where_} ({})", header.kind);
        if header.datasize > MAX_BLOB_BYTES {
            return Err(format!(
                "{place}: its blob is {} bytes, more than the {MAX_BLOB_BYTES} the format allows",
                header.datasize
            ));
        }
        let blob_bytes = input.take(header.datasize, &format!("the blob of {place}"))?;
        // The blob of a block of another type is skipped unread, as the format asks: it is
        // not a reader's to check.
        let blob = match header.kind.as_str() {
            "OSMHeader" | "OSMData" => Some(read_blob(&blob_bytes, &place)?),
            _ => None,
        };
        match (header.kind.as_str(), blob) {
            ("OSMHeader", Some(blob)) => {
                if header_seen {
                    return Err(format!(
                        "{place}: a second OSMHeader; a file has one, before its data"
                    ));
                }
                let data = blob.data(&place)?;
                read_header_block(&data, &place, &mut state.out)?;
                header_seen = true;
            }
            ("OSMData", Some(blob)) => {
                if !header_seen {
                    return Err(format!(
                        "{place}: an OSMData block before any OSMHeader; a file starts with \
                         its header"
                    ));
                }
                let data = blob.data(&place)?;
                read_data_block(&data, &place, &mut state, limits)?;
            }
            _ => {}
        }
    }
    if !header_seen {
        return Err(if block == 0 {
            "the file is empty; an .osm.pbf file starts with the length of a block header"
                .to_string()
        } else {
            "the file holds no OSMHeader block".to_string()
        });
    }
    state.out.bytes = input.bytes;
    state.out.content = input.hasher.finish();
    state.out.nodes.shrink_to_fit();
    Ok(state.out)
}

/// The file as it is read: a buffered reader, and the hash and count of what was read.
struct Input<R: BufRead> {
    reader: R,
    hasher: StateHasher,
    bytes: u64,
}

impl<R: BufRead> Input<R> {
    /// Whether the file holds more.
    fn more(&mut self) -> Result<bool, String> {
        Ok(!self
            .reader
            .fill_buf()
            .map_err(|e| format!("cannot read the file: {e}"))?
            .is_empty())
    }

    /// Reads a `uint32` in network byte order.
    fn uint32(&mut self, what: &str) -> Result<u32, String> {
        let bytes: [u8; 4] = self
            .take(4, what)?
            .as_slice()
            .try_into()
            .map_err(|_| format!("{what}: four bytes did not come back as four (a bug)"))?;
        Ok(u32::from_be_bytes(bytes))
    }

    /// Reads exactly `len` bytes, hashing them; an error says `what` was being read and how
    /// much of it came.
    fn take(&mut self, len: usize, what: &str) -> Result<Vec<u8>, String> {
        let mut out = vec![0u8; len];
        let mut got = 0usize;
        while got < len {
            let filled = self
                .reader
                .fill_buf()
                .map_err(|e| format!("cannot read the file: {e}"))?;
            if filled.is_empty() {
                return Err(format!(
                    "the file ends inside {what}: it says {len} bytes, {got} came"
                ));
            }
            let n = filled.len().min(len - got);
            let part = out
                .get_mut(got..got + n)
                .ok_or("a buffer is broken (a bug)")?;
            let from = filled.get(..n).ok_or("a buffer is broken (a bug)")?;
            part.copy_from_slice(from);
            self.hasher.write_bytes(part);
            self.reader.consume(n);
            got += n;
        }
        self.bytes += len as u64;
        Ok(out)
    }
}

/// A block header: the block's type and the size of its blob.
struct BlobHeader {
    kind: String,
    datasize: usize,
}

/// A `BlobHeader`: `type` (a string) and `datasize` (an `int32`), both required.
fn read_blob_header(bytes: &[u8], where_: &str) -> Result<BlobHeader, String> {
    let place = format!("the header of {where_}");
    let (mut kind, mut datasize) = (None, None);
    let mut message = Message::new(bytes);
    while !message.done() {
        let field = message.field(&place)?;
        match field.number {
            1 => kind = Some(utf8(bytes_of(&field, &place)?, &place, "the block's type")?),
            3 => datasize = Some(varint_of(&field, &place)? as i32),
            _ => {}
        }
    }
    let kind = kind
        .ok_or_else(|| format!("{place}: it states no `type`"))?
        .to_string();
    let datasize = datasize.ok_or_else(|| format!("{place}: it states no `datasize`"))?;
    if datasize < 0 {
        return Err(format!("{place}: its `datasize` is negative ({datasize})"));
    }
    Ok(BlobHeader {
        kind,
        datasize: datasize as usize,
    })
}

/// A blob as it came: its data is raw or zlib-compressed, one of the two.
struct Blob<'a> {
    raw: Option<&'a [u8]>,
    raw_size: Option<i64>,
    zlib: Option<&'a [u8]>,
    /// The name of a compression this reader does not decode.
    other: Option<&'static str>,
}

/// A `Blob`: `raw_size`, and one of `raw`, `zlib_data` or a compression this reader does
/// not decode (which is named).
fn read_blob<'a>(bytes: &'a [u8], place: &str) -> Result<Blob<'a>, String> {
    let mut blob = Blob {
        raw: None,
        raw_size: None,
        zlib: None,
        other: None,
    };
    let mut message = Message::new(bytes);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => blob.raw = Some(bytes_of(&field, place)?),
            2 => blob.raw_size = Some(varint_of(&field, place)? as i32 as i64),
            3 => blob.zlib = Some(bytes_of(&field, place)?),
            4 => blob.other = Some("lzma_data (LZMA)"),
            5 => blob.other = Some("OBSOLETE_bzip2_data (bzip2, deprecated in 2010)"),
            6 => blob.other = Some("lz4_data (LZ4)"),
            7 => blob.other = Some("zstd_data (Zstandard)"),
            _ => {}
        }
    }
    Ok(blob)
}

impl Blob<'_> {
    /// The blob's data, decompressed: at most 32 MiB, as the format says.
    fn data(&self, place: &str) -> Result<Vec<u8>, String> {
        let kinds = [
            self.raw.is_some(),
            self.zlib.is_some(),
            self.other.is_some(),
        ]
        .iter()
        .filter(|held| **held)
        .count();
        if kinds > 1 {
            return Err(format!(
                "{place}: its blob holds more than one data (raw, zlib_data or another \
                 compression); a blob has one"
            ));
        }
        if let Some(raw) = self.raw {
            if let Some(size) = self.raw_size
                && usize::try_from(size) != Ok(raw.len())
            {
                return Err(format!(
                    "{place}: its blob states raw_size {size}, but holds {} bytes",
                    raw.len()
                ));
            }
            return Ok(raw.to_vec());
        }
        if let Some(zlib) = self.zlib {
            let size = self.raw_size.ok_or_else(|| {
                format!(
                    "{place}: its blob is zlib-compressed and states no raw_size, the size of \
                     its data"
                )
            })?;
            if size < 0 || size as usize > MAX_BLOB_BYTES {
                return Err(format!(
                    "{place}: its blob says its data is {size} bytes, more than the \
                     {MAX_BLOB_BYTES} the format allows"
                ));
            }
            let data = inflate::zlib(zlib, size as usize)
                .map_err(|e| format!("{place}: its blob, zlib-compressed, {e}"))?;
            if data.len() != size as usize {
                return Err(format!(
                    "{place}: its blob inflates to {} bytes, not the {size} its raw_size says",
                    data.len()
                ));
            }
            return Ok(data);
        }
        if let Some(other) = self.other {
            return Err(format!(
                "{place}: its blob is compressed with {other}, which this reader does not \
                 decode (zlib or none only); convert it first (for example osmium cat \
                 --pbf-compression=none -o out.osm.pbf in.osm.pbf)"
            ));
        }
        Err(format!(
            "{place}: its blob holds no data: neither raw nor zlib_data"
        ))
    }
}

/// A `HeaderBlock`: the bounding box, the required features (one this reader does not support
/// refuses the file, naming it), the writing program.
fn read_header_block(data: &[u8], place: &str, out: &mut OsmData) -> Result<(), String> {
    let (mut bbox, mut program) = (None, None);
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => bbox = Some(read_bbox(bytes_of(&field, place)?, place)?),
            4 => {
                let feature = utf8(bytes_of(&field, place)?, place, "a required feature")?;
                if !SUPPORTED_FEATURES.contains(&feature) {
                    return Err(refused_feature(feature, place));
                }
            }
            16 => {
                program = Some(utf8(
                    bytes_of(&field, place)?,
                    place,
                    "the writing program",
                )?)
            }
            _ => {}
        }
    }
    out.bounds = bbox;
    out.generator = program.map(str::to_string);
    Ok(())
}

/// Why a file is refused for the feature it requires.
fn refused_feature(feature: &str, place: &str) -> String {
    if feature == "HistoricalInformation" {
        format!(
            "{place}: the file requires the feature `HistoricalInformation`: it holds the \
             map's history (old versions and deleted elements), not the map; import a current \
             extract"
        )
    } else {
        format!(
            "{place}: the file requires the feature `{feature}`, which this reader does not \
             support (it reads {})",
            SUPPORTED_FEATURES
                .iter()
                .map(|f| format!("`{f}`"))
                .collect::<Vec<_>>()
                .join(" and ")
        )
    }
}

/// The header's `HeaderBBox` in nanodegrees as the XML reader gives `<bounds>`: `[minlat,
/// minlon, maxlat, maxlon]` in degrees.
fn read_bbox(data: &[u8], place: &str) -> Result<[f64; 4], String> {
    let (mut left, mut right, mut top, mut bottom) = (None, None, None, None);
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        if field.wire == 0 {
            let value = zigzag(field.varint);
            match field.number {
                1 => left = Some(value),
                2 => right = Some(value),
                3 => top = Some(value),
                4 => bottom = Some(value),
                _ => {}
            }
        }
    }
    let side = |value: Option<i64>, name: &str| {
        value.ok_or_else(|| format!("{place}: the header's bbox states no `{name}`"))
    };
    let left = side(left, "left")?;
    let right = side(right, "right")?;
    let top = side(top, "top")?;
    let bottom = side(bottom, "bottom")?;
    Ok([
        bottom as f64 / NANOS_PER_DEGREE,
        left as f64 / NANOS_PER_DEGREE,
        top as f64 / NANOS_PER_DEGREE,
        right as f64 / NANOS_PER_DEGREE,
    ])
}

/// A data block while its groups are read.
struct Block {
    /// Where it is in the file, for errors: `block 3 (OSMData)`.
    place: String,
    /// The block's string table, into the block's bytes.
    strings: Vec<String>,
    /// Nanodegrees per stored unit of a coordinate (100 by default).
    granularity: i64,
    /// Nanodegrees added to every latitude and longitude of the block.
    lat_offset: i64,
    lon_offset: i64,
}

impl Block {
    /// The string at `index`; `what` names the index in the error.
    fn string(&self, index: u64, what: &str) -> Result<&str, String> {
        let negative = || format!("{}: {what} is {index}, not a string index", self.place);
        let signed = i64::try_from(index).map_err(|_| negative())?;
        let index = usize::try_from(signed).map_err(|_| negative())?;
        self.strings.get(index).map(String::as_str).ok_or_else(|| {
            format!(
                "{}: {what} is {index}, but the block's string table holds {} strings",
                self.place,
                self.strings.len()
            )
        })
    }

    /// A stored latitude in degrees.
    fn latitude(&self, stored: i64) -> Result<f64, String> {
        self.degrees(stored, self.lat_offset, "latitude")
    }

    /// A stored longitude in degrees.
    fn longitude(&self, stored: i64) -> Result<f64, String> {
        self.degrees(stored, self.lon_offset, "longitude")
    }

    fn degrees(&self, stored: i64, offset: i64, axis: &str) -> Result<f64, String> {
        let nanos = stored
            .checked_mul(self.granularity)
            .and_then(|nanos| nanos.checked_add(offset))
            .ok_or_else(|| format!("{}: a {axis} does not fit in 64 bits", self.place))?;
        Ok(nanos as f64 / NANOS_PER_DEGREE)
    }
}

/// A `PrimitiveBlock`: the string table and the scalars first, whatever order the writer
/// used, then its groups in that order.
fn read_data_block(
    data: &[u8],
    place: &str,
    state: &mut State,
    limits: &OsmLimits,
) -> Result<(), String> {
    let mut block = Block {
        place: place.to_string(),
        strings: Vec::new(),
        granularity: 100,
        lat_offset: 0,
        lon_offset: 0,
    };
    let mut groups = Vec::new();
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => block.strings = read_string_table(bytes_of(&field, place)?, place, limits)?,
            2 => groups.push(bytes_of(&field, place)?),
            17 => block.granularity = i64::from(varint_of(&field, place)? as i32),
            19 => block.lat_offset = varint_of(&field, place)? as i64,
            20 => block.lon_offset = varint_of(&field, place)? as i64,
            _ => {}
        }
    }
    if block.granularity <= 0 {
        return Err(format!(
            "{place}: the block states granularity {}, which is not a positive number of \
             nanodegrees",
            block.granularity
        ));
    }
    for group in groups {
        read_group(group, &block, state, limits)?;
    }
    Ok(())
}

/// A `StringTable`: every string UTF-8 and no longer than one value ([`OsmLimits::value_bytes`]).
fn read_string_table(data: &[u8], place: &str, limits: &OsmLimits) -> Result<Vec<String>, String> {
    let mut strings: Vec<String> = Vec::new();
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        if field.number == 1 {
            let bytes = bytes_of(&field, place)?;
            if bytes.len() > limits.value_bytes {
                return Err(format!(
                    "{place}: string number {} is {} bytes, more than the {} of one value",
                    strings.len(),
                    bytes.len(),
                    limits.value_bytes
                ));
            }
            strings.push(
                std::str::from_utf8(bytes)
                    .map_err(|_| format!("{place}: string number {} is not UTF-8", strings.len()))?
                    .to_string(),
            );
            if strings.len() > MAX_STRING_TABLE {
                return Err(format!(
                    "{place}: its string table holds more than {MAX_STRING_TABLE} strings"
                ));
            }
        }
    }
    Ok(strings)
}

/// A `PrimitiveGroup`: its primitives in the order the writer used. `changesets` are not read.
fn read_group(
    data: &[u8],
    block: &Block,
    state: &mut State,
    limits: &OsmLimits,
) -> Result<(), String> {
    let place = block.place.as_str();
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => read_node(bytes_of(&field, place)?, block, state, limits)?,
            2 => read_dense_nodes(bytes_of(&field, place)?, block, state, limits)?,
            3 => read_way(bytes_of(&field, place)?, block, state, limits)?,
            4 => read_relation(bytes_of(&field, place)?, block, state, limits)?,
            _ => {}
        }
    }
    Ok(())
}

/// A `Node`: an id (zigzag), coordinates (zigzag, in units of the block's granularity) and
/// tags. The tags of a node are not kept, as in XML; they are still checked.
fn read_node(
    data: &[u8],
    block: &Block,
    state: &mut State,
    limits: &OsmLimits,
) -> Result<(), String> {
    let place = block.place.as_str();
    let (mut id, mut lat, mut lon) = (None, None, None);
    let (mut keys, mut vals) = (Vec::new(), Vec::new());
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => id = Some(zigzag(varint_of(&field, place)?)),
            2 => unsigned(&field, &mut keys, limits.tags, place, || {
                format!("a node holds more than {} tags", limits.tags)
            })?,
            3 => unsigned(&field, &mut vals, limits.tags, place, || {
                format!("a node holds more than {} tags", limits.tags)
            })?,
            8 => lat = Some(zigzag(varint_of(&field, place)?)),
            9 => lon = Some(zigzag(varint_of(&field, place)?)),
            _ => {}
        }
    }
    let named = format!("<node id=\"{}\">", id.unwrap_or_default());
    state.add_node(
        id,
        || {
            let lat = lat.ok_or_else(|| format!("{named} states no latitude"))?;
            let lon = lon.ok_or_else(|| format!("{named} states no longitude"))?;
            tags(&keys, &vals, block, &named)?;
            Ok([block.longitude(lon)?, block.latitude(lat)?])
        },
        limits,
        place,
    )
}

/// A `DenseNodes`: ids, latitudes and longitudes as zigzag deltas, in units of the block's
/// granularity; the tags of every node as key and value indices, ended by a 0.
fn read_dense_nodes(
    data: &[u8],
    block: &Block,
    state: &mut State,
    limits: &OsmLimits,
) -> Result<(), String> {
    let place = block.place.as_str();
    let (mut ids, mut lats, mut lons) = (Vec::new(), Vec::new(), Vec::new());
    let mut keys_vals: Vec<i32> = Vec::new();
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => deltas(&field, &mut ids, limits.nodes, place, "node id", || {
                format!("a dense node group holds more than {} nodes", limits.nodes)
            })?,
            8 => deltas(&field, &mut lats, limits.nodes, place, "latitude", || {
                format!("a dense node group holds more than {} nodes", limits.nodes)
            })?,
            9 => deltas(&field, &mut lons, limits.nodes, place, "longitude", || {
                format!("a dense node group holds more than {} nodes", limits.nodes)
            })?,
            10 => int32s(&field, &mut keys_vals, place)?,
            _ => {}
        }
    }
    if ids.len() != lats.len() || lats.len() != lons.len() {
        return Err(format!(
            "{place}: a dense node group holds {} ids, {} latitudes and {} longitudes, which \
             disagree",
            ids.len(),
            lats.len(),
            lons.len()
        ));
    }
    let mut at = 0usize;
    for (i, id) in ids.iter().enumerate() {
        // The node's tags end at a 0; an array that ends ends them for every node after.
        let mut kept = 0usize;
        while let Some(&key) = keys_vals.get(at) {
            at += 1;
            if key == 0 {
                break;
            }
            let value = keys_vals.get(at).copied().ok_or_else(|| {
                format!(
                    "{place}: the keys_vals of a dense node group end inside a tag (a key \
                     without its value)"
                )
            })?;
            at += 1;
            kept += 1;
            if kept > limits.tags {
                return Err(format!(
                    "{place}: a node holds more than {} tags",
                    limits.tags
                ));
            }
            if key < 0 || value < 0 {
                return Err(format!(
                    "{place}: a tag index of a dense node group is negative ({})",
                    key.min(value)
                ));
            }
            block.string(key as u64, "a tag key")?;
            block.string(value as u64, "a tag value")?;
        }
        let stored = |values: &[i64]| {
            values
                .get(i)
                .copied()
                .ok_or_else(|| format!("{place}: a dense node group lost a column (a bug)"))
        };
        let lat = stored(&lats)?;
        let lon = stored(&lons)?;
        state.add_node(
            Some(*id),
            || Ok([block.longitude(lon)?, block.latitude(lat)?]),
            limits,
            place,
        )?;
    }
    Ok(())
}

/// A `Way`: an id, tags and node references as zigzag deltas.
fn read_way(
    data: &[u8],
    block: &Block,
    state: &mut State,
    limits: &OsmLimits,
) -> Result<(), String> {
    let place = block.place.as_str();
    let (mut id, mut keys, mut vals, mut refs) = (None, Vec::new(), Vec::new(), Vec::new());
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => id = Some(varint_of(&field, place)? as i64),
            2 => unsigned(&field, &mut keys, limits.tags, place, || {
                format!("a way holds more than {} tags", limits.tags)
            })?,
            3 => unsigned(&field, &mut vals, limits.tags, place, || {
                format!("a way holds more than {} tags", limits.tags)
            })?,
            8 => deltas(
                &field,
                &mut refs,
                limits.way_nodes,
                place,
                "node reference",
                || {
                    format!(
                        "way id=\"{}\" holds more than {} node references",
                        id.unwrap_or_default(),
                        limits.way_nodes
                    )
                },
            )?,
            _ => {}
        }
    }
    let named = format!("way id=\"{}\"", id.unwrap_or_default());
    let tags = tags(&keys, &vals, block, &named)?;
    let nodes: Vec<NodeRef> = refs
        .iter()
        .map(|r#ref| NodeRef {
            index: state.node_ids.get(r#ref).copied(),
        })
        .collect();
    state.add_way(id, nodes, tags, limits, place)
}

/// A `Relation`: an id, tags, and members as three parallel arrays (roles as string indices,
/// member ids as zigzag deltas, types).
fn read_relation(
    data: &[u8],
    block: &Block,
    state: &mut State,
    limits: &OsmLimits,
) -> Result<(), String> {
    let place = block.place.as_str();
    let (mut id, mut keys, mut vals) = (None, Vec::new(), Vec::new());
    let (mut roles, mut memids, mut types) = (Vec::new(), Vec::new(), Vec::new());
    let mut message = Message::new(data);
    while !message.done() {
        let field = message.field(place)?;
        match field.number {
            1 => id = Some(varint_of(&field, place)? as i64),
            2 => unsigned(&field, &mut keys, limits.tags, place, || {
                format!("a relation holds more than {} tags", limits.tags)
            })?,
            3 => unsigned(&field, &mut vals, limits.tags, place, || {
                format!("a relation holds more than {} tags", limits.tags)
            })?,
            8 => unsigned(&field, &mut roles, limits.members, place, || {
                format!("a relation holds more than {} members", limits.members)
            })?,
            9 => deltas(
                &field,
                &mut memids,
                limits.members,
                place,
                "member id",
                || format!("a relation holds more than {} members", limits.members),
            )?,
            10 => unsigned(&field, &mut types, limits.members, place, || {
                format!("a relation holds more than {} members", limits.members)
            })?,
            _ => {}
        }
    }
    let named = format!("relation id=\"{}\"", id.unwrap_or_default());
    if roles.len() != memids.len() || memids.len() != types.len() {
        return Err(format!(
            "{place}: {named} holds {} roles, {} member ids and {} types, which disagree",
            roles.len(),
            memids.len(),
            types.len()
        ));
    }
    let mut members = Vec::with_capacity(roles.len());
    for ((role, member), kind) in roles.iter().zip(memids.iter()).zip(types.iter()) {
        let kind = match kind {
            0 => MemberKind::Node,
            1 => MemberKind::Way,
            2 => MemberKind::Relation,
            other => {
                return Err(format!(
                    "{place}: {named} holds a member of type {other}, which the format does not \
                     define (0 node, 1 way, 2 relation)"
                ));
            }
        };
        let role = block.string(*role, "a member role")?;
        members.push(OsmMember {
            kind,
            id: *member,
            role: role.to_string(),
            index: match kind {
                MemberKind::Node => None,
                MemberKind::Way => state.way_ids.get(member).copied(),
                MemberKind::Relation => state.relation_ids.get(member).copied(),
            },
        });
    }
    let tags = tags(&keys, &vals, block, &named)?;
    state.add_relation(id, members, tags, limits, place)
}

/// The tags of two parallel arrays of string indices.
fn tags(keys: &[u64], vals: &[u64], block: &Block, element: &str) -> Result<Vec<OsmTag>, String> {
    if keys.len() != vals.len() {
        return Err(format!(
            "{}: {element} holds {} tag keys and {} tag values",
            block.place,
            keys.len(),
            vals.len()
        ));
    }
    let mut tags = Vec::with_capacity(keys.len());
    for (key, value) in keys.iter().zip(vals) {
        tags.push((
            block.string(*key, "a tag key")?.to_string(),
            block.string(*value, "a tag value")?.to_string(),
        ));
    }
    Ok(tags)
}

/// A field of a message as the wire format holds it.
struct Field<'a> {
    number: u32,
    /// 0: a varint, 1: 64 bits, 2: length-delimited, 5: 32 bits.
    wire: u8,
    /// A varint's value (wire type 0), else 0.
    varint: u64,
    /// The bytes of a length-delimited field (wire type 2), or of a fixed one (4 or 8 bytes);
    /// else empty.
    bytes: &'a [u8],
}

/// A cursor over the bytes of one message.
struct Message<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Message<'a> {
    fn new(data: &'a [u8]) -> Message<'a> {
        Message { data, at: 0 }
    }

    fn done(&self) -> bool {
        self.at >= self.data.len()
    }

    /// The next field, its value consumed; unknown fields are skipped by moving past them.
    fn field(&mut self, place: &str) -> Result<Field<'a>, String> {
        let tag = self.varint(place)?;
        let number = u32::try_from(tag >> 3)
            .map_err(|_| format!("{place}: a field number ({}) is too large", tag >> 3))?;
        if number == 0 {
            return Err(format!(
                "{place}: a field number of 0, which the wire format does not have"
            ));
        }
        let wire = (tag & 7) as u8;
        let (varint, bytes) = match wire {
            0 => (self.varint(place)?, &[][..]),
            1 => (0, self.take(8, place)?),
            2 => {
                let len = self.varint(place)?;
                let len = usize::try_from(len)
                    .map_err(|_| format!("{place}: a length ({len}) does not fit"))?;
                (0, self.take(len, place)?)
            }
            5 => (0, self.take(4, place)?),
            3 | 4 => {
                return Err(format!(
                    "{place}: a field of wire type {wire} (a group), which the OSM format does \
                     not use"
                ));
            }
            _ => {
                return Err(format!(
                    "{place}: a field of wire type {wire}, which the wire format does not have"
                ));
            }
        };
        Ok(Field {
            number,
            wire,
            varint,
            bytes,
        })
    }

    /// A varint: at most ten bytes, and at most 64 bits (the tenth byte carries one bit).
    fn varint(&mut self, place: &str) -> Result<u64, String> {
        let mut value = 0u64;
        let mut count = 0u32;
        loop {
            let Some(&byte) = self.data.get(self.at) else {
                return Err(format!(
                    "{place}: a varint runs past the end of its message"
                ));
            };
            self.at += 1;
            if count == 9 && byte > 1 {
                return Err(format!("{place}: a varint of more than 64 bits"));
            }
            value |= u64::from(byte & 0x7f) << (count * 7);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            count += 1;
        }
    }

    /// `len` bytes of the message.
    fn take(&mut self, len: usize, place: &str) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(len)
            .ok_or_else(|| format!("{place}: a length ({len}) does not fit"))?;
        let bytes = self.data.get(self.at..end).ok_or_else(|| {
            format!(
                "{place}: a field of {len} bytes runs past the end of its message ({} bytes \
                 were left)",
                self.data.len() - self.at
            )
        })?;
        self.at = end;
        Ok(bytes)
    }
}

/// The bytes of a length-delimited field (a string, bytes or a message).
fn bytes_of<'a>(field: &Field<'a>, place: &str) -> Result<&'a [u8], String> {
    if field.wire == 2 {
        Ok(field.bytes)
    } else {
        Err(format!(
            "{place}: field {} has wire type {}, not the 2 of a string, bytes or message",
            field.number, field.wire
        ))
    }
}

/// The value of a varint field.
fn varint_of(field: &Field, place: &str) -> Result<u64, String> {
    if field.wire == 0 {
        Ok(field.varint)
    } else {
        Err(format!(
            "{place}: field {} has wire type {}, not the 0 of a varint",
            field.number, field.wire
        ))
    }
}

/// A string field, in UTF-8.
fn utf8<'a>(bytes: &'a [u8], place: &str, what: &str) -> Result<&'a str, String> {
    std::str::from_utf8(bytes).map_err(|_| format!("{place}: {what} is not UTF-8"))
}

/// Zigzag: a signed integer as the varint holds it.
fn zigzag(value: u64) -> i64 {
    ((value >> 1) as i64) ^ -((value & 1) as i64)
}

/// The integers of a repeated numeric field in either encoding: packed (wire type 2) or one
/// by one (wire type 0).
struct Ints<'a> {
    packed: &'a [u8],
    one: Option<u64>,
}

impl<'a> Ints<'a> {
    fn new(field: &Field<'a>, place: &str) -> Result<Ints<'a>, String> {
        match field.wire {
            0 => Ok(Ints {
                packed: &[],
                one: Some(field.varint),
            }),
            2 => Ok(Ints {
                packed: field.bytes,
                one: None,
            }),
            _ => Err(format!(
                "{place}: field {} has wire type {}, not the 0 or 2 of a repeated integer",
                field.number, field.wire
            )),
        }
    }

    /// The next integer, `None` at the end.
    fn next(&mut self, place: &str) -> Result<Option<u64>, String> {
        if let Some(one) = self.one.take() {
            return Ok(Some(one));
        }
        if self.packed.is_empty() {
            return Ok(None);
        }
        let mut message = Message {
            data: self.packed,
            at: 0,
        };
        let value = message.varint(place)?;
        self.packed = self.packed.get(message.at..).unwrap_or(&[]);
        Ok(Some(value))
    }
}

/// Appends the integers of a repeated unsigned field, stopping at `cap` (then `too_many` says
/// what is wrong).
fn unsigned(
    field: &Field,
    out: &mut Vec<u64>,
    cap: usize,
    place: &str,
    too_many: impl FnOnce() -> String,
) -> Result<(), String> {
    let mut ints = Ints::new(field, place)?;
    while let Some(value) = ints.next(place)? {
        if out.len() >= cap {
            return Err(format!("{place}: {}", too_many()));
        }
        out.push(value);
    }
    Ok(())
}

/// Appends a repeated delta-coded signed field, summed into ids, references or coordinates;
/// `what` names the values.
fn deltas(
    field: &Field,
    out: &mut Vec<i64>,
    cap: usize,
    place: &str,
    what: &str,
    too_many: impl FnOnce() -> String,
) -> Result<(), String> {
    let mut ints = Ints::new(field, place)?;
    let mut sum = 0i64;
    while let Some(value) = ints.next(place)? {
        if out.len() >= cap {
            return Err(format!("{place}: {}", too_many()));
        }
        sum = sum
            .checked_add(zigzag(value))
            .ok_or_else(|| format!("{place}: a delta-coded {what} does not fit in 64 bits"))?;
        out.push(sum);
    }
    Ok(())
}

/// Appends the `int32` values of a repeated field (the dense tags' keys and values).
fn int32s(field: &Field, out: &mut Vec<i32>, place: &str) -> Result<(), String> {
    let mut ints = Ints::new(field, place)?;
    while let Some(value) = ints.next(place)? {
        out.push(i32::try_from(value as i64).map_err(|_| {
            format!("{place}: a key or value index ({value}) does not fit in 32 bits")
        })?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodata::osm::fixture::{
        Compression, Node, SAMPLE_XML, Writer, bytes_field, packed_field, sample_nodes,
        sample_relations, sample_ways, varint_field, zigzag, zlib_stored,
    };
    use crate::geodata::osm::{OsmDropped, read_extract, read_osm};
    use gamecraft_math::{Rng, StateHasher};

    /// The sample read as XML: what the PBF reader must yield.
    fn xml() -> OsmData {
        read_osm(SAMPLE_XML.as_bytes(), "extract.osm", &OsmLimits::default()).unwrap()
    }

    /// What both readers must agree on (the bytes and the content hash are the file's own).
    fn same_elements(pbf: &OsmData, xml: &OsmData) {
        assert_eq!(pbf.nodes, xml.nodes);
        assert_eq!(pbf.ways, xml.ways);
        assert_eq!(pbf.relations, xml.relations);
        assert_eq!(pbf.bounds, xml.bounds);
        assert_eq!(pbf.generator, xml.generator);
        assert_eq!(pbf.dropped, xml.dropped);
    }

    fn read(bytes: &[u8], limits: &OsmLimits) -> Result<OsmData, String> {
        read_osm_pbf(bytes, "extract.osm.pbf", limits)
    }

    /// A file of one `OSMHeader` block and one `OSMData` block whose groups and string table
    /// are given, raw (so a test can write the bytes of the data itself).
    fn raw_file(groups: &[Vec<u8>], table: &[u8]) -> Vec<u8> {
        let mut data = bytes_field(1, table);
        for group in groups {
            data.extend(bytes_field(2, group));
        }
        data.extend(varint_field(17, 100));
        let writer = Writer {
            compression: Compression::Raw,
            ..Writer::new()
        };
        let mut out = writer.blocks(&[], &[], &[]).remove(0);
        out.extend(raw_block(b"OSMData", &data));
        out
    }

    /// A file block of kind `kind` whose blob is `data`, raw.
    fn raw_block(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let blob = bytes_field(1, data);
        let mut header = bytes_field(1, kind);
        header.extend(varint_field(3, blob.len() as u64));
        let mut out = (header.len() as u32).to_be_bytes().to_vec();
        out.extend(header);
        out.extend(blob);
        out
    }

    /// A string table of `strings` (the empty string at 0), as a message.
    fn table(strings: &[&str]) -> Vec<u8> {
        let mut out = bytes_field(1, b"");
        for text in strings {
            out.extend(bytes_field(1, text.as_bytes()));
        }
        out
    }

    #[test]
    fn the_sample_as_pbf_is_what_it_is_as_xml() {
        let xml = xml();
        assert_eq!(xml.nodes.len(), 9);
        let variants: Vec<(&str, Writer)> = vec![
            ("dense nodes, zlib, the default granularity", Writer::new()),
            (
                "single nodes, raw blobs",
                Writer {
                    single_nodes: true,
                    compression: Compression::Raw,
                    ..Writer::new()
                },
            ),
            (
                "a granularity of one nanodegree",
                Writer {
                    granularity: 1,
                    ..Writer::new()
                },
            ),
            (
                "a granularity of a microdegree, with offsets",
                Writer {
                    granularity: 1000,
                    lat_offset: 11_000_000,
                    lon_offset: -5_500_000,
                    ..Writer::new()
                },
            ),
            (
                "three nodes a block",
                Writer {
                    nodes_per_block: 3,
                    compression: Compression::Raw,
                    ..Writer::new()
                },
            ),
        ];
        for (name, writer) in &variants {
            let file = writer.sample();
            let pbf = read(&file, &OsmLimits::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut hasher = StateHasher::new();
            hasher.write_bytes(&file);
            assert_eq!(pbf.bytes, file.len() as u64, "{name}");
            assert_eq!(pbf.content, hasher.finish(), "{name}");
            same_elements(&pbf, &xml);
            // By its first bytes, the same.
            let by_magic = read_extract(&file[..], "extract.osm.pbf", &OsmLimits::default())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(by_magic, pbf, "{name}");
        }
        // No bounding box and no writing program: both absent, as in XML without them.
        let writer = Writer {
            bbox: None,
            writingprogram: None,
            ..Writer::new()
        };
        let pbf = read(&writer.sample(), &OsmLimits::default()).unwrap();
        assert_eq!(pbf.bounds, None);
        assert_eq!(pbf.generator, None);
        // The multipolygon with a hole, as the XML reader yields it.
        let relation = &xml.relations[0];
        assert_eq!(relation.members.len(), 2);
        assert_eq!(relation.members[0].role, "outer");
        assert_eq!(relation.members[1].role, "inner");
        assert_eq!(
            pbf.dropped,
            OsmDropped {
                without_id: 0,
                duplicate_ids: 0,
                ways_unusable: 2,
                relations_unusable: 1,
                node_members: 1,
            }
        );
        // XML is still XML by its first byte, and an empty file says so.
        let by_magic =
            read_extract(SAMPLE_XML.as_bytes(), "extract.osm", &OsmLimits::default()).unwrap();
        assert_eq!(by_magic, xml);
        let error = read_extract(&b""[..], "extract.osm", &OsmLimits::default()).unwrap_err();
        assert!(error.contains("extract.osm: the file is empty"), "{error}");
    }

    #[test]
    fn the_header_block_of_the_wiki_example_reads() {
        // The HeaderBlock of bremen.osm.pbf as the OpenStreetMap wiki prints it decompressed in
        // its walkthrough of the bytes: the bbox of Bremen, two required features, the writing
        // program and the source.
        const HEADER: [u8; 113] = [
            0x0a, 0x1a, 0x08, 0xd0, 0xda, 0xd6, 0x98, 0x3f, 0x10, 0xd0, 0xbc, 0x8d, 0xfe, 0x42,
            0x18, 0x80, 0xe1, 0xad, 0xb7, 0x8f, 0x03, 0x20, 0x80, 0x9c, 0xa2, 0xfb, 0x8a, 0x03,
            0x22, 0x0e, 0x4f, 0x73, 0x6d, 0x53, 0x63, 0x68, 0x65, 0x6d, 0x61, 0x2d, 0x56, 0x30,
            0x2e, 0x36, 0x22, 0x0a, 0x44, 0x65, 0x6e, 0x73, 0x65, 0x4e, 0x6f, 0x64, 0x65, 0x73,
            0x82, 0x01, 0x0f, 0x53, 0x4e, 0x41, 0x50, 0x53, 0x48, 0x4f, 0x54, 0x2d, 0x72, 0x32,
            0x34, 0x39, 0x38, 0x34, 0x8a, 0x01, 0x24, 0x68, 0x74, 0x74, 0x70, 0x3a, 0x2f, 0x2f,
            0x77, 0x77, 0x77, 0x2e, 0x6f, 0x70, 0x65, 0x6e, 0x73, 0x74, 0x72, 0x65, 0x65, 0x74,
            0x6d, 0x61, 0x70, 0x2e, 0x6f, 0x72, 0x67, 0x2f, 0x61, 0x70, 0x69, 0x2f, 0x30, 0x2e,
            0x36,
        ];
        let blob = bytes_field(1, &HEADER);
        let mut header = bytes_field(1, b"OSMHeader");
        header.extend(varint_field(3, blob.len() as u64));
        let mut file = (header.len() as u32).to_be_bytes().to_vec();
        file.extend(header);
        file.extend(blob);
        let data = read(&file, &OsmLimits::default()).unwrap();
        assert_eq!(data.bounds, Some([53.01104, 8.481593, 53.61092, 8.990601]));
        assert_eq!(data.generator.as_deref(), Some("SNAPSHOT-r24984"));
        assert!(data.nodes.is_empty());
        // The same block, zlib-compressed, with its raw_size: the example's compression.
        let blob = {
            let mut blob = varint_field(2, HEADER.len() as u64);
            blob.extend(bytes_field(3, &zlib_stored(&HEADER)));
            blob
        };
        let mut header = bytes_field(1, b"OSMHeader");
        header.extend(varint_field(3, blob.len() as u64));
        let mut file = (header.len() as u32).to_be_bytes().to_vec();
        file.extend(header);
        file.extend(blob);
        let data = read(&file, &OsmLimits::default()).unwrap();
        assert_eq!(data.generator.as_deref(), Some("SNAPSHOT-r24984"));
    }

    #[test]
    fn a_required_feature_the_reader_does_not_support_is_refused_by_name() {
        let limits = OsmLimits::default();
        let writer = Writer {
            required_features: vec!["OsmSchema-V0.6".into(), "HistoricalInformation".into()],
            ..Writer::new()
        };
        let error = read(&writer.sample(), &limits).unwrap_err();
        assert!(
            error.starts_with(
                "extract.osm.pbf: block 1 (OSMHeader): the file requires the feature \
                 `HistoricalInformation`: it holds the map's history"
            ),
            "{error}"
        );
        let writer = Writer {
            required_features: vec!["Sort.Type_then_ID".into()],
            ..Writer::new()
        };
        let error = read(&writer.sample(), &limits).unwrap_err();
        assert!(
            error.contains("requires the feature `Sort.Type_then_ID`")
                && error.contains("does not support")
                && error.contains("`OsmSchema-V0.6` and `DenseNodes`"),
            "{error}"
        );
        // A header block of no bbox at all is fine; one with three sides is not.
        let writer = Writer {
            bbox: None,
            ..Writer::new()
        };
        assert_eq!(read(&writer.sample(), &limits).unwrap().bounds, None);
        let mut three_sides = varint_field(1, 1);
        three_sides.extend(varint_field(2, 2));
        three_sides.extend(varint_field(3, 3));
        let mut header = bytes_field(1, &three_sides);
        header.extend(bytes_field(4, b"OsmSchema-V0.6"));
        let blob = bytes_field(1, &header);
        let mut block_header = bytes_field(1, b"OSMHeader");
        block_header.extend(varint_field(3, blob.len() as u64));
        let mut file = (block_header.len() as u32).to_be_bytes().to_vec();
        file.extend(block_header);
        file.extend(blob);
        let error = read(&file, &limits).unwrap_err();
        assert!(
            error.contains("block 1 (OSMHeader): the header's bbox states no `bottom`"),
            "{error}"
        );
    }

    #[test]
    fn a_bad_block_is_refused_by_name() {
        let limits = OsmLimits::default();
        let good = Writer::new().sample();
        // A file that is empty, or too short for its first length.
        let error = read(&good[..0], &limits).unwrap_err();
        assert!(
            error.contains("the file is empty; an .osm.pbf file starts with the length"),
            "{error}"
        );
        for cut in [1usize, 3] {
            let error = read(&good[..cut], &limits).unwrap_err();
            assert!(
                error.contains(&format!(
                    "the file ends inside the length of block 1: it says 4 bytes, {cut} came"
                )),
                "{error}"
            );
        }
        // A header length over 64 KiB and one of zero, both refused before anything is read.
        let mut bytes = good.clone();
        bytes[0..4].copy_from_slice(&70_000u32.to_be_bytes());
        let error = read(&bytes, &limits).unwrap_err();
        assert!(
            error.contains(
                "block 1: its block header says 70000 bytes, more than the 65536 the format \
                 allows"
            ),
            "{error}"
        );
        let mut bytes = good.clone();
        bytes[0..4].copy_from_slice(&0u32.to_be_bytes());
        let error = read(&bytes, &limits).unwrap_err();
        assert!(
            error.contains("block 1: its block header has no length (0 bytes)"),
            "{error}"
        );
        // Cut inside the header and inside the blob.
        let error = read(&good[..10], &limits).unwrap_err();
        assert!(
            error.contains("the file ends inside the header of block 1: it says")
                && error.contains("bytes, 6 came"),
            "{error}"
        );
        let error = read(&good[..good.len() - 1], &limits).unwrap_err();
        assert!(
            error.contains("the file ends inside the blob of block 2 (OSMData)"),
            "{error}"
        );
        // A block header: no type, no datasize, a negative datasize, a group, a varint too
        // long, a wire type that does not exist.
        let file = |header: &[u8], blob: &[u8]| -> Vec<u8> {
            let mut file = (header.len() as u32).to_be_bytes().to_vec();
            file.extend(header);
            file.extend(blob);
            file
        };
        let error = read(&file(&varint_field(3, 0), &[]), &limits).unwrap_err();
        assert!(
            error.contains("the header of block 1: it states no `type`"),
            "{error}"
        );
        let error = read(&file(&bytes_field(1, b"OSMHeader"), &[]), &limits).unwrap_err();
        assert!(
            error.contains("the header of block 1: it states no `datasize`"),
            "{error}"
        );
        let mut header = bytes_field(1, b"OSMHeader");
        header.extend(varint_field(3, (-5i64) as u64));
        let error = read(&file(&header, &[]), &limits).unwrap_err();
        assert!(error.contains("its `datasize` is negative (-5)"), "{error}");
        for (bytes, said) in [
            (vec![0x1b], "a field of wire type 3 (a group)"),
            (
                vec![0x0e],
                "a field of wire type 6, which the wire format does not have",
            ),
            (vec![0x00], "a field number of 0"),
        ] {
            let error = read(&file(&bytes, &[]), &limits).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
        }
        let mut long_varint = vec![0x08];
        long_varint.extend([0x80; 10]);
        let error = read(&file(&long_varint, &[]), &limits).unwrap_err();
        assert!(error.contains("a varint of more than 64 bits"), "{error}");
        let mut wide_varint = vec![0x08];
        wide_varint.extend([0x80; 9]);
        wide_varint.push(0x02);
        let error = read(&file(&wide_varint, &[]), &limits).unwrap_err();
        assert!(error.contains("a varint of more than 64 bits"), "{error}");
        // A blob over 32 MiB by the size its header gives, refused before a byte of it is read;
        // then nothing follows, so the file ends inside it at a smaller size.
        let mut header = bytes_field(1, b"OSMData");
        header.extend(varint_field(3, (MAX_BLOB_BYTES + 1) as u64));
        let error = read(&file(&header, &[]), &limits).unwrap_err();
        assert!(
            error.contains(&format!(
                "block 1 (OSMData): its blob is {} bytes, more than the {MAX_BLOB_BYTES} the \
                 format allows",
                MAX_BLOB_BYTES + 1
            )),
            "{error}"
        );
        let mut header = bytes_field(1, b"OSMData");
        header.extend(varint_field(3, 1_000));
        let error = read(&file(&header, &[0]), &limits).unwrap_err();
        assert!(
            error.contains(
                "the file ends inside the blob of block 1 (OSMData): it says 1000 bytes, 1 came"
            ),
            "{error}"
        );
        // Blobs: no data, two, a compression this reader does not decode, zlib without its
        // raw_size, a raw_size that lies, an inflated size that disagrees with its raw_size, a
        // raw_size over the limit, a corrupt checksum and corrupt data.
        let blob = |header: &[u8], data: &[u8]| -> Vec<u8> {
            let mut header = bytes_field(1, header);
            header.extend(varint_field(3, data.len() as u64));
            file(&header, data)
        };
        let error = read(&blob(b"OSMHeader", &[]), &limits).unwrap_err();
        assert!(
            error
                .contains("block 1 (OSMHeader): its blob holds no data: neither raw nor zlib_data"),
            "{error}"
        );
        let mut two = bytes_field(1, b"x");
        two.extend(bytes_field(3, b"y"));
        let error = read(&blob(b"OSMHeader", &two), &limits).unwrap_err();
        assert!(error.contains("holds more than one data"), "{error}");
        let writer = Writer {
            compression: Compression::Lzma,
            ..Writer::new()
        };
        let error = read(&writer.sample(), &limits).unwrap_err();
        assert!(
            error.contains("block 1 (OSMHeader): its blob is compressed with lzma_data (LZMA)")
                && error.contains("osmium cat --pbf-compression=none"),
            "{error}"
        );
        let error = read(
            &blob(b"OSMHeader", &bytes_field(3, &zlib_stored(b""))),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("zlib-compressed and states no raw_size, the size of its data"),
            "{error}"
        );
        let mut lies = varint_field(2, 5);
        lies.extend(bytes_field(1, b"x"));
        let error = read(&blob(b"OSMHeader", &lies), &limits).unwrap_err();
        assert!(
            error.contains("states raw_size 5, but holds 1 bytes"),
            "{error}"
        );
        let mut long = varint_field(2, 5);
        long.extend(bytes_field(3, &zlib_stored(b"hello!!")));
        let error = read(&blob(b"OSMHeader", &long), &limits).unwrap_err();
        assert!(
            error.contains("zlib-compressed, holds more than the 5 bytes its shape says"),
            "{error}"
        );
        let mut short = varint_field(2, 7);
        short.extend(bytes_field(3, &zlib_stored(b"hello")));
        let error = read(&blob(b"OSMHeader", &short), &limits).unwrap_err();
        assert!(
            error.contains("inflates to 5 bytes, not the 7 its raw_size says"),
            "{error}"
        );
        let mut huge = varint_field(2, (MAX_BLOB_BYTES + 1) as u64);
        huge.extend(bytes_field(3, &zlib_stored(b"")));
        let error = read(&blob(b"OSMHeader", &huge), &limits).unwrap_err();
        assert!(
            error.contains(&format!(
                "says its data is {} bytes, more than the {MAX_BLOB_BYTES} the format allows",
                MAX_BLOB_BYTES + 1
            )),
            "{error}"
        );
        let mut flipped = Writer::new().sample();
        let last = flipped.len() - 1;
        flipped[last] ^= 0xff;
        let error = read(&flipped, &limits).unwrap_err();
        assert!(
            error.contains(
                "block 2 (OSMData): its blob, zlib-compressed, is corrupt: its \
                            Adler-32 checksum is"
            ) && error.contains(", not "),
            "{error}"
        );
        // The zlib header of the second block: the stream is refused before it is read.
        let sample = Writer::new().sample();
        let second = find(
            &sample[find(&sample, &[0x78, 0x01]).unwrap() + 1..],
            &[0x78, 0x01],
        )
        .unwrap()
            + find(&sample, &[0x78, 0x01]).unwrap()
            + 1;
        let mut flipped = sample.clone();
        flipped[second] ^= 0x01;
        let error = read(&flipped, &limits).unwrap_err();
        assert!(
            error.contains(
                "block 2 (OSMData): its blob, zlib-compressed, is not a zlib stream: its \
                 compression method is 9, not 8"
            ),
            "{error}"
        );
        // No header before the data, a second header, and a block of another type, skipped.
        let writer = Writer {
            no_header: true,
            ..Writer::new()
        };
        let error = read(&writer.sample(), &limits).unwrap_err();
        assert!(
            error.contains(
                "block 1 (OSMData): an OSMData block before any OSMHeader; a file starts with \
                 its header"
            ),
            "{error}"
        );
        let blocks = Writer::new().blocks(&sample_nodes(), &sample_ways(), &sample_relations());
        let twice: Vec<u8> = blocks[0]
            .iter()
            .chain(&blocks[0])
            .chain(&blocks[1])
            .copied()
            .collect();
        let error = read(&twice, &limits).unwrap_err();
        assert!(
            error.contains(
                "block 2 (OSMHeader): a second OSMHeader; a file has one, before its data"
            ),
            "{error}"
        );
        let mut other = bytes_field(1, b"SomethingElse");
        other.extend(varint_field(3, 4));
        let mut other_block = (other.len() as u32).to_be_bytes().to_vec();
        other_block.extend(other);
        other_block.extend(*b"junk");
        let with_other: Vec<u8> = blocks[0]
            .iter()
            .chain(&other_block)
            .chain(&blocks[1])
            .copied()
            .collect();
        let data = read(&with_other, &limits).unwrap();
        assert_eq!(data.nodes.len(), 9);
        assert!(error_free(&with_other, &limits));
        // Only unknown blocks: the file holds no header.
        let error = read(&other_block, &limits).unwrap_err();
        assert!(
            error.contains("the file holds no OSMHeader block"),
            "{error}"
        );
        // Inside the data: a granularity that is not positive (the sample's block, raw, with
        // its granularity byte set to zero).
        let raw = Writer {
            compression: Compression::Raw,
            ..Writer::new()
        }
        .sample();
        let at = find(&raw, &[0x88, 0x01, 0x64, 0x98, 0x01, 0x00]).unwrap();
        let mut bytes = raw.clone();
        bytes[at + 2] = 0;
        let error = read(&bytes, &limits).unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): the block states granularity 0"),
            "{error}"
        );
        // A node out of range, at its block.
        let nodes = vec![Node {
            id: 1,
            lat: 91.0,
            lon: 3.0,
            tags: Vec::new(),
        }];
        let error = read(&Writer::new().write(&nodes, &[], &[]), &limits).unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): <node id=\"1\"> has latitude 91, outside -90 to 90"),
            "{error}"
        );
        let nodes = vec![Node {
            id: 1,
            lat: 51.0,
            lon: 181.0,
            tags: Vec::new(),
        }];
        let error = read(&Writer::new().write(&nodes, &[], &[]), &limits).unwrap_err();
        assert!(
            error.contains("longitude 181, outside -180 to 180"),
            "{error}"
        );
    }

    fn error_free(bytes: &[u8], limits: &OsmLimits) -> bool {
        read(bytes, limits).is_ok()
    }

    /// Where `needle` is in `bytes`.
    fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
        bytes.windows(needle.len()).position(|w| w == needle)
    }

    #[test]
    fn a_bad_element_is_refused_by_name() {
        let limits = OsmLimits::default();
        // A dense group whose columns disagree.
        let mut group = packed_field(1, &[2, 2]);
        group.extend(packed_field(8, &[100]));
        let error = read(&raw_file(&[bytes_field(2, &group)], &table(&[])), &limits).unwrap_err();
        assert!(
            error.contains(
                "a dense node group holds 2 ids, 1 latitudes and 0 longitudes, which disagree"
            ),
            "{error}"
        );
        // Keys and values: one ended inside a tag, one out of the table, one negative, a way
        // with more keys than values.
        let mut group = packed_field(1, &[2]);
        group.extend(packed_field(8, &[100]));
        group.extend(packed_field(9, &[100]));
        group.extend(packed_field(10, &[1]));
        let error = read(
            &raw_file(&[bytes_field(2, &group)], &table(&["k"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("end inside a tag (a key without its value)"),
            "{error}"
        );
        let mut group = packed_field(1, &[2]);
        group.extend(packed_field(8, &[100]));
        group.extend(packed_field(9, &[100]));
        group.extend(packed_field(10, &[7, 1, 0]));
        let error = read(
            &raw_file(&[bytes_field(2, &group)], &table(&["k", "v"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains(
                "block 2 (OSMData): a tag key is 7, but the block's string table holds 3 strings"
            ),
            "{error}"
        );
        let mut group = packed_field(1, &[2]);
        group.extend(packed_field(8, &[100]));
        group.extend(packed_field(9, &[100]));
        group.extend(packed_field(10, &[u64::MAX, 1, 0]));
        let error = read(
            &raw_file(&[bytes_field(2, &group)], &table(&["k", "v"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("a tag index of a dense node group is negative (-1)"),
            "{error}"
        );
        let mut group = packed_field(1, &[2]);
        group.extend(packed_field(8, &[100]));
        group.extend(packed_field(9, &[100]));
        group.extend(packed_field(10, &[0xffff_ffff, 1, 0]));
        let error = read(
            &raw_file(&[bytes_field(2, &group)], &table(&["k", "v"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("a key or value index (4294967295) does not fit in 32 bits"),
            "{error}"
        );
        let mut way = varint_field(1, 9);
        way.extend(packed_field(2, &[1, 1]));
        way.extend(packed_field(3, &[2]));
        let error = read(
            &raw_file(&[bytes_field(3, &way)], &table(&["k", "v"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): way id=\"9\" holds 2 tag keys and 1 tag values"),
            "{error}"
        );
        let mut way = varint_field(1, 9);
        way.extend(packed_field(2, &[1]));
        way.extend(packed_field(3, &[5]));
        let error = read(
            &raw_file(&[bytes_field(3, &way)], &table(&["k", "v"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("a tag value is 5, but the block's string table holds 3 strings"),
            "{error}"
        );
        // A node without its latitude, one without its id (dropped and counted), a delta that
        // does not fit, a way's reference that does not fit.
        let mut node = varint_field(1, 2);
        node.extend(varint_field(9, 100));
        let error = read(&raw_file(&[bytes_field(1, &node)], &table(&[])), &limits).unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): <node id=\"1\"> states no latitude"),
            "{error}"
        );
        let mut node = varint_field(8, 100);
        node.extend(varint_field(9, 100));
        let data = read(&raw_file(&[bytes_field(1, &node)], &table(&[])), &limits).unwrap();
        assert_eq!(data.nodes.len(), 0);
        assert_eq!(data.dropped.without_id, 1);
        let mut group = packed_field(1, &[zigzag(i64::MAX), 2]);
        group.extend(packed_field(8, &[100, 100]));
        group.extend(packed_field(9, &[100, 100]));
        let error = read(&raw_file(&[bytes_field(2, &group)], &table(&[])), &limits).unwrap_err();
        assert!(
            error.contains("a delta-coded node id does not fit in 64 bits"),
            "{error}"
        );
        let mut way = varint_field(1, 9);
        way.extend(packed_field(8, &[zigzag(i64::MIN), 1]));
        let error = read(&raw_file(&[bytes_field(3, &way)], &table(&[])), &limits).unwrap_err();
        assert!(
            error.contains("a delta-coded node reference does not fit in 64 bits"),
            "{error}"
        );
        // A relation whose arrays disagree, and one with a type the format does not define.
        let mut relation = varint_field(1, 5);
        relation.extend(packed_field(8, &[1, 1]));
        relation.extend(packed_field(9, &[1, 1]));
        relation.extend(packed_field(10, &[1]));
        let error = read(
            &raw_file(&[bytes_field(4, &relation)], &table(&["", "r"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains(
                "relation id=\"5\" holds 2 roles, 2 member ids and 1 types, which disagree"
            ),
            "{error}"
        );
        let mut relation = varint_field(1, 5);
        relation.extend(packed_field(8, &[1]));
        relation.extend(packed_field(9, &[1]));
        relation.extend(packed_field(10, &[7]));
        let error = read(
            &raw_file(&[bytes_field(4, &relation)], &table(&["", "r"])),
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("member of type 7, which the format does not define"),
            "{error}"
        );
        // A string that is not UTF-8, and one that is too long.
        let mut bad_table = bytes_field(1, b"");
        bad_table.extend(bytes_field(1, &[0xff, 0xfe]));
        let error = read(&raw_file(&[], &bad_table), &limits).unwrap_err();
        assert!(error.contains("string number 1 is not UTF-8"), "{error}");
        let limits = OsmLimits {
            value_bytes: 4,
            ..OsmLimits::default()
        };
        let mut long_table = bytes_field(1, b"");
        long_table.extend(bytes_field(1, b"short"));
        let error = read(&raw_file(&[], &long_table), &limits).unwrap_err();
        assert!(
            error.contains("string number 1 is 5 bytes, more than the 4 of one value"),
            "{error}"
        );
        // A string table that is not a message.
        let mut data = varint_field(1, 5);
        data.extend(varint_field(17, 100));
        let mut file = Writer::new().blocks(&[], &[], &[]).remove(0);
        file.extend(raw_block(b"OSMData", &data));
        let error = read(&file, &OsmLimits::default()).unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): field 1 has wire type 0, not the 2 of a string"),
            "{error}"
        );
    }

    #[test]
    fn every_cap_stops_the_file_with_the_place() {
        let sample = Writer::new().sample();
        let single = Writer {
            single_nodes: true,
            ..Writer::new()
        }
        .sample();
        let cap = |limits: &OsmLimits, said: &str| {
            for file in [&sample, &single] {
                let error = read(file, limits).unwrap_err();
                assert!(
                    error.contains("extract.osm.pbf: block 2 (OSMData): "),
                    "{error}"
                );
                assert!(error.contains(said), "{error}");
            }
        };
        let error = read(
            &sample,
            &OsmLimits {
                nodes: 3,
                ..OsmLimits::default()
            },
        )
        .unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): a dense node group holds more than 3 nodes"),
            "{error}"
        );
        let error = read(
            &single,
            &OsmLimits {
                nodes: 3,
                ..OsmLimits::default()
            },
        )
        .unwrap_err();
        assert!(
            error.contains("block 2 (OSMData): the file holds more than 3 nodes"),
            "{error}"
        );
        cap(
            &OsmLimits {
                ways: 1,
                ..OsmLimits::default()
            },
            "the file holds more than 1 ways",
        );
        cap(
            &OsmLimits {
                relations: 1,
                ..OsmLimits::default()
            },
            "the file holds more than 1 relations",
        );
        cap(
            &OsmLimits {
                way_nodes: 2,
                ..OsmLimits::default()
            },
            "way id=\"100\" holds more than 2 node references",
        );
        cap(
            &OsmLimits {
                tags: 1,
                ..OsmLimits::default()
            },
            "a way holds more than 1 tags",
        );
        cap(
            &OsmLimits {
                members: 0,
                ..OsmLimits::default()
            },
            "a relation holds more than 0 members",
        );
        cap(
            &OsmLimits {
                value_bytes: 8,
                ..OsmLimits::default()
            },
            "bytes, more than the 8 of one value",
        );
        // The limit on nodes stops a dense group while it is read, and a single group cannot
        // hold more nodes than the file.
        let mut group = packed_field(1, &[2, 2, 2, 2, 2]);
        group.extend(packed_field(8, &[100, 100, 100, 100, 100]));
        group.extend(packed_field(9, &[100, 100, 100, 100, 100]));
        let error = read(
            &raw_file(&[bytes_field(2, &group)], &table(&[])),
            &OsmLimits {
                nodes: 3,
                ..OsmLimits::default()
            },
        )
        .unwrap_err();
        assert!(
            error.contains("a dense node group holds more than 3 nodes"),
            "{error}"
        );
        // A node with more tags than allowed, in a dense group.
        let mut group = packed_field(1, &[2]);
        group.extend(packed_field(8, &[100]));
        group.extend(packed_field(9, &[100]));
        group.extend(packed_field(10, &[1, 2, 1, 2, 0]));
        let error = read(
            &raw_file(&[bytes_field(2, &group)], &table(&["k", "v"])),
            &OsmLimits {
                tags: 1,
                ..OsmLimits::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("a node holds more than 1 tags"), "{error}");
    }

    #[test]
    fn mutated_bytes_never_panic_and_every_error_names_the_file() {
        // The sample, and a file of three thousand nodes in blocks of a thousand with the
        // sample's ways and relations, raw so that a mutation reaches the data itself.
        let small = Writer::new().sample();
        let many: Vec<Node> = (0..3_000)
            .map(|i| Node {
                id: i + 1,
                lat: 51.0 + (i as f64) * 1e-5,
                lon: 3.0 + (i as f64) * 1e-5,
                tags: Vec::new(),
            })
            .collect();
        let big = Writer {
            nodes_per_block: 1_000,
            compression: Compression::Raw,
            ..Writer::new()
        }
        .write(&many, &sample_ways(), &sample_relations());
        let big_compressed = Writer {
            nodes_per_block: 1_000,
            ..Writer::new()
        }
        .write(&many, &sample_ways(), &sample_relations());
        let limits = OsmLimits::default();
        assert_eq!(read(&big, &limits).unwrap().nodes.len(), 3_000);
        assert_eq!(read(&big_compressed, &limits).unwrap().nodes.len(), 3_000);
        let mut rng = Rng::new(0x50bf_2026);
        let (mut fine, mut refused, mut reads) = (0usize, 0usize, 0usize);
        for round in 0..24_000 {
            let (base, bytes): (&[u8], Vec<u8>) = match round % 12 {
                0 => (&big, big.clone()),
                1 => (&big_compressed, big_compressed.clone()),
                _ => (&small, small.clone()),
            };
            let mut bytes = bytes;
            match rng.below(3) {
                0 => {
                    let at = rng.below(bytes.len() as u64) as usize;
                    bytes[at] ^= 1 << rng.below(8);
                }
                1 => bytes.truncate(rng.below(bytes.len() as u64 + 1) as usize),
                _ => {
                    let at = rng.below(bytes.len() as u64) as usize;
                    let len = rng.below(8) as usize + 1;
                    for i in 0..len {
                        if let Some(slot) = bytes.get_mut(at + i) {
                            *slot = rng.next_u32() as u8;
                        }
                    }
                }
            }
            reads += 1;
            match read(&bytes, &limits) {
                Ok(_) => fine += 1,
                Err(e) => {
                    refused += 1;
                    assert!(e.starts_with("extract.osm.pbf: "), "{e}");
                    assert!(!base.is_empty());
                }
            }
        }
        assert_eq!(reads, 24_000);
        // Most mutations break a length, a checksum or a column: few files still read.
        assert!(fine > 100 && refused > 1_000, "{fine} {refused}");
    }
}

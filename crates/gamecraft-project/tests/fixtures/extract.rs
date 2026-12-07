//! The hand-written extract of the OpenStreetMap readers' tests (`gamecraft_project::geodata::osm`
//! and its PBF reader `pbf`): the same small extract as `.osm` (XML) and as `.osm.pbf`, written
//! by a writer of our own. Shared through `#[path]` by the reader's unit tests, the host's
//! integration tests (`gamecraft-automation`) and the CLI's (`gamecraft-cli`), like `rig.rs`.
//!
//! The PBF writer is test code and writes what the tests need, not what a real writer optimises
//! for: dense or single nodes, several data blocks, raw or zlib blobs (a zlib stream of stored
//! blocks: valid, and the reader's inflate takes it), a feature a reader may not support. Every
//! byte of the fixture is ours, so no extract under ODbL is committed.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::HashMap;

/// A small hand-written extract: a road, a building with its levels, a multipolygon with a hole,
/// a lake, a way with a missing node.
pub const SAMPLE_XML: &str = "<?xml version='1.0' encoding='UTF-8'?>
<!DOCTYPE osm [ <!ENTITY e \"x\"> ]>
<osm version=\"0.6\" generator=\"hand\" timestamp=\"2026-12-05T00:00:00Z\">
  <!-- a comment with > and < inside -->
  <bounds minlat=\"51.0\" minlon=\"3.0\" maxlat=\"51.01\" maxlon=\"3.01\"/>
  <node id=\"1\" lat=\"51.000\" lon=\"3.000\"/>
  <node id=\"2\" lat=\"51.000\" lon=\"3.005\" version='1' user=\"a > b\"/>
  <node id=\"3\" lat=\"51.005\" lon=\"3.005\"/>
  <node id=\"4\" lat=\"51.005\" lon=\"3.000\"/>
  <node id=\"10\" lat=\"51.001\" lon=\"3.001\"/>
  <node id=\"11\" lat=\"51.001\" lon=\"3.002\"/>
  <node id=\"12\" lat=\"51.002\" lon=\"3.002\"/>
  <node id=\"13\" lat=\"51.002\" lon=\"3.001\"/>
  <node id=\"20\" lat=\"51.003\" lon=\"3.003\"><tag k=\"amenity\" v=\"bench\"/></node>
  <?processing instruction?>
  <way id=\"100\">
    <nd ref=\"1\"/><nd ref=\"2\"/><nd ref=\"3\"/>
    <tag k=\"highway\" v=\"primary\"/>
    <tag k=\"name\" v=\"Hoofdstraat &amp; co\"/>
  </way>
  <way id=\"101\">
    <nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/>
    <tag k=\"building\" v=\"yes\"/><tag k=\"building:levels\" v=\"3\"/>
  </way>
  <way id=\"102\"><nd ref=\"1\"/><nd ref=\"99\"/><nd ref=\"3\"/><tag k=\"highway\" v=\"track\"/></way>
  <way id=\"103\"><nd ref=\"1\"/><nd ref=\"2\"/><tag k=\"highway\" v=\"path\"/><tag k=\"name\" v=\"A &quot;quoted&quot; &#x27;name&#x27;\"/></way>
  <way id=\"110\"><nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/><tag k=\"building\" v=\"yes\"/></way>
  <way id=\"111\"><nd ref=\"12\"/><nd ref=\"13\"/><nd ref=\"10\"/><nd ref=\"11\"/><nd ref=\"12\"/></way>
  <way id=\"104\"><nd ref=\"20\"/></way>
  <relation id=\"200\">
    <member type=\"way\" ref=\"110\" role=\"outer\"/>
    <member type=\"node\" ref=\"20\" role=\"label\"/>
    <member type=\"way\" ref=\"111\" role=\"inner\"/>
    <tag k=\"type\" v=\"multipolygon\"/><tag k=\"building\" v=\"yes\"/><tag k=\"height\" v=\"12.5 m\"/>
  </relation>
  <relation id=\"201\"><member type=\"way\" ref=\"999\" role=\"outer\"/><member type=\"relation\" ref=\"200\" role=\"subarea\"/><tag k=\"type\" v=\"multipolygon\"/><tag k=\"natural\" v=\"water\"/></relation>
</osm>
";

/// A node of an extract to write.
pub struct Node {
    pub id: i64,
    pub lat: f64,
    pub lon: f64,
    pub tags: Vec<(String, String)>,
}

/// A way of an extract to write.
pub struct Way {
    pub id: i64,
    pub refs: Vec<i64>,
    pub tags: Vec<(String, String)>,
}

/// A relation of an extract to write.
pub struct Relation {
    pub id: i64,
    /// `(type, id, role)`.
    pub members: Vec<(MemberType, i64, String)>,
    pub tags: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberType {
    Node = 0,
    Way = 1,
    Relation = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    Raw,
    /// A zlib stream of stored blocks.
    Zlib,
    /// `lzma_data` with bytes that are not LZMA: a blob a reader must refuse by name.
    Lzma,
}

/// The writer of a small `.osm.pbf` file; [`Writer::new`] is a plain current extract.
#[derive(Clone, Debug)]
pub struct Writer {
    pub required_features: Vec<String>,
    pub writingprogram: Option<String>,
    /// `left, right, top, bottom` in nanodegrees.
    pub bbox: Option<[i64; 4]>,
    pub compression: Compression,
    /// Nanodegrees per stored unit of a coordinate.
    pub granularity: i64,
    pub lat_offset: i64,
    pub lon_offset: i64,
    /// Nodes as single `Node` messages instead of a dense group.
    pub single_nodes: bool,
    /// Nodes per data block (0: all of them in one); the ways and the relations go into the
    /// last block.
    pub nodes_per_block: usize,
    /// No `OSMHeader` block: a file that starts with data.
    pub no_header: bool,
}

impl Default for Writer {
    fn default() -> Writer {
        Writer::new()
    }
}

impl Writer {
    /// A current extract: `OsmSchema-V0.6` with `DenseNodes`, zlib blobs, the default
    /// granularity, dense nodes, one data block.
    pub fn new() -> Writer {
        Writer {
            required_features: vec!["OsmSchema-V0.6".into(), "DenseNodes".into()],
            writingprogram: Some("hand".into()),
            bbox: Some([3_000_000_000, 3_010_000_000, 51_010_000_000, 51_000_000_000]),
            compression: Compression::Zlib,
            granularity: 100,
            lat_offset: 0,
            lon_offset: 0,
            single_nodes: false,
            nodes_per_block: 0,
            no_header: false,
        }
    }

    /// The sample extract as this writer writes it.
    pub fn sample(&self) -> Vec<u8> {
        self.write(&sample_nodes(), &sample_ways(), &sample_relations())
    }

    /// The file: the header block, then the data blocks ([`Writer::blocks`], in a row).
    pub fn write(&self, nodes: &[Node], ways: &[Way], relations: &[Relation]) -> Vec<u8> {
        self.blocks(nodes, ways, relations)
            .iter()
            .flatten()
            .copied()
            .collect()
    }

    /// The file's blocks, each from its four-byte length to the end of its blob, so a test
    /// can put them in another order or put one of its own between them.
    pub fn blocks(&self, nodes: &[Node], ways: &[Way], relations: &[Relation]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if !self.no_header {
            out.push(self.block("OSMHeader", &self.header_block()));
        }
        let per_block = if self.nodes_per_block == 0 {
            nodes.len().max(1)
        } else {
            self.nodes_per_block
        };
        let blocks = nodes.len().div_ceil(per_block);
        for b in 0..blocks.max(1) {
            let last = b + 1 == blocks.max(1);
            let end = ((b + 1) * per_block).min(nodes.len());
            let nodes = nodes.get(b * per_block..end).unwrap_or(&[]);
            let data = self.data_block(
                nodes,
                if last { ways } else { &[] },
                if last { relations } else { &[] },
            );
            out.push(self.block("OSMData", &data));
        }
        out
    }

    /// A file block: the length of its header, the header, the blob.
    fn block(&self, kind: &str, data: &[u8]) -> Vec<u8> {
        // An uncompressed blob states no `raw_size`, as writers of the format leave it.
        let mut blob = if self.compression == Compression::Raw {
            Vec::new()
        } else {
            varint_field(2, data.len() as u64)
        };
        match self.compression {
            Compression::Raw => blob.extend(bytes_field(1, data)),
            Compression::Zlib => blob.extend(bytes_field(3, &zlib_stored(data))),
            Compression::Lzma => blob.extend(bytes_field(4, &[0x5d, 0x00, 0x00])),
        }
        let mut header = bytes_field(1, kind.as_bytes());
        header.extend(varint_field(3, blob.len() as u64));
        let mut out = (header.len() as u32).to_be_bytes().to_vec();
        out.extend(header);
        out.extend(blob);
        out
    }

    /// The `HeaderBlock`: the bbox, the required features, the writing program.
    fn header_block(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some([left, right, top, bottom]) = self.bbox {
            let mut bbox = varint_field(1, zigzag(left));
            bbox.extend(varint_field(2, zigzag(right)));
            bbox.extend(varint_field(3, zigzag(top)));
            bbox.extend(varint_field(4, zigzag(bottom)));
            out.extend(bytes_field(1, &bbox));
        }
        for feature in &self.required_features {
            out.extend(bytes_field(4, feature.as_bytes()));
        }
        if let Some(program) = &self.writingprogram {
            out.extend(bytes_field(16, program.as_bytes()));
        }
        out
    }

    /// The `PrimitiveBlock` of `nodes` (one group), `ways` and `relations` (one group each,
    /// when there are any).
    fn data_block(&self, nodes: &[Node], ways: &[Way], relations: &[Relation]) -> Vec<u8> {
        let mut strings = Strings::default();
        let mut groups = Vec::new();
        if !nodes.is_empty() {
            groups.push(if self.single_nodes {
                let mut group = Vec::new();
                for node in nodes {
                    group.extend(bytes_field(1, &self.single_node(node, &mut strings)));
                }
                group
            } else {
                bytes_field(2, &self.dense_nodes(nodes, &mut strings))
            });
        }
        if !ways.is_empty() {
            let mut group = Vec::new();
            for way in ways {
                group.extend(bytes_field(3, &self.way(way, &mut strings)));
            }
            groups.push(group);
        }
        if !relations.is_empty() {
            let mut group = Vec::new();
            for relation in relations {
                group.extend(bytes_field(4, &self.relation(relation, &mut strings)));
            }
            groups.push(group);
        }
        let mut out = bytes_field(1, &strings.bytes());
        for group in &groups {
            out.extend(bytes_field(2, group));
        }
        out.extend(varint_field(17, self.granularity as u64));
        out.extend(varint_field(19, self.lat_offset as u64));
        out.extend(varint_field(20, self.lon_offset as u64));
        out
    }

    /// A `Node` message.
    fn single_node(&self, node: &Node, strings: &mut Strings) -> Vec<u8> {
        let mut out = varint_field(1, zigzag(node.id));
        let (keys, vals): (Vec<u64>, Vec<u64>) = node
            .tags
            .iter()
            .map(|(k, v)| (u64::from(strings.sid(k)), u64::from(strings.sid(v))))
            .unzip();
        out.extend(packed_field(2, &keys));
        out.extend(packed_field(3, &vals));
        out.extend(varint_field(
            8,
            zigzag(self.stored(node.lat, self.lat_offset)),
        ));
        out.extend(varint_field(
            9,
            zigzag(self.stored(node.lon, self.lon_offset)),
        ));
        out
    }

    /// A `DenseNodes` message: ids, latitudes and longitudes as zigzag deltas, the tags of
    /// every node as key and value indices ended by a 0.
    fn dense_nodes(&self, nodes: &[Node], strings: &mut Strings) -> Vec<u8> {
        let mut ids = Vec::new();
        let mut lats = Vec::new();
        let mut lons = Vec::new();
        let mut keys_vals = Vec::new();
        let (mut id, mut lat, mut lon) = (0i64, 0i64, 0i64);
        for node in nodes {
            let node_lat = self.stored(node.lat, self.lat_offset);
            let node_lon = self.stored(node.lon, self.lon_offset);
            ids.push(zigzag(node.id - id));
            lats.push(zigzag(node_lat - lat));
            lons.push(zigzag(node_lon - lon));
            (id, lat, lon) = (node.id, node_lat, node_lon);
            for (k, v) in &node.tags {
                keys_vals.push(u64::from(strings.sid(k)));
                keys_vals.push(u64::from(strings.sid(v)));
            }
            keys_vals.push(0);
        }
        let mut out = packed_field(1, &ids);
        out.extend(packed_field(8, &lats));
        out.extend(packed_field(9, &lons));
        if !keys_vals.is_empty() {
            out.extend(packed_field(10, &keys_vals));
        }
        out
    }

    /// A `Way` message: the references as zigzag deltas.
    fn way(&self, way: &Way, strings: &mut Strings) -> Vec<u8> {
        let mut out = varint_field(1, way.id as u64);
        let (keys, vals): (Vec<u64>, Vec<u64>) = way
            .tags
            .iter()
            .map(|(k, v)| (u64::from(strings.sid(k)), u64::from(strings.sid(v))))
            .unzip();
        out.extend(packed_field(2, &keys));
        out.extend(packed_field(3, &vals));
        let mut previous = 0i64;
        let refs: Vec<u64> = way
            .refs
            .iter()
            .map(|r| {
                let delta = zigzag(*r - previous);
                previous = *r;
                delta
            })
            .collect();
        if !refs.is_empty() {
            out.extend(packed_field(8, &refs));
        }
        out
    }

    /// A `Relation` message: roles as string indices, member ids as zigzag deltas, types.
    fn relation(&self, relation: &Relation, strings: &mut Strings) -> Vec<u8> {
        let mut out = varint_field(1, relation.id as u64);
        let (keys, vals): (Vec<u64>, Vec<u64>) = relation
            .tags
            .iter()
            .map(|(k, v)| (u64::from(strings.sid(k)), u64::from(strings.sid(v))))
            .unzip();
        out.extend(packed_field(2, &keys));
        out.extend(packed_field(3, &vals));
        let roles: Vec<u64> = relation
            .members
            .iter()
            .map(|(_, _, role)| u64::from(strings.sid(role)))
            .collect();
        let mut memids = Vec::new();
        let mut previous = 0i64;
        for (_, id, _) in &relation.members {
            memids.push(zigzag(*id - previous));
            previous = *id;
        }
        let types: Vec<u64> = relation
            .members
            .iter()
            .map(|(kind, _, _)| *kind as u64)
            .collect();
        out.extend(packed_field(8, &roles));
        out.extend(packed_field(9, &memids));
        out.extend(packed_field(10, &types));
        out
    }

    /// A coordinate as the block stores it: a whole number of units from the offset.
    fn stored(&self, degrees: f64, offset: i64) -> i64 {
        let nanos = (degrees * 1e9).round() as i64;
        (nanos - offset) / self.granularity
    }
}

/// The sample's nodes.
pub fn sample_nodes() -> Vec<Node> {
    [
        (1, 51.000, 3.000),
        (2, 51.000, 3.005),
        (3, 51.005, 3.005),
        (4, 51.005, 3.000),
        (10, 51.001, 3.001),
        (11, 51.001, 3.002),
        (12, 51.002, 3.002),
        (13, 51.002, 3.001),
        (20, 51.003, 3.003),
    ]
    .into_iter()
    .map(|(id, lat, lon)| Node {
        id,
        lat,
        lon,
        tags: if id == 20 {
            vec![("amenity".into(), "bench".into())]
        } else {
            Vec::new()
        },
    })
    .collect()
}

fn tags(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// The sample's ways.
pub fn sample_ways() -> Vec<Way> {
    vec![
        Way {
            id: 100,
            refs: vec![1, 2, 3],
            tags: tags(&[("highway", "primary"), ("name", "Hoofdstraat & co")]),
        },
        Way {
            id: 101,
            refs: vec![10, 11, 12, 13, 10],
            tags: tags(&[("building", "yes"), ("building:levels", "3")]),
        },
        Way {
            id: 102,
            refs: vec![1, 99, 3],
            tags: tags(&[("highway", "track")]),
        },
        Way {
            id: 103,
            refs: vec![1, 2],
            tags: tags(&[("highway", "path"), ("name", "A \"quoted\" 'name'")]),
        },
        Way {
            id: 110,
            refs: vec![10, 11, 12, 13, 10],
            tags: tags(&[("building", "yes")]),
        },
        Way {
            id: 111,
            refs: vec![12, 13, 10, 11, 12],
            tags: Vec::new(),
        },
        Way {
            id: 104,
            refs: vec![20],
            tags: Vec::new(),
        },
    ]
}

/// The sample's relations: a multipolygon with a hole and a node member, and one that refers
/// to a way and a relation the file does not hold.
pub fn sample_relations() -> Vec<Relation> {
    vec![
        Relation {
            id: 200,
            members: vec![
                (MemberType::Way, 110, "outer".into()),
                (MemberType::Node, 20, "label".into()),
                (MemberType::Way, 111, "inner".into()),
            ],
            tags: tags(&[
                ("type", "multipolygon"),
                ("building", "yes"),
                ("height", "12.5 m"),
            ]),
        },
        Relation {
            id: 201,
            members: vec![
                (MemberType::Way, 999, "outer".into()),
                (MemberType::Relation, 200, "subarea".into()),
            ],
            tags: tags(&[("type", "multipolygon"), ("natural", "water")]),
        },
    ]
}

/// The nodes of the host's and the CLI's extract (a road, a building, a lake, a way with a
/// missing node, a road far outside and an area of grass, around 3 degrees east, 45 north).
pub fn hill_nodes() -> Vec<Node> {
    [
        (1, 45.0, 3.0),
        (2, 45.0, 3.000254),
        (3, 45.0, 3.000508),
        (10, 44.999865, 3.00019),
        (11, 44.999865, 3.000318),
        (12, 44.999955, 3.000318),
        (13, 44.999955, 3.00019),
        (20, 45.000135, 3.000382),
        (21, 45.000135, 3.000508),
        (22, 45.000045, 3.000508),
        (23, 45.000045, 3.000382),
        (30, 46.0, 3.0),
        (31, 46.0, 3.001),
    ]
    .into_iter()
    .map(|(id, lat, lon)| Node {
        id,
        lat,
        lon,
        tags: Vec::new(),
    })
    .collect()
}

/// The ways of the host's and the CLI's extract.
pub fn hill_ways() -> Vec<Way> {
    vec![
        Way {
            id: 100,
            refs: vec![1, 2, 3],
            tags: tags(&[("highway", "secondary")]),
        },
        Way {
            id: 101,
            refs: vec![10, 11, 12, 13, 10],
            tags: tags(&[("building", "yes"), ("building:levels", "2")]),
        },
        Way {
            id: 102,
            refs: vec![20, 21, 22, 23, 20],
            tags: tags(&[("natural", "water"), ("name", "Mill Pond")]),
        },
        Way {
            id: 103,
            refs: vec![1, 99, 3],
            tags: tags(&[("highway", "track")]),
        },
        Way {
            id: 104,
            refs: vec![30, 31],
            tags: tags(&[("highway", "residential")]),
        },
        Way {
            id: 105,
            refs: vec![1, 2],
            tags: tags(&[("landuse", "grass")]),
        },
    ]
}

/// That extract as a `.osm.pbf` file, with the bounds of its `.osm` twin.
pub fn hill_pbf(writer: &Writer) -> Vec<u8> {
    let mut writer = writer.clone();
    writer.bbox = Some([2_999_000_000, 3_001_000_000, 45_001_000_000, 44_999_000_000]);
    writer.write(&hill_nodes(), &hill_ways(), &[])
}

/// The string table of a block: the empty string at 0, then every string once.
#[derive(Default)]
struct Strings {
    list: Vec<String>,
    index: HashMap<String, u32>,
}

impl Strings {
    /// The index of `text`, added when it is new.
    fn sid(&mut self, text: &str) -> u32 {
        if self.list.is_empty() {
            self.list.push(String::new());
            self.index.insert(String::new(), 0);
        }
        if let Some(&i) = self.index.get(text) {
            return i;
        }
        let i = self.list.len() as u32;
        self.list.push(text.to_string());
        self.index.insert(text.to_string(), i);
        i
    }

    /// The `StringTable` message.
    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.list.is_empty() {
            return bytes_field(1, b"");
        }
        for text in &self.list {
            out.extend(bytes_field(1, text.as_bytes()));
        }
        out
    }
}

/// A varint (least significant group first).
pub fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// Zigzag: a signed integer in a varint.
pub fn zigzag(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)) as u64
}

/// A field that holds a varint.
pub fn varint_field(number: u32, value: u64) -> Vec<u8> {
    let mut out = varint(u64::from(number) << 3);
    out.extend(varint(value));
    out
}

/// A length-delimited field.
pub fn bytes_field(number: u32, bytes: &[u8]) -> Vec<u8> {
    let mut out = varint((u64::from(number) << 3) | 2);
    out.extend(varint(bytes.len() as u64));
    out.extend_from_slice(bytes);
    out
}

/// A repeated field, packed.
pub fn packed_field(number: u32, values: &[u64]) -> Vec<u8> {
    let mut packed = Vec::new();
    for value in values {
        packed.extend(varint(*value));
    }
    bytes_field(number, &packed)
}

/// A zlib stream (RFC 1950) of stored Deflate blocks (RFC 1951, 3.2.4): no compression, so
/// the reader's inflate has blocks to walk and a checksum to check.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(65_535).collect()
    };
    for (i, chunk) in chunks.iter().enumerate() {
        out.push(u8::from(i + 1 == chunks.len()));
        out.extend((chunk.len() as u16).to_le_bytes());
        out.extend((!(chunk.len() as u16)).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend(adler32(data).to_be_bytes());
    out
}

/// Adler-32 over `data`.
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

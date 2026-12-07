//! The OpenStreetMap XML reader of the geodata importer (`super`): a streamed pull parser of
//! our own, for the `.osm` format (version 0.6), and nothing else. No dependency: OSM XML is
//! plain elements with attributes, and this reads exactly that. The binary format of real
//! extracts, `.osm.pbf`, is read by [`pbf`] into the same [`OsmData`], through the same
//! bookkeeping; [`read_extract`] tells the two by their first bytes.
//!
//! Read: `node`, `way` and `relation` elements with their `tag` children, a way's `nd`
//! references and a relation's `member` references, the file's `bounds` and `generator`.
//! Comments, processing instructions, DOCTYPE declarations and CDATA sections are skipped;
//! the five entities and numeric character references are decoded.
//!
//! Hostile input: every name, value, list and count has a cap ([`OsmLimits`]), every number is
//! parsed and checked, and an error names the file, the line and the element. A node whose
//! coordinate is not a number is an error; a way that refers to a node the file does not
//! hold is skipped and counted, as is a relation that refers to a way it does not hold, so
//! one gap in an extract does not stop a map. The PBF reader keeps those rules, with the
//! block for the line.

#[cfg(test)]
#[path = "../../tests/fixtures/extract.rs"]
mod fixture;
pub mod pbf;

use gamecraft_math::StateHasher;
use std::collections::HashMap;
use std::io::BufRead;

/// The most nodes one file may hold.
pub const MAX_OSM_NODES: usize = 20_000_000;
/// The most ways one file may hold.
pub const MAX_OSM_WAYS: usize = 5_000_000;
/// The most relations one file may hold.
pub const MAX_OSM_RELATIONS: usize = 1_000_000;
/// The most node references one way may hold.
pub const MAX_OSM_WAY_NODES: usize = 100_000;
/// The most members one relation may hold.
pub const MAX_OSM_MEMBERS: usize = 100_000;
/// The most tags one element may hold. A country's boundary relations carry hundreds (TMC
/// location codes; 506 on one of Luxembourg's, 2026-12-07), so a few hundred is too few;
/// 16 384 is more than any known element and, at two string indices each in PBF and a few
/// bytes each in XML, bounds nothing a real file holds.
pub const MAX_OSM_TAGS: usize = 16_384;
/// The most bytes of a name (of an element or an attribute).
pub const MAX_OSM_NAME_BYTES: usize = 256;
/// The most bytes of one attribute value.
pub const MAX_OSM_VALUE_BYTES: usize = 8_192;
/// The most attributes one element may hold.
pub const MAX_OSM_ATTRIBUTES: usize = 64;
/// The most elements deep a file may nest.
pub const MAX_OSM_DEPTH: usize = 8;

/// The caps of the reader; [`OsmLimits::default`] is every `MAX_OSM_*` constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OsmLimits {
    pub nodes: usize,
    pub ways: usize,
    pub relations: usize,
    pub way_nodes: usize,
    pub members: usize,
    pub tags: usize,
    pub name_bytes: usize,
    pub value_bytes: usize,
    pub attributes: usize,
    pub depth: usize,
}

impl Default for OsmLimits {
    fn default() -> OsmLimits {
        OsmLimits {
            nodes: MAX_OSM_NODES,
            ways: MAX_OSM_WAYS,
            relations: MAX_OSM_RELATIONS,
            way_nodes: MAX_OSM_WAY_NODES,
            members: MAX_OSM_MEMBERS,
            tags: MAX_OSM_TAGS,
            name_bytes: MAX_OSM_NAME_BYTES,
            value_bytes: MAX_OSM_VALUE_BYTES,
            attributes: MAX_OSM_ATTRIBUTES,
            depth: MAX_OSM_DEPTH,
        }
    }
}

/// A way of the file: its node references, resolved to the file's nodes by index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsmWay {
    pub id: i64,
    /// Indices into [`OsmData::nodes`], in order; empty when a reference was missing.
    pub nodes: Vec<u32>,
    pub tags: Vec<(String, String)>,
}

impl OsmWay {
    /// The value of the tag `key`.
    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Whether its first and last node are the same (a closed way: an area).
    pub fn is_closed(&self) -> bool {
        self.nodes.len() >= 3 && self.nodes.first() == self.nodes.last()
    }
}

/// What a relation's member refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Node,
    Way,
    Relation,
}

/// A member of a relation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsmMember {
    pub kind: MemberKind,
    /// The member's id.
    pub id: i64,
    /// Its role (`outer`, `inner`, `stop`, ...; empty when the file gives none).
    pub role: String,
    /// The index of the way or relation in the file, `None` when the file does not hold it.
    pub index: Option<u32>,
}

/// A relation of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsmRelation {
    pub id: i64,
    pub members: Vec<OsmMember>,
    pub tags: Vec<(String, String)>,
}

impl OsmRelation {
    /// The value of the tag `key`.
    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// What the reader left out, counted, so a map can be checked against its source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OsmDropped {
    /// Elements that state no `id`.
    pub without_id: usize,
    /// Duplicate ids (the later one is dropped).
    pub duplicate_ids: usize,
    /// Ways that refer to a node the file does not hold, or hold fewer than two nodes.
    pub ways_unusable: usize,
    /// Relations that refer to a way or a relation the file does not hold.
    pub relations_unusable: usize,
    /// Relation members that are neither a way nor a relation (nodes are not areas).
    pub node_members: usize,
}

/// An OpenStreetMap file as the importer reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OsmData {
    /// The nodes' coordinates, `[lon, lat]` in degrees, by index.
    pub nodes: Vec<[f64; 2]>,
    pub ways: Vec<OsmWay>,
    pub relations: Vec<OsmRelation>,
    /// The file's `<bounds>`: `[minlat, minlon, maxlat, maxlon]`.
    pub bounds: Option<[f64; 4]>,
    /// The file's `generator` attribute, when it states one.
    pub generator: Option<String>,
    pub dropped: OsmDropped,
    /// The file's size in bytes, and the content hash of its bytes (FNV-1a, 64 bits).
    pub bytes: u64,
    pub content: u64,
}

/// A tag of an element, as written.
pub type OsmTag = (String, String);

/// Reads an OpenStreetMap extract from `input` (buffered), XML or PBF, by what its first
/// bytes say: a PBF file starts with the length of a block header, whose first byte is zero
/// (a block header is at most 64 KiB); XML starts with `<`, white space or a byte order mark.
/// `file` names it in errors.
pub fn read_extract<R: BufRead>(
    mut input: R,
    file: &str,
    limits: &OsmLimits,
) -> Result<OsmData, String> {
    let first = input
        .fill_buf()
        .map_err(|e| format!("{file}: cannot read the file: {e}"))?
        .first()
        .copied();
    match first {
        None => Err(format!(
            "{file}: the file is empty; an extract is an .osm file (XML) or an .osm.pbf file"
        )),
        Some(0) => pbf::read_osm_pbf(input, file, limits),
        Some(_) => read_osm(input, file, limits),
    }
}

/// Reads an OpenStreetMap XML file from `input` (buffered): `file` names it in errors, which
/// say the line. A file that is not XML (a PBF starts with a zero byte) is an error that
/// names [`read_extract`], which tells both formats apart.
pub fn read_osm<R: BufRead>(
    mut input: R,
    file: &str,
    limits: &OsmLimits,
) -> Result<OsmData, String> {
    let mut scanner = Scanner::new(&mut input, limits);
    let first = scanner
        .peek()
        .map_err(|e| format!("{file}: {e}"))?
        .ok_or_else(|| format!("{file}: the file is empty; an .osm file is XML"))?;
    if first == 0 {
        return Err(format!(
            "{file}: this is not an .osm file in XML (its first byte is zero): it looks like \
             PBF, the binary format, which read_extract reads by its first bytes"
        ));
    }
    let mut state = State::default();
    while let Some(event) = scanner.event().map_err(|e| format!("{file}: {e}"))? {
        match event {
            Event::Start { name, attrs } => {
                let line = scanner.line;
                let self_closing = scanner.self_closing;
                match name.as_str() {
                    "tag" => {
                        let Some(parent) = state.open.last_mut() else {
                            return Err(format!(
                                "{file}: {}",
                                scanner.error("<tag> outside node, way or relation")
                            ));
                        };
                        if parent.tags.len() >= limits.tags {
                            return Err(format!(
                                "{file}: {}",
                                scanner.error(format!(
                                    "<{}> at line {} holds more than {} tags",
                                    parent.name, parent.line, limits.tags
                                ))
                            ));
                        }
                        let k = attr(&attrs, "k").map_err(|e| scanner.error(e))?;
                        let v = attr(&attrs, "v").map_err(|e| scanner.error(e))?;
                        parent.tags.push((k, v));
                    }
                    "nd" => {
                        let Some(parent) = state.open.last_mut().filter(|p| p.name == "way") else {
                            return Err(format!("{file}: {}", scanner.error("<nd> outside a way")));
                        };
                        if parent.nodes.len() >= limits.way_nodes {
                            return Err(format!(
                                "{file}: {}",
                                scanner.error(format!(
                                    "<way> at line {} holds more than {} node references",
                                    parent.line, limits.way_nodes
                                ))
                            ));
                        }
                        let r#ref = number_attr(&attrs, "ref").map_err(|e| scanner.error(e))?;
                        let index = state.node_ids.get(&r#ref).copied();
                        parent.nodes.push(NodeRef { index });
                    }
                    "member" => {
                        let Some(parent) = state.open.last_mut().filter(|p| p.name == "relation")
                        else {
                            return Err(format!(
                                "{file}: {}",
                                scanner.error("<member> outside a relation")
                            ));
                        };
                        if parent.members.len() >= limits.members {
                            return Err(format!(
                                "{file}: {}",
                                scanner.error(format!(
                                    "<relation> at line {} holds more than {} members",
                                    parent.line, limits.members
                                ))
                            ));
                        }
                        let kind =
                            match attr(&attrs, "type").map_err(|e| scanner.error(e))?.as_str() {
                                "node" => MemberKind::Node,
                                "way" => MemberKind::Way,
                                "relation" => MemberKind::Relation,
                                other => {
                                    return Err(format!(
                                        "{file}: {}",
                                        scanner.error(format!(
                                            "<member> has type {other:?}; node, way or relation"
                                        ))
                                    ));
                                }
                            };
                        let r#ref = number_attr(&attrs, "ref").map_err(|e| scanner.error(e))?;
                        let index = match kind {
                            MemberKind::Node => None,
                            MemberKind::Way => state.way_ids.get(&r#ref).copied(),
                            MemberKind::Relation => state.relation_ids.get(&r#ref).copied(),
                        };
                        let role = attrs
                            .iter()
                            .find(|(k, _)| k == "role")
                            .map_or(String::new(), |(_, v)| v.clone());
                        parent.members.push(OsmMember {
                            kind,
                            id: r#ref,
                            role,
                            index,
                        });
                    }
                    _ => {
                        if state.open.len() >= limits.depth {
                            return Err(format!(
                                "{file}: {}",
                                scanner.error(format!(
                                    "<{name}> lies more than {} elements deep",
                                    limits.depth
                                ))
                            ));
                        }
                        state.open.push(Open {
                            name,
                            attrs,
                            line,
                            tags: Vec::new(),
                            nodes: Vec::new(),
                            members: Vec::new(),
                        });
                        if self_closing {
                            let Some(element) = state.open.pop() else {
                                continue;
                            };
                            state
                                .finish(element, limits)
                                .map_err(|e| format!("{file}: {e}"))?;
                        }
                    }
                }
            }
            Event::End { name } => {
                if matches!(name.as_str(), "tag" | "nd" | "member") {
                    continue;
                }
                let Some(done) = state.open.pop() else {
                    return Err(format!(
                        "{file}: {}",
                        scanner.error(format!("</{name}> closes nothing"))
                    ));
                };
                if done.name != name {
                    return Err(format!(
                        "{file}: {}",
                        scanner.error(format!(
                            "</{name}> closes <{}> of line {}",
                            done.name, done.line
                        ))
                    ));
                }
                state
                    .finish(done, limits)
                    .map_err(|e| format!("{file}: {e}"))?;
            }
        }
    }
    if let Some(left) = state.open.last() {
        return Err(format!(
            "{file}: {}",
            scanner.error(format!(
                "the file ends inside <{}> of line {}",
                left.name, left.line
            ))
        ));
    }
    state.out.nodes.shrink_to_fit();
    state.out.bytes = scanner.bytes;
    state.out.content = scanner.hasher.finish();
    Ok(state.out)
}

/// What both readers keep while they run: the data, and the ids seen, so that a way's or a
/// relation's references resolve to indices and a duplicate id is counted.
#[derive(Default)]
struct State {
    out: OsmData,
    /// The elements the XML reader is inside (it is empty for the PBF reader).
    open: Vec<Open>,
    node_ids: HashMap<i64, u32>,
    way_ids: HashMap<i64, u32>,
    relation_ids: HashMap<i64, u32>,
}

impl State {
    /// An element that ended: what it says goes into the data.
    fn finish(&mut self, element: Open, limits: &OsmLimits) -> Result<(), String> {
        let Open {
            name,
            attrs,
            line,
            tags,
            nodes,
            members,
        } = element;
        let place = format!("line {line}");
        match name.as_str() {
            "osm" => {
                self.out.generator = attrs
                    .iter()
                    .find(|(k, _)| k == "generator")
                    .map(|(_, v)| v.clone());
            }
            "bounds" => {
                let value =
                    |key: &str| coordinate_attr(&attrs, key).map_err(|e| format!("{place}: {e}"));
                self.out.bounds = Some([
                    value("minlat")?,
                    value("minlon")?,
                    value("maxlat")?,
                    value("maxlon")?,
                ]);
            }
            "node" => {
                // An element without an id cannot be referred to: skipped and counted, before
                // its coordinates are looked at.
                let id = number_attr(&attrs, "id").ok();
                let named = format!("<node id=\"{}\">", id.unwrap_or_default());
                let coordinates = || {
                    let coordinate = |key: &str| match attrs.iter().find(|(k, _)| k == key) {
                        Some((_, text)) => parse_coordinate(text, key, id.unwrap_or_default()),
                        None => Err(format!("{named} states no `{key}`")),
                    };
                    let lat = coordinate("lat")?;
                    let lon = coordinate("lon")?;
                    Ok([lon, lat])
                };
                self.add_node(id, coordinates, limits, &place)?;
            }
            "way" => self.add_way(number_attr(&attrs, "id").ok(), nodes, tags, limits, &place)?,
            "relation" => self.add_relation(
                number_attr(&attrs, "id").ok(),
                members,
                tags,
                limits,
                &place,
            )?,
            _ => {}
        }
        Ok(())
    }

    /// A node as it was read: `id` is `None` when the element states none (it is dropped and
    /// counted, as a duplicate id is), `coordinates` gives `[lon, lat]` in degrees or says
    /// what is wrong (it runs for a node that is kept), `place` names where in the file.
    fn add_node(
        &mut self,
        id: Option<i64>,
        coordinates: impl FnOnce() -> Result<[f64; 2], String>,
        limits: &OsmLimits,
        place: &str,
    ) -> Result<(), String> {
        if self.out.nodes.len() >= limits.nodes {
            return Err(format!(
                "{place}: the file holds more than {} nodes",
                limits.nodes
            ));
        }
        let Some(id) = id else {
            self.out.dropped.without_id += 1;
            return Ok(());
        };
        if self.node_ids.contains_key(&id) {
            self.out.dropped.duplicate_ids += 1;
            return Ok(());
        }
        let [lon, lat] = coordinates().map_err(|what| format!("{place}: {what}"))?;
        if lat.abs() > 90.0 {
            return Err(format!(
                "{place}: <node id=\"{id}\"> has latitude {lat}, outside -90 to 90"
            ));
        }
        if lon.abs() > 180.0 {
            return Err(format!(
                "{place}: <node id=\"{id}\"> has longitude {lon}, outside -180 to 180"
            ));
        }
        self.node_ids.insert(id, self.out.nodes.len() as u32);
        self.out.nodes.push([lon, lat]);
        Ok(())
    }

    /// A way as it was read: its references resolved to the file's nodes by index, its tags.
    /// A way that refers to a node the file does not hold, or holds fewer than two nodes, is
    /// kept without its nodes and counted.
    fn add_way(
        &mut self,
        id: Option<i64>,
        nodes: Vec<NodeRef>,
        tags: Vec<OsmTag>,
        limits: &OsmLimits,
        place: &str,
    ) -> Result<(), String> {
        if self.out.ways.len() >= limits.ways {
            return Err(format!(
                "{place}: the file holds more than {} ways",
                limits.ways
            ));
        }
        let Some(id) = id else {
            self.out.dropped.without_id += 1;
            return Ok(());
        };
        if self.way_ids.contains_key(&id) {
            self.out.dropped.duplicate_ids += 1;
            return Ok(());
        }
        self.way_ids.insert(id, self.out.ways.len() as u32);
        let missing = nodes.iter().any(|n| n.index.is_none());
        let resolved: Vec<u32> = nodes.iter().filter_map(|n| n.index).collect();
        let short = resolved.len() < 2;
        if missing || short {
            self.out.dropped.ways_unusable += 1;
        }
        self.out.ways.push(OsmWay {
            id,
            nodes: if missing || short {
                Vec::new()
            } else {
                resolved
            },
            tags,
        });
        Ok(())
    }

    /// A relation as it was read: its way and relation members resolved by index, its tags.
    /// One that refers to a way or a relation the file does not hold is kept without its
    /// members and counted; a node member is left out and counted (nodes are not areas).
    fn add_relation(
        &mut self,
        id: Option<i64>,
        members: Vec<OsmMember>,
        tags: Vec<OsmTag>,
        limits: &OsmLimits,
        place: &str,
    ) -> Result<(), String> {
        if self.out.relations.len() >= limits.relations {
            return Err(format!(
                "{place}: the file holds more than {} relations",
                limits.relations
            ));
        }
        let Some(id) = id else {
            self.out.dropped.without_id += 1;
            return Ok(());
        };
        if self.relation_ids.contains_key(&id) {
            self.out.dropped.duplicate_ids += 1;
            return Ok(());
        }
        self.relation_ids
            .insert(id, self.out.relations.len() as u32);
        let mut kept = Vec::with_capacity(members.len());
        let mut missing = false;
        for m in members {
            match m.kind {
                MemberKind::Node => self.out.dropped.node_members += 1,
                _ => match m.index {
                    Some(_) => kept.push(m),
                    None => missing = true,
                },
            }
        }
        if missing {
            self.out.dropped.relations_unusable += 1;
        }
        self.out.relations.push(OsmRelation {
            id,
            members: if missing { Vec::new() } else { kept },
            tags,
        });
        Ok(())
    }
}

/// An element being read.
struct Open {
    name: String,
    attrs: Vec<(String, String)>,
    line: usize,
    tags: Vec<OsmTag>,
    nodes: Vec<NodeRef>,
    members: Vec<OsmMember>,
}

/// A way's node reference before it is resolved: the node's index, `None` when the file
/// does not hold the node.
struct NodeRef {
    index: Option<u32>,
}

enum Event {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
    },
    End {
        name: String,
    },
}

/// The value of attribute `name`, or the error that it is missing.
fn attr(attrs: &[(String, String)], name: &str) -> Result<String, String> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
        .ok_or_else(|| format!("`{name}` is missing"))
}

/// The value of attribute `name` as a whole number (an id or a reference).
fn number_attr(attrs: &[(String, String)], name: &str) -> Result<i64, String> {
    let text = attr(attrs, name)?;
    text.parse::<i64>()
        .map_err(|_| format!("`{name}` is {text:?}, not a whole number"))
}

/// The value of attribute `name` as a coordinate, checked to be a finite number.
fn coordinate_attr(attrs: &[(String, String)], name: &str) -> Result<f64, String> {
    let text = attr(attrs, name)?;
    let v: f64 = text
        .parse()
        .map_err(|_| format!("`{name}` is {text:?}, not a number"))?;
    if !v.is_finite() {
        return Err(format!("`{name}` is {text:?}, not a finite number"));
    }
    Ok(v)
}

/// A node's latitude or longitude: a finite number, else an error naming the node (the
/// caller names the line).
fn parse_coordinate(text: &str, axis: &str, id: i64) -> Result<f64, String> {
    let v: f64 = text
        .parse()
        .map_err(|_| format!("<node id=\"{id}\"> has {axis} {text:?}, not a number"))?;
    if !v.is_finite() {
        return Err(format!(
            "<node id=\"{id}\"> has {axis} {text:?}, not a finite number"
        ));
    }
    Ok(v)
}

/// The scanner over the file's bytes: a buffer refilled from the reader, a line counter and
/// the caps.
struct Scanner<'a> {
    reader: &'a mut dyn BufRead,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
    /// What was read: the bytes and their hash.
    hasher: StateHasher,
    bytes: u64,
    line: usize,
    limits: &'a OsmLimits,
    /// Whether the last start tag was self-closing (`/>`).
    self_closing: bool,
}

impl<'a> Scanner<'a> {
    fn new(reader: &'a mut dyn BufRead, limits: &'a OsmLimits) -> Scanner<'a> {
        Scanner {
            reader,
            buf: Vec::with_capacity(64 * 1024),
            pos: 0,
            eof: false,
            hasher: StateHasher::new(),
            bytes: 0,
            line: 1,
            limits,
            self_closing: false,
        }
    }

    /// The error of this scanner at its line.
    fn error(&self, what: impl std::fmt::Display) -> String {
        format!("line {}: {what}", self.line)
    }

    /// The next byte without taking it; `None` at the end of the file.
    fn peek(&mut self) -> Result<Option<u8>, String> {
        if self.pos >= self.buf.len() {
            if self.eof {
                return Ok(None);
            }
            self.buf.clear();
            self.pos = 0;
            let read = {
                let filled = self
                    .reader
                    .fill_buf()
                    .map_err(|e| format!("cannot read the file: {e}"))?;
                self.buf.extend_from_slice(filled);
                self.hasher.write_bytes(filled);
                self.bytes += filled.len() as u64;
                filled.len()
            };
            self.reader.consume(read);
            if read == 0 {
                self.eof = true;
                return Ok(None);
            }
        }
        Ok(self.buf.get(self.pos).copied())
    }

    /// Takes the next byte; counts the lines.
    fn bump(&mut self) {
        if self.buf.get(self.pos) == Some(&b'\n') {
            self.line += 1;
        }
        self.pos += 1;
    }

    /// Takes bytes while `keep` holds; the end of the file stops it.
    fn take_while(&mut self, keep: impl Fn(u8) -> bool) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        loop {
            match self.peek()? {
                Some(b) if keep(b) => {
                    out.push(b);
                    self.bump();
                }
                _ => return Ok(out),
            }
        }
    }

    /// Skips bytes until one is `<` (left in place) or the file ends; returns whether a `<`
    /// was found.
    fn skip_to_markup(&mut self) -> Result<bool, String> {
        loop {
            match self.peek()? {
                Some(b'<') => return Ok(true),
                Some(_) => self.bump(),
                None => return Ok(false),
            }
        }
    }

    /// Skips to the end of a comment, a CDATA section, a DOCTYPE declaration or a processing
    /// instruction (`until` is what ends it).
    fn skip_until(&mut self, until: &[u8]) -> Result<(), String> {
        let mut matched = 0;
        loop {
            match self.peek()? {
                Some(b) => {
                    self.bump();
                    if b == until.get(matched).copied().unwrap_or(0) {
                        matched += 1;
                        if matched == until.len() {
                            return Ok(());
                        }
                    } else {
                        matched = usize::from(b == until.first().copied().unwrap_or(0));
                    }
                }
                None => {
                    return Err(self.error(format!(
                        "the file ends inside a construct that ends with `{}`",
                        String::from_utf8_lossy(until)
                    )));
                }
            }
        }
    }

    /// The next event, `None` at the end of the file.
    fn event(&mut self) -> Result<Option<Event>, String> {
        if !self.skip_to_markup()? {
            return Ok(None);
        }
        self.bump(); // '<'
        match self.peek()? {
            Some(b'!') => {
                self.bump();
                match self.peek()? {
                    Some(b'-') => {
                        // A comment: `<!--` ... `-->`.
                        self.bump();
                        self.expect(b'-')?;
                        self.skip_until(b"-->")?;
                    }
                    Some(b'[') => {
                        // CDATA: `<![CDATA[` ... `]]>`.
                        self.bump();
                        let word = self.take_while(|b| b.is_ascii_alphabetic())?;
                        if word != b"CDATA" {
                            return Err(
                                self.error("a declaration starts with `<![` but is not CDATA")
                            );
                        }
                        self.expect(b'[')?;
                        self.skip_until(b"]]>")?;
                    }
                    _ => {
                        // A DOCTYPE or another declaration: to its `>`, brackets included.
                        let mut depth = 0usize;
                        loop {
                            match self.peek()? {
                                Some(b'[') => {
                                    depth += 1;
                                    self.bump();
                                }
                                Some(b']') => {
                                    depth = depth.saturating_sub(1);
                                    self.bump();
                                }
                                Some(b'>') if depth == 0 => {
                                    self.bump();
                                    break;
                                }
                                Some(_) => self.bump(),
                                None => {
                                    return Err(self.error("the file ends inside a declaration"));
                                }
                            }
                        }
                    }
                }
                self.event()
            }
            Some(b'?') => {
                self.skip_until(b"?>")?;
                self.event()
            }
            Some(b'/') => {
                self.bump();
                let name = self.name()?;
                self.expect(b'>')?;
                Ok(Some(Event::End { name }))
            }
            Some(_) => {
                let name = self.name()?;
                let attrs = self.attributes()?;
                Ok(Some(Event::Start { name, attrs }))
            }
            None => Err(self.error("the file ends after `<`")),
        }
    }

    /// An element's name: ASCII letters, digits, `:`, `_`, `-` and `.`.
    fn name(&mut self) -> Result<String, String> {
        let bytes = self
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.'))?;
        if bytes.is_empty() {
            return Err(self.error("an element has no name"));
        }
        if bytes.len() > self.limits.name_bytes {
            return Err(self.error(format!(
                "an element's name is longer than {} bytes",
                self.limits.name_bytes
            )));
        }
        String::from_utf8(bytes).map_err(|_| self.error("an element's name is not UTF-8"))
    }

    /// The attributes of a start tag, up to its `>` or `/>` (which says whether it closes
    /// itself).
    fn attributes(&mut self) -> Result<Vec<(String, String)>, String> {
        let mut attrs = Vec::new();
        self.self_closing = false;
        loop {
            let spaces = self.take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))?;
            match self.peek()? {
                Some(b'>') => {
                    self.bump();
                    return Ok(attrs);
                }
                Some(b'/') => {
                    self.bump();
                    self.expect(b'>')?;
                    self.self_closing = true;
                    return Ok(attrs);
                }
                Some(_) if spaces.is_empty() && !attrs.is_empty() => {
                    return Err(self.error("attributes of a tag are not separated by a space"));
                }
                Some(_) => {
                    if attrs.len() >= self.limits.attributes {
                        return Err(self.error(format!(
                            "a tag holds more than {} attributes",
                            self.limits.attributes
                        )));
                    }
                    let name = self.name()?;
                    self.expect(b'=')?;
                    let quote = match self.peek()? {
                        Some(q @ (b'"' | b'\'')) => q,
                        Some(other) => {
                            return Err(self.error(format!(
                                "the value of `{name}` does not start with a quote (it starts \\
                                 with {})",
                                char::from(other)
                            )));
                        }
                        None => return Err(self.error("the file ends inside a tag")),
                    };
                    self.bump();
                    let raw = self.take_while(|b| b != quote)?;
                    self.expect(quote)?;
                    if raw.len() > self.limits.value_bytes {
                        return Err(self.error(format!(
                            "the value of `{name}` is longer than {} bytes",
                            self.limits.value_bytes
                        )));
                    }
                    let value = decode_entities(&raw, self.line)?;
                    if attrs.iter().any(|(k, _): &(String, String)| k == &name) {
                        return Err(self.error(format!("a tag gives `{name}` twice")));
                    }
                    attrs.push((name, value));
                }
                None => return Err(self.error("the file ends inside a tag")),
            }
        }
    }

    /// Takes the next byte, which must be `b`.
    fn expect(&mut self, b: u8) -> Result<(), String> {
        match self.peek()? {
            Some(found) if found == b => {
                self.bump();
                Ok(())
            }
            Some(found) => Err(self.error(format!(
                "`{}` was expected, not `{}`",
                char::from(b),
                char::from(found)
            ))),
            None => Err(self.error("the file ends inside a tag")),
        }
    }
}

/// Decodes the entities of an attribute's value: the five of XML and numeric character
/// references. A `&` that starts none of them is an error naming the line.
fn decode_entities(raw: &[u8], line: usize) -> Result<String, String> {
    let text = |bytes: &[u8]| {
        String::from_utf8(bytes.to_vec())
            .map_err(|_| format!("line {line}: an attribute's value is not UTF-8"))
    };
    if !raw.contains(&b'&') {
        return text(raw);
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.iter().position(|&b| b == b'&') {
        out.extend_from_slice(rest.get(..at).unwrap_or(&[]));
        let tail = rest.get(at..).unwrap_or(&[]);
        let end = tail.iter().position(|&b| b == b';');
        let Some(end) = end else {
            return Err(format!(
                "line {line}: an attribute's value has `&` that starts no entity"
            ));
        };
        let name = tail.get(1..end).unwrap_or(&[]);
        let decoded: Vec<u8> = match name {
            b"amp" => vec![b'&'],
            b"lt" => vec![b'<'],
            b"gt" => vec![b'>'],
            b"quot" => vec![b'"'],
            b"apos" => vec![b'\''],
            _ if name.first() == Some(&b'#') => {
                let digits = name.get(1..).unwrap_or(&[]);
                let code = if digits.first() == Some(&b'x') || digits.first() == Some(&b'X') {
                    u32::from_str_radix(
                        &String::from_utf8_lossy(digits.get(1..).unwrap_or(&[])),
                        16,
                    )
                    .ok()
                } else {
                    String::from_utf8_lossy(digits).parse::<u32>().ok()
                };
                let Some(code) = code else {
                    return Err(format!(
                        "line {line}: a character reference is not a number"
                    ));
                };
                let ch = char::from_u32(code).ok_or_else(|| {
                    format!("line {line}: character reference #{code} is not a character")
                })?;
                let mut bytes = [0u8; 4];
                ch.encode_utf8(&mut bytes).as_bytes().to_vec()
            }
            _ => {
                return Err(format!(
                    "line {line}: `&{};` is not an entity XML defines",
                    String::from_utf8_lossy(name)
                ));
            }
        };
        out.extend_from_slice(&decoded);
        rest = tail.get(end + 1..).unwrap_or(&[]);
    }
    out.extend_from_slice(rest);
    text(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small hand-written extract: a road, a building with its levels, a multipolygon with
    /// a hole, a lake, a way with a missing node. The PBF reader's tests read the same extract
    /// through the fixture's writer.
    const SAMPLE: &str = fixture::SAMPLE_XML;

    fn read(text: &str, limits: &OsmLimits) -> Result<OsmData, String> {
        read_osm(text.as_bytes(), "extract.osm", limits)
    }

    fn way(data: &OsmData, id: i64) -> &OsmWay {
        data.ways.iter().find(|w| w.id == id).unwrap()
    }

    #[test]
    fn a_file_is_read_with_its_nodes_ways_and_relations() {
        let data = read(SAMPLE, &OsmLimits::default()).unwrap();
        assert_eq!(data.generator.as_deref(), Some("hand"));
        assert_eq!(data.bounds, Some([51.0, 3.0, 51.01, 3.01]));
        assert_eq!(data.nodes.len(), 9);
        assert_eq!(data.nodes[0], [3.0, 51.0]);
        assert_eq!(data.nodes[8], [3.003, 51.003]);
        assert_eq!(data.ways.len(), 7);
        assert_eq!(data.relations.len(), 2);
        assert_eq!(data.bytes, SAMPLE.len() as u64);
        assert_ne!(data.content, 0);
        // The road: its three nodes in order, its tags decoded.
        let road = way(&data, 100);
        assert_eq!(road.nodes, vec![0, 1, 2]);
        assert_eq!(road.tag("highway"), Some("primary"));
        assert_eq!(road.tag("name"), Some("Hoofdstraat & co"));
        assert_eq!(way(&data, 103).tag("name"), Some("A \"quoted\" 'name'"));
        // A closed way is an area.
        assert!(way(&data, 101).is_closed());
        assert!(!road.is_closed());
        // The multipolygon: two way members resolved by index, the node member left out.
        let relation = &data.relations[0];
        assert_eq!(relation.id, 200);
        assert_eq!(relation.members.len(), 2);
        assert_eq!(relation.members[0].role, "outer");
        assert_eq!(relation.members[0].index, Some(4));
        assert_eq!(relation.members[1].index, Some(5));
        assert_eq!(relation.tag("type"), Some("multipolygon"));
        assert_eq!(relation.tag("height"), Some("12.5 m"));
        // What was dropped, counted: a way with a missing node and a way of one node, a
        // relation with a missing way, and the relation's node member.
        assert_eq!(
            data.dropped,
            OsmDropped {
                without_id: 0,
                duplicate_ids: 0,
                ways_unusable: 2,
                relations_unusable: 1,
                node_members: 1,
            }
        );
        assert!(way(&data, 102).nodes.is_empty());
        assert!(data.relations[1].members.is_empty());
    }

    #[test]
    fn elements_without_an_id_or_twice_are_dropped_and_counted() {
        let text = "<osm><node id=\"1\" lat=\"1\" lon=\"2\"/><node lat=\"1\" lon=\"2\"/><node id=\"1\" lat=\"3\" lon=\"4\"/>\
            <way id=\"7\"><nd ref=\"1\"/><nd ref=\"1\"/></way><way><nd ref=\"1\"/></way>\
            <relation id=\"8\"><tag k=\"type\" v=\"multipolygon\"/></relation><relation><member type=\"way\" ref=\"7\"/></relation></osm>";
        let data = read(text, &OsmLimits::default()).unwrap();
        assert_eq!(data.nodes.len(), 1);
        assert_eq!(data.ways.len(), 1);
        assert_eq!(data.relations.len(), 1);
        assert_eq!(
            data.dropped,
            OsmDropped {
                without_id: 3,
                duplicate_ids: 1,
                ways_unusable: 0,
                relations_unusable: 0,
                node_members: 0,
            }
        );
    }

    #[test]
    fn a_truncated_file_names_the_line_it_ends_at() {
        let cut = SAMPLE.split("</way>").next().unwrap();
        let error = read(cut, &OsmLimits::default()).unwrap_err();
        assert!(error.starts_with("extract.osm: line"), "{error}");
        assert!(error.contains("ends inside <way> of line"), "{error}");
        let cut = SAMPLE.split("<way id=\"101\">").next().unwrap();
        let error = read(cut, &OsmLimits::default()).unwrap_err();
        assert!(error.contains("ends inside <osm> of line"), "{error}");
        let error = read(
            "<osm><node id=\"1\" lat=\"1\" lon=\"2\"></osm>",
            &OsmLimits::default(),
        )
        .unwrap_err();
        assert!(error.contains("</osm> closes <node>"), "{error}");
        let error = read("", &OsmLimits::default()).unwrap_err();
        assert!(error.contains("empty"), "{error}");
    }

    #[test]
    fn a_coordinate_that_is_not_a_number_is_an_error_naming_the_node() {
        let limits = OsmLimits::default();
        let error = read("<osm><node id=\"5\" lat=\"NaN\" lon=\"3\"/></osm>", &limits).unwrap_err();
        assert!(
            error.contains("extract.osm: line 1") && error.contains("node id=\"5\""),
            "{error}"
        );
        assert!(
            error.contains("lat \"NaN\", not a finite number"),
            "{error}"
        );
        let error = read("<osm><node id=\"5\" lat=\"inf\" lon=\"3\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("not a finite number"), "{error}");
        let error = read("<osm><node id=\"5\" lat=\"abc\" lon=\"3\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("lat \"abc\", not a number"), "{error}");
        let error = read("<osm><node id=\"5\" lat=\"91\" lon=\"3\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("latitude 91, outside -90 to 90"), "{error}");
        let error = read(
            "<osm><node id=\"5\" lat=\"1\" lon=\"-180.5\"/></osm>",
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains("longitude -180.5, outside -180 to 180"),
            "{error}"
        );
        let error = read("<osm><node id=\"5\" lon=\"3\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("states no `lat`"), "{error}");
        let error = read("<osm><node lat=\"1\" lon=\"2\" lat=\"3\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("gives `lat` twice"), "{error}");
        // A missing node reference is not an error: the way is dropped and counted.
        let data = read("<osm><node id=\"1\" lat=\"1\" lon=\"2\"/><way id=\"7\"><nd ref=\"1\"/><nd ref=\"2\"/></way></osm>", &limits).unwrap();
        assert_eq!(data.dropped.ways_unusable, 1);
        let error = read("<osm><way id=\"7\"><nd ref=\"x\"/></way></osm>", &limits).unwrap_err();
        assert!(
            error.contains("`ref` is \"x\", not a whole number"),
            "{error}"
        );
    }

    #[test]
    fn a_pbf_file_is_read_as_pbf_whatever_its_name() {
        let limits = OsmLimits::default();
        // The XML reader alone refuses PBF by its first byte, and says who reads it.
        let error = read_osm(
            &[0u8, 0, 0, 20, b'O', b'S', b'M'][..],
            "extract.osm",
            &limits,
        )
        .unwrap_err();
        assert!(
            error.starts_with("extract.osm: this is not an .osm file in XML"),
            "{error}"
        );
        assert!(
            error.contains("PBF") && error.contains("read_extract"),
            "{error}"
        );
        // The PBF reader, by the first bytes: a file cut inside its first header is an error
        // of the block, never a panic.
        let error = read_extract(
            &[0u8, 0, 0, 20, b'O', b'S', b'M'][..],
            "extract.osm",
            &limits,
        )
        .unwrap_err();
        assert!(
            error.contains(
                "extract.osm: the file ends inside the header of block 1: it says 20 bytes, 3 \
                 came"
            ),
            "{error}"
        );
        // A PBF file named .osm reads as PBF; XML named .osm.pbf reads as XML.
        let pbf = fixture::Writer::new().sample();
        let data = read_extract(&pbf[..], "extract.osm", &limits).unwrap();
        assert_eq!(data.nodes.len(), 9);
        assert_eq!(data.bytes, pbf.len() as u64);
        let data = read_extract(SAMPLE.as_bytes(), "extract.osm.pbf", &limits).unwrap();
        assert_eq!(data.bytes, SAMPLE.len() as u64);
        let error = read_extract(&b"\xff\xfe<"[..], "extract.osm", &limits).unwrap_err();
        assert!(
            error.contains("extract.osm: ") && !error.contains("PBF"),
            "{error}"
        );
    }

    #[test]
    fn every_cap_stops_the_file_with_the_place() {
        let limits = OsmLimits {
            nodes: 3,
            ways: 1,
            relations: 1,
            way_nodes: 2,
            tags: 1,
            members: 1,
            attributes: 5,
            depth: 2,
            name_bytes: 16,
            value_bytes: 32,
        };
        let error = read(SAMPLE, &limits).unwrap_err();
        assert!(error.contains("more than 3 nodes"), "{error}");
        let error = read(
            "<osm><node id=\"1\" lat=\"1\" lon=\"2\" version=\"1\" changeset=\"2\" \
             timestamp=\"2020\" user=\"x\"/></osm>",
            &limits,
        )
        .unwrap_err();
        assert!(error.contains("more than 5 attributes"), "{error}");
        let error = read(
            "<osm><node id=\"1\" lat=\"1\" lon=\"2\" user=\"averyveryverylongname\"/></osm>",
            &OsmLimits {
                value_bytes: 8,
                ..limits
            },
        )
        .unwrap_err();
        assert!(error.contains("longer than 8 bytes"), "{error}");
        let error = read(
            "<osm><node id=\"1\" lat=\"1\" lon=\"2\"/></osm>",
            &OsmLimits {
                name_bytes: 3,
                ..limits
            },
        )
        .unwrap_err();
        assert!(error.contains("name is longer than 3 bytes"), "{error}");
        let error = read("<osm><node id=\"1\" lat=\"1\" lon=\"2\"><tag k=\"a\" v=\"b\"/><tag k=\"c\" v=\"d\"/></node></osm>", &limits).unwrap_err();
        assert!(error.contains("more than 1 tags"), "{error}");
        let error = read(
            "<osm><way id=\"7\"><nd ref=\"1\"/><nd ref=\"1\"/><nd ref=\"1\"/></way></osm>",
            &limits,
        )
        .unwrap_err();
        assert!(error.contains("more than 2 node references"), "{error}");
        let error = read("<osm><relation id=\"8\"><member type=\"way\" ref=\"1\"/><member type=\"way\" ref=\"2\"/></relation></osm>", &limits).unwrap_err();
        assert!(error.contains("more than 1 members"), "{error}");
        let error = read("<osm><node id=\"1\" lat=\"1\" lon=\"2\"/><way id=\"7\"><nd ref=\"1\"/></way><way id=\"8\"><nd ref=\"1\"/></way></osm>", &limits).unwrap_err();
        assert!(error.contains("more than 1 ways"), "{error}");
        let error = read("<osm><a><b><c/></b></a></osm>", &limits).unwrap_err();
        assert!(error.contains("more than 2 elements deep"), "{error}");
    }

    #[test]
    fn broken_markup_is_an_error_naming_the_line() {
        let limits = OsmLimits::default();
        let error = read("<osm><node id=\"1\" lat=\"1\" lon=2\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("does not start with a quote"), "{error}");
        let error = read("<osm><tag k=\"name\" v=\"&foo;\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("`&foo;` is not an entity"), "{error}");
        let error = read("<osm><tag k=\"name\" v=\"&#x110000;\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("is not a character"), "{error}");
        let error = read("<osm><way id=\"7\"><nd/></way></osm>", &limits).unwrap_err();
        assert!(error.contains("`ref` is missing"), "{error}");
        // A way without node references is not broken: it is dropped and counted.
        let data = read(
            "<osm><way id=\"7\"><tag k=\"a\" v=\"b\"/></way></osm>",
            &limits,
        )
        .unwrap();
        assert_eq!(data.dropped.ways_unusable, 1);
        let error = read(
            "<osm><node id=\"1\" lat=\"1\" lon=\"2\"></way></osm>",
            &limits,
        )
        .unwrap_err();
        assert!(error.contains("</way> closes <node>"), "{error}");
        let error = read("<osm><!-- never closed", &limits).unwrap_err();
        assert!(error.contains("ends inside a construct"), "{error}");
        let error = read("<osm><![notcdata[x]]></osm>", &limits).unwrap_err();
        assert!(error.contains("is not CDATA"), "{error}");
        let error = read("<osm><member type=\"way\" ref=\"1\"/></osm>", &limits).unwrap_err();
        assert!(error.contains("<member> outside a relation"), "{error}");
        let error = read(
            "<osm><relation id=\"1\"><member type=\"blob\" ref=\"1\"/></relation></osm>",
            &limits,
        )
        .unwrap_err();
        assert!(error.contains("type \"blob\""), "{error}");
    }
}

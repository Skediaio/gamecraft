//! The OpenStreetMap XML reader of the geodata importer (`super`): a streamed pull parser of
//! our own, for the `.osm` format (version 0.6), and nothing else. No dependency: OSM XML is
//! plain elements with attributes, and this reads exactly that.
//!
//! Read: `node`, `way` and `relation` elements with their `tag` children, a way's `nd`
//! references and a relation's `member` references, the file's `bounds` and `generator`.
//! Comments, processing instructions, DOCTYPE declarations and CDATA sections are skipped;
//! the five entities and numeric character references are decoded. Not read, and said so:
//! PBF (its header starts with a 0 length, not `<`).
//!
//! Hostile input: every name, value, list and count has a cap ([`OsmLimits`]), every number is
//! parsed and checked, and an error names the file, the line and the element. A node whose
//! coordinate is not a number is an error; a way that refers to a node the file does not
//! hold is skipped and counted, as is a relation that refers to a way it does not hold, so
//! one gap in an extract does not stop a map.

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
/// The most tags one element may hold.
pub const MAX_OSM_TAGS: usize = 256;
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

/// Reads an OpenStreetMap XML file from `input` (buffered): `file` names it in errors, which
/// say the line. A file that is not XML (a PBF starts with four zero bytes) is an error that
/// says how to convert it.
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
             PBF, the binary format; convert it first (for example osmium cat -f osm -o \
             extract.osm extract.osm.pbf)"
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

/// What the reader keeps while it runs.
#[derive(Default)]
struct State {
    out: OsmData,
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
        let error = |what: String| format!("line {line}: {what}");
        match name.as_str() {
            "osm" => {
                self.out.generator = attrs
                    .iter()
                    .find(|(k, _)| k == "generator")
                    .map(|(_, v)| v.clone());
            }
            "bounds" => {
                let value = |key: &str| coordinate_attr(&attrs, key).map_err(&error);
                self.out.bounds = Some([
                    value("minlat")?,
                    value("minlon")?,
                    value("maxlat")?,
                    value("maxlon")?,
                ]);
            }
            "node" => {
                if self.out.nodes.len() >= limits.nodes {
                    return Err(error(format!(
                        "the file holds more than {} nodes",
                        limits.nodes
                    )));
                }
                // An element without an id cannot be referred to: skipped and counted.
                let Ok(id) = number_attr(&attrs, "id") else {
                    self.out.dropped.without_id += 1;
                    return Ok(());
                };
                if self.node_ids.contains_key(&id) {
                    self.out.dropped.duplicate_ids += 1;
                    return Ok(());
                }
                let coordinate = |key: &str| match attrs.iter().find(|(k, _)| k == key) {
                    Some((_, text)) => parse_coordinate(text, key, id),
                    None => Err(format!("<node id=\"{id}\"> states no `{key}`")),
                };
                let lat = coordinate("lat").map_err(&error)?;
                let lon = coordinate("lon").map_err(&error)?;
                if lat.abs() > 90.0 {
                    return Err(error(format!(
                        "<node id=\"{id}\"> at line {line} has latitude {lat}, outside -90 to 90"
                    )));
                }
                if lon.abs() > 180.0 {
                    return Err(error(format!(
                        "<node id=\"{id}\"> at line {line} has longitude {lon}, outside -180 to \
                         180"
                    )));
                }
                self.node_ids.insert(id, self.out.nodes.len() as u32);
                self.out.nodes.push([lon, lat]);
            }
            "way" => {
                if self.out.ways.len() >= limits.ways {
                    return Err(error(format!(
                        "the file holds more than {} ways",
                        limits.ways
                    )));
                }
                let Ok(id) = number_attr(&attrs, "id") else {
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
            }
            "relation" => {
                if self.out.relations.len() >= limits.relations {
                    return Err(error(format!(
                        "the file holds more than {} relations",
                        limits.relations
                    )));
                }
                let Ok(id) = number_attr(&attrs, "id") else {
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
            }
            _ => {}
        }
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
                    "line {line}: `&{}` is not an entity XML defines",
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

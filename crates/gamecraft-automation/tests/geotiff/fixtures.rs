//! GeoTIFFs of a few hundred bytes, written by the tests themselves: the TIFF structure by
//! hand, with encoders for the three compressions the importer reads (none, LZW and Deflate)
//! and for the three ways a Deflate block is coded. No binary file is committed.

#![allow(dead_code)]

use std::collections::HashMap;

/// The sample format of a raster: BitsPerSample and SampleFormat together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sample {
    /// 16 bits, unsigned.
    U16,
    /// 16 bits, signed.
    I16,
    /// 32 bits, IEEE float.
    F32,
}

impl Sample {
    /// BitsPerSample.
    fn bits(self) -> u16 {
        match self {
            Sample::U16 | Sample::I16 => 16,
            Sample::F32 => 32,
        }
    }

    /// SampleFormat: 1 unsigned, 2 signed, 3 float.
    fn code(self) -> u16 {
        match self {
            Sample::U16 => 1,
            Sample::I16 => 2,
            Sample::F32 => 3,
        }
    }

    fn width(self) -> usize {
        usize::from(self.bits()) / 8
    }

    /// The name the importer answers.
    pub fn name(self) -> &'static str {
        match self {
            Sample::U16 => "u16",
            Sample::I16 => "i16",
            Sample::F32 => "f32",
        }
    }

    /// One sample's bytes in the file's byte order.
    fn write(self, value: f32, little: bool, out: &mut Vec<u8>) {
        let bytes = match self {
            Sample::U16 => (value as u16).to_le_bytes().to_vec(),
            Sample::I16 => (value as i16).to_le_bytes().to_vec(),
            Sample::F32 => value.to_le_bytes().to_vec(),
        };
        if little {
            out.extend_from_slice(&bytes);
        } else {
            out.extend(bytes.iter().rev());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None,
    Lzw,
    Deflate,
}

impl Compression {
    /// The Compression tag.
    fn code(self) -> u16 {
        match self {
            Compression::None => 1,
            Compression::Lzw => 5,
            Compression::Deflate => 8,
        }
    }

    /// The name the importer answers.
    pub fn name(self) -> &'static str {
        match self {
            Compression::None => "none",
            Compression::Lzw => "lzw",
            Compression::Deflate => "deflate",
        }
    }
}

/// How the Deflate blocks of a chunk are coded: stored (no codes), fixed Huffman codes or
/// dynamic ones over literals only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zlib {
    Stored,
    Fixed,
    Dynamic,
}

/// A raster and the tags that describe it.
#[derive(Clone, Debug)]
pub struct Raster {
    pub cols: usize,
    pub rows: usize,
    pub sample: Sample,
    pub compression: Compression,
    /// The Compression tag's own number, for the old Deflate code 32946 (`None` leaves
    /// `compression`'s).
    pub compression_code: Option<u16>,
    pub zlib: Zlib,
    /// The Predictor tag: 1 (none) or 2 (horizontal differences).
    pub predictor: u16,
    /// `Some((width, length))`: tiles; `None`: strips of `rows_per_strip` rows.
    pub tiles: Option<(usize, usize)>,
    pub rows_per_strip: usize,
    pub little_endian: bool,
    /// ModelPixelScale: (x, y, z).
    pub pixel_scale: Option<[f64; 3]>,
    /// GDAL_NODATA, as its text.
    pub nodata: Option<String>,
    /// GeoKeyDirectoryTag, header included.
    pub geo_keys: Vec<u16>,
    /// Write the SampleFormat tag (left out, TIFF says unsigned).
    pub sample_format_tag: bool,
    /// BitsPerSample and SampleFormat as the test states them, for rasters that are not
    /// plain (`None`: those of `sample`).
    pub bits: Option<u16>,
    pub sample_format: Option<u16>,
    pub samples_per_pixel: u16,
    pub photometric: u16,
    /// More tags, raw: (tag, type, the values' bytes in the file's order).
    pub extra: Vec<(u16, u16, Vec<u8>)>,
    /// Tags left out, whatever the raster says.
    pub omit: Vec<u16>,
    /// The chunks as the file holds them, coded by the test instead of `compression`.
    pub coded_chunks: Vec<Vec<u8>>,
}

impl Raster {
    /// A little-endian, uncompressed raster in one strip, without georeference.
    pub fn new(cols: usize, rows: usize, sample: Sample) -> Raster {
        Raster {
            cols,
            rows,
            sample,
            compression: Compression::None,
            compression_code: None,
            zlib: Zlib::Stored,
            predictor: 1,
            tiles: None,
            rows_per_strip: rows,
            little_endian: true,
            pixel_scale: None,
            nodata: None,
            geo_keys: Vec::new(),
            sample_format_tag: true,
            bits: None,
            sample_format: None,
            samples_per_pixel: 1,
            photometric: 1,
            extra: Vec::new(),
            omit: Vec::new(),
            coded_chunks: Vec::new(),
        }
    }

    /// The strips (rows from, rows in) or tiles (from column, from row) of the raster, in
    /// the order the file holds them: (column, row, width, height).
    fn chunks(&self) -> Vec<(usize, usize, usize, usize)> {
        match self.tiles {
            Some((tw, th)) => {
                let mut out = Vec::new();
                for ty in 0..self.rows.div_ceil(th) {
                    for tx in 0..self.cols.div_ceil(tw) {
                        out.push((tx * tw, ty * th, tw, th));
                    }
                }
                out
            }
            None => {
                let per = self.rows_per_strip.clamp(1, self.rows.max(1));
                (0..self.rows)
                    .step_by(per)
                    .map(|from| (0, from, self.cols, (from + per).min(self.rows) - from))
                    .collect()
            }
        }
    }

    /// A chunk at (column, row), `width` by `height` samples: zero past the raster's edge,
    /// the predictor applied to every line.
    fn chunk(
        &self,
        values: &[f32],
        column: usize,
        row: usize,
        width: usize,
        height: usize,
    ) -> Vec<u8> {
        let per = self.sample.width();
        let mut out = Vec::with_capacity(width * height * per);
        for line in 0..height {
            let mut bytes = Vec::with_capacity(width * per);
            for col in 0..width {
                let (c, r) = (column + col, row + line);
                let value = if r < self.rows && c < self.cols {
                    values[r * self.cols + c]
                } else {
                    0.0
                };
                self.sample.write(value, self.little_endian, &mut bytes);
            }
            if self.predictor == 2 {
                differences(&mut bytes, per, self.little_endian);
            }
            out.extend_from_slice(&bytes);
        }
        out
    }
}

/// A sample of `width` bytes as a number, in the file's byte order.
fn read_number(line: &[u8], at: usize, width: usize, little: bool) -> u32 {
    let b = &line[at..at + width];
    match (width, little) {
        (2, true) => u32::from(u16::from_le_bytes([b[0], b[1]])),
        (2, false) => u32::from(u16::from_be_bytes([b[0], b[1]])),
        (4, true) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
    }
}

/// Horizontal differencing in place: every sample becomes its difference with the sample
/// before it on the line (the first stays), wrapping at the sample's width.
fn differences(line: &mut [u8], width: usize, little: bool) {
    for i in (1..line.len() / width).rev() {
        let difference = read_number(line, i * width, width, little).wrapping_sub(read_number(
            line,
            (i - 1) * width,
            width,
            little,
        ));
        let b = &mut line[i * width..(i + 1) * width];
        match (width, little) {
            (2, true) => b.copy_from_slice(&(difference as u16).to_le_bytes()),
            (2, false) => b.copy_from_slice(&(difference as u16).to_be_bytes()),
            (4, true) => b.copy_from_slice(&difference.to_le_bytes()),
            _ => b.copy_from_slice(&difference.to_be_bytes()),
        }
    }
}

/// The GeoKeyDirectoryTag of keys that name their value in place (location 0, count 1).
pub fn geo_keys(entries: &[(u16, u16)]) -> Vec<u16> {
    let mut out = vec![1, 1, 0, entries.len() as u16];
    for (key, value) in entries {
        out.extend_from_slice(&[*key, 0, 1, *value]);
    }
    out
}

/// The keys of a projected CRS: ModelTypeProjected and a UTM zone's EPSG code.
pub const PROJECTED: [(u16, u16); 2] = [(1024, 1), (3072, 32631)];
/// The keys of a geographic CRS: ModelTypeGeographic and WGS 84.
pub const GEOGRAPHIC: [(u16, u16); 2] = [(1024, 2), (2048, 4326)];

pub const SHORT: u16 = 3;
pub const LONG: u16 = 4;
pub const ASCII: u16 = 2;
pub const DOUBLE: u16 = 12;

/// A tag: its id, its TIFF type and its values' bytes in the file's byte order.
struct Tag(u16, u16, Vec<u8>);

fn shorts(little: bool, values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        })
        .collect()
}

fn longs(little: bool, values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        })
        .collect()
}

fn doubles(little: bool, values: &[f64]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        })
        .collect()
}

/// The GeoTIFF of `raster` holding `values` (row-major). Its chunks follow the first IFD.
pub fn write(raster: &Raster, values: &[f32]) -> Vec<u8> {
    assert_eq!(values.len(), raster.cols * raster.rows);
    let little = raster.little_endian;
    let shapes = raster.chunks();
    let chunks: Vec<Vec<u8>> = if raster.coded_chunks.is_empty() {
        shapes
            .iter()
            .map(|&(c, r, w, h)| {
                let raw = raster.chunk(values, c, r, w, h);
                match raster.compression {
                    Compression::None => raw,
                    Compression::Lzw => lzw_encode(&raw),
                    Compression::Deflate => zlib_encode(&raw, raster.zlib),
                }
            })
            .collect()
    } else {
        assert_eq!(raster.coded_chunks.len(), shapes.len());
        raster.coded_chunks.clone()
    };
    let mut tags = vec![
        Tag(256, LONG, longs(little, &[raster.cols as u32])),
        Tag(257, LONG, longs(little, &[raster.rows as u32])),
        Tag(
            258,
            SHORT,
            shorts(
                little,
                &vec![
                    raster.bits.unwrap_or(raster.sample.bits());
                    usize::from(raster.samples_per_pixel)
                ],
            ),
        ),
        Tag(
            259,
            SHORT,
            shorts(
                little,
                &[raster.compression_code.unwrap_or(raster.compression.code())],
            ),
        ),
        Tag(262, SHORT, shorts(little, &[raster.photometric])),
        Tag(277, SHORT, shorts(little, &[raster.samples_per_pixel])),
        Tag(284, SHORT, shorts(little, &[1])),
    ];
    if raster.sample_format_tag {
        tags.push(Tag(
            339,
            SHORT,
            shorts(
                little,
                &vec![
                    raster.sample_format.unwrap_or(raster.sample.code());
                    usize::from(raster.samples_per_pixel)
                ],
            ),
        ));
    }
    if raster.predictor != 1 {
        tags.push(Tag(317, SHORT, shorts(little, &[raster.predictor])));
    }
    let (offsets_tag, counts_tag) = match raster.tiles {
        Some((tw, th)) => {
            tags.push(Tag(322, SHORT, shorts(little, &[tw as u16])));
            tags.push(Tag(323, SHORT, shorts(little, &[th as u16])));
            (324, 325)
        }
        None => {
            tags.push(Tag(
                278,
                LONG,
                longs(little, &[raster.rows_per_strip as u32]),
            ));
            (273, 279)
        }
    };
    // Filled in below, once the sizes are known.
    tags.push(Tag(
        offsets_tag,
        LONG,
        longs(little, &vec![0; chunks.len()]),
    ));
    tags.push(Tag(counts_tag, LONG, longs(little, &vec![0; chunks.len()])));
    if let Some(scale) = raster.pixel_scale {
        tags.push(Tag(33550, DOUBLE, doubles(little, &scale)));
    }
    if !raster.geo_keys.is_empty() {
        tags.push(Tag(34735, SHORT, shorts(little, &raster.geo_keys)));
    }
    if let Some(nodata) = &raster.nodata {
        tags.push(Tag(
            42113,
            ASCII,
            nodata.as_bytes().iter().copied().chain(Some(0)).collect(),
        ));
    }
    for (tag, ty, bytes) in &raster.extra {
        tags.push(Tag(*tag, *ty, bytes.clone()));
    }
    tags.retain(|t| !raster.omit.contains(&t.0));
    tags.sort_by_key(|t| t.0);

    // Everything before the chunks: the header, the IFD and the values that do not fit a
    // tag's four bytes.
    let ifd_bytes = 2 + 12 * tags.len() + 4;
    let outside: usize = tags
        .iter()
        .filter(|t| t.2.len() > 4)
        .map(|t| t.2.len())
        .sum();
    let mut data_at = 8 + ifd_bytes + outside;
    let mut offsets = Vec::new();
    for chunk in &chunks {
        offsets.push(data_at as u32);
        data_at += chunk.len();
    }
    for tag in &mut tags {
        if tag.0 == offsets_tag {
            tag.2 = longs(little, &offsets);
        } else if tag.0 == counts_tag {
            tag.2 = longs(
                little,
                &chunks.iter().map(|c| c.len() as u32).collect::<Vec<_>>(),
            );
        }
    }

    let mut out = Vec::new();
    out.extend_from_slice(if little { b"II" } else { b"MM" });
    out.extend_from_slice(&shorts(little, &[42]));
    out.extend_from_slice(&longs(little, &[8]));
    out.extend_from_slice(&shorts(little, &[tags.len() as u16]));
    let mut next = 8 + ifd_bytes;
    for tag in &tags {
        let mut field = [0u8; 4];
        if tag.2.len() <= 4 {
            field[..tag.2.len()].copy_from_slice(&tag.2);
        } else {
            field.copy_from_slice(&longs(little, &[next as u32])[..4]);
            next += tag.2.len();
        }
        let numbers = match tag.1 {
            SHORT => tag.2.len() / 2,
            LONG => tag.2.len() / 4,
            DOUBLE => tag.2.len() / 8,
            _ => tag.2.len(),
        };
        out.extend_from_slice(&shorts(little, &[tag.0, tag.1]));
        out.extend_from_slice(&longs(little, &[numbers as u32]));
        out.extend_from_slice(&field);
    }
    out.extend_from_slice(&longs(little, &[0]));
    for tag in &tags {
        if tag.2.len() > 4 {
            out.extend_from_slice(&tag.2);
        }
    }
    // An assertion of test code, so one that `cargo test --release` keeps too.
    assert_eq!(out.len(), 8 + ifd_bytes + outside);
    for chunk in &chunks {
        out.extend_from_slice(chunk);
    }
    out
}

/// A most-significant-bit-first bit writer (TIFF LZW).
struct Msb {
    out: Vec<u8>,
    held: u32,
    bits: u32,
}

impl Msb {
    fn push(&mut self, code: u32, width: u32) {
        self.held = (self.held << width) | code;
        self.bits += width;
        while self.bits >= 8 {
            self.out.push((self.held >> (self.bits - 8)) as u8);
            self.bits -= 8;
        }
        self.held &= (1 << self.bits) - 1;
    }

    fn flush(&mut self) {
        if self.bits > 0 {
            self.out.push((self.held << (8 - self.bits)) as u8);
            (self.held, self.bits) = (0, 0);
        }
    }
}

const CLEAR: u16 = 256;
const EOI: u16 = 257;
/// The next code to add at which the encoder's codes grow a bit: the decoder, one entry
/// behind, grows its reading at 511, 1023 and 2047 (the early change of TIFF and GIF).
const GROWS: [u16; 3] = [512, 1024, 2048];
/// The decoder's thresholds, in the encoder's terms: after the last code the decoder adds an
/// entry too, so the end code may need the wider code already.
const GROWS_OF_READER: [u16; 3] = [511, 1023, 2047];
/// The code at which the table is dropped and starts again, as libtiff does.
const FULL: u16 = 4094;

/// LZW as TIFF 6.0 section 13 codes it: codes of 9 to 12 bits, most significant bit first,
/// starting with Clear and ending with EOI.
pub fn lzw_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Msb {
        out: Vec::new(),
        held: 0,
        bits: 0,
    };
    let mut table: HashMap<(u16, u8), u16> = HashMap::new();
    let (mut next, mut width) = (258u16, 9u32);
    out.push(u32::from(CLEAR), width);
    let Some(&first) = data.first() else {
        out.push(u32::from(EOI), width);
        out.flush();
        return out.out;
    };
    // The running string, as the code of its longest prefix that is in the table.
    let mut running = u16::from(first);
    for &byte in &data[1..] {
        if let Some(&longer) = table.get(&(running, byte)) {
            running = longer;
            continue;
        }
        out.push(u32::from(running), width);
        table.insert((running, byte), next);
        next += 1;
        if GROWS.contains(&next) {
            width += 1;
        }
        if next == FULL {
            out.push(u32::from(CLEAR), width);
            table.clear();
            next = 258;
            width = 9;
        }
        running = u16::from(byte);
    }
    out.push(u32::from(running), width);
    if GROWS_OF_READER.contains(&next) {
        width += 1;
    }
    out.push(u32::from(EOI), width);
    out.flush();
    out.out
}

/// A least-significant-bit-first bit writer (Deflate).
struct Lsb {
    out: Vec<u8>,
    held: u32,
    bits: u32,
}

impl Lsb {
    fn push(&mut self, value: u32, width: u32) {
        self.held |= value << self.bits;
        self.bits += width;
        while self.bits >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.bits -= 8;
        }
    }

    /// A Huffman code, which is written most significant bit first.
    fn code(&mut self, code: u32, width: u32) {
        let mut reversed = 0u32;
        for i in 0..width {
            reversed |= ((code >> i) & 1) << (width - 1 - i);
        }
        self.push(reversed, width);
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.out.push(self.held as u8);
            (self.held, self.bits) = (0, 0);
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn zlib_header() -> Vec<u8> {
    vec![0x78, 0x01]
}

/// `data` as a zlib stream (RFC 1950) around Deflate blocks (RFC 1951) coded the given way.
pub fn zlib_encode(data: &[u8], how: Zlib) -> Vec<u8> {
    match how {
        Zlib::Stored => zlib_stored(data),
        Zlib::Fixed => zlib_fixed(&data.iter().copied().map(Tok::Lit).collect::<Vec<_>>()).0,
        Zlib::Dynamic => zlib_dynamic(&data.iter().copied().map(Tok::Lit).collect::<Vec<_>>()).0,
    }
}

/// `data` in stored blocks.
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = zlib_header();
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    let mut rest = data;
    while !rest.is_empty() {
        let n = rest.len().min(65535);
        let (block, tail) = rest.split_at(n);
        rest = tail;
        out.push(u8::from(rest.is_empty()));
        let len = n as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// What a Deflate block holds: a literal byte, or a match of `length` bytes `distance` back.
#[derive(Clone, Copy, Debug)]
pub enum Tok {
    Lit(u8),
    Match { length: usize, distance: usize },
}

/// What the tokens expand to.
fn expand(tokens: &[Tok]) -> Vec<u8> {
    let mut data = Vec::new();
    for token in tokens {
        match *token {
            Tok::Lit(byte) => data.push(byte),
            Tok::Match { length, distance } => {
                assert!(distance <= data.len() && distance > 0);
                for _ in 0..length {
                    let byte = data[data.len() - distance];
                    data.push(byte);
                }
            }
        }
    }
    data
}

/// `tokens` in one final block with fixed Huffman codes: (the zlib stream, what it expands
/// to).
pub fn zlib_fixed(tokens: &[Tok]) -> (Vec<u8>, Vec<u8>) {
    let mut bits = Lsb {
        out: Vec::new(),
        held: 0,
        bits: 0,
    };
    bits.push(1, 1);
    bits.push(1, 2);
    for token in tokens {
        match *token {
            Tok::Lit(byte) => fixed_code(&mut bits, u16::from(byte)),
            Tok::Match { length, distance } => {
                let (symbol, extra_bits, extra) = length_code(length);
                fixed_code(&mut bits, symbol);
                bits.push(extra, extra_bits);
                let (symbol, extra_bits, extra) = distance_code(distance);
                fixed_distance_code(&mut bits, symbol);
                bits.push(extra, extra_bits);
            }
        }
    }
    fixed_code(&mut bits, 256);
    bits.align();
    let mut out = zlib_header();
    out.extend_from_slice(&bits.out);
    let data = expand(tokens);
    out.extend_from_slice(&adler32(&data).to_be_bytes());
    (out, data)
}

/// A literal/length symbol's fixed code.
fn fixed_code(bits: &mut Lsb, symbol: u16) {
    let (code, width) = if symbol < 144 {
        (0x30 + u32::from(symbol), 8)
    } else if symbol < 256 {
        (0x190 + u32::from(symbol) - 144, 9)
    } else if symbol < 280 {
        (u32::from(symbol) - 256, 7)
    } else {
        (0xc0 + u32::from(symbol) - 280, 8)
    };
    bits.code(code, width);
}

/// A distance symbol's fixed code: its own number in five bits.
fn fixed_distance_code(bits: &mut Lsb, symbol: u16) {
    bits.code(u32::from(symbol), 5);
}

/// (code, extra bits, the extra value) of a match length.
fn length_code(length: usize) -> (u16, u32, u32) {
    const BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    let best = BASE.iter().rposition(|&base| base <= length).unwrap();
    (257 + best as u16, EXTRA[best], (length - BASE[best]) as u32)
}

/// (code, extra bits, the extra value) of a match distance.
fn distance_code(distance: usize) -> (u16, u32, u32) {
    const BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const EXTRA: [u32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    let best = BASE.iter().rposition(|&base| base <= distance).unwrap();
    (best as u16, EXTRA[best], (distance - BASE[best]) as u32)
}

/// The code lengths of a complete code over the symbols that are used, all as short as each
/// other: the first `2^(l+1) - k` used symbols (in symbol order) get `l = floor(log2 k)` bits,
/// the rest `l + 1`. One used symbol gets a code of one bit.
fn balanced(used: &[bool]) -> Vec<u8> {
    let k = used.iter().filter(|u| **u).count();
    let mut lengths = vec![0u8; used.len()];
    if k == 0 {
        return lengths;
    }
    if k == 1 {
        let only = used.iter().position(|u| *u).unwrap();
        lengths[only] = 1;
        return lengths;
    }
    let l = k.ilog2();
    let few = (1usize << (l + 1)) - k;
    let mut seen = 0;
    for (symbol, is_used) in used.iter().enumerate() {
        if *is_used {
            lengths[symbol] = if seen < few { l as u8 } else { l as u8 + 1 };
            seen += 1;
        }
    }
    lengths
}

/// Canonical codes (RFC 1951 section 3.2.2) of code lengths: (code, width) a symbol.
fn canonical(lengths: &[u8]) -> Vec<(u32, u32)> {
    let mut codes = vec![(0u32, 0u32); lengths.len()];
    let mut code = 0u32;
    for width in 1..=15u32 {
        for (symbol, &length) in lengths.iter().enumerate() {
            if u32::from(length) == width {
                codes[symbol] = (code, width);
                code += 1;
            }
        }
        code <<= 1;
    }
    codes
}

/// `tokens` in one final block with dynamic Huffman codes: (the zlib stream, what it expands
/// to). Every length is spelled out by the run codes 16, 17 and 18 where they apply.
pub fn zlib_dynamic(tokens: &[Tok]) -> (Vec<u8>, Vec<u8>) {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut lit_used = vec![false; 286];
    let mut dist_used = vec![false; 30];
    lit_used[256] = true;
    for token in tokens {
        if let Tok::Match { length, distance } = *token {
            lit_used[usize::from(length_code(length).0)] = true;
            dist_used[usize::from(distance_code(distance).0)] = true;
        }
    }
    for token in tokens {
        if let Tok::Lit(byte) = *token {
            lit_used[usize::from(byte)] = true;
        }
    }
    let lit_lengths = balanced(&lit_used);
    // As zlib writes it: a block without matches still has one distance code, of one bit.
    let dist_lengths = if dist_used.iter().any(|used| *used) {
        balanced(&dist_used)
    } else {
        vec![
            1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0,
        ]
    };
    let all: Vec<u8> = lit_lengths
        .iter()
        .chain(dist_lengths.iter())
        .copied()
        .collect();
    // (symbol, extra bits, the extra value)
    let mut sequence: Vec<(u16, u32, u32)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let value = all[i];
        let mut run = 1;
        while i + run < all.len() && all[i + run] == value {
            run += 1;
        }
        i += run;
        let mut left = run;
        if value == 0 {
            while left >= 11 {
                let n = left.min(138);
                sequence.push((18, 7, (n - 11) as u32));
                left -= n;
            }
            while left >= 3 {
                let n = left.min(10);
                sequence.push((17, 3, (n - 3) as u32));
                left -= n;
            }
        } else {
            sequence.push((value.into(), 0, 0));
            left -= 1;
            while left >= 3 {
                let n = left.min(6);
                sequence.push((16, 2, (n - 3) as u32));
                left -= n;
            }
        }
        for _ in 0..left {
            sequence.push((value.into(), 0, 0));
        }
    }
    let mut cl_used = vec![false; 19];
    for (symbol, _, _) in &sequence {
        cl_used[usize::from(*symbol)] = true;
    }
    let cl_lengths = balanced(&cl_used);
    let cl_codes = canonical(&cl_lengths);
    let hclen = ORDER
        .iter()
        .rposition(|&s| cl_lengths[s] != 0)
        .map_or(4, |at| (at + 1).max(4));

    let mut bits = Lsb {
        out: Vec::new(),
        held: 0,
        bits: 0,
    };
    bits.push(1, 1);
    bits.push(2, 2);
    bits.push(286 - 257, 5);
    bits.push(30 - 1, 5);
    bits.push((hclen - 4) as u32, 4);
    for &symbol in ORDER.iter().take(hclen) {
        bits.push(u32::from(cl_lengths[symbol]), 3);
    }
    for (symbol, extra_bits, extra) in &sequence {
        let (code, width) = cl_codes[usize::from(*symbol)];
        bits.code(code, width);
        bits.push(*extra, *extra_bits);
    }
    let lit_codes = canonical(&lit_lengths);
    let dist_codes = canonical(&dist_lengths);
    for token in tokens {
        match *token {
            Tok::Lit(byte) => {
                let (code, width) = lit_codes[usize::from(byte)];
                bits.code(code, width);
            }
            Tok::Match { length, distance } => {
                let (symbol, extra_bits, extra) = length_code(length);
                let (code, width) = lit_codes[usize::from(symbol)];
                bits.code(code, width);
                bits.push(extra, extra_bits);
                let (symbol, extra_bits, extra) = distance_code(distance);
                let (code, width) = dist_codes[usize::from(symbol)];
                bits.code(code, width);
                bits.push(extra, extra_bits);
            }
        }
    }
    let (code, width) = lit_codes[256];
    bits.code(code, width);
    bits.align();
    let mut out = zlib_header();
    out.extend_from_slice(&bits.out);
    let data = expand(tokens);
    out.extend_from_slice(&adler32(&data).to_be_bytes());
    (out, data)
}

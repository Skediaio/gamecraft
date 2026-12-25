//! The images of a map's sheet on their way to the GPU (`docs/design/map.md`, *What a frame
//! costs*). A sheet can be 8192 pixels wide and tall: read, halved into its mips and uploaded
//! in one frame it held the window for a second. Here the reading and the mips are an
//! [`ImageWork`], done in steps of about a millisecond: by a thread of its own where there are
//! threads, and between the frames on a page ([`Pace::Frame`]). What is read is uploaded in
//! portions of at most [`MAX_FRAME_BYTES`] a frame. A picture waits for all of it
//! ([`Pace::Whole`]), so it shows the same as ever.
//!
//! An image's size is read from its header, so a map is laid out before its image is there.
//! An image that turns out to be broken has no size from then on, which is what the map says
//! of a file it cannot read.

use crate::model::{self, Rgba};
use crate::sprites::{self, BoxFilter, Sprites};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use web_time::Instant;

/// The most bytes of sheets' images a frame uploads: some milliseconds of copying, and a sheet
/// of 8192 x 8192 pixels with its mips in 43 frames.
pub(crate) const MAX_FRAME_BYTES: u64 = 8 * 1024 * 1024;
/// How long a frame on a page works at an image, milliseconds, and one step more: what a frame
/// of loading takes for the plants.
const SLICE_MS: f64 = 12.0;
/// Images in the works at a time, read or waiting for their upload: each is held whole.
const MAX_IN_WORK: usize = 4;
/// Pixels a step reads, and pixels of a mip a step makes: about a millisecond each.
const READ_PIXELS: u32 = 65_536;
const MIP_PIXELS: u32 = 16_384;

/// How far [`MapImages::advance`] goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pace {
    /// A frame of a window: what is ready is uploaded, at most [`MAX_FRAME_BYTES`]. `slice`:
    /// where there is no thread for it, the frame works at the images itself for [`SLICE_MS`].
    Frame { slice: bool },
    /// Until every image asked for is on the GPU, or cannot be: a picture. Native only, as a
    /// picture's pixels are.
    #[cfg(not(target_arch = "wasm32"))]
    Whole,
}

/// A file on its way to a reader, shared without a copy.
#[derive(Clone)]
struct File(Arc<Vec<u8>>);

impl AsRef<[u8]> for File {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// What a step of the work on an image gave.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    /// Nothing yet: there is more to do.
    More,
    /// The next level: the image, then each mip.
    Level(Arc<Rgba>),
    /// The image cannot be read, and why.
    Failed(String),
    /// Every level was given.
    Done,
}

/// The work of reading an image and halving it into its mips, a step at a time.
struct ImageWork {
    at: At,
}

/// Where the work is.
enum At {
    /// Nothing done yet: the file's bytes.
    Begin(File),
    /// Rows of a PNG are read.
    Rows(Box<Rows>),
    /// The file is one that is read whole, in one step: a JPEG, or a PNG that is interlaced,
    /// animated or of 16 bits a channel. Also one whose rows broke off, for the error a read
    /// of the whole gives.
    Whole(File),
    /// A level is halved: its rows made so far.
    Halving {
        filter: Box<BoxFilter>,
        from: Arc<Rgba>,
        rows: u32,
        pixels: Vec<u8>,
    },
    Over,
}

impl ImageWork {
    fn new(file: File) -> ImageWork {
        ImageWork {
            at: At::Begin(file),
        }
    }

    /// Does the next step.
    fn step(&mut self) -> Step {
        match std::mem::replace(&mut self.at, At::Over) {
            At::Begin(bytes) => {
                self.at = match Rows::of(&bytes) {
                    Some(rows) => At::Rows(Box::new(rows)),
                    None => At::Whole(bytes),
                };
                Step::More
            }
            At::Rows(mut rows) => match rows.read_some() {
                Some(false) => {
                    self.at = At::Rows(rows);
                    Step::More
                }
                Some(true) => self.level(rows.image(), None),
                None => {
                    self.at = At::Whole(rows.bytes);
                    Step::More
                }
            },
            At::Whole(bytes) => match model::decode_image(bytes.as_ref()) {
                Ok(image) => self.level(image, None),
                Err(why) => Step::Failed(why),
            },
            At::Halving {
                filter,
                from,
                rows,
                mut pixels,
            } => {
                let (width, height) = (from.width / 2, from.height / 2);
                let end = (MIP_PIXELS / width.max(1))
                    .max(1)
                    .saturating_add(rows)
                    .min(height);
                filter.downsample_rows(&from, rows..end, &mut pixels);
                if end < height {
                    self.at = At::Halving {
                        filter,
                        from,
                        rows: end,
                        pixels,
                    };
                    return Step::More;
                }
                let mip = Rgba {
                    width,
                    height,
                    pixels,
                };
                self.level(mip, Some(filter))
            }
            At::Over => Step::Done,
        }
    }

    /// A level is made: it is given, and the next is to be made from it, down to the first
    /// whose shorter side is one pixel.
    fn level(&mut self, image: Rgba, filter: Option<Box<BoxFilter>>) -> Step {
        let image = Arc::new(image);
        if image.width.min(image.height) > 1 {
            let bytes = (image.width / 2) as usize * (image.height / 2) as usize * 4;
            self.at = At::Halving {
                filter: filter.unwrap_or_else(|| Box::new(BoxFilter::new())),
                from: image.clone(),
                rows: 0,
                pixels: Vec::with_capacity(bytes),
            };
        }
        Step::Level(image)
    }
}

/// A PNG read row by row.
struct Rows {
    reader: png::Reader<std::io::Cursor<File>>,
    /// The file, for a read of the whole should the rows break off.
    bytes: File,
    color: png::ColorType,
    width: u32,
    height: u32,
    read: u32,
    pixels: Vec<u8>,
}

impl Rows {
    /// `None` for a file that is not a PNG whose rows come one after the other, eight bits a
    /// channel once its palette is looked up.
    fn of(bytes: &File) -> Option<Rows> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes.clone()));
        decoder.set_transformations(png::Transformations::EXPAND);
        decoder.set_ignore_text_chunk(true);
        let reader = decoder.read_info().ok()?;
        let info = reader.info();
        let (width, height) = info.size();
        let side = 1..=model::MAX_TEXTURE_SIDE;
        if info.interlaced
            || info.animation_control.is_some()
            || !(side.contains(&width) && side.contains(&height))
        {
            return None;
        }
        let (color, depth) = reader.output_color_type();
        if depth != png::BitDepth::Eight || color == png::ColorType::Indexed {
            return None;
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(width as usize * height as usize * 4)
            .ok()?;
        Some(Rows {
            reader,
            bytes: bytes.clone(),
            color,
            width,
            height,
            read: 0,
            pixels,
        })
    }

    /// Reads some rows: whether they were the last, or `None` when the file breaks off.
    fn read_some(&mut self) -> Option<bool> {
        let rows = (READ_PIXELS / self.width.max(1)).max(1);
        for _ in 0..rows {
            if self.read == self.height {
                break;
            }
            let row = self.reader.next_row().ok()??;
            let data = row.data();
            match self.color {
                png::ColorType::Rgba => self.pixels.extend_from_slice(data),
                png::ColorType::Rgb => {
                    for [r, g, b] in data.as_chunks::<3>().0 {
                        self.pixels.extend_from_slice(&[*r, *g, *b, 255]);
                    }
                }
                png::ColorType::GrayscaleAlpha => {
                    for [v, a] in data.as_chunks::<2>().0 {
                        self.pixels.extend_from_slice(&[*v, *v, *v, *a]);
                    }
                }
                png::ColorType::Grayscale => {
                    for v in data {
                        self.pixels.extend_from_slice(&[*v, *v, *v, 255]);
                    }
                }
                png::ColorType::Indexed => return None,
            }
            self.read += 1;
        }
        let done = self.read == self.height;
        let whole = self.width as usize * self.height as usize * 4;
        (!done || self.pixels.len() == whole).then_some(done)
    }

    fn image(self) -> Rgba {
        Rgba {
            width: self.width,
            height: self.height,
            pixels: self.pixels,
        }
    }
}

/// Who does an image's work.
enum Worker {
    /// A thread of its own. It is told to stop when the image is let go and ends within a
    /// step; nobody waits for it, since the step can be the read of a whole JPEG and a frame
    /// would stand still for it. It holds nothing but the image.
    #[cfg(not(target_arch = "wasm32"))]
    Thread {
        steps: std::sync::mpsc::Receiver<Step>,
        stop: Arc<std::sync::atomic::AtomicBool>,
    },
    /// The frames, a slice each.
    Frames(ImageWork),
}

impl Worker {
    /// `threads`: a thread does it, where one can be had.
    fn begin(file: File, threads: bool) -> Worker {
        #[cfg(not(target_arch = "wasm32"))]
        if threads {
            use std::sync::atomic::{AtomicBool, Ordering};
            let (send, steps) = std::sync::mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let (mut work, told) = (ImageWork::new(file.clone()), stop.clone());
            let thread = std::thread::Builder::new()
                .name("gamecraft-map".to_string())
                .spawn(move || {
                    while !told.load(Ordering::Relaxed) {
                        let step = work.step();
                        let last = matches!(step, Step::Failed(_) | Step::Done);
                        if step != Step::More && send.send(step).is_err() || last {
                            break;
                        }
                    }
                });
            if thread.is_ok() {
                return Worker::Thread { steps, stop };
            }
        }
        let _ = threads;
        Worker::Frames(ImageWork::new(file))
    }

    /// The next step that gave something, or [`Step::More`] when there is none now. `wait`:
    /// it is waited for. `more` says whether the frame has time left to work.
    fn next(&mut self, wait: bool, more: &mut dyn FnMut() -> bool) -> Step {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Worker::Thread { steps, .. } => {
                use std::sync::mpsc::TryRecvError;
                let ended = || Step::Failed("its reading ended early".to_string());
                if wait {
                    return steps.recv().unwrap_or_else(|_| ended());
                }
                match steps.try_recv() {
                    Ok(step) => step,
                    Err(TryRecvError::Empty) => Step::More,
                    Err(TryRecvError::Disconnected) => ended(),
                }
            }
            Worker::Frames(work) => {
                while wait || more() {
                    let step = work.step();
                    if step != Step::More {
                        return step;
                    }
                }
                Step::More
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Worker {
    fn drop(&mut self) {
        if let Worker::Thread { stop, .. } = self {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Where an image is on its way.
enum State {
    /// Its header was read and nobody asked for more.
    Sized,
    /// It waits for its turn.
    Asked,
    /// Its file is copied for the worker, a portion a frame: one of 100 MiB takes longer than
    /// a frame has.
    Copied(Vec<u8>),
    /// It is read and halved, and what is made is uploaded meanwhile.
    Works(Worker),
    /// Every level is made; the last are still to be uploaded.
    Made,
    /// It is on the GPU, bound for the sprites.
    There(wgpu::BindGroup),
    /// It cannot be drawn.
    Failed,
}

struct Image {
    size: (u32, u32),
    state: State,
    texture: Option<wgpu::Texture>,
    /// The levels made and not uploaded yet, the next first, with its number, and the rows of
    /// the first that were.
    levels: VecDeque<(u32, Arc<Rgba>)>,
    made: u32,
    rows: u32,
}

impl Image {
    fn of(size: (u32, u32), state: State) -> Image {
        Image {
            size,
            state,
            texture: None,
            levels: VecDeque::new(),
            made: 0,
            rows: 0,
        }
    }

    fn fail(&mut self) {
        *self = Image::of(self.size, State::Failed);
    }

    /// Whether its pixels are held in memory now.
    fn in_work(&self) -> bool {
        matches!(self.state, State::Copied(_) | State::Works(_) | State::Made)
    }
}

/// The device images are uploaded to, and the layout they are bound with.
pub(crate) struct Target<'a> {
    pub(crate) device: &'a wgpu::Device,
    pub(crate) queue: &'a wgpu::Queue,
    pub(crate) sprites: &'a Sprites,
}

/// The images of maps' sheets, by their path inside a pack's `assets/` folder.
pub(crate) struct MapImages {
    images: BTreeMap<String, Image>,
    /// The images asked for, in that order: they are read in it.
    asked: VecDeque<String>,
    threads: bool,
    uploaded_bytes: u64,
    /// Grows when what can be drawn of the images changes: one is there, or cannot be, or
    /// was let go.
    revision: u64,
}

impl Default for MapImages {
    fn default() -> MapImages {
        MapImages {
            images: BTreeMap::new(),
            asked: VecDeque::new(),
            threads: cfg!(not(target_arch = "wasm32")),
            uploaded_bytes: 0,
            revision: 0,
        }
    }
}

impl MapImages {
    /// Bytes uploaded since it was made.
    pub(crate) fn uploaded_bytes(&self) -> u64 {
        self.uploaded_bytes
    }

    /// Changes whenever what can be drawn of the images does.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// The size of `path`'s image, from its header; `None` when its file was not handed over
    /// or cannot be read.
    pub(crate) fn size_of(
        &mut self,
        path: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<(u32, u32)> {
        if let Some(known) = self.known_size(path) {
            return known;
        }
        let (size, state) = match model::image_dimensions(files.get(path)?) {
            Ok(size) => (size, State::Sized),
            Err(_) => ((0, 0), State::Failed),
        };
        let known = matches!(state, State::Sized).then_some(size);
        self.images.insert(path.to_string(), Image::of(size, state));
        known
    }

    /// Asks for `path`'s image: it is on its way from the next [`Self::advance`] on. One that
    /// is, or whose file is not there, stays as it is.
    pub(crate) fn ask(&mut self, path: &str, files: &BTreeMap<String, Vec<u8>>) {
        if self.size_of(path, files).is_none() {
            return;
        }
        if let Some(image) = self.images.get_mut(path)
            && matches!(image.state, State::Sized)
        {
            image.state = State::Asked;
            self.asked.push_back(path.to_string());
        }
    }

    /// The size of `path`'s image when it was asked for: inside, `None` for a broken one.
    pub(crate) fn known_size(&self, path: &str) -> Option<Option<(u32, u32)>> {
        let image = self.images.get(path)?;
        Some((!matches!(image.state, State::Failed)).then_some(image.size))
    }

    /// The bind group of `path`'s image, once all of it is on the GPU.
    pub(crate) fn there(&self, path: &str) -> Option<&wgpu::BindGroup> {
        match &self.images.get(path)?.state {
            State::There(group) => Some(group),
            _ => None,
        }
    }

    /// How many of the images asked for are there, and how many are on their way.
    pub(crate) fn progress(&self) -> (u64, u64) {
        let count = |is: fn(&State) -> bool| {
            self.images
                .values()
                .filter(|image| is(&image.state))
                .count() as u64
        };
        (
            count(|state| matches!(state, State::There(_))),
            count(|state| !matches!(state, State::Sized | State::There(_) | State::Failed)),
        )
    }

    /// Forgets `path` (its file changed): it is read again when asked for.
    pub(crate) fn forget(&mut self, path: &str) {
        self.keep(|known| known != path);
    }

    /// Lets go of the images `kept` does not name.
    pub(crate) fn keep(&mut self, kept: impl Fn(&str) -> bool) {
        let before = self.images.len();
        self.images.retain(|path, _| kept(path));
        self.asked.retain(|path| kept(path));
        if self.images.len() != before {
            self.revision += 1;
        }
    }

    /// Takes the images asked for a frame further, or all the way.
    pub(crate) fn advance(
        &mut self,
        pace: Pace,
        files: &BTreeMap<String, Vec<u8>>,
        target: &Target<'_>,
    ) {
        let (whole, slice) = match pace {
            Pace::Frame { slice } => (false, slice),
            #[cfg(not(target_arch = "wasm32"))]
            Pace::Whole => (true, true),
        };
        let clock = Instant::now();
        let mut more = || slice && clock.elapsed().as_secs_f64() * 1000.0 < SLICE_MS;
        let mut left = if whole { u64::MAX } else { MAX_FRAME_BYTES };
        loop {
            self.begin_some(files);
            for (path, image) in &mut self.images {
                if image.copy(files.get(path), whole, self.threads)
                    || image.take_steps(whole, &mut more)
                {
                    self.revision += 1;
                }
            }
            for image in self.images.values_mut() {
                let sent = image.upload(target, left);
                left = left.saturating_sub(sent);
                self.uploaded_bytes = self.uploaded_bytes.saturating_add(sent);
                if matches!(image.state, State::Made)
                    && image.levels.is_empty()
                    && let Some(texture) = &image.texture
                {
                    let group = target.sprites.bind_whole(target.device, texture);
                    image.state = State::There(group);
                    self.revision += 1;
                }
            }
            // Whole: each round takes the images in the works to their end, and begins others.
            if !whole || self.asked.is_empty() {
                break;
            }
        }
    }

    /// Begins the images whose turn it is.
    fn begin_some(&mut self, files: &BTreeMap<String, Vec<u8>>) {
        let mut works = self.images.values().filter(|image| image.in_work()).count();
        while works < MAX_IN_WORK
            && let Some(path) = self.asked.pop_front()
        {
            let Some(image) = self.images.get_mut(&path) else {
                continue;
            };
            image.state = State::Copied(Vec::with_capacity(files.get(&path).map_or(0, Vec::len)));
            works += 1;
        }
    }
}

impl Image {
    /// Copies some of its `file`, or the `whole` of what is left, and gives it to a worker
    /// when all of it is; whether it turned out that there is none.
    fn copy(&mut self, file: Option<&Vec<u8>>, whole: bool, threads: bool) -> bool {
        let State::Copied(copy) = &mut self.state else {
            return false;
        };
        let Some(left) = file.and_then(|file| file.get(copy.len()..)) else {
            self.fail();
            return true;
        };
        let portion = if whole {
            left.len()
        } else {
            MAX_FRAME_BYTES as usize
        };
        copy.extend_from_slice(left.get(..portion).unwrap_or(left));
        if portion >= left.len() {
            let file = File(Arc::new(std::mem::take(copy)));
            self.state = State::Works(Worker::begin(file, threads));
        }
        false
    }

    /// Takes what its worker made; whether it turned out that it cannot be drawn.
    fn take_steps(&mut self, wait: bool, more: &mut dyn FnMut() -> bool) -> bool {
        while let State::Works(worker) = &mut self.state {
            match worker.next(wait, more) {
                Step::More => break,
                Step::Level(level) => {
                    if self.made == 0 && (level.width, level.height) != self.size {
                        self.fail();
                        return true;
                    }
                    self.levels.push_back((self.made, level));
                    self.made += 1;
                }
                Step::Failed(_) => {
                    self.fail();
                    return true;
                }
                Step::Done => self.state = State::Made,
            }
        }
        false
    }

    /// Uploads rows of the levels made, at most `limit` bytes and whole rows; the bytes sent.
    fn upload(&mut self, target: &Target<'_>, limit: u64) -> u64 {
        let mut sent = 0;
        while let Some((number, level)) = self.levels.front() {
            let row = u64::from(level.width.max(1)) * 4;
            let rows = (limit.saturating_sub(sent) / row)
                .min(u64::from(level.height.saturating_sub(self.rows)));
            let end = self
                .rows
                .saturating_add(u32::try_from(rows).unwrap_or(u32::MAX));
            if end > self.rows {
                // A part of a level is written into a texture that holds nothing yet, so the
                // rest of the level is cleared first: as an attachment that costs the GPU
                // nothing, and without it a copy of zeros as large as the level.
                let texture = self.texture.get_or_insert_with(|| {
                    sprites::image_texture(
                        target.device,
                        self.size,
                        wgpu::TextureUsages::RENDER_ATTACHMENT,
                    )
                });
                sent += sprites::write_rows(target.queue, texture, *number, level, self.rows..end);
                self.rows = end;
            }
            if self.rows < level.height {
                break;
            }
            self.rows = 0;
            if let Some((_, level)) = self.levels.pop_front() {
                let_go(level);
            }
        }
        sent
    }
}

/// Frees a level that was uploaded: a large one on a thread, since giving back 256 MiB takes
/// longer than a frame has.
fn let_go(level: Arc<Rgba>) {
    #[cfg(not(target_arch = "wasm32"))]
    if level.pixels.len() as u64 > MAX_FRAME_BYTES {
        let _ = std::thread::Builder::new()
            .name("gamecraft-map".to_string())
            .spawn(move || drop(level));
        return;
    }
    drop(level);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(bytes: &[u8]) -> File {
        File(Arc::new(bytes.to_vec()))
    }

    /// Everything the work on `bytes` gives.
    fn levels(bytes: &[u8]) -> Result<Vec<Arc<Rgba>>, String> {
        let mut work = ImageWork::new(file(bytes));
        let mut levels = Vec::new();
        for _ in 0..1_000_000 {
            match work.step() {
                Step::More => {}
                Step::Level(level) => levels.push(level),
                Step::Failed(why) => return Err(why),
                Step::Done => return Ok(levels),
            }
        }
        panic!("the work does not end");
    }

    fn png_of(width: u32, height: u32, color: png::ColorType, depth: png::BitDepth) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if color == png::ColorType::Indexed {
            encoder.set_palette((0..48).map(|v| v * 5).collect::<Vec<u8>>());
            encoder.set_trns(vec![0, 90, 200]);
        }
        let row = color.samples() * width as usize * depth as usize / 8;
        let limit = if color == png::ColorType::Indexed {
            16
        } else {
            256
        };
        let data: Vec<u8> = (0..row * height as usize)
            .map(|i| (i * 37 % 251 % limit) as u8)
            .collect();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn an_image_read_in_steps_is_the_image_read_at_once() {
        use png::{BitDepth::*, ColorType::*};
        for (color, depth, in_rows) in [
            (Rgba, Eight, true),
            (Rgb, Eight, true),
            (Grayscale, Eight, true),
            (GrayscaleAlpha, Eight, true),
            (Indexed, Eight, true),
            (Rgb, Sixteen, false),
        ] {
            let bytes = png_of(501, 203, color, depth);
            assert_eq!(Rows::of(&file(&bytes)).is_some(), in_rows);
            let levels = levels(&bytes).unwrap();
            let once = model::decode_image(&bytes).unwrap();
            assert_eq!(*levels[0], once, "{color:?} {depth:?}");
            assert_eq!(levels.len(), sprites::mip_levels(501, 203) as usize);
            for pair in levels.windows(2) {
                let mut half = Vec::new();
                BoxFilter::new().downsample_rows(&pair[0], 0..pair[0].height / 2, &mut half);
                assert_eq!(pair[1].pixels, half);
            }
        }
    }

    #[test]
    fn a_broken_image_fails_with_the_words_of_a_read_at_once() {
        let good = png_of(300, 300, png::ColorType::Rgb, png::BitDepth::Eight);
        for bytes in [&good[..good.len() / 2], b"not a png", b""] {
            let why = levels(bytes).unwrap_err();
            assert_eq!(why, model::decode_image(bytes).unwrap_err());
        }
    }

    /// Without threads (a page) the frames do the work, and only while the map is wanted now.
    #[test]
    fn a_frame_without_time_leaves_the_work_where_it_is() {
        let bytes = png_of(700, 700, png::ColorType::Rgba, png::BitDepth::Eight);
        let mut worker = Worker::begin(file(&bytes), false);
        assert_eq!(worker.next(false, &mut || false), Step::More);
        assert!(matches!(&worker, Worker::Frames(work) if matches!(work.at, At::Begin(_))));
        // Three steps' time: the file is opened and some rows are read.
        let mut steps = 3;
        let mut more = || {
            steps -= 1;
            steps >= 0
        };
        assert_eq!(worker.next(false, &mut more), Step::More);
        assert!(matches!(&worker, Worker::Frames(work)
            if matches!(&work.at, At::Rows(rows) if rows.read == 2 * (READ_PIXELS / 700))));
        assert!(matches!(worker.next(true, &mut || false), Step::Level(_)));
    }
}

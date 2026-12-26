//! Reads the files of a hand-over on threads the window owns, while frames are drawn
//! (`docs/design/streaming.md`, *Reading off the frame*).
//!
//! The host lists what the view needs and has not been given
//! (`gamecraft_automation::Host::wanted_assets`); the [`AssetReader`] reads those files on its
//! threads, reads the models they are ([`read_asset`]), and decodes what the view would
//! decode on its frames: every image file, a model's own images, and the road surfaces and
//! the terrain layers' images the look names ([`Make`]). A frame takes what has arrived,
//! without reading, decoding or waiting. The results are given out **in the order they were
//! asked for**, whichever finished first ([`InOrder`]), and a hand-over's files together. So
//! what the view was given after any number of frames is the first hand-overs of what reading
//! on the spot gives, and once everything arrived it is all of them, file for file; what was
//! decoded ahead it takes by its content (`gamecraft_render::images_ahead`), or makes itself.
//!
//! The threads belong to the window (layer L5; nothing below it has one) and are joined when
//! the reader is dropped. A reader whose threads could not be started, or whose threads are
//! gone, reads on the thread that asks, and so is a job that panicked on its thread done
//! again: it is slower, and never wrong or stuck.

use crate::in_order::InOrder;
use gamecraft_automation::AssetWant;
use gamecraft_project::textures::content_hash;
use gamecraft_render::{DecodedAhead, Make, ModelAhead};
use std::collections::BTreeSet;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// How many threads read: files are small and many, and two keep a slow one from holding the
/// rest.
pub const READER_THREADS: usize = 2;

/// How a job is done on a thread: a file read, a model's files read and the model parsed, or
/// a test's stand-in.
pub type Work<J, T> = Arc<dyn Fn(J) -> T + Send + Sync>;

/// The threads that work, and the jobs on their way. A job `J` is what to read; its result
/// `T` is what the frame is given. The jobs of one [`AssetReader::ask`] are a **batch**: their
/// results are given out together, once the last of them is in, and batch after batch in the
/// order asked. So the frame sees what a hand-over that reads on the spot would have given
/// it, hand-over by hand-over, only later: never a model without the files that came with it.
pub struct AssetReader<J, T> {
    /// Where the jobs go; `None` when no thread works.
    jobs: Option<Sender<(u64, J)>>,
    /// Where the results come back; `None` for a job its thread could not do.
    done: Receiver<(u64, Option<T>)>,
    /// The threads, joined when the reader is dropped.
    workers: Vec<JoinHandle<()>>,
    /// The order of the jobs.
    order: InOrder<T>,
    /// The jobs whose results have not come back, to do here should the threads be gone.
    pending: BTreeMap<u64, J>,
    /// Where each batch that is not given out yet ends: the count of jobs asked up to it.
    ends: VecDeque<u64>,
    /// The results that are in, in order, of batches that are not whole yet.
    held: Vec<T>,
    /// How many results were given out.
    given: u64,
    /// How a job is done.
    work: Work<J, T>,
    /// How many jobs the asking thread did itself (a count of work).
    done_here: u64,
}

impl<J: Clone + Send + 'static, T: Send + 'static> AssetReader<J, T> {
    /// A reader with `threads` threads (none: every job is done by the thread that asks)
    /// that does a job with `work`.
    pub fn new(threads: usize, work: Work<J, T>) -> Self {
        let (jobs, taken) = channel::<(u64, J)>();
        let (finished, done) = channel::<(u64, Option<T>)>();
        let taken = Arc::new(Mutex::new(taken));
        let mut workers = Vec::new();
        for at in 0..threads {
            let taken = Arc::clone(&taken);
            let finished = finished.clone();
            let work = Arc::clone(&work);
            let worker = std::thread::Builder::new()
                .name(format!("gamecraft-assets-{at}"))
                .spawn(move || {
                    loop {
                        // The lock is held to take one job, never while it is done.
                        let job = match taken.lock() {
                            Ok(taken) => taken.recv(),
                            Err(_) => return,
                        };
                        let Ok((number, job)) = job else {
                            return;
                        };
                        // A job that panics must not take its thread, and the jobs behind it,
                        // with it: the thread that asked does that job itself.
                        let result =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(job)))
                                .ok();
                        if finished.send((number, result)).is_err() {
                            return;
                        }
                    }
                });
            // A thread that cannot be started is done without.
            if let Ok(worker) = worker {
                workers.push(worker);
            }
        }
        Self {
            jobs: (!workers.is_empty()).then_some(jobs),
            done,
            workers,
            order: InOrder::default(),
            pending: BTreeMap::new(),
            ends: VecDeque::new(),
            held: Vec::new(),
            given: 0,
            work,
            done_here: 0,
        }
    }

    /// Asks for `batch`, its jobs in their order. Nothing is done by the thread that asks,
    /// unless no thread works. An empty batch asks nothing.
    pub fn ask(&mut self, batch: Vec<J>) {
        if batch.is_empty() {
            return;
        }
        let mut end = self.ends.back().copied().unwrap_or(self.given);
        for job in batch {
            let number = self.order.ask();
            end = number.saturating_add(1);
            let sent = match &self.jobs {
                Some(jobs) => jobs.send((number, job.clone())).is_ok(),
                None => false,
            };
            if sent {
                self.pending.insert(number, job);
            } else {
                self.jobs = None;
                self.done_here = self.done_here.saturating_add(1);
                self.order.arrive(number, (self.work)(job));
            }
        }
        self.ends.push_back(end);
    }

    /// The results of the batches that are whole, in the order asked: it neither works nor
    /// waits (unless the threads are gone: what they were asked is done here then).
    pub fn poll(&mut self) -> Vec<T> {
        loop {
            match self.done.try_recv() {
                Ok((number, result)) => self.arrived(number, result),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.do_the_rest_here();
                    break;
                }
            }
        }
        self.whole_batches()
    }

    /// Every result asked for and not given out yet, in the order asked: it waits for the
    /// threads. What a picture needs, which must not depend on how far the reading is.
    pub fn wait(&mut self) -> Vec<T> {
        while !self.pending.is_empty() {
            match self.done.recv() {
                Ok((number, result)) => self.arrived(number, result),
                Err(_) => self.do_the_rest_here(),
            }
        }
        self.whole_batches()
    }

    /// How many jobs were asked and their results not given out yet.
    pub fn outstanding(&self) -> u64 {
        self.ends
            .back()
            .map_or(0, |end| end.saturating_sub(self.given))
    }

    /// How many jobs' results were given out so far.
    pub fn given(&self) -> u64 {
        self.given
    }

    /// How many jobs are done and how many are not, whether their results were given out or
    /// not: what a loading bar shows. A batch is given out whole, so what was given stands
    /// still while its files come in one by one.
    pub fn progress(&self) -> (u64, u64) {
        let asked = self.ends.back().copied().unwrap_or(self.given);
        let left = u64::try_from(self.pending.len()).unwrap_or(u64::MAX);
        (asked.saturating_sub(left), left)
    }

    /// How many jobs the asking thread did itself: zero while the threads work.
    pub fn done_here(&self) -> u64 {
        self.done_here
    }

    fn arrived(&mut self, number: u64, result: Option<T>) {
        let Some(job) = self.pending.remove(&number) else {
            return;
        };
        let result = match result {
            Some(result) => result,
            // Its thread could not do it: done here.
            None => {
                self.done_here = self.done_here.saturating_add(1);
                (self.work)(job)
            }
        };
        self.order.arrive(number, result);
    }

    /// The threads are gone: what they were asked and did not answer is done here.
    fn do_the_rest_here(&mut self) {
        self.jobs = None;
        for (number, job) in std::mem::take(&mut self.pending) {
            self.done_here = self.done_here.saturating_add(1);
            self.order.arrive(number, (self.work)(job));
        }
    }

    /// The results of every batch whose last result is in, batch after batch.
    fn whole_batches(&mut self) -> Vec<T> {
        self.held.extend(self.order.ready());
        let mut out = Vec::new();
        while let Some(&end) = self.ends.front() {
            let size = usize::try_from(end.saturating_sub(self.given)).unwrap_or(usize::MAX);
            if self.held.len() < size {
                break;
            }
            out.extend(self.held.drain(..size));
            self.given = end;
            self.ends.pop_front();
        }
        out
    }
}

impl<J, T> Drop for AssetReader<J, T> {
    fn drop(&mut self) {
        // Without jobs the threads end; each is joined, so none outlives the window.
        self.jobs = None;
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// The files of one asset, read; the model they are when they are one, read ahead of the
/// frame that uploads it (`gamecraft_render::read_model_ahead`); and what was decoded ahead
/// of the frames that would decode it (`gamecraft_render::images_ahead`).
pub struct ReadAsset {
    /// The files that could be read, by their paths inside `assets/`, in the order asked.
    pub files: Vec<(String, Vec<u8>)>,
    /// The model, read from those files and the graphs known so far.
    pub model: Option<ModelAhead>,
    /// The images decoded and the surfaces and layers made on the thread, for the renderer.
    pub decoded: DecodedAhead,
}

/// The job of one asset: its files, and the state machine graphs of the project handed over
/// so far (a model may name one; they are small texts the host holds), and what to make of
/// files for the renderer, with the wants of the files that `wants` does not carry.
#[derive(Clone)]
pub struct AssetJob {
    /// The files of the asset, in the order of the hand-over.
    pub wants: Vec<AssetWant>,
    /// The graphs, by their paths in a pack.
    pub graphs: Arc<BTreeMap<String, Vec<u8>>>,
    /// What to make of files on the thread ([`Make`]), each with the wants of the files it
    /// reads that this job's `wants` does not hold: read again for the making, and handed
    /// over by their own job, as ever.
    pub makes: Vec<(Make, Vec<AssetWant>)>,
}

/// Whether an asset path names a model (`.glb` or `.gltf`).
fn is_model(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".glb") || lower.ends_with(".gltf")
}

/// Does an [`AssetJob`]: reads its files as a hand-over does, reads the model they are, and
/// decodes what the frames would: every image file read, the model's own images, and each of
/// its makes. It touches files and plain data only, so a reader's thread runs it.
pub fn read_asset(job: AssetJob) -> ReadAsset {
    let asset = job.wants.first().map(|want| want.asset.clone());
    let files: Vec<(String, Vec<u8>)> = job.wants.into_iter().filter_map(AssetWant::read).collect();
    let mut decoded = DecodedAhead::default();
    // Every image file is decoded: a decal's, a marking's, a sheet's, an icon's, and a
    // road's or a layer's; the same bytes once.
    let mut seen = BTreeSet::new();
    for (path, bytes) in &files {
        if gamecraft_world::is_image_path(path) && seen.insert(content_hash(bytes)) {
            decoded
                .images
                .push(gamecraft_render::decode_image_ahead(bytes.clone()));
        }
    }
    let model = asset.filter(|asset| is_model(asset)).map(|asset| {
        let mut graph_files: BTreeMap<String, Vec<u8>> = job.graphs.as_ref().clone();
        graph_files.extend(files.iter().cloned());
        // A model with parts of its own, where the world says which: read as its build reads
        // it, so the build takes this read for its room and for its upload.
        let parts = job.makes.iter().find_map(|(make, _)| match make {
            Make::Read { asset: of, parts } if *of == asset => Some(parts.clone()),
            _ => None,
        });
        let model = match &parts {
            Some(parts) => {
                gamecraft_render::read_model_ahead_with_parts(&asset, &graph_files, parts)
            }
            None => gamecraft_render::read_model_ahead(&asset, &graph_files),
        };
        decoded.images.extend(
            model
                .decode_images_ahead()
                .into_iter()
                .filter(|image| seen.insert(content_hash(image.encoded()))),
        );
        model
    });
    // What the job was told to make of files: the surface a road shows, baked with its wear,
    // and a terrain layer's images; of the files it read, and of those it reads again.
    for (make, extra) in job.makes {
        let names: BTreeSet<String> = make.files().into_iter().collect();
        let mut files_of: BTreeMap<String, Vec<u8>> = files
            .iter()
            .filter(|(path, _)| names.contains(path))
            .cloned()
            .collect();
        files_of.extend(extra.into_iter().filter_map(AssetWant::read));
        match make {
            Make::Surface(surface) => decoded
                .surfaces
                .push(gamecraft_render::bake_surface_ahead(&surface, &files_of)),
            Make::Layer(material) => decoded
                .layers
                .push(gamecraft_render::read_layer_ahead(&material, &files_of)),
            // Read above, with the model.
            Make::Read { .. } => {}
        }
    }
    ReadAsset {
        files,
        model,
        decoded,
    }
}

/// The wants of a hand-over as one batch of jobs: the files of an asset together (they
/// follow each other), each job with `graphs`. Each of `makes` goes to the job that reads the
/// first of its files among `wants`, with wants for the files it reads that that job does not
/// carry: from `wants` (their own job hands them over) or from `want_of` (a file handed over
/// before). A make none of whose files is in `wants` is not made ahead: the build makes it,
/// as before.
pub fn jobs_of(
    wants: Vec<AssetWant>,
    graphs: &Arc<BTreeMap<String, Vec<u8>>>,
    makes: &[Make],
    want_of: &dyn Fn(&str) -> Option<AssetWant>,
) -> Vec<AssetJob> {
    let mut jobs: Vec<AssetJob> = Vec::new();
    // Which job reads each path, and each want by its path.
    let mut job_of: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_path: BTreeMap<String, AssetWant> = BTreeMap::new();
    for want in wants {
        by_path.insert(want.path.clone(), want.clone());
        let path = want.path.clone();
        match jobs.last_mut() {
            Some(job) if job.wants.last().is_some_and(|w| w.asset == want.asset) => {
                job.wants.push(want);
            }
            _ => jobs.push(AssetJob {
                wants: vec![want],
                graphs: Arc::clone(graphs),
                makes: Vec::new(),
            }),
        }
        job_of.insert(path, jobs.len().saturating_sub(1));
    }
    for make in makes {
        let files = make.files();
        let Some(at) = files.iter().find_map(|file| job_of.get(file)) else {
            continue;
        };
        let Some(job) = jobs.get_mut(*at) else {
            continue;
        };
        let extra = files
            .iter()
            .filter(|file| !job.wants.iter().any(|want| &want.path == *file))
            .filter_map(|file| by_path.get(file).cloned().or_else(|| want_of(file)))
            .collect();
        job.makes.push((make.clone(), extra));
    }
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_automation::AssetSource;
    use gamecraft_math::Rng;

    type Read = Option<(String, Vec<u8>)>;

    fn want(at: usize) -> AssetWant {
        AssetWant {
            asset: format!("models/{at}.glb"),
            path: format!("models/{at}.glb"),
            source: AssetSource::Bytes(vec![at as u8; at + 1]),
        }
    }

    fn files(results: Vec<Read>) -> Vec<(String, Vec<u8>)> {
        results.into_iter().flatten().collect()
    }

    /// The oracle of the brief: whatever order the reads finish in, what is handed out is the
    /// asks' own order, at every moment a prefix of it, and whole once all arrived.
    #[test]
    fn what_is_handed_out_is_the_order_asked_whatever_order_it_arrives_in() {
        const N: u64 = 40;
        let mut rng = Rng::new(20261216);
        for _ in 0..200 {
            let mut order = InOrder::default();
            let mut numbers: Vec<u64> = (0..N).map(|_| order.ask()).collect();
            // A shuffle of the completion order (Fisher-Yates, seeded).
            for i in (1..numbers.len()).rev() {
                let j = (rng.next_u64() % (i as u64 + 1)) as usize;
                numbers.swap(i, j);
            }
            let mut out = Vec::new();
            for number in numbers {
                order.arrive(number, number * 3);
                out.extend(order.ready());
                let prefix: Vec<u64> = (0..out.len() as u64).map(|n| n * 3).collect();
                assert_eq!(out, prefix, "a prefix of the order asked");
            }
            assert_eq!(out.len() as u64, N);
            assert_eq!(order.outstanding(), 0);
        }
    }

    #[test]
    fn a_result_never_asked_or_arrived_twice_is_dropped() {
        let mut order = InOrder::default();
        order.arrive(0, "never asked");
        assert!(order.ready().is_empty());
        let a = order.ask();
        order.arrive(a, "first");
        order.arrive(a, "again");
        assert_eq!(order.ready(), ["first"]);
        order.arrive(a, "late");
        assert!(order.ready().is_empty());
    }

    /// A stand-in that takes the longer the earlier a file was asked, so the threads finish
    /// in an order of their own.
    fn slow_first() -> Work<AssetWant, Read> {
        Arc::new(|want: AssetWant| {
            let at = match &want.source {
                AssetSource::Bytes(bytes) => bytes.len() as u64,
                AssetSource::File { .. } => 0,
            };
            std::thread::sleep(std::time::Duration::from_millis((13 - at.min(13)) * 3));
            want.read()
        })
    }

    /// The threads finish out of order: the files come out as asked, at every poll a prefix,
    /// and in the end what a reader without threads gives.
    #[test]
    fn threads_that_finish_out_of_order_hand_over_as_a_read_on_the_spot() {
        let wants: Vec<AssetWant> = (0..12).map(want).collect();
        let mut plain = AssetReader::new(0, Arc::new(AssetWant::read) as Work<AssetWant, Read>);
        for want in wants.clone() {
            plain.ask(vec![want]);
        }
        assert_eq!(plain.done_here(), 12);
        let expected = files(plain.poll());
        assert_eq!(expected.len(), 12);

        let mut reader = AssetReader::new(4, slow_first());
        for want in wants {
            reader.ask(vec![want]);
        }
        let mut given = Vec::new();
        while reader.outstanding() > 0 {
            given.extend(files(reader.poll()));
            assert!(given[..] == expected[..given.len()], "a prefix, in order");
            std::thread::yield_now();
        }
        assert!(given == expected);
        assert_eq!(reader.done_here(), 0, "the threads read every file");
        assert!(reader.wait().is_empty());
    }

    /// The jobs of one ask come out together or not at all: a poll never gives a part of a
    /// hand-over.
    #[test]
    fn a_batch_is_given_out_whole() {
        let mut reader = AssetReader::new(4, slow_first());
        reader.ask((0..6).map(want).collect());
        reader.ask(Vec::new());
        reader.ask((6..12).map(want).collect());
        assert_eq!(reader.outstanding(), 12);
        let mut sizes = Vec::new();
        let mut given = 0;
        while reader.outstanding() > 0 {
            let more = reader.poll().len();
            if more > 0 {
                sizes.push(more);
                given += more;
            }
            assert_eq!(reader.outstanding(), 12 - given as u64);
            std::thread::yield_now();
        }
        assert!(
            sizes == [6, 6] || sizes == [12],
            "whole batches only: {sizes:?}"
        );
    }

    /// A job that panics on its thread is done by the thread that asks, and the jobs behind
    /// it are done as ever: nothing waits for ever.
    #[test]
    fn a_job_that_panics_on_its_thread_is_done_by_the_thread_that_asks() {
        let asking = std::thread::current().id();
        let work: Work<AssetWant, Read> = Arc::new(move |want: AssetWant| {
            if want.path == "models/2.glb" && std::thread::current().id() != asking {
                panic!("a read that goes wrong on a reader's thread");
            }
            want.read()
        });
        let mut reader = AssetReader::new(2, work);
        reader.ask((0..6).map(want).collect());
        let given: Vec<String> = files(reader.wait()).into_iter().map(|(p, _)| p).collect();
        let expected: Vec<String> = (0..6).map(|at| format!("models/{at}.glb")).collect();
        assert_eq!(given, expected);
        assert_eq!(reader.done_here(), 1);
    }

    /// A file that cannot be read is left out, and holds nothing up.
    #[test]
    fn a_file_that_cannot_be_read_is_left_out() {
        let gone = AssetWant {
            asset: "models/gone.glb".into(),
            path: "models/gone.glb".into(),
            source: AssetSource::File {
                dir: std::env::temp_dir().join("gamecraft-no-such-pack"),
                file: "assets/models/gone.glb".into(),
            },
        };
        let mut reader = AssetReader::new(
            READER_THREADS,
            Arc::new(AssetWant::read) as Work<AssetWant, Read>,
        );
        reader.ask(vec![want(1), gone, want(2)]);
        let given: Vec<String> = files(reader.wait()).into_iter().map(|(p, _)| p).collect();
        assert_eq!(given, ["models/1.glb", "models/2.glb"]);
        assert_eq!(reader.outstanding(), 0);
    }

    /// The files of an asset make one job, and a model among them is read ahead.
    #[test]
    fn the_files_of_an_asset_are_one_job_and_its_model_is_read_ahead() {
        // The pack as the host names it: resolved, so that a file is seen to lie in it.
        let crate_glb = std::fs::canonicalize(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo"),
        )
        .unwrap();
        let file = |asset: &str, path: &str| AssetWant {
            asset: asset.into(),
            path: path.into(),
            source: AssetSource::File {
                dir: crate_glb.clone(),
                file: format!("assets/{path}"),
            },
        };
        let graphs = Arc::new(BTreeMap::new());
        let jobs = jobs_of(
            vec![
                file("models/crate.glb", "models/crate.glb"),
                file("models/crate.glb", "models/crate.glb.license.json"),
                file("models/fence.glb", "models/fence.glb"),
                want(3),
            ],
            &graphs,
            &[],
            &|_| None,
        );
        let sizes: Vec<usize> = jobs.iter().map(|job| job.wants.len()).collect();
        assert_eq!(sizes, [2, 1, 1]);
        let read: Vec<ReadAsset> = jobs.into_iter().map(read_asset).collect();
        assert_eq!(read[0].files.len(), 2);
        assert_eq!(
            read[0].model.as_ref().map(|m| m.path()),
            Some("models/crate.glb")
        );
        assert_eq!(
            read[1].model.as_ref().map(|m| m.path()),
            Some("models/fence.glb")
        );
        // `models/3.glb` is no model file: it is read ahead all the same, and says so when
        // a build asks (the renderer's own read says the same).
        assert!(read[2].model.is_some());
    }

    /// A pack folder with two small PNGs under `assets/roads/`, as a host names files.
    fn pack_with_roads(tag: &str) -> (std::path::PathBuf, Vec<u8>, Vec<u8>) {
        let dir = std::env::temp_dir().join(format!("gamecraft-decode-ahead-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets/roads")).unwrap();
        let side = |n: u32, shade: u8| {
            let mut bytes = Vec::new();
            for _ in 0..n * n {
                bytes.extend([shade, shade / 2, shade / 3, 255]);
            }
            let rgba = gamecraft_render::model::Rgba {
                width: n,
                height: n,
                pixels: bytes,
            };
            gamecraft_render::encode_png(&rgba.pixels, n, n).unwrap()
        };
        let (a, b) = (side(8, 200), side(4, 90));
        std::fs::write(dir.join("assets/roads/a.png"), &a).unwrap();
        std::fs::write(dir.join("assets/roads/a-copy.png"), &a).unwrap();
        std::fs::write(dir.join("assets/roads/b_n.png"), &b).unwrap();
        (dir, a, b)
    }

    fn road_file(dir: &std::path::Path, asset: &str, path: &str) -> AssetWant {
        AssetWant {
            asset: asset.into(),
            path: path.into(),
            source: AssetSource::File {
                dir: dir.to_path_buf(),
                file: format!("assets/{path}"),
            },
        }
    }

    /// The surface of a road of two images, as the renderer bakes it.
    fn surface() -> Make {
        use gamecraft_world::{Road, RoadMaterial};
        let road = Road {
            material: Some(RoadMaterial {
                base: Some("roads/a.png".into()),
                normal: Some("roads/b_n.png".into()),
                ..RoadMaterial::default()
            }),
            ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
        };
        match gamecraft_render::roads::RoadLook::of(&road) {
            gamecraft_render::roads::RoadLook::Textured(surface) => Make::Surface(surface),
            gamecraft_render::roads::RoadLook::Flat(_) => panic!("a textured road"),
        }
    }

    /// Every image file a job reads is decoded on the thread, a model's own images with its
    /// read, and the same bytes once; what was decoded is what the spot decodes.
    #[test]
    fn a_job_decodes_its_images_and_its_model_s_and_makes_the_surface_it_was_given() {
        let (dir, a, b) = pack_with_roads("images");
        let graphs = Arc::new(BTreeMap::new());
        // The road's two images are two assets; the surface goes to the job of the first,
        // with a want for the second.
        let jobs = jobs_of(
            vec![
                road_file(&dir, "roads/a.png", "roads/a.png"),
                road_file(&dir, "roads/b_n.png", "roads/b_n.png"),
            ],
            &graphs,
            std::slice::from_ref(&surface()),
            &|_| None,
        );
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].makes.len(), 1, "the surface goes to its base's job");
        assert_eq!(jobs[0].makes[0].1.len(), 1, "with the normal map's want");
        assert_eq!(jobs[0].makes[0].1[0].path, "roads/b_n.png");
        assert!(jobs[1].makes.is_empty());
        let read: Vec<ReadAsset> = jobs.into_iter().map(read_asset).collect();
        // Each job decodes its own image file; the files are handed over as ever.
        assert_eq!(read[0].decoded.images.len(), 1);
        assert_eq!(read[1].decoded.images.len(), 1);
        assert_eq!(read[0].files, vec![("roads/a.png".to_string(), a.clone())]);
        assert_eq!(
            read[1].files,
            vec![("roads/b_n.png".to_string(), b.clone())]
        );
        let decoded = read[0].decoded.images[0].decoded().unwrap();
        assert_eq!((decoded.width, decoded.height), (8, 8));
        assert_eq!(
            decoded.pixels,
            gamecraft_render::model::decode_image(&a).unwrap().pixels
        );
        // The surface, baked on the thread from both files: what the renderer bakes itself.
        assert_eq!(read[0].decoded.surfaces.len(), 1);
        let baked = read[0].decoded.surfaces[0].baked().unwrap();
        assert_eq!(baked.base.width, 8);
        assert!(baked.normal.is_some());
        assert!(
            read[1].decoded.surfaces.is_empty(),
            "the normal map's job makes nothing"
        );
        // A model's job: its own images decoded with its read (the crate's texture is 64 x 64).
        let demo = std::fs::canonicalize(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo"),
        )
        .unwrap();
        let job = AssetJob {
            wants: vec![road_file(&demo, "models/crate.glb", "models/crate.glb")],
            graphs,
            makes: Vec::new(),
        };
        let read = read_asset(job);
        assert_eq!(read.decoded.images.len(), 1, "the crate's one image");
        assert_eq!(read.decoded.images[0].decoded().unwrap().width, 64);
        assert!(read.decoded.surfaces.is_empty() && read.decoded.layers.is_empty());
        // The same image twice among the files is decoded once; a licence file is no image.
        let job = AssetJob {
            wants: vec![
                road_file(&dir, "roads/a.png", "roads/a.png"),
                road_file(&dir, "roads/a.png", "roads/a.png.license.json"),
                road_file(&dir, "roads/a.png", "roads/a-copy.png"),
            ],
            graphs: Arc::new(BTreeMap::new()),
            makes: Vec::new(),
        };
        let read = read_asset(job);
        assert_eq!(read.decoded.images.len(), 1, "one image, decoded once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A job whose image takes long to decode holds nothing up: the hand-over is still in
    /// the order asked, and what a job decoded comes out with the files it decoded.
    #[test]
    fn a_slow_image_changes_nothing_of_the_order_of_the_hand_over() {
        let (dir, _a, _b) = pack_with_roads("slow");
        let work: Work<AssetJob, ReadAsset> = Arc::new(|job: AssetJob| {
            if job.wants.iter().any(|want| want.path == "roads/a.png") {
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            read_asset(job)
        });
        let mut reader = AssetReader::new(4, work);
        let graphs = Arc::new(BTreeMap::new());
        let wants = vec![
            road_file(&dir, "roads/a.png", "roads/a.png"),
            want(1),
            want(2),
            road_file(&dir, "roads/b_n.png", "roads/b_n.png"),
        ];
        for job in jobs_of(wants, &graphs, &[], &|_| None) {
            reader.ask(vec![job]);
        }
        let read = reader.wait();
        let paths: Vec<String> = read
            .iter()
            .flat_map(|asset| asset.files.iter().map(|(path, _)| path.clone()))
            .collect();
        assert_eq!(
            paths,
            [
                "roads/a.png",
                "models/1.glb",
                "models/2.glb",
                "roads/b_n.png"
            ]
        );
        let decoded: Vec<usize> = read
            .iter()
            .map(|asset| asset.decoded.images.len())
            .collect();
        assert_eq!(decoded, [1, 0, 0, 1], "each image with its own files");
        assert_eq!(reader.done_here(), 0, "the threads did every job");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A make whose files were handed over before is made from where the host says they
    /// lie; one whose files are nowhere is not made ahead, and the build makes it.
    #[test]
    fn a_make_takes_the_wants_it_lacks_from_the_hand_over_or_the_host() {
        let (dir, _a, _b) = pack_with_roads("makes");
        let graphs = Arc::new(BTreeMap::new());
        // Only the base image is new: the normal map's want comes from the host.
        let jobs = jobs_of(
            vec![road_file(&dir, "roads/a.png", "roads/a.png")],
            &graphs,
            std::slice::from_ref(&surface()),
            &|path: &str| Some(road_file(&dir, path, path)),
        );
        assert_eq!(jobs[0].makes.len(), 1);
        assert_eq!(jobs[0].makes[0].1[0].path, "roads/b_n.png");
        let read = read_asset(jobs.into_iter().next().unwrap());
        assert!(read.decoded.surfaces[0].baked().is_ok());
        // Neither file is new: not made ahead.
        let jobs = jobs_of(
            vec![AssetWant {
                asset: "models/x.glb".into(),
                path: "models/x.glb".into(),
                source: AssetSource::Bytes(vec![0]),
            }],
            &graphs,
            std::slice::from_ref(&surface()),
            &|path: &str| Some(road_file(&dir, path, path)),
        );
        assert!(jobs[0].makes.is_empty());
        // New, but the host does not know the other file: made ahead from what there is,
        // and says so as the build would.
        let jobs = jobs_of(
            vec![road_file(&dir, "roads/a.png", "roads/a.png")],
            &graphs,
            std::slice::from_ref(&surface()),
            &|_| None,
        );
        let read = read_asset(jobs.into_iter().next().unwrap());
        let why = read.decoded.surfaces[0].baked().unwrap_err().to_string();
        assert!(why.contains("roads/b_n.png"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

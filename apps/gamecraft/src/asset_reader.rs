//! Reads the files of a hand-over on threads the window owns, while frames are drawn
//! (`docs/design/streaming.md`, *Reading off the frame*).
//!
//! The host lists what the view needs and has not been given
//! (`gamecraft_automation::Host::wanted_assets`); the [`AssetReader`] reads those files on its
//! threads, reads the models they are ([`read_asset`]), decodes what the view would decode
//! on its frames: every image file, a model's own images, and the road surfaces and the
//! terrain layers' images the look names, and reads the variants a dressed character's body
//! and gear are drawn with, cutting their triangles ([`Make`]). A frame takes what has arrived,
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
use gamecraft_render::{DecodedAhead, Make, ModelAhead, SharedBudget, VariantAhead};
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

/// A batch asked and not given out yet.
#[derive(Clone, Copy, Debug)]
struct Batch {
    /// The count of jobs asked up to it.
    end: u64,
    /// How many of its jobs were asked only for what they decode ahead.
    ahead: u64,
}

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
    /// The batches not given out yet: the count of jobs asked up to each, and how many of
    /// its jobs were asked only for what they decode ahead
    /// ([`AssetReader::ask_ahead`]).
    ends: VecDeque<Batch>,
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
        self.ask_in(batch, |_| 0, false);
    }

    /// Asks for `batch`: its results are given out in the order asked, whoever finishes
    /// first, and the threads take its jobs by `first` (the smaller first, the order asked
    /// within a key), so that what a loading screen needs dearest is made first. Nothing is
    /// done by the thread that asks, unless no thread works.
    pub fn ask_first(&mut self, batch: Vec<J>, first: impl Fn(&J) -> u8) {
        self.ask_in(batch, first, false);
    }

    /// [`Self::ask_first`] for jobs asked only for what they decode ahead (their files were
    /// handed over before): they are not counted by [`Self::outstanding`] and
    /// [`Self::progress`], so a loading screen's wait for files does not wait for them.
    pub fn ask_ahead(&mut self, batch: Vec<J>, first: impl Fn(&J) -> u8) {
        self.ask_in(batch, first, true);
    }

    fn ask_in(&mut self, batch: Vec<J>, first: impl Fn(&J) -> u8, ahead: bool) {
        if batch.is_empty() {
            return;
        }
        let end = self.order.issued().saturating_add(batch.len() as u64);
        // Numbered in the order asked; done by `first`.
        let mut numbered: Vec<(u8, u64, J)> = Vec::with_capacity(batch.len());
        for job in batch {
            let number = self.order.ask();
            numbered.push((first(&job), number, job));
        }
        numbered.sort_by_key(|(key, _, _)| *key);
        let ahead = if ahead {
            u64::try_from(numbered.len()).unwrap_or(u64::MAX)
        } else {
            0
        };
        for (_, number, job) in numbered {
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
        self.ends.push_back(Batch { end, ahead });
    }

    /// How many jobs asked only for what they decode ahead ([`Self::ask_ahead`]) were
    /// asked and not given out yet.
    pub fn ahead_on_their_way(&self) -> u64 {
        self.ahead_outstanding()
    }

    /// The jobs asked only for what they decode ahead, of the batches not given out yet.
    fn ahead_outstanding(&self) -> u64 {
        self.ends
            .iter()
            .map(|batch| batch.ahead)
            .fold(0, u64::saturating_add)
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

    /// How many jobs were asked and their results not given out yet, those asked only for
    /// what they decode ahead aside ([`Self::ask_ahead`]).
    pub fn outstanding(&self) -> u64 {
        self.ends
            .back()
            .map_or(0, |batch| batch.end.saturating_sub(self.given))
            .saturating_sub(self.ahead_outstanding())
    }

    /// How many jobs' results were given out so far.
    pub fn given(&self) -> u64 {
        self.given
    }

    /// How many jobs are done and how many are not, whether their results were given out or
    /// not: what a loading bar shows. A batch is given out whole, so what was given stands
    /// still while its files come in one by one.
    pub fn progress(&self) -> (u64, u64) {
        let asked = self.ends.back().map_or(self.given, |batch| batch.end);
        let ahead = self.ahead_outstanding();
        let left = u64::try_from(self.pending.len())
            .unwrap_or(u64::MAX)
            .saturating_sub(ahead);
        (asked.saturating_sub(ahead).saturating_sub(left), left)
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
        while let Some(batch) = self.ends.front().copied() {
            let size = usize::try_from(batch.end.saturating_sub(self.given)).unwrap_or(usize::MAX);
            if self.held.len() < size {
                break;
            }
            out.extend(self.held.drain(..size));
            self.given = batch.end;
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
/// frame that uploads it (`gamecraft_render::read_model_ahead`); what was decoded ahead of
/// the frames that would decode it (`gamecraft_render::images_ahead`), within the budget;
/// and what the thread could not make for lack of room, to ask again as room comes free.
pub struct ReadAsset {
    /// The files that could be read, by their paths inside `assets/`, in the order asked.
    /// None for a job asked only for what it decodes ahead ([`AssetJob::ahead_only`]).
    pub files: Vec<(String, Vec<u8>)>,
    /// The model, read from those files and the graphs known so far. None for a job asked
    /// only for what it decodes ahead.
    pub model: Option<ModelAhead>,
    /// The images decoded and the surfaces and layers made on the thread, for the renderer.
    pub decoded: DecodedAhead,
    /// What was not made ahead for lack of room in the budget ([`Deferred`]), in the order
    /// it would have been made in.
    pub deferred: Vec<Deferred>,
    /// The variants of a dressed character's models read ahead
    /// ([`gamecraft_render::read_dressed_ahead`]): a job of their own
    /// ([`Make::Variants`]), which hands over no files.
    pub variants: Vec<VariantAhead>,
    /// The wants the job was asked for ([`ReadAsset::asked_paths`]).
    asked: Vec<AssetWant>,
}

impl ReadAsset {
    /// The paths this job was asked for, handed over or not: what a host that keeps a list
    /// of what it asked ahead takes off it.
    pub fn asked_paths(&self) -> Vec<String> {
        self.asked.iter().map(|want| want.path.clone()).collect()
    }
}

/// What a job could not make ahead because the budget had no room for it: to ask again, as a
/// job of its own, when room comes free (`Deferred::cost`).
#[derive(Clone, Debug)]
pub struct Deferred {
    /// What it costs, in bytes, as [`Make::cost`] and [`gamecraft_render::DecodeBudget::image_cost`]
    /// count it.
    pub cost: u64,
    /// The job that makes it, asked only for what it decodes ahead.
    pub job: AssetJob,
}

/// The job of one asset: its files, and the state machine graphs of the project handed over
/// so far (a model may name one; they are small texts the host holds), the budget what it
/// decodes ahead waits in, and what to make of files for the renderer, with the wants of the
/// files that `wants` does not carry.
#[derive(Clone, Debug)]
pub struct AssetJob {
    /// The files of the asset, in the order of the hand-over.
    pub wants: Vec<AssetWant>,
    /// The graphs, by their paths in a pack.
    pub graphs: Arc<BTreeMap<String, Vec<u8>>>,
    /// The budget room is reserved from before anything is decoded ahead
    /// ([`gamecraft_render::DecodeBudget`]).
    pub budget: SharedBudget,
    /// What to make of files on the thread ([`Make`]), each with the wants of the files it
    /// reads that this job's `wants` does not hold: read again for the making, and handed
    /// over by their own job, as ever.
    pub makes: Vec<(Make, Vec<AssetWant>)>,
    /// The image files not to decode by themselves: a surface or a layer is made of them and
    /// nothing shows them as a decal, a sheet or an icon, so the build would not decode
    /// them by themselves either.
    pub skip: BTreeSet<String>,
    /// Asked only for what it decodes ahead: its files were handed over before, so its
    /// result carries none, and the loading's bar does not wait for it.
    pub ahead_only: bool,
}

impl AssetJob {
    /// Who gets room first: a job that bakes a surface or reads a layer (the dearest steps of
    /// a loading screen), or reads the variants of a dressed model (few, and what the budget
    /// has room for once the models' images are decoded it would not have), before one that
    /// decodes an image a decal or a sheet shows, before a model's; the same number keeps the
    /// order asked, in the hand-over as on the threads.
    pub fn priority(&self) -> u8 {
        if !self.makes.is_empty() {
            0
        } else if self.wants.first().is_some_and(|want| is_model(&want.asset)) {
            2
        } else {
            1
        }
    }
}

/// Whether an asset path names a model (`.glb` or `.gltf`).
fn is_model(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".glb") || lower.ends_with(".gltf")
}

/// Does an [`AssetJob`]: reads its files as a hand-over does, reads the model they are, and
/// decodes what the frames would within the budget, room first for the surfaces and the
/// layers, then for the images decals and sheets show, then for the model's own, all of a
/// model's together or none; what has no room is deferred ([`Deferred`]). It touches files and
/// plain data only, so a reader's thread runs it.
pub fn read_asset(mut job: AssetJob) -> ReadAsset {
    let asset = job.wants.first().map(|want| want.asset.clone());
    let files: Vec<(String, Vec<u8>)> = job
        .wants
        .iter()
        .cloned()
        .filter_map(AssetWant::read)
        .collect();
    let budget = Arc::clone(&job.budget);
    // The variants of a dressed character's models: the body and the gear read from the
    // job's own wants (handed over by their own jobs), looked up beside the graphs known so
    // far, each where it lies (nothing copied for it). Few, and read before the models'
    // images take the room of the budget.
    if let [
        (
            Make::Variants {
                model,
                mounts_hidden,
                parts,
            },
            _,
        ),
    ] = job.makes.as_slice()
    {
        let lookup = ReadFrom {
            read: &files,
            graphs: job.graphs.as_ref(),
        };
        let variants =
            gamecraft_render::read_dressed_ahead(model, mounts_hidden, parts, &lookup, &budget);
        let asked = job.wants.clone();
        return ReadAsset {
            files: Vec::new(),
            model: None,
            decoded: DecodedAhead::default(),
            deferred: Vec::new(),
            variants,
            asked,
        };
    }
    let mut decoded = DecodedAhead::default();
    let mut deferred = Vec::new();
    let mut by_path: BTreeMap<String, Vec<u8>> = files.iter().cloned().collect();
    // The surfaces and the layers first: the dearest steps of a loading screen.
    for (make, extra) in std::mem::take(&mut job.makes) {
        if matches!(make, Make::Read { .. }) {
            job.makes.push((make, extra));
            continue;
        }
        let names: BTreeSet<String> = make.files().into_iter().collect();
        let mut files_of: BTreeMap<String, Vec<u8>> = by_path
            .iter()
            .filter(|(path, _)| names.contains(*path))
            .map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect();
        for want in &extra {
            if let Some((path, bytes)) = want.clone().read() {
                by_path.entry(path.clone()).or_insert_with(|| bytes.clone());
                files_of.insert(path, bytes);
            }
        }
        let Some(cost) = make.cost(&files_of) else {
            // A file that is no image: the build makes it and says why, as before.
            continue;
        };
        if cost > budget.max_bytes() {
            // Dearer than the whole budget: never room for it; the build makes it.
            continue;
        }
        let made = match &make {
            Make::Surface(surface) => {
                budget
                    .bake_surface(surface, &files_of)
                    .map(|a| DecodedAhead {
                        surfaces: vec![a],
                        ..Default::default()
                    })
            }
            Make::Layer(material) => budget
                .read_layer(material, &files_of)
                .map(|a| DecodedAhead {
                    layers: vec![a],
                    ..Default::default()
                }),
            Make::Read { .. } => None,
            // Read by a job of its own (`read_asset`), never from a file's job.
            Make::Variants { .. } => None,
        };
        match made {
            Some(made) => decoded.extend(made),
            None => deferred.push(Deferred {
                cost,
                job: AssetJob {
                    wants: wants_of(&make, job.wants.iter().chain(extra.iter())),
                    graphs: Arc::clone(&job.graphs),
                    budget: Arc::clone(&budget),
                    makes: vec![(make, Vec::new())],
                    skip: BTreeSet::new(),
                    ahead_only: true,
                },
            }),
        }
    }
    // The images decals and sheets show, and the icons: each decoded once by its bytes. The
    // image files among a model's own files are the model's textures: decoded with the model
    // below, all of them or none, and never by themselves.
    let of_a_model: BTreeSet<String> = job
        .wants
        .iter()
        .filter(|want| is_model(&want.asset))
        .map(|want| want.path.clone())
        .collect();
    let mut seen = BTreeSet::new();
    for (path, bytes) in &files {
        if !gamecraft_world::is_image_path(path)
            || job.skip.contains(path)
            || of_a_model.contains(path)
        {
            continue;
        }
        if !seen.insert(content_hash(bytes)) {
            continue;
        }
        match budget.decode_image(path, bytes.clone()) {
            Some(image) => decoded.images.push(image),
            // No room: asked again as room comes free. No readable header: nothing to make
            // ahead (its cost is unknown), the frame says why. Dearer than the whole budget:
            // never room for it.
            None if job.ahead_only => {}
            None => match (
                gamecraft_render::DecodeBudget::image_cost(bytes),
                budget.max_bytes(),
            ) {
                (Some(cost), max) if cost <= max => deferred.push(Deferred {
                    cost,
                    job: AssetJob {
                        wants: job
                            .wants
                            .iter()
                            .filter(|want| want.path == *path)
                            .cloned()
                            .collect(),
                        graphs: Arc::clone(&job.graphs),
                        budget: Arc::clone(&budget),
                        makes: Vec::new(),
                        skip: BTreeSet::new(),
                        ahead_only: true,
                    },
                }),
                _ => {}
            },
        }
    }
    // The model, with its own images whole: a build uploads a model whole.
    let model = asset.filter(|asset| is_model(asset)).map(|asset| {
        let mut graph_files: BTreeMap<String, Vec<u8>> = job.graphs.as_ref().clone();
        graph_files.extend(
            by_path
                .iter()
                .map(|(path, bytes)| (path.clone(), bytes.clone())),
        );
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
        match model.decode_images_ahead(&budget) {
            Some(images) => decoded.images.extend(
                images
                    .into_iter()
                    .filter(|image| seen.insert(content_hash(image.encoded()))),
            ),
            None if !job.ahead_only => {
                // Not read, or no room for its images together: asked again as room comes
                // free, unless the images alone are dearer than the whole budget.
                if let Some(cost) = model
                    .images_cost()
                    .filter(|cost| *cost <= budget.max_bytes())
                {
                    deferred.push(Deferred {
                        cost,
                        job: AssetJob {
                            wants: job.wants.clone(),
                            graphs: Arc::clone(&job.graphs),
                            budget: Arc::clone(&budget),
                            makes: Vec::new(),
                            skip: BTreeSet::new(),
                            ahead_only: true,
                        },
                    });
                }
            }
            None => {}
        }
        model
    });
    let asked = job.wants.clone();
    if job.ahead_only {
        ReadAsset {
            files: Vec::new(),
            model: None,
            decoded,
            deferred,
            variants: Vec::new(),
            asked,
        }
    } else {
        ReadAsset {
            files,
            model,
            decoded,
            deferred,
            variants: Vec::new(),
            asked,
        }
    }
}

/// The wants of the files a make reads, among `wants`.
fn wants_of<'a>(make: &Make, wants: impl Iterator<Item = &'a AssetWant>) -> Vec<AssetWant> {
    let names: BTreeSet<String> = make.files().into_iter().collect();
    wants
        .filter(|want| names.contains(&want.path))
        .cloned()
        .collect()
}

/// Where the variants' job finds a file ([`gamecraft_render::Files`]): among the files it
/// read itself (by their path inside `assets/`), then among the graphs known so far.
struct ReadFrom<'a> {
    read: &'a [(String, Vec<u8>)],
    graphs: &'a BTreeMap<String, Vec<u8>>,
}

impl gamecraft_render::Files for ReadFrom<'_> {
    fn file(&self, path: &str) -> Option<&Vec<u8>> {
        self.read
            .iter()
            .find(|(read, _)| read == path)
            .map(|(_, bytes)| bytes)
            .or_else(|| self.graphs.get(path))
    }
}

/// The wants of a hand-over as one batch of jobs: the files of an asset together (they
/// follow each other), each job with `graphs` and `budget`. Each of `makes` goes to the job
/// that reads the first of its files among `wants`, with wants for the files it reads that
/// that job does not carry: from `wants` (their own job hands them over) or from
/// `handed_before` (every file of the asset a path names, handed over before). A make none of
/// whose files is in `wants` is not made ahead: the build makes it, as before. A file a make
/// is made of is not decoded by itself unless `shown` names it (a decal's, a sheet's or an
/// icon's). A [`Make::Variants`] is a job of its own, after the files' (the gear's own jobs
/// say, by their files, what is hidden): asked only for what it reads ahead, it hands over no
/// files and reads the body's and the gear's itself, from `wants` or from where they lie.
pub fn jobs_of(
    wants: Vec<AssetWant>,
    graphs: &Arc<BTreeMap<String, Vec<u8>>>,
    budget: &SharedBudget,
    makes: &[Make],
    shown: &BTreeSet<String>,
    handed_before: &dyn Fn(&str) -> Vec<AssetWant>,
) -> Vec<AssetJob> {
    let mut jobs: Vec<AssetJob> = Vec::new();
    // Which job reads each path, each want by its path, and each asset's wants.
    let mut job_of: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_path: BTreeMap<String, AssetWant> = BTreeMap::new();
    let mut by_asset: BTreeMap<String, Vec<AssetWant>> = BTreeMap::new();
    for want in wants {
        by_path.insert(want.path.clone(), want.clone());
        by_asset
            .entry(want.asset.clone())
            .or_default()
            .push(want.clone());
        let path = want.path.clone();
        match jobs.last_mut() {
            Some(job) if job.wants.last().is_some_and(|w| w.asset == want.asset) => {
                job.wants.push(want);
            }
            _ => jobs.push(AssetJob {
                wants: vec![want],
                graphs: Arc::clone(graphs),
                budget: Arc::clone(budget),
                makes: Vec::new(),
                skip: BTreeSet::new(),
                ahead_only: false,
            }),
        }
        job_of.insert(path, jobs.len().saturating_sub(1));
    }
    // The files a surface or a layer is made of are not decoded by themselves: in the job
    // that reads each of them (the making job gets the others as wants, read again there and
    // not decoded either), unless a decal or a sheet shows the file.
    let mut skip: BTreeSet<String> = BTreeSet::new();
    for make in makes
        .iter()
        .filter(|make| !matches!(make, Make::Variants { .. }))
    {
        let files = make.files();
        if !matches!(make, Make::Read { .. }) {
            skip.extend(files.iter().filter(|file| !shown.contains(*file)).cloned());
        }
        let Some(at) = files.iter().find_map(|file| job_of.get(file)) else {
            continue;
        };
        let Some(job) = jobs.get_mut(*at) else {
            continue;
        };
        let extra = files
            .iter()
            .filter(|file| !job.wants.iter().any(|want| &want.path == *file))
            .filter_map(|file| {
                by_path
                    .get(file)
                    .cloned()
                    .or_else(|| handed_before(file).into_iter().next())
            })
            .collect();
        job.makes.push((make.clone(), extra));
    }
    for job in &mut jobs {
        job.skip = skip.clone();
    }
    // The variants of the models the look's entities show: a job each, after the files'.
    for make in makes
        .iter()
        .filter(|make| matches!(make, Make::Variants { .. }))
    {
        let mut wants: Vec<AssetWant> = Vec::new();
        for file in make.files() {
            let of_the_batch = by_asset.get(&file).into_iter().flatten().cloned();
            let handed = handed_before(&file);
            for want in of_the_batch.chain(handed) {
                if !wants.iter().any(|kept| kept.path == want.path) {
                    wants.push(want);
                }
            }
        }
        // A body no pack has: nothing to read, and the build says why.
        if wants.is_empty() {
            continue;
        }
        jobs.push(AssetJob {
            wants,
            graphs: Arc::clone(graphs),
            budget: Arc::clone(budget),
            makes: vec![(make.clone(), Vec::new())],
            skip: BTreeSet::new(),
            ahead_only: true,
        });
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
            &gamecraft_render::DecodeBudget::shared(),
            &[],
            &BTreeSet::new(),
            &|_| Vec::new(),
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

    /// Every image file a job reads is decoded on the thread (a road's and a layer's not by
    /// itself: its surface or its images are made ahead as a whole, unless a decal or a sheet
    /// shows the file), a model's own images with its read, and the same bytes once; what was
    /// decoded is what the spot decodes.
    #[test]
    fn a_job_decodes_its_images_and_its_model_s_and_makes_the_surface_it_was_given() {
        let (dir, a, b) = pack_with_roads("images");
        let graphs = Arc::new(BTreeMap::new());
        let budget = gamecraft_render::DecodeBudget::shared();
        // The road's two images are two assets; the surface goes to the job of the first,
        // with a want for the second. Neither is decoded by itself: the surface is baked of
        // them, and nothing shows them as a decal or a sheet.
        let jobs = jobs_of(
            vec![
                road_file(&dir, "roads/a.png", "roads/a.png"),
                road_file(&dir, "roads/b_n.png", "roads/b_n.png"),
            ],
            &graphs,
            &budget,
            std::slice::from_ref(&surface()),
            &BTreeSet::new(),
            &|_| Vec::new(),
        );
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].makes.len(), 1, "the surface goes to its base's job");
        assert_eq!(jobs[0].makes[0].1.len(), 1, "with the normal map's want");
        assert_eq!(jobs[0].makes[0].1[0].path, "roads/b_n.png");
        let both: BTreeSet<String> = ["roads/a.png", "roads/b_n.png"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(
            jobs[0].skip, both,
            "every job skips both: the surface is made of them"
        );
        assert_eq!(jobs[1].skip, both);
        assert!(jobs[1].makes.is_empty());
        let read: Vec<ReadAsset> = jobs.into_iter().map(read_asset).collect();
        // The files are handed over as ever; the images are in the surface, not one by one.
        assert_eq!(read[0].decoded.images.len(), 0);
        assert_eq!(read[1].decoded.images.len(), 0);
        assert_eq!(read[0].files, vec![("roads/a.png".to_string(), a.clone())]);
        assert_eq!(
            read[1].files,
            vec![("roads/b_n.png".to_string(), b.clone())]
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
        assert!(read.iter().all(|asset| asset.deferred.is_empty()));
        // The same road, with its base image shown by a decal: that file is decoded by itself
        // too, once.
        let jobs = jobs_of(
            vec![road_file(&dir, "roads/a.png", "roads/a.png")],
            &graphs,
            &budget,
            std::slice::from_ref(&surface()),
            &["roads/a.png".into()].into_iter().collect(),
            &|path: &str| vec![road_file(&dir, path, path)],
        );
        let read = read_asset(jobs.into_iter().next().unwrap());
        assert_eq!(read.decoded.images.len(), 1, "the decal's image");
        assert_eq!(
            read.decoded.surfaces.len(),
            1,
            "and the surface, of the same file"
        );
        // A model's job: its own images decoded with its read (the crate's texture is 64 x 64).
        let demo = std::fs::canonicalize(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo"),
        )
        .unwrap();
        let job = AssetJob {
            wants: vec![road_file(&demo, "models/crate.glb", "models/crate.glb")],
            graphs,
            budget: Arc::clone(&budget),
            makes: Vec::new(),
            skip: BTreeSet::new(),
            ahead_only: false,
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
            budget: Arc::clone(&budget),
            makes: Vec::new(),
            skip: BTreeSet::new(),
            ahead_only: false,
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
        let budget = gamecraft_render::DecodeBudget::shared();
        let wants = vec![
            road_file(&dir, "roads/a.png", "roads/a.png"),
            want(1),
            want(2),
            road_file(&dir, "roads/b_n.png", "roads/b_n.png"),
        ];
        for job in jobs_of(wants, &graphs, &budget, &[], &BTreeSet::new(), &|_| {
            Vec::new()
        }) {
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

    /// The oracle of the bound: a batch of images of at least four times a small budget
    /// never has more than the budget waiting, wherever it waits (on the threads, in the
    /// hand-over on its way, in the reader's held results, in what the frames were given and
    /// in the renderer's store), and every image is decoded once in all, threads and frames
    /// together: what a thread made ahead is taken by the frame that uploads it; what it
    /// could not make for lack of room is decoded by that frame on the spot and never asked
    /// again; what it makes later, as the uploads free room, is taken by the frame that
    /// uploads it after. The frames upload a few files at a time, as a loading screen does.
    #[test]
    fn what_waits_decoded_never_passes_the_budget_and_no_image_is_decoded_twice() {
        // Twelve images of 64 x 64 (16 KB decoded each) and a budget of two and a half.
        const N: usize = 12;
        const A_FRAME_UPLOADS: usize = 2;
        let dir = std::env::temp_dir().join("gamecraft-decode-ahead-bound");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets/decals")).unwrap();
        let png = |shade: u8| {
            let side = 64u32;
            let mut bytes = Vec::new();
            for i in 0..side * side {
                bytes.extend([shade, (i % 7) as u8, shade / 2, 255]);
            }
            gamecraft_render::encode_png(&bytes, side, side).unwrap()
        };
        let files: Vec<Vec<u8>> = (0..N).map(|at| png(20 + at as u8)).collect();
        for (at, bytes) in files.iter().enumerate() {
            std::fs::write(dir.join(format!("assets/decals/{at}.png")), bytes).unwrap();
        }
        let cost = |bytes: &[u8]| gamecraft_render::DecodeBudget::image_cost(bytes).unwrap();
        let one = cost(&files[0]);
        let budget = gamecraft_render::DecodeBudget::shared_of(one * 5 / 2);
        assert!(
            budget.max_bytes() * 4 <= one * N as u64,
            "the batch is four times the budget"
        );
        // The threads sleep as they decode, so results wait on the way.
        let work: Work<AssetJob, ReadAsset> = Arc::new(|job: AssetJob| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            read_asset(job)
        });
        let mut reader = AssetReader::new(4, work);
        let graphs = Arc::new(BTreeMap::new());
        let wants: Vec<AssetWant> = (0..N)
            .map(|at| {
                road_file(
                    &dir,
                    &format!("decals/{at}.png"),
                    &format!("decals/{at}.png"),
                )
            })
            .collect();
        let jobs = jobs_of(
            wants,
            &graphs,
            &budget,
            &[],
            &(0..N)
                .map(|at| format!("decals/{at}.png"))
                .collect::<BTreeSet<_>>(),
            &|_| Vec::new(),
        );
        reader.ask_first(jobs, |job| job.priority());

        // The frames: what the view does. The store is the renderer's; a frame uploads a
        // few of the files given so far (its build takes a result ahead or decodes on the
        // spot), the files it asked ahead are left for the result; what was deferred is
        // asked again as room comes free, unless the frame uploaded it already.
        let mut given: Vec<(String, Vec<u8>)> = Vec::new();
        let mut store = gamecraft_render::ImagesAhead::over(Arc::clone(&budget));
        let mut deferred: Vec<Deferred> = Vec::new();
        let mut uploaded: BTreeSet<String> = BTreeSet::new();
        let mut asked_ahead: BTreeSet<String> = BTreeSet::new();
        let mut decoded_by_threads = 0usize;
        let mut most = 0u64;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "the hand-over never ends: {} given, {} uploaded, {} ahead, {} deferred",
                given.len(),
                uploaded.len(),
                reader.ahead_on_their_way(),
                deferred.len()
            );
            std::thread::yield_now();
            for asset in reader.poll() {
                for path in asset.asked_paths() {
                    asked_ahead.remove(&path);
                }
                given.extend(asset.files);
                decoded_by_threads += asset.decoded.images.len();
                store.provide(asset.decoded);
                deferred.extend(asset.deferred);
            }
            // Ask again what fits and is not uploaded yet, as a frame does.
            let mut again = Vec::new();
            let mut left = Vec::new();
            for d in std::mem::take(&mut deferred) {
                let paths: Vec<String> = d.job.wants.iter().map(|w| w.path.clone()).collect();
                if paths.iter().all(|path| uploaded.contains(path)) {
                    continue;
                }
                if budget.room_for(d.cost) {
                    again.push(d.job);
                } else {
                    left.push(d);
                }
            }
            deferred = left;
            if !again.is_empty() {
                for job in &again {
                    for want in &job.wants {
                        asked_ahead.insert(want.path.clone());
                    }
                }
                reader.ask_ahead(again, |job| job.priority());
            }
            // The frame uploads a few of the files given, in their order.
            let mut uploads = 0;
            for (path, bytes) in &given {
                if uploads == A_FRAME_UPLOADS
                    || uploaded.contains(path)
                    || asked_ahead.contains(path)
                {
                    continue;
                }
                let _ = store.decode(bytes.as_slice());
                uploaded.insert(path.clone());
                uploads += 1;
            }
            most = most.max(budget.waiting());
            assert!(
                budget.waiting() <= budget.max_bytes(),
                "what waits ({}) passes the budget ({})",
                budget.waiting(),
                budget.max_bytes()
            );
            if reader.outstanding() == 0
                && reader.ahead_on_their_way() == 0
                && deferred.is_empty()
                && uploaded.len() == N
            {
                break;
            }
        }
        let counts = store.counts();
        assert_eq!(given.len(), N, "every file comes handed over, once");
        assert_eq!(
            decoded_by_threads,
            usize::try_from(counts.images.taken).unwrap(),
            "every result the threads made was taken by a frame"
        );
        assert_eq!(
            decoded_by_threads + usize::try_from(counts.images.made).unwrap(),
            N,
            "every image decoded once in all: {decoded_by_threads} ahead, {} on frames",
            counts.images.made
        );
        assert!(
            counts.images.made > 0,
            "a batch four times the budget leaves images for the frames"
        );
        assert!(
            most <= budget.max_bytes() && most > 0,
            "the most that waits is {most}, the budget {}",
            budget.max_bytes()
        );
        assert_eq!(
            budget.waiting(),
            0,
            "nothing waits once every image is uploaded"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The threads take the jobs that bake a surface or read a layer first, then the images
    /// decals and sheets show, then the models', and keep the order asked within each.
    #[test]
    fn the_threads_take_the_surfaces_and_layers_first_then_the_decals_then_the_models() {
        let budget = gamecraft_render::DecodeBudget::shared();
        let job = |asset: &str, makes: Vec<(Make, Vec<AssetWant>)>| AssetJob {
            wants: vec![AssetWant {
                asset: asset.into(),
                path: asset.into(),
                source: AssetSource::Bytes(vec![0]),
            }],
            graphs: Arc::new(BTreeMap::new()),
            budget: Arc::clone(&budget),
            makes,
            skip: BTreeSet::new(),
            ahead_only: false,
        };
        assert_eq!(job("roads/a.png", vec![(surface(), vec![])]).priority(), 0);
        assert_eq!(job("decals/d.png", vec![]).priority(), 1);
        assert_eq!(job("sprites/s.png", vec![]).priority(), 1);
        assert_eq!(job("models/crate.glb", vec![]).priority(), 2);
        // Asked with models first: done by priority, given out in the order asked.
        let asking = std::thread::current().id();
        let done: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let work: Work<AssetJob, ReadAsset> = {
            let done = Arc::clone(&done);
            Arc::new(move |job: AssetJob| {
                if std::thread::current().id() != asking {
                    done.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(job.wants[0].path.clone());
                }
                read_asset(job)
            })
        };
        let mut reader = AssetReader::new(1, work);
        reader.ask_first(
            vec![
                job("models/1.glb", vec![]),
                job("models/2.glb", vec![]),
                job("decals/d.png", vec![]),
                job("sprites/s.png", vec![]),
                job("roads/a.png", vec![(surface(), vec![])]),
            ],
            |job| job.priority(),
        );
        let read = reader.wait();
        let paths: Vec<String> = read
            .iter()
            .flat_map(|asset| asset.files.iter().map(|(path, _)| path.clone()))
            .collect();
        assert_eq!(
            paths,
            [
                "models/1.glb",
                "models/2.glb",
                "decals/d.png",
                "sprites/s.png",
                "roads/a.png"
            ],
            "given out in the order asked"
        );
        let done = done.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(
            done.first().map(String::as_str),
            Some("roads/a.png"),
            "the surface first"
        );
        assert_eq!(
            done[1..3],
            ["decals/d.png", "sprites/s.png"],
            "then the decals and sheets"
        );
        assert_eq!(
            done[3..],
            ["models/1.glb", "models/2.glb"],
            "then the models, in order"
        );
    }

    /// A job that panics after it reserved room gives the room back as it unwinds: nothing
    /// waits for ever for room that no result holds.
    #[test]
    fn a_job_that_panics_gives_its_room_back() {
        let budget = gamecraft_render::DecodeBudget::shared_of(1 << 20);
        let asking = std::thread::current().id();
        let work: Work<AssetJob, ReadAsset> = {
            let budget = Arc::clone(&budget);
            Arc::new(move |job: AssetJob| {
                // Room for the job's cost, as a decoding reserves it; then the thread dies.
                // (On the thread that asks, after a thread died, the job is done as ever.)
                let _room = budget.reserve_for(u64::from(job.priority()) + 4096);
                if std::thread::current().id() != asking {
                    panic!("after the reservation");
                }
                read_asset(job)
            })
        };
        let mut reader = AssetReader::new(2, work);
        let job = AssetJob {
            wants: vec![AssetWant {
                asset: "decals/d.png".into(),
                path: "decals/d.png".into(),
                source: AssetSource::Bytes(vec![0; 16]),
            }],
            graphs: Arc::new(BTreeMap::new()),
            budget: Arc::clone(&budget),
            makes: Vec::new(),
            skip: BTreeSet::new(),
            ahead_only: false,
        };
        reader.ask(vec![job]);
        let read = reader.wait();
        assert_eq!(read.len(), 1, "done by the thread that asks");
        assert_eq!(reader.done_here(), 1);
        assert_eq!(budget.waiting(), 0, "the room came back with the unwind");
    }

    /// A make whose files were handed over before is made from where the host says they
    /// lie; one whose files are nowhere is not made ahead, and the build makes it.
    #[test]
    fn a_make_takes_the_wants_it_lacks_from_the_hand_over_or_the_host() {
        let (dir, _a, _b) = pack_with_roads("makes");
        let graphs = Arc::new(BTreeMap::new());
        let budget = gamecraft_render::DecodeBudget::shared();
        // Only the base image is new: the normal map's want comes from the host.
        let jobs = jobs_of(
            vec![road_file(&dir, "roads/a.png", "roads/a.png")],
            &graphs,
            &budget,
            std::slice::from_ref(&surface()),
            &BTreeSet::new(),
            &|path: &str| vec![road_file(&dir, path, path)],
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
            &budget,
            std::slice::from_ref(&surface()),
            &BTreeSet::new(),
            &|path: &str| vec![road_file(&dir, path, path)],
        );
        assert!(jobs[0].makes.is_empty());
        // New, but the host does not know the other file: made ahead from what there is,
        // and says so as the build would.
        let jobs = jobs_of(
            vec![road_file(&dir, "roads/a.png", "roads/a.png")],
            &graphs,
            &budget,
            std::slice::from_ref(&surface()),
            &BTreeSet::new(),
            &|_| Vec::new(),
        );
        let read = read_asset(jobs.into_iter().next().unwrap());
        let why = read.decoded.surfaces[0].baked().unwrap_err().to_string();
        assert!(why.contains("roads/b_n.png"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

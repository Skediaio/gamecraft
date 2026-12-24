//! Reads the files of a hand-over on threads the window owns, while frames are drawn
//! (`docs/design/streaming.md`, *Reading off the frame*).
//!
//! The host lists what the view needs and has not been given
//! (`gamecraft_automation::Host::wanted_assets`); the [`AssetReader`] reads those files on its
//! threads, and reads the models they are ([`read_asset`]), and a frame takes what has
//! arrived, without reading or waiting. The results are given out **in the order they were
//! asked for**, whichever finished first ([`InOrder`]), and a hand-over's files together. So
//! what the view was given after any number of frames is the first hand-overs of what reading
//! on the spot gives, and once everything arrived it is all of them, file for file.
//!
//! The threads belong to the window (layer L5; nothing below it has one) and are joined when
//! the reader is dropped. A reader whose threads could not be started, or whose threads are
//! gone, reads on the thread that asks, and so is a job that panicked on its thread done
//! again: it is slower, and never wrong or stuck.

use gamecraft_automation::AssetWant;
use gamecraft_render::ModelAhead;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// How many threads read: files are small and many, and two keep a slow one from holding the
/// rest.
pub const READER_THREADS: usize = 2;

/// Hands out what arrives in the order it was asked for, whatever order it arrives in.
#[derive(Debug)]
pub struct InOrder<T> {
    /// The number the next ask gets.
    issued: u64,
    /// The number of the next result to hand out.
    next: u64,
    /// What arrived before something asked earlier did.
    waiting: BTreeMap<u64, T>,
}

impl<T> Default for InOrder<T> {
    fn default() -> Self {
        Self {
            issued: 0,
            next: 0,
            waiting: BTreeMap::new(),
        }
    }
}

impl<T> InOrder<T> {
    /// The number of a new ask: its place in the order.
    pub fn ask(&mut self) -> u64 {
        let number = self.issued;
        self.issued = self.issued.saturating_add(1);
        number
    }

    /// The result of ask `number` arrived. One that was never asked, or that arrived before,
    /// is dropped.
    pub fn arrive(&mut self, number: u64, result: T) {
        if number >= self.next && number < self.issued {
            self.waiting.entry(number).or_insert(result);
        }
    }

    /// What can be handed out now: the results of the asks up to the first that has not
    /// arrived, in the order asked.
    pub fn ready(&mut self) -> Vec<T> {
        let mut out = Vec::new();
        while let Some(result) = self.waiting.remove(&self.next) {
            out.push(result);
            self.next = self.next.saturating_add(1);
        }
        out
    }

    /// How many asks have not been handed out yet.
    pub fn outstanding(&self) -> u64 {
        self.issued.saturating_sub(self.next)
    }
}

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

/// The files of one asset, read, and the model they are when they are one, read ahead of
/// the frame that uploads it (`gamecraft_render::read_model_ahead`).
pub struct ReadAsset {
    /// The files that could be read, by their paths inside `assets/`, in the order asked.
    pub files: Vec<(String, Vec<u8>)>,
    /// The model, read from those files and the graphs known so far.
    pub model: Option<ModelAhead>,
}

/// The job of one asset: its files, and the state machine graphs of the project handed over
/// so far (a model may name one; they are small texts the host holds).
#[derive(Clone)]
pub struct AssetJob {
    /// The files of the asset, in the order of the hand-over.
    pub wants: Vec<AssetWant>,
    /// The graphs, by their paths in a pack.
    pub graphs: Arc<BTreeMap<String, Vec<u8>>>,
}

/// Whether an asset path names a model (`.glb` or `.gltf`).
fn is_model(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".glb") || lower.ends_with(".gltf")
}

/// Does an [`AssetJob`]: reads its files as a hand-over does, and reads the model they are.
/// It touches files and plain data only, so a reader's thread runs it.
pub fn read_asset(job: AssetJob) -> ReadAsset {
    let asset = job.wants.first().map(|want| want.asset.clone());
    let files: Vec<(String, Vec<u8>)> = job.wants.into_iter().filter_map(AssetWant::read).collect();
    let model = asset.filter(|asset| is_model(asset)).map(|asset| {
        let mut seen: BTreeMap<String, Vec<u8>> = job.graphs.as_ref().clone();
        seen.extend(files.iter().cloned());
        gamecraft_render::read_model_ahead(&asset, &seen)
    });
    ReadAsset { files, model }
}

/// The wants of a hand-over as one batch of jobs: the files of an asset together (they
/// follow each other), each job with `graphs`.
pub fn jobs_of(wants: Vec<AssetWant>, graphs: &Arc<BTreeMap<String, Vec<u8>>>) -> Vec<AssetJob> {
    let mut jobs: Vec<AssetJob> = Vec::new();
    for want in wants {
        match jobs.last_mut() {
            Some(job) if job.wants.last().is_some_and(|w| w.asset == want.asset) => {
                job.wants.push(want);
            }
            _ => jobs.push(AssetJob {
                wants: vec![want],
                graphs: Arc::clone(graphs),
            }),
        }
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
}

//! Compiles the renderer's pipelines beside the frames (`docs/design/hud.md`, *Loading
//! screens*): the driver's first compile of the scene's shaders takes a minute of one core on
//! a small machine, so the window compiles them on threads of its own while the loading
//! screen shows, and counts them there ([`gamecraft_project::loading::Stage::Pipelines`]).
//! What a file that comes while the game is played brings is compiled the same way, on one
//! thread, and a pipeline that a frame needs before it is there is counted. In the browser there
//! are no threads: a frame hands one pipeline to the browser's own process, and the next when
//! that one is compiled.
//!
//! The driver compiles the first pipeline of a shader and finds the others in its cache, so
//! two pipelines of one shader never compile at once. The threads belong to the window
//! (layer L5) and are joined when the compiler is dropped: closing a window may wait for the
//! one shader each of them is at.

use gamecraft_render::PipelineJob;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use web_time::Instant;

/// How long a frame compiles natively where there are no threads, milliseconds: one pipeline at
/// least. In a browser it is one pipeline ([`Compiler::slice`]).
pub const SLICE_MS: f64 = 8.0;

/// Most names of late pipelines that are told.
const MAX_LATE_NAMES: usize = 16;

/// Pipelines to compile and those that were, on threads or in slices.
pub struct Compiler {
    /// Every pipeline asked for since [`Compiler::begin`]: what a loading counts.
    listed: Vec<PipelineJob>,
    /// Those that frames of the game needed too early ([`Compiler::late`]).
    late: Vec<PipelineJob>,
    shared: Shared,
    workers: Vec<JoinHandle<()>>,
    /// The pipelines of the last slice, until the GPU's own process is through with them
    /// ([`Compiler::slice`]).
    behind: usize,
    caught_up: Arc<AtomicBool>,
    /// The queue of the device the pipelines are for.
    queue: wgpu::Queue,
}

/// The threads that compile: all of the machine's but one, which draws the loading screen.
pub fn threads() -> usize {
    if cfg!(target_arch = "wasm32") {
        return 0;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
}

impl Compiler {
    /// A compiler for the device of `queue` with `threads` threads ([`threads`]); none, and
    /// [`Compiler::slice`] does the work.
    pub fn new(threads: usize, queue: wgpu::Queue) -> Compiler {
        let shared = Shared::default();
        let workers = start(&shared, threads);
        Compiler {
            listed: Vec::new(),
            late: Vec::new(),
            shared,
            workers,
            behind: 0,
            caught_up: Arc::new(AtomicBool::new(true)),
            queue,
        }
    }

    /// A loading begins: it counts from here, with what is still to compile, on every thread.
    pub fn begin(&mut self) {
        self.listed.retain(|job| !job.is_compiled());
        self.set_playing(false);
    }

    /// The game is played: one thread compiles and the others leave the machine to it.
    pub fn play(&mut self) {
        self.set_playing(true);
    }

    fn set_playing(&mut self, on: bool) {
        let mut queue = locked(&self.shared);
        if queue.playing != on {
            queue.playing = on;
            self.shared.1.notify_all();
        }
    }

    /// Asks for `jobs`, in their order, after what was asked before; those asked already are
    /// passed over.
    pub fn ask(&mut self, jobs: Vec<PipelineJob>) {
        let new: Vec<PipelineJob> = jobs
            .into_iter()
            .filter(|job| !job.is_compiled() && !self.listed.contains(job))
            .collect();
        if new.is_empty() {
            return;
        }
        self.listed.extend(new.iter().cloned());
        locked(&self.shared).waiting.extend(new);
        self.shared.1.notify_all();
    }

    /// Asks for what frames of the game needed and found not compiled: the frame compiled it
    /// itself, or left the particles out that need it. Each is counted once.
    pub fn ask_late(&mut self, jobs: Vec<PipelineJob>) {
        for job in &jobs {
            if !self.late.contains(job) {
                self.late.push(job.clone());
            }
        }
        self.ask(jobs);
    }

    /// How many are compiled of how many that were asked for since [`Compiler::begin`].
    pub fn progress(&self) -> (u64, u64) {
        let done = self.listed.iter().filter(|job| job.is_compiled()).count();
        let done = done.saturating_sub(self.behind());
        (count(done), count(self.listed.len()))
    }

    /// Whether everything asked for is compiled, or was given up ([`Compiler::gave_up`]).
    pub fn is_done(&self) -> bool {
        self.behind() == 0
            && self
                .listed
                .iter()
                .all(|job| job.is_compiled() || self.gave_up(job))
    }

    /// Whether compiling `job` ended in a panic: nobody waits for it, and the frame that needs
    /// it does as before.
    pub fn gave_up(&self, job: &PipelineJob) -> bool {
        locked(&self.shared).failed.contains(job)
    }

    /// How many pipelines a frame of the game needed before they were compiled.
    pub fn late(&self) -> u64 {
        count(self.late.len())
    }

    /// Their names, the first [`MAX_LATE_NAMES`].
    pub fn late_names(&self) -> Vec<&str> {
        let names = self.late.iter().map(PipelineJob::label);
        names.take(MAX_LATE_NAMES).collect()
    }

    fn behind(&self) -> usize {
        if self.caught_up.load(Ordering::Acquire) {
            0
        } else {
            self.behind
        }
    }

    /// The next job for this thread; the lock is not held while it is compiled.
    fn next(&self) -> Option<PipelineJob> {
        locked(&self.shared).take()
    }

    /// Where no thread compiles, a slice of it here: for [`SLICE_MS`], one pipeline at least.
    /// A browser takes the call at once and compiles in the process that also draws the page:
    /// the clock says nothing there, so a slice is one pipeline, and the next waits until that
    /// process is through with it. The page draws between any two, and what is counted is
    /// compiled.
    pub fn slice(&mut self) {
        if !self.workers.is_empty() || !self.caught_up.load(Ordering::Acquire) {
            return;
        }
        self.behind = 0;
        let clock = Instant::now();
        while let Some(job) = self.next() {
            let made = compile(&job);
            locked(&self.shared).finished(job, made);
            self.behind = self.behind.saturating_add(1);
            if cfg!(target_arch = "wasm32") || clock.elapsed().as_secs_f64() * 1000.0 >= SLICE_MS {
                break;
            }
        }
        if cfg!(target_arch = "wasm32") && self.behind > 0 {
            self.caught_up.store(false, Ordering::Release);
            let caught_up = Arc::clone(&self.caught_up);
            self.queue.submit([]);
            self.queue
                .on_submitted_work_done(move || caught_up.store(true, Ordering::Release));
        }
    }
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The jobs that wait and the shaders that are being compiled.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<PipelineJob>,
    busy: Vec<String>,
    /// Those that could not be compiled.
    failed: Vec<PipelineJob>,
    /// The game is played: one at a time.
    playing: bool,
    stop: bool,
}

impl Queue {
    /// The next job that may begin, if any: none of its shader is being compiled.
    fn take(&mut self) -> Option<PipelineJob> {
        if self.playing && !self.busy.is_empty() {
            return None;
        }
        let free = |job: &PipelineJob| !self.busy.iter().any(|b| b == job.shader());
        let at = self.waiting.iter().position(free)?;
        let job = self.waiting.remove(at)?;
        self.busy.push(job.shader().to_owned());
        Some(job)
    }

    fn finished(&mut self, job: PipelineJob, made: bool) {
        self.busy.retain(|b| b != job.shader());
        if !made {
            self.failed.push(job);
        }
    }
}

/// Compiles `job` and says whether it is; a panic is told, never passed on.
fn compile(job: &PipelineJob) -> bool {
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.compile()));
    if made.is_err() {
        crate::app::tell(&format!(
            "The pipeline \"{}\" could not be compiled ahead: an internal error (a bug)",
            job.label()
        ));
    }
    made.is_ok()
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn locked(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one thread does until the compiler is dropped.
#[cfg(not(target_arch = "wasm32"))]
fn run(shared: &Shared) {
    let mut queue = locked(shared);
    loop {
        if queue.stop {
            return;
        }
        let Some(job) = queue.take() else {
            queue = shared.1.wait(queue).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        drop(queue);
        let made = compile(&job);
        queue = locked(shared);
        queue.finished(job, made);
        // One that waited for this shader, or for its turn, may begin.
        shared.1.notify_all();
    }
}

/// Starts `threads` threads on `shared`; one that cannot be started is done without.
#[cfg(not(target_arch = "wasm32"))]
fn start(shared: &Shared, threads: usize) -> Vec<JoinHandle<()>> {
    (0..threads)
        .filter_map(|at| {
            let shared = Arc::clone(shared);
            std::thread::Builder::new()
                .name(format!("gamecraft-pipelines-{at}"))
                .spawn(move || run(&shared))
                .ok()
        })
        .collect()
}

/// A page has no threads, and its handles do not leave the one it is.
#[cfg(target_arch = "wasm32")]
fn start(_shared: &Shared, _threads: usize) -> Vec<JoinHandle<()>> {
    Vec::new()
}

impl Drop for Compiler {
    fn drop(&mut self) {
        locked(&self.shared).stop = true;
        self.shared.1.notify_all();
        for worker in self.workers.drain(..) {
            // One that ended in a panic has nothing to say any more.
            let _ = worker.join();
        }
    }
}

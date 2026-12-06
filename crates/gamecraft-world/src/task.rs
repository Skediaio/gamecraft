//! Tasks and workers: the `task` and `worker` components (`docs/design/tasks.md`).
//!
//! **A task is what there is to do at an entity**: `{"type": "task", "kind": "dig",
//! "duration_s": 4}` on a block of earth says a worker can dig it out in four seconds. The
//! kind is a word of the pack's (what the work *is* stays the pack's: the simulation only
//! moves the worker there, keeps it at it for `duration_s` and raises `task_done`); a worker
//! is a character with a `worker` component whose `jobs` name the kinds it takes.
//!
//! **Nothing else is stored.** Who works on a task, how far it got and which tasks are used
//! up are state of the simulation (`gamecraft_sim::tasks`), written to the state hash under
//! its own mark and only while somebody works: a world without a `worker` hashes as it did.
//! A task that is not `repeat` is used up when it is done, until its component changes; one
//! that repeats (a bed to rest in, a store to bring things to) is there for the next worker.
//! `slots` is how many may work on it at once.
//!
//! A worker goes to its task over the ground as any character walks, and over the navigation
//! mesh when its behaviour asks for it (`path: "nav"`): it stands `reach_m` from the middle of
//! what it works on, on the side it came from.

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    TASK_DURATION_DEFAULT_S, TASK_DURATION_MAX_S, TASK_KIND_MAX_CHARS, TASK_SLOTS_MAX,
    WORKER_JOBS_MAX, WORKER_REACH_DEFAULT_M, WORKER_REACH_MAX_M, WORKER_REACH_MIN_M,
};
use serde::{Deserialize, Serialize};

/// The default of [`Task::duration_s`], seconds.
fn default_duration() -> f64 {
    TASK_DURATION_DEFAULT_S
}

/// The default of [`Task::slots`].
fn default_slots() -> u32 {
    1
}

/// The default of [`Worker::reach_m`], metres.
fn default_reach() -> f64 {
    WORKER_REACH_DEFAULT_M
}

/// Bit equality: only the exact default is left out, so a world that sets it keeps its text.
fn is(v: &f64, default: f64) -> bool {
    v.to_bits() == default.to_bits()
}

fn is_default_duration(v: &f64) -> bool {
    is(v, TASK_DURATION_DEFAULT_S)
}

fn is_default_slots(v: &u32) -> bool {
    *v == 1
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_default_reach(v: &f64) -> bool {
    is(v, WORKER_REACH_DEFAULT_M)
}

/// Whether `name` is a word a kind of work may be: 1 to [`TASK_KIND_MAX_CHARS`] of the small
/// letters, the digits and the underscore.
pub fn is_kind_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= TASK_KIND_MAX_CHARS
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// What there is to do at an entity: the `task` component (the module docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// The kind of work, a word of the pack's (`dig`, `haul`, `harvest`): the `jobs` of a
    /// `worker` name the kinds it takes, and the `task_started` and `task_done` events say it.
    pub kind: String,
    /// How long one work takes, seconds, 0 to [`TASK_DURATION_MAX_S`]. Default 1.
    #[serde(
        default = "default_duration",
        skip_serializing_if = "is_default_duration"
    )]
    pub duration_s: f64,
    /// Whether the task stays for the next worker once it is done (a bed to rest in, a store
    /// to bring things to). Default false: the task is used up, until its component changes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeat: bool,
    /// How many workers may work on it at once, 1 to [`TASK_SLOTS_MAX`]. Default 1.
    #[serde(default = "default_slots", skip_serializing_if = "is_default_slots")]
    pub slots: u32,
}

impl Task {
    /// A task of `kind` that takes one second, once, by one worker.
    pub fn of(kind: impl Into<String>) -> Task {
        Task {
            kind: kind.into(),
            duration_s: TASK_DURATION_DEFAULT_S,
            repeat: false,
            slots: 1,
        }
    }

    /// Whether a worker whose jobs are `jobs` takes this task: one of them is its kind.
    pub fn wanted_by(&self, jobs: &[String]) -> bool {
        jobs.iter().any(|job| job == &self.kind)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !is_kind_name(&self.kind) {
            return Err(ctx.invalid(
                "task.kind",
                if self.kind.is_empty() {
                    "empty".to_owned()
                } else {
                    format!("{:?}", self.kind)
                },
                format!(
                    "a kind of work is 1 to {TASK_KIND_MAX_CHARS} of the small letters, the \
                     digits and the underscore (a word of the pack's, as a `worker`'s `jobs` \
                     name it)"
                ),
            ));
        }
        ctx.range(
            "task.duration_s",
            self.duration_s,
            0.0,
            TASK_DURATION_MAX_S,
            " seconds",
        )?;
        if self.slots == 0 {
            return Err(ctx.invalid(
                "task.slots",
                0,
                "at least 1 worker works on a task; raise it for a place several may use at \
                 once",
            ));
        }
        if self.slots > TASK_SLOTS_MAX {
            return Err(ctx.invalid(
                "task.slots",
                self.slots,
                format!("at most {TASK_SLOTS_MAX} workers work on one task at once"),
            ));
        }
        Ok(())
    }
}

/// A character that does tasks: the `worker` component (the module docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worker {
    /// The kinds of work it takes (`task.kind`), each once, at most [`WORKER_JOBS_MAX`]. A
    /// worker with none stands and waits. Default none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<String>,
    /// How far it reaches from the middle of what it works on, metres, 0.5 to
    /// [`WORKER_REACH_MAX_M`]: a worker within it works. Default 2.
    #[serde(default = "default_reach", skip_serializing_if = "is_default_reach")]
    pub reach_m: f64,
}

impl Default for Worker {
    /// A worker that takes no work and reaches 2 m.
    fn default() -> Self {
        Worker {
            jobs: Vec::new(),
            reach_m: WORKER_REACH_DEFAULT_M,
        }
    }
}

impl Worker {
    /// A worker that takes the kinds `jobs`, reaching 2 m.
    pub fn of(jobs: &[&str]) -> Worker {
        Worker {
            jobs: jobs.iter().map(|s| s.to_string()).collect(),
            ..Worker::default()
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.jobs.len() > WORKER_JOBS_MAX {
            return Err(ctx.invalid(
                "worker.jobs",
                format!("{} kinds", self.jobs.len()),
                format!("a worker takes at most {WORKER_JOBS_MAX} kinds of work"),
            ));
        }
        for (i, job) in self.jobs.iter().enumerate() {
            let field = format!("worker.jobs[{i}]");
            if !is_kind_name(job) {
                return Err(ctx.invalid(
                    field.clone(),
                    format!("{job:?}"),
                    format!(
                        "a kind of work is 1 to {TASK_KIND_MAX_CHARS} of the small letters, the \
                         digits and the underscore, as the tasks' `kind` name it"
                    ),
                ));
            }
            if self.jobs.iter().take(i).any(|other| other == job) {
                return Err(ctx.invalid(
                    field,
                    format!("{job:?}"),
                    "a kind of work is listed more than once; list each once",
                ));
            }
        }
        ctx.range(
            "worker.reach_m",
            self.reach_m,
            WORKER_REACH_MIN_M,
            WORKER_REACH_MAX_M,
            " metres",
        )?;
        Ok(())
    }
}

//! Tasks and workers: work to do at a place, and the characters that do it.
//!
//! A [`Task`] on an entity says what there is to do there: a kind (a word of the pack's), how
//! long one work takes, whether there is work again once one is done, and how many may work on
//! it at once. A [`Worker`] on a character says which kinds of work it takes and how far it
//! reaches. What a kind of work *does* stays with the pack: scripts that run on
//! `task_started` and `task_done`, the events raised when the work begins and when it is done.
//! The simulation only brings the worker there and keeps it at the work.
//!
//! Each tick a worker without a task takes the nearest one it has a job for that has a slot
//! free: nearest by distance, the lowest id first at equal distance. It goes there over the
//! mesh when its behaviour says so, and straight otherwise. Its goal is a stand point: the
//! task's position moved towards where the worker stood when it took the task. Within its
//! reach it stands facing the task for the duration, counted in whole ticks and fixed when the
//! work begins, and raises `task_done`. A task that does not repeat is then used up until its
//! component changes. A task whose way is blocked, or that its worker did not get nearer to
//! for ten seconds, is left alone for ten seconds by everybody: stalled.
//!
//! What the simulation keeps is in the state hash under [`HASH_MARK_TASKS`], written only
//! while some exists: a world without workers hashes as it did.

use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::{Entity, EntityId, Task, WalkStyle, Worker, World};

use crate::TICK_HZ;
use crate::behaviour::{Decision, Mind, yaw_towards};
use crate::events::EventKind;
use crate::steer::Steer;

/// Marks what the workers do and the tasks used up or stalled, in the state hash, only while
/// some exists (a world without workers hashes as it did).
pub const HASH_MARK_TASKS: u64 = 0x7A5C_B00B_1E55_7A5C;
/// How far from the task's position a worker stands to work, metres, at most three quarters of
/// its reach. The way there leads to open ground beside the task, not into it.
pub const STAND_OFF_M: f64 = 1.5;
/// How long a task nobody reaches is left alone by everybody, in ticks: ten seconds.
pub const STALL_TICKS: u64 = 10 * TICK_HZ as u64;
/// How long a worker tries to get to its task without getting nearer before it gives up, in
/// ticks: ten seconds.
pub const NO_PROGRESS_TICKS: u64 = 10 * TICK_HZ as u64;
/// What getting nearer means: at least this much closer to its goal, metres.
pub const NEARER_M: f64 = 0.1;

/// The ticks one work of `duration_s` takes, rounded to whole ticks: fixed when the work
/// begins, so it ends on the same tick on every run.
pub fn ticks_of(duration_s: f64) -> u64 {
    let ticks = (duration_s * f64::from(TICK_HZ)).round();
    if ticks.is_finite() && ticks >= 1.0 {
        ticks as u64
    } else {
        0
    }
}

/// Where a worker stands to work on a task at `at`: `at` moved [`STAND_OFF_M`], at most three
/// quarters of its reach, towards where the worker stands, at the height of its feet. A worker
/// standing on the task itself stands off in front of where it faces.
fn stand_point(me: [f64; 3], at: [f64; 3], reach_m: f64, facing_deg: f64) -> [f64; 3] {
    let (dx, dz) = (me[0] - at[0], me[2] - at[2]);
    let d = (dx * dx + dz * dz).sqrt();
    let (ux, uz) = if d.is_finite() && d > 1e-6 {
        (dx / d, dz / d)
    } else {
        let f = gamecraft_math::yaw_forward(facing_deg);
        (f.x, f.z)
    };
    let off = STAND_OFF_M.min(reach_m * 0.75);
    [at[0] + ux * off, me[1], at[2] + uz * off]
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// What a worker does with the task it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskMind {
    /// The entity carrying the task.
    pub target: EntityId,
    /// The task as it was taken: it is let go when the component is no longer this.
    pub task: Task,
    /// Where the worker goes to work: its stand point.
    pub goal: [f64; 3],
    /// The tick the task was taken.
    pub since_tick: u64,
    /// The tick the work began, `None` while the worker is on its way.
    pub working_since_tick: Option<u64>,
    /// The tick the work is done, fixed when it begins.
    pub done_tick: Option<u64>,
    /// The closest the worker has come to its goal, metres, and when that last improved.
    nearer: f64,
    since_nearer: u64,
    /// The corner of the way the worker last walked to: a way that moves on is progress.
    corner: usize,
}

impl TaskMind {
    fn take(
        me: &Entity,
        worker: &Worker,
        target: EntityId,
        task: &Task,
        at: [f64; 3],
        tick: u64,
    ) -> TaskMind {
        let goal = stand_point(me.position, at, worker.reach_m, me.rotation_y_deg);
        let nearer = distance(me.position, goal);
        TaskMind {
            target,
            task: task.clone(),
            goal,
            since_tick: tick,
            working_since_tick: None,
            done_tick: None,
            nearer,
            since_nearer: tick,
            corner: usize::MAX,
        }
    }

    /// The share of the work done, 0 to 1: 0 while the worker is on its way.
    pub fn progress(&self, tick: u64) -> f64 {
        let (Some(since), Some(done)) = (self.working_since_tick, self.done_tick) else {
            return 0.0;
        };
        if tick >= done {
            return 1.0;
        }
        if done <= since {
            return 0.0;
        }
        (tick.saturating_sub(since) as f64 / (done - since) as f64).clamp(0.0, 1.0)
    }

    /// Whether the worker is at the task and working.
    pub fn is_working(&self) -> bool {
        self.working_since_tick.is_some()
    }

    /// What the state hash keeps of it.
    pub(crate) fn write_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u64(self.target.0);
        hasher.write_str(&self.task.kind);
        hasher.write_f64(self.task.duration_s);
        hasher.write_bool(self.task.repeat);
        hasher.write_u64(u64::from(self.task.slots));
        for v in self.goal {
            hasher.write_f64(v);
        }
        hasher.write_u64(self.since_tick);
        hasher.write_u64(self.working_since_tick.unwrap_or(u64::MAX));
        hasher.write_u64(self.done_tick.unwrap_or(u64::MAX));
        hasher.write_f64(self.nearer);
        hasher.write_u64(self.since_nearer);
    }
}

/// The state of the tasks of a running world, while one tick is decided.
pub(crate) struct Tasks<'a> {
    /// What each worker does with the task it holds.
    pub minds: &'a mut BTreeMap<EntityId, TaskMind>,
    /// The tasks used up (one that does not repeat, as its component was when it was done),
    /// until that component changes.
    pub done: &'a mut BTreeMap<EntityId, Task>,
    /// The tasks nobody is to take before a tick, by entity.
    pub stalled: &'a mut BTreeMap<EntityId, u64>,
    /// How many workers hold each task, as the tick began and as they take and let go.
    pub claims: &'a mut BTreeMap<EntityId, u32>,
    /// The entities of the running world with a `task`, in id order.
    pub entities: &'a [EntityId],
    /// The tasks that may have a place, as the tick stands ([`OpenTasks`]).
    pub open: &'a mut OpenTasks,
    /// How many tasks the workers looked at to find work in this tick, as it goes
    /// ([`super::TickWork::task_looks`]).
    pub looks: &'a mut u64,
}

/// The tasks that may have a place as the tick stands: not used up and not stalled, with
/// where they are, in id order. A worker looking for work looks these over and no others,
/// so a world of used-up tasks costs an idle worker nothing (2026-12-06: 240 idle workers
/// over 240 used-up tasks stepped 84 ticks a second in a debug build while each looked at
/// every task each tick, with three map lookups a pair). Built over the tasks once a tick at
/// the first look, and again as soon as one is used up or stalled; the places still free
/// are read as each worker looks, since they change with every task taken and let go.
#[derive(Clone, Debug, Default)]
pub(crate) struct OpenTasks {
    /// An open task: its entity, where it is, and the task.
    list: Vec<(EntityId, [f64; 3], Task)>,
    /// The tick `list` was built for.
    tick: u64,
    /// Whether nothing that closes a task changed since it was built.
    fresh: bool,
}

impl OpenTasks {
    /// A task was used up or stalled: the list is built again before the next look.
    pub(crate) fn invalidate(&mut self) {
        self.fresh = false;
    }
}

impl Tasks<'_> {
    /// The decision of the worker `me` (`mind`), this tick: the task it goes to or works on.
    /// The way it was handed, if any, is walked on, or dropped when it lets a task go.
    pub(crate) fn work(
        &mut self,
        mind: &Mind<'_>,
        worker: &Worker,
        steer: &mut Option<Steer>,
        raised: &mut Vec<EventKind>,
    ) -> Decision {
        let me = mind.me;
        let id = me.id;
        let tick = mind.tick;
        // The task held is let go when it is no longer there as it was taken, or when the
        // worker no longer does that kind of work.
        if self.minds.get(&id).is_some_and(|held| {
            !self.is_open(mind.world, held) || !held.task.wanted_by(&worker.jobs)
        }) {
            self.let_go(id, steer);
        }
        if !self.minds.contains_key(&id)
            && let Some((target, task, at)) = self.nearest(mind, worker)
        {
            *self.claims.entry(target).or_default() += 1;
            self.minds
                .insert(id, TaskMind::take(me, worker, target, &task, at, tick));
        }
        let Some(mut held) = self.minds.get(&id).cloned() else {
            return mind.still();
        };
        let Some(at) = mind.world.entity(held.target).map(|e| e.position) else {
            self.let_go(id, steer);
            return mind.still();
        };
        if distance(me.position, at) > worker.reach_m {
            self.go_there(mind, &mut held, steer)
        } else {
            self.work_at(mind, &mut held, at, raised, steer)
        }
    }

    /// Whether the task `held` took is still there, as it was, and not used up.
    fn is_open(&self, world: &World, held: &TaskMind) -> bool {
        world
            .entity(held.target)
            .and_then(Entity::task)
            .is_some_and(|task| {
                task == &held.task && (task.repeat || self.done.get(&held.target) != Some(task))
            })
    }

    /// The nearest task the worker has a job for, with a slot free, not used up and not
    /// stalled: by distance, the lowest id first at equal distance. Only the tasks that
    /// may have a place are looked at ([`OpenTasks`]).
    fn nearest(&mut self, mind: &Mind<'_>, worker: &Worker) -> Option<(EntityId, Task, [f64; 3])> {
        if !self.open.fresh || self.open.tick != mind.tick {
            self.reopen(mind.world, mind.tick);
        }
        let me = mind.me;
        let mut best: Option<(f64, usize)> = None;
        for (k, (id, at, task)) in self.open.list.iter().enumerate() {
            *self.looks += 1;
            if self
                .claims
                .get(id)
                .is_some_and(|claimed| *claimed >= task.slots)
                || !task.wanted_by(&worker.jobs)
            {
                continue;
            }
            let d = distance(me.position, *at);
            if d.is_finite() && best.is_none_or(|(nearest, _)| d < nearest) {
                best = Some((d, k));
            }
        }
        best.and_then(|(_, k)| {
            self.open
                .list
                .get(k)
                .map(|(id, at, task)| (*id, task.clone(), *at))
        })
    }

    /// The tasks with a place to take, as the tick stands: not used up and not stalled.
    fn reopen(&mut self, world: &World, tick: u64) {
        self.open.list.clear();
        for &id in self.entities {
            let Some(entity) = world.entity(id) else {
                continue;
            };
            let Some(task) = entity.task() else {
                continue;
            };
            let used_up = !task.repeat && self.done.get(&id) == Some(task);
            let stalled = self.stalled.get(&id).is_some_and(|until| *until > tick);
            if !used_up && !stalled {
                self.open.list.push((id, entity.position, task.clone()));
            }
        }
        self.open.tick = tick;
        self.open.fresh = true;
    }

    /// On its way: towards the stand point, over the mesh or straight. A blocked way, or ten
    /// seconds without getting nearer, stalls the task and lets it go.
    fn go_there(
        &mut self,
        mind: &Mind<'_>,
        held: &mut TaskMind,
        steer: &mut Option<Steer>,
    ) -> Decision {
        let me = mind.me;
        let tick = mind.tick;
        let way = steer.as_ref();
        let blocked = way.is_some_and(|s| s.is_for(held.goal) && s.blocked().is_some());
        let to_goal = distance(me.position, held.goal);
        let corner = way.map_or(usize::MAX, |s| s.corner());
        if to_goal < held.nearer - NEARER_M || (way.is_some() && corner != held.corner) {
            held.nearer = held.nearer.min(to_goal);
            held.since_nearer = tick;
        }
        held.corner = corner;
        if blocked || tick.saturating_sub(held.since_nearer) > NO_PROGRESS_TICKS {
            // Nothing comes of it now: left alone for a while by everybody.
            self.stalled
                .insert(held.target, tick.saturating_add(STALL_TICKS));
            self.open.invalidate();
            self.let_go(me.id, steer);
            return mind.still();
        }
        // On its way still: what got nearer, and when, is kept for the next tick.
        self.minds.insert(me.id, held.clone());
        // Over the mesh when the behaviour asks for it: then a way is asked for. Straight
        // otherwise: no way is asked for, and one handed from before is dropped.
        let (input, link, wanted) = if mind.behaviour.path == WalkStyle::Nav {
            let mut wanted = None;
            let (input, link) = mind.head_for(held.goal, false, steer.as_mut(), &mut wanted);
            (input, link, wanted)
        } else {
            *steer = None;
            (mind.go(held.goal, false), None, None)
        };
        let moving = input.forward != 0.0 || input.right != 0.0;
        Decision {
            input,
            wanted,
            gives_way: mind.behaviour.path == WalkStyle::Nav && moving && link.is_none(),
            closes_on: None,
            link,
            problems: Vec::new(),
        }
    }

    /// At the task: the work begins (and is said), and is done on the tick it was counted to.
    fn work_at(
        &mut self,
        mind: &Mind<'_>,
        held: &mut TaskMind,
        at: [f64; 3],
        raised: &mut Vec<EventKind>,
        steer: &mut Option<Steer>,
    ) -> Decision {
        let me = mind.me;
        let tick = mind.tick;
        if held.working_since_tick.is_none() {
            held.working_since_tick = Some(tick);
            held.done_tick = Some(tick.saturating_add(ticks_of(held.task.duration_s)));
            raised.push(EventKind::TaskStarted {
                who: me.id,
                target: held.target,
                kind: held.task.kind.clone(),
            });
        }
        if held.done_tick.is_some_and(|done| tick >= done) {
            raised.push(EventKind::TaskDone {
                who: me.id,
                target: held.target,
                kind: held.task.kind.clone(),
            });
            if !held.task.repeat {
                self.done.insert(held.target, held.task.clone());
                self.open.invalidate();
            }
            self.let_go(me.id, steer);
        } else {
            self.minds.insert(me.id, held.clone());
        }
        Decision {
            input: mind.stand(yaw_towards(me.position, at).unwrap_or(me.rotation_y_deg)),
            wanted: None,
            gives_way: false,
            closes_on: None,
            link: None,
            problems: Vec::new(),
        }
    }

    /// The worker lets its task go: its slot is free again and its way is dropped.
    fn let_go(&mut self, who: EntityId, steer: &mut Option<Steer>) {
        let held = self.minds.remove(&who);
        if let Some(held) = held
            && let Some(claimed) = self.claims.get_mut(&held.target)
        {
            *claimed = claimed.saturating_sub(1);
        }
        *steer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_work_is_whole_ticks() {
        assert_eq!(ticks_of(0.0), 0);
        assert_eq!(ticks_of(1.0), 60);
        assert_eq!(ticks_of(4.0), 240);
        assert_eq!(ticks_of(0.5), 30);
        assert_eq!(ticks_of(-1.0), 0);
        assert_eq!(ticks_of(f64::NAN), 0);
    }

    #[test]
    fn a_stand_point_is_beside_the_task_towards_the_worker() {
        // 1.5 m from the task towards the worker, at the worker's feet.
        let p = stand_point([3.0, 0.0, 4.0], [0.0, 5.0, 0.0], 2.0, 0.0);
        assert!((p[0] - 0.9).abs() < 1e-9, "{p:?}");
        assert!((p[1] - 0.0).abs() < 1e-9, "{p:?}");
        assert!((p[2] - 1.2).abs() < 1e-9, "{p:?}");
        // At most three quarters of the reach.
        let near = stand_point([10.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0, 0.0);
        assert!((near[0] - 0.75).abs() < 1e-9, "{near:?}");
        // A worker on the task itself stands off in front of where it faces: yaw 90 faces west.
        let on_it = stand_point([0.0, 1.0, 0.0], [0.0, 1.0, 0.0], 2.0, 90.0);
        assert!((on_it[0] + 1.5).abs() < 1e-9, "{on_it:?}");
        assert!(
            (on_it[1] - 1.0).abs() < 1e-9 && on_it[2].abs() < 1e-9,
            "{on_it:?}"
        );
    }
}

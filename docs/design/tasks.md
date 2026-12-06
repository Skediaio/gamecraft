# Tasks and workers

*Decided 2026-12-06, for the tenth example game (a colony of workers under a hill). The mechanism is in the engine in its general form (AGENTS.md rule 16); everything that names a worker, a tunnel or food is the pack's.*

A **task** is work to do at a place. A **worker** is a character that does tasks. The engine
brings a worker to its task and keeps it there for the duration; what the work *does* is the
pack's: scripts and triggers that run on `task_started` and `task_done` (a dug-out block is
removed, food appears, a store grows, a worker tires). The simulation never names a kind of
work.

## The components

| Component | On | Fields | Rules |
|---|---|---|---|
| `task` | any entity | `kind` (required: 1 to 32 of `a-z0-9_`), `duration_s` (0 to 3600, default 1), `repeat` (default false), `slots` (1 to 32, default 1) | A task on an entity is what there is to do *there*: at the entity's position. It collides with nothing and is drawn nowhere. |
| `worker` | a character (refused on anything else) | `jobs` (at most 16 kinds, default none), `reach_m` (0.5 to 5, default 2) | The kinds of work it takes, and how far from a task's position it works from. |

A worker with no `jobs` takes no task. `task.add` puts a task on entities named by id, name or
`tag:<tag>` and replaces the task that was there; `worker.set` makes characters workers.

## What the simulation does

Each tick, in id order, for every character with a `worker` component that is not down and not
taken over:

1. **It keeps or lets go.** The task it holds is let go when the entity's `task` component is
   no longer the one it took (changed or removed), or when its `jobs` no longer name the kind.
   Letting go frees the slot and drops its way.
2. **It takes one.** A worker without a task takes the **nearest open** task: among the
   entities with a `task`, those whose `kind` is one of its jobs, that fewer than `slots`
   workers hold, that are not used up and not stalled. Nearest by distance from the worker to
   the task; at equal distance the lowest id.
3. **It goes there.** Its goal is a **stand point**: the task's position moved 1.5 m (at most
   three quarters of the reach) towards where the worker stood when it took the task, at the
   height of its feet. Over the navigation mesh when its behaviour has `path: "nav"` (it asks
   the engine for a way, gives way to other characters, and a refused way stalls the task);
   in a straight line otherwise (a worker without a behaviour walks straight). A worker with a
   behaviour does not run that behaviour's states: the behaviour only says how it walks.
4. **It works.** Within `reach_m` of the task's position it stands facing the task. The work
   begins on that tick (`task_started`) and is done a whole number of ticks later
   (`duration_s` rounded at 60 ticks a second, fixed when the work begins: `task_done`).
5. **Used up, or again.** A task that does not `repeat` is **used up** from the tick a worker
   finished it, for everybody, until its component changes (an unchanged `task.add` opens it
   again). One that repeats is there for the next worker at once.

**Stalled.** A task whose way the engine refused, or that its worker did not get nearer to for
ten seconds (nearer: 0.1 m closer to the stand point, or a corner of its way further), is left
alone by everybody for ten seconds.

A worker that an agent took over (`sim.input`) is not decided while it is taken over; it keeps
its task and goes on when it is released.

## State and hash

The simulation keeps, per worker, the task it holds (target, the task as taken, its stand
point, since when, when the work began and will be done, how near it came) and, per task,
whether it is used up and until which tick it is stalled. All of it is in the state hash under
one mark (`tasks::HASH_MARK_TASKS`), written **only while some exists**: a world without
workers hashes as it did. A journal replay rebuilds it like a brain, so save and resume needs
nothing of its own (`design/save.md`).

## Commands

| Command | Scope | What |
|---|---|---|
| `task.add` | World | a task on each entity named (id, name or `tag:<tag>`), replacing what was there |
| `task.set` | World | only the fields given |
| `task.remove` | World | the component; the entity goes with it when the task was all it had |
| `worker.set` | World | makes each character named a worker: `jobs` is the whole list, `reach_m` the reach |
| `task.inspect` | Query | the tasks with `done`, `stalled_until` and `held_by` (who, working, progress 0 to 1) |

All work on the running world as on the document. Errors name the parameter and the nearest
valid value (`kind`, `slots`, `duration_s`, `reach_m`, `jobs`), and a list by tag is checked
whole before any entity changes.

## Events

| Event | Fields | Trigger pattern |
|---|---|---|
| `task_started` | `who`, `target`, `kind` | `{"event": "task_started", "target"?, "who"?}` |
| `task_done` | `who`, `target`, `kind` | `{"event": "task_done", "target"?, "who"?}` |

`who` is the worker, `target` the entity carrying the task; `$who` and `$target` name them in
a trigger's commands, `tag:<tag>` filters either. The event carries no `kind` filter: a pack
that hears several kinds with one trigger gives each kind its own tag on the task's entity
and filters `target` by it, or hears them with a script.

## Limits

| Constant | Value | Why |
|---|---|---|
| `TASK_KIND_MAX_CHARS` | 32 | a kind is a word of the pack's, safe in a tag, a script text and an event |
| `TASK_DURATION_MAX_S` | 3600 | an hour of work at most for one task |
| `TASK_SLOTS_MAX` | 32 | how many may hold one task |
| `WORKER_JOBS_MAX` | 16 | kinds of work one worker takes |
| `WORKER_REACH_MIN_M` / `MAX_M` | 0.5 / 5 | from half a metre to across a chamber |
| `STALL_TICKS`, `NO_PROGRESS_TICKS` | 600 | ten seconds |
| `STAND_OFF_M` | 1.5 | the stand point: `nav.path` snaps by horizontal distance first, so a goal on the task itself would be the walkable top of a block, not the ground beside it |

## Tests

`gamecraft-world`: reading and writing the components, every refusal naming its field, a
worker only on a character. `gamecraft-sim`: the walk, the work and the events in whole
ticks; a worker without the job stands; the hash follows the workers. `gamecraft-engine`
(`tests/it/task_cmds.rs`): the commands on the document and what they refuse; one `task_done`
for a task that does not repeat, the same hash and events on a second run; repeat and
`slots`; a changed task open again and a trigger on `task_done`; through a gate over the
mesh; stalled behind a wall for a worker that walks straight. `panic_hunt` covers the commands.

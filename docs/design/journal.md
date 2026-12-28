# The journal and prefabs

How a directed session is kept so it replays to the same hash, and how an entity described once
is placed many times. Status: built 2026-11-19 for M2 (`roadmap.md`).

## The journal

### What is recorded

While a simulation runs, the session records every command that reaches it from outside and
changes the running world or the simulation:

- every world command (scope `world`: `entity.*`, `environment.set`, `prefab.spawn`,
  `var.set`, `objective.set`, ...),
- `sim.input`, `sim.fire`, `sim.release`, `sim.listen`, `message.show`, `timer.start`, `timer.stop`,
  `sound.emit` and `sim.step`.

Each entry is `{tick, command, params, end_tick?, hash, reads?}`: the tick at which it took
effect (for `sim.step` the tick it started from), the command and its parameters exactly as
sent, for a step the tick it ended on, the state hash after it, and `reads` (since 2026-12-28)
the records its triggers and scripts read meanwhile that said something new, `[{name, value,
after?}]` with `null` for a record that was not there and `after` for a read that applies past
the first of its record in the entry, in their order, written only when there was one. Only a
command that succeeded is recorded; a failed command changes nothing.

Not recorded: queries (they change nothing), `sim.start` and `sim.stop` (the journal begins and
ends with them), and the commands of triggers. Those run inside a step or inside another command
(`Session::run` nested in a handler) and follow from the rest: the same world and the same
commands give the same events, so the same triggers. The session records only the outermost
`Session::run`.

`sim.start` begins a new journal and embeds a copy of the document the simulation starts from.
After `sim.stop` the last journal stays readable (`journal.get`, `journal.save`) until the next
`sim.start`. A transaction that fails puts the journal back as it was, also when it started a new
simulation inside. A journal holds at most 1,000,000 entries; beyond that it stops recording and
is marked `truncated`, and `replay --check` refuses to check it to its end.

When a session resumes from a [checkpoint](save.md), `journal.get` and the journal file
include `started_from`: the count of entries in the checkpoint and its tick and hash. The
journal retains the prefix so it can play from the beginning or select the remaining entries
with `replay --from SAVE`.

### Why a hash after every entry

The brief asked for one in each `sim.step`. Every entry has one because inputs and world commands
are part of the state hash at once (an input record, a held facing, the world's text in its
static part): a journal edited by hand diverges at the edited entry itself, so the first tick
named is the tick of the change, not the end of the next step. The cost is one hash per command,
which is small next to a step. What an input sets (a launcher's fire mode and zero, a held
breath, a switched lamp: `design/controls.md`, `design/ballistics.md`) and the actions a pack
declares (`sim.input`'s `actions`) are state the same way, hashed only from the moment they are
used, so the journal of a world without them is unchanged; a replay sets them again from the
recorded `sim.input`. The wear of a plate whose material declares it is state the same way
(`design/ballistics.md`, *Plates wear*): a round writes it, `plate.set_wear` and
`plate.replace` are recorded commands, and a journal of a world without a `wear` block is
unchanged.

A host that steps every frame and never replays (the window) turns the per-entry hashes off with
`Session::set_journal_hashes(false)`. The hash visits every entity that has health, which in a
world of hundreds of thousands of entities costs more than the frame. Such a journal still checks
state: the first entry that ends past each multiple of `CHECKPOINT_TICKS` (600) carries a hash,
and `final` is hashed when the journal is read (`journal.get`), saved (`journal.save`) or the
simulation stops (`Session::journal_end`), so a replay compares state every ten seconds and at the
end, not only ticks. A journal with no hash at all (hand-made, or older) can only be checked by
its ticks: `gamecraft-cli replay` says so in `caveat`. The file format is unchanged; sessions
that do not opt out record as before.

### The file

One JSON document, version 1, written with the world, the ammunition catalog and each entry on
a line of their own so a person can read, diff and edit it:

```json
{"gamecraft_journal": 1,
"world": {"gamecraft": 1, "name": "Skirmish", ...},
"ammo": [{"id": "m855", "name": "M855 ball", ...}],
"entries": [
{"tick":0,"command":"sim.input","params":{"entity":"Player","face":[0,50.5],"forward":1},"hash":"..."},
{"tick":0,"command":"sim.step","params":{"ticks":708},"end_tick":708,"hash":"..."}
],
"final": {"tick":3600,"hash":"0221de111eb7dd5d"}
}
```

JSON rather than JSON lines: the world embedded is a document of its own, and one document is
read and checked in one go (`Journal::from_json` refuses unknown fields and another version, and
reads the world with all of its checks). `final` is the tick and hash after the last entry (after
`sim.start` when there is none). `ammo` is the ammunition catalog the host handed the simulation
(2026-12-04, *Replay* below): written only when there is one, so a journal of a host that handed
none is written as before; an earlier engine refuses a file that has it (an unknown field)
rather than replaying a shot without its round. `presets`, `markings` and `graphs` (the packs'
effect presets, kinds of road marking and state machines) are written the same way, each on a line
of its own; a graph is `{"id", "pack", "machine"}`, its document checked as a pack's file is.
`start_reads` (since 2026-12-28) are the records the triggers and scripts that waited for the
start read, `[{"name", "value", "after"?}]`, and `reads` on an entry those of that entry;
written only when there is something in them. `cut_short` (since 2026-12-28) says why a journal
was cut short, `"entries"` or `"reads"`, and is written only on one that was.

### Replay

`Journal::replay(to_tick)` (and `gamecraft-cli replay`) starts a new session on the embedded
world, runs `sim.start`, then every entry in order, and compares: the tick the entry was recorded
at with the tick the replay is at, a step's end tick, and the hash after it. The first difference
is kept (`Divergence {entry, tick, message}`); the replay goes on, so its session ends where the
journal ends and can still be inspected. A recorded command that fails in the replay is a
divergence too, never a crash. Without `to_tick` the final tick and hash are compared as well.

`to_tick` stops the replay when the simulation reaches that tick, before the commands recorded at
it; a step that crosses it is cut short (`sim.step {ticks}` up to it). Bisecting a bug is then:
replay to the middle, look at `sim.state`, halve.

A journal embeds the document and, since 2026-12-04, the ammunition catalog the host handed
the simulation (`Session::set_ammo_catalog`), whose cards the rounds of a launcher's magazine
fly with (`ballistics.md`, *The round in the shot*). A game built on the engine found that a
journal with one shot from a weapon fed by a magazine (`inventory.md`, *Weapons*) diverged at
that step in `gamecraft-cli replay --check`, where the same journal with a plain launcher, which
names no round, replayed: the bare replay had no card for the round, so it fired nothing. The
catalog is now taken when the journal starts (`Journal::ammo`), written as `ammo` and handed to
the bare session of `Journal::replay`, which fires the same shots and ends on the recorded hash.
A journal without `ammo` (written before, or by a host that handed no catalog) still diverges
where the first shot names a round nobody handed a card of.

The packs' state machines and kinds of road marking are kept so since 2026-12-26. A game put a
character on a pack's graph while it played, and its save was refused: the replay had no such graph,
so the behaviour decided with the engine's own. A `road.add` that names a pack's marking failed in
the replay the same way. What the packs say is thus the run's from its start: a replay and a loaded
save play on the graphs the run began with, whatever the packs say by then, and a new run takes the
packs' present ones.

The file writes each card's `meta` as the pack wrote it (typed, not through a value); a
[save](save.md) is a JSON value, where it comes back compact with its keys sorted. A card is
compared by the JSON its `meta` says, never by the text it keeps, so the journal of a save is
the beginning of the run's journal whichever way each read its cards (2026-12-07: before, no
save of a pack whose `ammo.json` was laid out over several lines replayed from).

Kept since 2026-12-28: what the run's scripts read of the player's records (`records.md`,
*A save*). A script that writes what `record` or `has_record` answers into the world made a
run that a replay could not repeat: the replay had no records, or the store of another day.
Every read that says something new is now kept with the entry it was made in (`reads`, and
`start_reads` on the journal for the triggers and scripts that waited for the start): the first
of a record, and each later one whose value differs from what the run last read or wrote of
it (`records.md`, *A save*). A kept read carries `after`, how many reads of its record came
before it in the entry, and before an entry runs the replay is handed its reads: each read of a
record gets what the run last read of it, and a kept change applies at the read it was kept
at. The scripts never ask the store. Measured before the rule (`tests/it/record_reads.rs`):
four rules reading a record every tick kept 108,000 reads and a save of 21 MB in half an hour;
now one read and 10 KB. A cap, `MAX_JOURNAL_READS`, cuts a journal short past 100,000 kept
reads, as `MAX_JOURNAL_ENTRIES` does past its entries.

A write with `keep` (`record.set` with `min` or `max`) and `record.remove` read the old value
through the gate before the store is written, so a replay decides from what the run read, and
answers the same (`records.md`, *A save*). The count of kept reads runs with the journal
(`Journal::record_reads`), and a file with more than `MAX_JOURNAL_READS` of them is refused.

A read the replay makes of a record the run never read, or a kept read of the run the replay
never comes to, goes with the divergence when one is found; alone it is none, so a journal
written before reads were kept replays as it did, from no records at all. What the hint no
longer sees: a read the run made of a value it had read before, which is not kept, cannot be
missed, and a replay that reads a record fewer times than the run before a change is not told:
the change applies at the read the run kept it at, whatever the replay read before it.

Still the host's to hand again: the measured models and sockets (`Session::set_model_nodes`),
which are not embedded. A play that depends on them (the hit zones of a measured model, where a
loose part starts) replays with `Journal::replay_in`, in a session the host set up on the
journal's world with that data set again; `gamecraft-cli replay` reads a file and has no project,
so it replays bare. Open: embedding those too.

### Epochs

A run of hours records more than one journal may hold (`MAX_JOURNAL_ENTRIES`, a million
entries): a server of a hundred players records an input for each of them every tick, which
filled the old cap in minutes. So a run cuts its journal into **epochs** (2026-12-09, M9 step 7):
`Session::begin_epoch` hands back the journal so far, with its final tick and hash, and starts
the next one empty, with `epoch: {index, first_entry, start: {tick, hash}}` saying where it
follows on. The host writes each away (`journal.epoch {path}`, or `net.save {dir}` on a server,
which names the files `epoch-NNNN.json`; `gamecraft-cli serve --net --epoch-dir DIR` does it
every ten minutes and before a journal is three quarters full), so memory holds one epoch.
`Journal::replay_epochs` (`gamecraft-cli replay EPOCH0 EPOCH1 ... --check`) runs them in order:
the first from its world, each next one from where the one before ended, which must be the tick
and hash it says it starts on, so a run past the old cap still replays to its hash. The epochs
must follow each other (their numbers and entry counts), and a wrong start is a divergence that
names the epoch.

What an epoch is not: a snapshot. The simulation keeps state in the solver's own way that no
file holds (`design/save.md`), so an epoch replays only after the ones before it, and recovery
of a long run costs its whole length. `sim.save` is refused from the second epoch on (a save
holds the history from tick 0); the server's save is its folder of epochs. A test shows the cap
with a small one (`Session::set_journal_cap`).

### Where it lives

The engine (L3) records and replays (`gamecraft_engine::journal`), with no files: `journal.get`
is an engine query. Writing a file is the host's (`journal.save`, inside the write root, `.json`,
through a temporary file and a rename). The CLI reads files (`replay`) and writes the journal of
`play --journal`.

## Prefabs

### The model

A prefab is `{id, name, components, children}` in the world's `prefabs` list. An entity placed
from it has `prefab: id`; its **effective components** are the prefab's, each replaced by the
override of the same type, followed by overrides of types the prefab lacks. Children are
`{name, offset, rotation_y_deg, prefab?, components}`: `prefab.spawn` creates each as an entity of its own,
placed by the instance's position and turn (`offset` is in the parent's frame: -Z its forward, +X
its right), with `parent` set to the instance. Removing an entity removes everything below it;
`entity.set` (through `World::place_entity`) moves and turns everything below it rigidly.

**An instance's scale is its children's, in the instance's frame** (2026-11-25): each stands
at its offset times the instance's scale, axis by axis, then turned, and its own scale is the
instance's turned into its own frame (a right angle swaps x and z; any other turn keeps the
scale along the child's own axes: `Scale::in_turned_frame`). `World::set_scale` rescales what is
below an entity the same way. An unedited child is still derived data, to the bit, so nothing
more is written for it; a child given a scale of its own keeps it when the instance's changes,
multiplied by the ratio in its own frame. Before this a scaled instance's children stayed where
the prefab put them, at scale 1. A scale is `x`, `y`, `z` along the entity's own axes
(`gamecraft_world::Scale`): one number in a file when the three are equal, else `[x, y, z]`.

**Spans** (`span` on `prefab.spawn` and `entity.add`; `decisions.md`, *The ground is asked for
while building*): the prefab's extent is measured from its children when the span needs a
length, as the smallest box in the instance's frame around every child's shape and every model
whose asset has bounds, each turned by the child's rotation and moved to its offset, a nested
prefab's children included (`gamecraft_world::prefab_box`).

Format version 1 is kept: `prefabs`, `prefab`, `parent` and `overrides` are optional, and a
document without them is written exactly as before (the same text, so the same static hash).

### Any entity's parent

**Any entity can belong to another, and moves with it while the world is played**
(2026-12-08; `decisions.md`, *Any entity can belong to another*). `parent` is no longer a
prefab's alone. `entity.add` takes a `parent`: its `position` and turn are then where the
entity stands in the parent's frame, as a child's `offset` and `rotation_y_deg` are, and
`at`, `span` and `offset_m` are errors. `entity.attach {id, parent, keep_world? = true}`
makes an entity that exists belong to another: it keeps its world pose (its place in the
parent's frame follows from where both stand), or with `keep_world: false` takes its
`position` and turn as that place and moves to where the parent puts it. `entity.detach
{id}` makes it stand on its own, where it is. The rules of a prefab's child apply to any
child: it moves with `entity.set`, is removed with its parent, a chain of parents is at
most 16 deep, an entity is never below itself, and an entity that sits in a slot is not
attached (`inventory.move` it out first). A child of a prefab attached elsewhere is an
entity of its own from then on.

**While a simulation runs, the tick carries them** (`gamecraft-sim/src/hierarchy.rs`). A
mover is an entity with a `body` or a `character`. After the characters, the bodies, the
riders and the mounts stepped, and before the launchers fire, every child of a mover is
placed where it stands in the parent's frame, level by level (the children of the movers
first, then theirs) and in id order, with the document's own maths
(`gamecraft_world::hierarchy::{place_child, relative}`): what the tick writes and what
`entity.set` writes agree to the bit. When the parent moved and the child did not, it goes
to its place in the parent's new frame. When the child moved itself (a character walking on
a character), it keeps what it walked and its place is measured again. When both moved,
what the child did itself is taken from the parent's frame of the tick before to the frame
now: walking on a platform. A prefab's child that stands exactly where its prefab puts it
is carried as that child, with the prefab's own `offset` and turn: it stays derived data,
and the document of a vehicle prefab with children does not grow a child edit per tick. A
carried child has no solid and no fixed collider to bring along (below): its entity's pose
is written and its cell in the spatial index. The poses are in the state hash under a mark
of their own, so a world without a child below a mover hashes as before. The document is
untouched until the result is kept. What the simulation met earlier in the tick (a ray, a
round in flight) sees a carried child one tick late. A door is no mover: its children stay
where they are, as before.

**What a child of a mover may be** (`World::check_child`). A rigid body is never a child:
the physics moves it, not a parent (as before). Below a rigid body or a character a child
holds no collider, a solid `shape` or a solid `model`: it would be a collider where the
mover is moved, and shove the body or stop the character (the finding of the review of
2026-11-29, kept). Below a rigid body a child is no character: it rides in a seat or stands
on the body. So a body above children that hold nothing it meets is a valid document since
2026-12-08, where before a body could have no children at all. The rules are checked on the
entity a command changes, and the sentence names the mover and the child and says what to
take off.

### Materialised, not resolved on read

The effective components are **materialised** in `gamecraft-world`: in memory an instance's
`Entity::components` holds its effective components, computed when the document is read
(`Prefab::effective`) and when a prefab is spawned or changed. Only the file keeps the
difference: an instance is written as `prefab` and `overrides`, and the overrides are computed on
writing as the components that differ from the prefab's (`Prefab::overrides_of`).

The alternative, `Entity::components_effective(&World)` resolved on every read, was rejected:
every reader (the simulation, every query, the renderer) would have to pass the world along and
call it, and one that forgot would silently see only the overrides. Materialising keeps every
reader as it is, the renderer's API unchanged (it reads `World` and sees the effective components),
and the simulation's hot path free of lookups. What it costs:

- **Changing a prefab updates its instances.** `World::put_prefab` (`prefab.set`) takes each
  instance's overrides against the old prefab and applies them to the new one.
- **An instance may lack a component type of its prefab (2026-12-26).** `entity.remove_component`
  on an instance works as on any entity: while the world plays it is a change like any other,
  and the entity's own rules refuse a component another one needs, as for an entity without a
  prefab. The file keeps it as `removed_components: [type, ...]` on the instance
  ([`Prefab::removed_of`]), read back by [`Prefab::without`]; a later `prefab.set` leaves those
  types out of the new prefab's components, so a changed prefab does not bring them back, and a
  type the new prefab has not is nothing to remove any more, whichever way the prefab changed
  (`prefab.set`, a later pack, a hand-edited file): the world loads as it did before the key
  was written, and the next save leaves the key out. The file refuses a type that is no
  component, one named twice, one that is also overridden, and the key on an entity without a
  prefab. A project's save compares a line's `removed_components` with what the instance
  lacks, as it does its `overrides`: a line that says it differently (an empty list, another
  order, a type the prefab has not) is written anew, and one that says exactly it is kept. A child of an instance already had this
  (`ChildEdit::removed_components`). An instance with every type of its prefab writes no key, as
  before.
- **An override equal to the prefab's component is no override.** Setting an instance's
  component to exactly the prefab's value makes it follow the prefab again; putting a removed
  component back the same way makes it no longer removed.

Changes made while playing work the same way: a trigger that switches a beacon's light on
changes the instance's components, and on `sim.stop {keep: true}` that light is written as an
override of that beacon.

### Children are derived data

An instance's children follow from its prefab and its placement, so the file does not store
them (rule 2), as scene files of most engines store a prefab instance: a reference, a placement
and a list of modifications. In memory nothing changes for readers: each child is a real entity
with materialised components, marked with the index of the prefab child it was placed as
(`Entity::prefab_child`, shown by `entity.get`). In the file (`gamecraft-world/src/instance.rs`):

- An instance is written as before (`prefab`, placement, `overrides`) and its children are left
  out. Reading it places them again from the prefab, relative to the instance, in its layer.
- **Ids.** `prefab.spawn` gives an instance and its children consecutive ids: the instance's,
  then each child's in the prefab's order, depth first through prefabs inside prefabs. Those are
  the ids reading gives them, so the file needs none of them. When they are not those ids (a
  child removed, a child the prefab gained later, which gets a fresh id), the instance writes
  `children: [id | null, ...]`, one per prefab child, `null` for a removed one. Ids are never
  handed out again, so a reserved id cannot collide with another entity, and they survive save,
  load, undo (a snapshot of the document) and the removal of other entities.
- **Edited children.** A child changed after spawning is written on its instance as
  `child_edits: [{index, ...}]`, holding only what differs from what the prefab places: `name`,
  `position`, `rotation_y_deg`, `pitch_deg` and `roll_deg` (its own world placement; the two
  angles only when they differ), `scale`, `layer`, `overrides` and
  `removed_components`, and for a child that is itself an instance its own `children` and
  `child_edits`. Numbers are compared bit for bit, so a read world writes the same text again.
  Moving an instance (`entity.set`) places an untouched child where the prefab puts it, to the
  bit, so it stays derived.
- **Entities added below an instance** that are not from its prefab are written as entities of
  their own with their `parent`, as before.
- **Prefabs inside prefabs.** A child with `prefab` is an instance of that prefab: its
  `components` are its overrides, and it places that prefab's children in turn. At most 8
  levels (`MAX_PREFAB_NESTING`) and 4096 entities per instance (`MAX_INSTANCE_ENTITIES`); a
  prefab that contains itself, or names a prefab that does not exist, is refused, and a prefab
  placed inside another cannot be removed.
- **`prefab.set` and children.** Children follow the rule of components, child by child: a child
  keeps what was edited in it and takes the rest from the new prefab child (moving what is below
  it when its placement changes); a child the prefab no longer has is removed when it was not
  edited and has nothing of its own below it, and otherwise stays as an entity of its own; a
  child the prefab gained is placed in every instance; a child removed from an instance stays
  removed. A child is recognised by its name when the name is unique in the old and the new
  prefab, otherwise by its index with the same name, so removing a wall from the middle of the
  list does not hand its edits to the next wall.
- **Older files.** A file says `"derived_children": true` when it stores children this way
  (the format version stays 1, so the text and the static hash of a world without prefab
  children do not change). A file without it, from an earlier engine or built from a project's
  layer files (which write every child), holds its children in full; a child at the id its
  instance would give it, with the instance as parent, is taken as that prefab child, and a
  missing one as removed. A child written in full in a new file is merged, not doubled. An
  earlier engine refuses a new file (the unknown field) rather than losing its children.

A 6-child prefab costs 220 bytes per instance in the pretty-printed file instead of 3392 (the
`bytes_per_instance_of_a_six_child_prefab` test counts them).

### Limits

At most 1000 prefabs, 64 children per prefab, and 16 levels of parents (a loop in a bad file is
an error that names the entity); prefabs nest 8 levels deep and one instance places at most 4096
entities. Children follow
`entity.set`, and below a mover the tick (*Any entity's parent*): a character that walks
carries its children along. Full orientation of a character's children (pitch and roll of the
parent) is not taken along: a character stands upright.

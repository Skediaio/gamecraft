# Records

A **record** is a number a player's runs leave beside a world: the best time of a course, the
highest score, the longest distance, the result of the last run, the number of runs. A game
shows it on its end screen ("Your time 1:23.4, best 1:20.1") and keeps it when the player comes
back.

A record is not a variable. A variable (`design/scenarios.md`) is part of the world while it
plays: it is in the state hash, so a second run that starts with last run's best time in a
variable is another world, and ends on another hash. A record is **the player's, beside the
world**: the store of them is in no document and in no state hash. The same playthrough run
twice, reading the same, ends on the same hash whatever was offered meanwhile. What a run's
scripts *read* of a record is part of the run, and is in its journal (*A save*, below).

## The rule

Each record has a name and a rule that says when an offered value becomes it:

| `keep` | the record is | for |
|---|---|---|
| `min` | the lowest value offered | a best time, the fewest tries |
| `max` | the highest value offered | a score, a distance, a combo |
| `set` | the last value offered | the result of the last run |

An offer that does not beat the record changes nothing, and the answer says so (`kept:
false`), so a script can tell the player that the record stood. A record nobody offered a
value yet is absent: `record.get` reads `null`, an expression that reads it is an error, and
`has_record` says whether it is there.

## The commands

| Command | What it does |
|---|---|
| `record.set {name, value, keep? = "set"}` | offers `value`; answers `{name, value, keep, kept}` |
| `record.get {name}` | `{name, value}`, `null` when there is none |
| `record.list {}` | every record, by name |
| `record.remove {name}` | takes it away, so the next offer under any rule becomes it |

They work while editing and while playing, and a trigger's step or a script can give them.
They are play commands that are not recorded: a replay of a journal does not offer anything
again. What a script *reads* is kept (*A save*, below).

## A save

**What a run read of a record is part of the run** (2026-12-28). A trigger's `if`, a
parameter given as an expression and a script read `record` and `has_record` through the
session, and the journal keeps those reads with the entry they were made in: the record's
name and the value read, `null` when there was none (`design/journal.md`). A replay of the
journal, and so a load of a save (`design/save.md`), runs the same entries through the one
path (`Journal::replay_entries`) and answers the scripts from those reads, never from the
store: the load gives the script what it read then, not what the store says now, whether the
record changed in the run, from outside it, or in another session between the save and the
load.

- **A read is kept only when it says something new**: the first of a record in the run, and
  each later one whose value differs from what the run last read or wrote of it. A rule that
  reads the same record every tick for half an hour keeps one read (before this rule, four
  such rules kept 108,000 reads and a save of 21 MB; now one of 10 KB). A kept read says at
  which read of its entry it applies (`after`: how many reads of the record came before it
  there), so a record a host changed from outside in the middle of an entry replays right.
- Only the reads a script made are kept, name and value, and nothing else: a record the run
  never read is in no journal and in no save, and neither is anything a record does not hold
  (a record is a number with a name).
- **A write with `keep` is a read as well.** `record.set` with `min` or `max` reads the record
  to decide whether the offer becomes it, and what it answers (`value`, `kept`) is read by a
  script too; `record.remove` answers whether there was one. Inside a run the old value goes
  through the gate as a read before the write, and `now` and `kept` follow from that old value,
  in the run and in the replay alike: the store is only written. A load into an empty store, or
  one that says 70 or 95, ends on the run's hash. A rule's write (`set`) keeps no read of what it
  wrote: the reads after it say nothing new. A `record.set` sent from outside is not journaled,
  so the first read after it is kept, whatever the write said. A script reads through the store
  as it was when the script began (its commands run after it), so within one script a read after
  its own write still sees the old value, in the run and in the replay.
- **A cap** (`MAX_JOURNAL_READS`, 100,000 kept reads in a journal, its start's and its
  entries' together): what reaches it is a record changed from outside the run again and
  again. The count is kept running with the journal (`Journal::record_reads`), not walked over
  the entries at every command: an hour of play is 216,000 entries, and a command at the
  200,000th takes what the 1,000th does. Past it the journal is cut short as past its entries
  (`journal.get` says `truncated: true` and `cut_short: "reads"`), the run can no longer be
  saved, and the sentence of `sim.save` says why. A file from outside with more reads is
  refused with a sentence, as one with too many entries is.
- The reads of the ticks after a load are of the store as it is then, and what the run writes
  (`record.set`, `record.remove`) goes to the store as in any run. A load does not change the
  store.
- A read from outside the commands of the run is the host's and is not kept: `record.get`,
  `record.list`, a HUD widget's `record.<name>` and a menu's words read the store.
- A save written before 2026-12-28 holds no reads. It loads as far as it did: a run whose
  scripts read no record, or none that was there, plays as it did. When they read a record
  that was there, the replay has nothing to give and the run goes another way, so the load
  is refused as a diverging one, and the sentence names the record and says that the save
  holds no read of it.
- The journal, and so the save, stay at version 1: `reads` is written on an entry, and
  `start_reads` on the journal, only when there is something in them.

## Reading a record

- An expression (`design/scenarios.md`, *Expressions*): `record("best_s")` is its value (an
  error when there is none) and `has_record("best_s")` is 1 or 0. A trigger that fires only
  when the record is there shows it, and another shows a dash:

  ```json
  {"id": "best", "when": {"event": "var", "name": "won"}, "if": {"expr": "has_record(\"best_s\") == 1"}, "do": [
    {"command": "var.set", "params": {"name": "best_text", "value": {"expr": "text(record(\"best_s\"))"}}}]}
  ```

- A HUD widget (`design/hud.md`): `{"kind": "text", "bind": "record.best_s", "format":
  "{:.1} s"}`. One that is not there reads `null`, so the widget is not drawn.
- A menu's words (`design/ui.md`): `{"key": "rally.best", "args": {"best": {"bind":
  "record.best_s"}}}`.

## Who keeps them

The session holds the records of the world it has open (`Session::records`,
`Session::records_revision`). A host keeps them between sessions and hands them back when the
world is opened again (`Session::set_records`):

- the window: a `records.json` beside the saves of the world, in the folder of the game
  (`design/save.md`);
- the page: the browser's local storage, as it keeps the player's settings.

What a host hands back replaces everything the session had; a name that is no record's and a
value that is not a finite number are dropped. A host that keeps nothing (the CLI's `run`, an
agent's session) loses the records when the session ends: within the session they work whole.

## Where things live

| Layer | What |
|---|---|
| `gamecraft-engine` (L3) | the records of a session and the commands (`record_cmds.rs`); the expressions `record` and `has_record` (`expr.rs`); the binding `record.<name>` of the HUD (`hud_cmds.rs`) |
| `gamecraft-project` (L2) | `record.<name>` as a binding a HUD profile or a menu may name (`hud.rs`, `menu.rs`) |
| the host (L4, L5) | keeps them between sessions |

Nothing is derived from the world and nothing of a record is derived at all: there is no index,
no hash and no file format of the world for it.

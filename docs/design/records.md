# Records

A **record** is a number a player's runs leave beside a world: the best time of a course, the
highest score, the longest distance, the result of the last run, the number of runs. A game
shows it on its end screen ("Your time 1:23.4, best 1:20.1") and keeps it when the player comes
back.

A record is not a variable. A variable (`design/scenarios.md`) is part of the world while it
plays: it is in the state hash, so a second run that starts with last run's best time in a
variable is another world, and ends on another hash. A record is **the player's, beside the
world**: it is in no document, in no state hash and in no journal. The same playthrough run
twice ends on the same hash whatever was recorded meanwhile, and a save does not carry it.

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

They work while editing and while playing, and a trigger's step or a script can give them. They
are play commands that are not recorded: a replay of a journal does not offer anything again.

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

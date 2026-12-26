# Directing a game: the game master's guide

A game master changes a world while it is being played: drops in enemies, turns the weather,
moves a squad, talks to the players. In GameCraft that is not a separate tool: it is whoever
sends world commands to a running world (AGENTS.md rule 6), a person at the command line or an
agent over MCP. This guide is for both. It assumes the conventions of [`../agent.md`](../agent.md)
(metres, Y up, north is -Z, entities by id or name) and uses the Skirmish prototype
(`examples/skirmish`) for its examples.

The MCP server has a prompt for it, `direct_scenario {goal}`, and serves this guide as the
resource `gamecraft://guide/game-master`.

## Start

```sh
gamecraft-cli serve --file examples/skirmish/world.gamecraft --automation-write-root /tmp/gm
# or, for an agent:
gamecraft-cli mcp --file examples/skirmish/world.gamecraft --automation-write-root /tmp/gm
```

Send `sim.start`. The player is a character like any other: a person drives it from the window,
a script or another agent with `sim.input`, and you direct around it.

## The loop

1. **Look.** `gm.overview` answers what is going on in one go: the tick and time, every
   character (team, position, health, down, its behaviour's `mode` and `state`, its `target`,
   whom it `sees`, whether an agent `taken_over` it), every team with its characters alive and
   down, the objectives, the timers with the time left, the last 50 events with their ticks (who
   entered which zone, who hit and
   downed whom, who heard a shot, who was hurt by a fall: `design/falls.md`), the messages
   showing, the weather with how far one sees
   (`visibility_m`, `light`) and the variables. Numbers are rounded to centimetres; `names`
   gives the name of every id an event mentions. `near: [x, z]` with `radius_m`, and `team`,
   narrow the characters listed when there are many.
2. **Decide.** What does the game need now: more pressure, a breather, a twist, a word? Keep it
   fair: the player must be able to see a threat coming and answer it.
3. **Act** with ordinary commands (below). Give each an `intent`, a sentence saying why: it
   tells the player's side of the story and the next reader of the journal.
4. **Step.** `sim.step {seconds}` advances the game; a few seconds of game time per round is a
   good rhythm. Each step answers with its events and the triggers that fired, so you see what
   your move did. Then look again.

`gm.sight {from}` tells who and what one character sees now, with the distance and with how
visible each character is (`visibility`: the share the leaves along the line leave of it, 1 in
the open), using the simulation's own perception: the view range shortened by night, mist and
rain and by the plants along the line, farther for a target that moves, the field of view and a
clear line of sight; `revealed` says whether its own shot of the last two seconds shows it.
Ask it before you place a sniper or a surprise: "would the player see this coming?" And ask it
of the enemy with the player in a bush: a character half a metre inside a shrub sees out, and
is seen only within a seventh of the enemy's range.

Everything you send while the game runs goes into the session's journal with its tick and the
state hash after it (`docs/design/journal.md`). `journal.save {path}` writes it, and
`gamecraft-cli replay FILE --check` plays the directed game again to the same hash.

## The commands

| What | Command |
|---|---|
| The view | `gm.overview {near?, radius_m?, team?}`, `gm.characters {ids, sees?}` (the overview's rows of the characters named, and nothing else), `gm.sight {from}`, `sim.state {for?}`, `scenario.inspect`, `entity.get`, `entity.find` |
| Move people | `gm.order {entity, order, route? \| point?, formation?, spacing_m?, facing_deg?, queue?}`: `patrol` a route, `move` to a point, `hold` where they stand, `guard` their post; `entity` is a character, `tag:<tag>` or a list, so one command moves a squad; `formation` `line`, `wedge` or `column` gives each character its own place around the point; with `path: "nav"` they walk the navigation mesh: round walls, through gates |
| One order after another | `gm.order {..., queue: true}` lets an order wait behind the ones before it; `gm.waypoint {entity, index, by? \| remove?}` shifts or takes off one of them (*A queue of orders*) |
| Who fights whom | `side.relation {a, b, relation}`: how two sides stand to each other from then on, the same both ways, `friend`, `neutral` or `enemy`; a side is a behaviour's `team` or a `team:<name>` tag. Works while the world plays: from the next tick a character that sees an enemy reacts, and what it knew of a side it no longer fights is gone. `gm.overview`'s `relations` say how every two sides stand (`design/ai.md`, *Sides*) |
| Groups | `gm.group {entity, group?, formation?, stance?}`: a name, the formation and the stance a group keeps; `tag:group:<name>` orders it as one (*Groups*) |
| Add people | `prefab.spawn {prefab, at, name?, rotation_y_deg?, overrides?}`; `entity.add` |
| The weather | `environment.set {time_of_day_h?, mist?, rain?, cloud_cover?, wind_direction_deg?, wind_speed_mps?, ...}` |
| The time | `clock.set {date?, time_of_day_h?, time_scale?}`: the world's clock while the game runs. A date (`"2004-11-08"`) starts it: the time of day runs with the ticks, the date rolls over at midnight, and the sun, the moon and the stars follow the date and the map's place (`environment.set {latitude_deg, longitude_deg, utc_offset_h}`); `time_scale` is game seconds per real second (60: a minute in a second; 0: frozen). `clock.set {time_of_day_h: 22}` makes it night now, `{time_scale: 600}` lets an hour pass in six seconds. Without a date the time only moves with a `time_scale` other than 1. `sim.state` shows the clock, `world.inspect` the sun, the moon (`illuminated`, `waxing`) and `sidereal_deg` (`design/clock.md`) |
| How bright the picture is | `environment.set {exposure?}`: stops on top of the automatic exposure (+1 one stop brighter, -1 darker), for the window and every picture; `view.render {exposure?}` for one picture |
| Talk | `message.show {text, to?, seconds?}`: `to` a character or `tag:<tag>` (`tag:player`); everyone when left out. The window tells a message only to the player it follows; `sim.state {for: "Player"}` shows what that player sees |
| The story | `objective.add`, `objective.set`, `var.set`, `trigger.add` |
| The clock | `timer.add {id, duration_s}`, `timer.start {id}`, `timer.stop {id}`: a named countdown; a trigger with `when: {event: "timer", timer}` acts when it runs out, and may itself start or stop one. `sim.state` and `gm.overview` list how long is left |
| Find the way | `nav.path {from, to, agent?}`: the corners of a path an agent can walk between two places on the navigation mesh (`docs/agent.md`, *Navigation*), or why there is none. `gm.order {path: "nav"}` lets characters find and walk the way themselves |
| Play a character | `sim.input {entity, ...}` takes a character with a behaviour over; `sim.release {entity}` gives it back |
| Keep it | `journal.save {path}`; `sim.stop {keep: true}` makes the directed world the document |

`gm.order` changes only the mode and route of a behaviour and keeps the rest (team, ranges,
aim). A character that is fighting or searching finishes that first, then follows its order;
one taken over by an agent follows it after `sim.release`.

With `formation` a squad arrives in shape: the first character of the list (the lowest id for
a tag) takes the point itself, the apex of a `wedge` or the head of a `column`, and a `line` is
centred on it, abreast across the heading; `spacing_m` is the distance between neighbours and
`facing_deg` the heading (0 north, 90 west), by default the direction the squad is sent in. On
a patrol every point of the route is formed the same way, headed along the leg that leads to
it. They walk to their places each on their own, at walking pace, so they keep the formation
once they arrive; they do not march locked together on the way.

**Round walls.** Left out, `path`, characters walk to the points of their route in a straight
line and get stuck against a wall. With `path: "nav"` the engine plans each character's way
over the navigation mesh with its own radius, height and slope: the first stretch from where it
stands, then from each point of the route to the next. While playing the answer's `walk` says
what became of it: `{ok: true, stretches, corners, length_m}`, or `{ok: false, reason}` when a
wall, a drop or deep water cuts the way, and then the character holds and `gm.overview` shows
`walk.blocked` with the reason. An edit on the way (a wall dropped on it) plans it again from
where the character stands. Without terrain there is nothing to plan over: the answer says
`straight: true` and they walk straight.

```json
{"command": "gm.order", "params": {"entity": "tag:enemy", "order": "move", "point": [40, -60], "path": "nav"}}
```

With `path: "nav"` on any order (hold and guard too) they also steer over the mesh when they
fight, search or return: a fighter closes on its enemy round walls and through gates, a
searcher goes to the last place it saw its enemy or heard the shot, and everybody walks home
the same way. They give way to each other on the way (at a doorway the lower id goes first),
and with no way they hold; `gm.overview` says why in `steer.blocked`.

## A queue of orders

An order replaces what a character does. With `queue: true` it waits instead: the character
finishes the order before it first. That is how a route with a purpose is given, one command a
leg: to the wall, then to the gate, then round the yard for good.

```json
{"command": "gm.order", "params": {"entity": "tag:group:alpha", "order": "move", "point": [0, 48], "formation": "line", "queue": true}}
{"command": "gm.order", "params": {"entity": "tag:group:alpha", "order": "move", "point": [4, -40], "formation": "column", "queue": true}}
{"command": "gm.order", "params": {"entity": "tag:group:alpha", "order": "patrol", "route": [[-10, -50], [20, -50], [20, -62]], "queue": true}}
```

The queue is data of each character's behaviour (`queue`, at most 32 orders, saved with the
world), and `gm.overview` lists it. The engine starts the next order between the ticks, a tenth
of a second apart, when the one before it is done:

- A **move** is done when the character stands within 1.5 m of its point (its own place of the
  formation). One that cannot arrive (a wall with no way round: `walk.blocked`) keeps its queue.
- A **hold**, a **guard** and a **patrol** have no end. So an order queued behind the one a
  character follows replaces it at once (a squad that holds starts walking on the first queued
  move), and nothing can be queued behind a queued hold, guard or patrol: the command is
  refused and says so. A queue is moves, and at its end one order that stays.
- An order without `queue` empties the queue, as it replaces everything. A character that is
  down keeps its queue.

`gm.waypoint` changes one order without sending the others again: `index` 0 is the order
followed, 1 the first that waits. `by: [dx, dz]` shifts its points (a squad in a formation keeps
its shape); `remove: true` takes it off, and the orders behind it move up.

```json
{"command": "gm.waypoint", "params": {"entity": "tag:group:alpha", "index": 1, "by": [6, 0]}}
{"command": "gm.waypoint", "params": {"entity": "tag:group:alpha", "index": 2, "remove": true}}
```

The simulation does not read the queue: the engine writes the next mode and route at a tick
that follows from the world alone, so a directed game with queues replays to the same hash.

## Groups

A group is characters with the tag `group:<name>`: `gm.group {entity, group}` writes it (in
place of the group a character was of; an empty name takes it out), and from then on
`tag:group:<name>` names the group in `gm.order`, `gm.waypoint`, `ai.set` and every other
command that takes a tag. A group keeps two things, as tags too: `formation` (`line`, `wedge`,
`column`, or `none`), the formation the window's game master sends it in, and `stance`
(`crouch`, `prone`, or `stand`), which its members keep at rest, on their ways and in cover. To
a cover in contact they run, and are down again when they are there; `stay_low: true` with the
stance keeps them down on that way too. Its alertness is
`ai.set {entity: "tag:group:alpha", state: "aware"}`. Groups are data of the world: a save, a
journal and a second game master see the same ones.

## Ten moves for the Skirmish

Each move below is the exact commands, one per line, as `command_run` takes them over MCP
(`{command, params, intent}`; over JSON lines wrap each in `engine.execute`). A test runs every
block on the running Skirmish, so they stay true. The map: the player starts at the south
`[0, 110]`, the wall line runs along z 48, the village (House 1 and 2) is at z -50 to -58, the
barn at `[40, -10]`, the Hill Sentry at `[90, -30]`; the enemies are of the prefab
`enemy-soldier`, tagged `enemy` and `team:red`.

**1. A fog bank rolls in.** Mist and drizzle cut how far anyone sees to about 85 m (the enemies
see 120 m in clear air), so the player can slip closer, and so can they.

```jsonl gamecraft-gm
{"command": "environment.set", "params": {"mist": 1, "rain": 1, "cloud_cover": 1}, "intent": "a fog bank rolls in from the river: sight drops to 85 m"}
```

**2. Reinforcements drop behind the village.** Two soldiers walk in from the north. Count them
in, so the village is cleared only when they are down too.

```jsonl gamecraft-gm
{"command": "prefab.spawn", "params": {"prefab": "enemy-soldier", "at": [-10, -85], "name": "Reinforcement 1", "overrides": [{"type": "behaviour", "mode": "patrol", "route": [[-10, -85], [-10, -62]], "team": "red", "view_range_m": 120, "fov_deg": 120, "engage_range_m": 100, "aim_error_mrad": 8, "reaction_s": 1.0, "search_s": 10}]}, "intent": "reinforcements arrive behind the village"}
{"command": "prefab.spawn", "params": {"prefab": "enemy-soldier", "at": [20, -85], "name": "Reinforcement 2", "overrides": [{"type": "behaviour", "mode": "patrol", "route": [[20, -85], [20, -68]], "team": "red", "view_range_m": 120, "fov_deg": 120, "engage_range_m": 100, "aim_error_mrad": 8, "reaction_s": 1.0, "search_s": 10}]}, "intent": "reinforcements arrive behind the village"}
{"command": "var.set", "params": {"name": "enemies_left", "add": 2}, "intent": "the village is clear only when they are down too"}
{"command": "message.show", "params": {"text": "HQ: two more hostiles behind the village.", "to": "tag:player", "seconds": 8}, "intent": "warn the player, fairly"}
```

**3. A sniper on the hill.** A sharpshooter far east who sees farther and aims better, but
reacts slowly: the player has two seconds to find cover once seen.

```jsonl gamecraft-gm
{"command": "prefab.spawn", "params": {"prefab": "enemy-soldier", "at": [110, 10], "name": "Sniper", "rotation_y_deg": 90, "overrides": [{"type": "behaviour", "mode": "guard", "team": "red", "view_range_m": 250, "fov_deg": 90, "engage_range_m": 240, "aim_error_mrad": 2, "reaction_s": 2.0, "search_s": 20}]}, "intent": "a sniper takes the hill east of the barn"}
{"command": "gm.sight", "params": {"from": "Sniper"}, "intent": "check what the sniper covers before the player meets it"}
```

**4. The wind turns.** A strong wind from the east bends every long shot: the player's 75 m
shots move a few centimetres, the sniper's much more.

```jsonl gamecraft-gm
{"command": "environment.set", "params": {"wind_direction_deg": 90, "wind_speed_mps": 16}, "intent": "the wind turns east and rises"}
```

**5. A message from HQ.** Only the player reads it (`tag:player`); `sim.state {for}` shows it as
the player sees it.

```jsonl gamecraft-gm
{"command": "message.show", "params": {"text": "HQ: the village guard is your priority. Out.", "to": "tag:player", "seconds": 10}, "intent": "give the player a lead"}
{"command": "sim.state", "params": {"for": "Player"}, "intent": "see the messages as the player does"}
```

**6. Night falls.** The light drops to 15 % of the view range: the enemies see the player only
within about 18 m.

```jsonl gamecraft-gm
{"command": "environment.set", "params": {"time_of_day_h": 21.5, "cloud_cover": 0.8}, "intent": "dusk becomes night: a stealth phase"}
```

**7. The patrol pulls back to the village.** One command per squad: both patrols fall back
between the houses, in a wedge six metres apart (Alpha takes the point, Bravo its right rear).

```jsonl gamecraft-gm
{"command": "gm.order", "params": {"entity": ["Patrol Alpha", "Patrol Bravo"], "order": "move", "point": [4, -62], "formation": "wedge", "spacing_m": 6}, "intent": "the patrols fall back to defend the houses"}
```

**8. The whole red team holds.** Everyone stops where they stand: a breather for a player under
pressure. `patrol` with no route sends the patrols back on their own routes later.

```jsonl gamecraft-gm
{"command": "gm.order", "params": {"entity": "tag:enemy", "order": "hold"}, "intent": "a lull: the enemy holds its ground"}
{"command": "gm.order", "params": {"entity": ["Patrol Alpha", "Patrol Bravo"], "order": "patrol"}, "intent": "the patrols resume their rounds"}
```

**9. A new objective: reach the barn.** A zone at the barn and a trigger that completes the
objective when the player enters it.

```jsonl gamecraft-gm
{"command": "objective.add", "params": {"id": "barn", "title": "Reach the barn"}, "intent": "a side task that draws the player east"}
{"command": "entity.add", "params": {"name": "Barn yard", "at": [40, -2], "components": [{"type": "zone", "shape": "circle", "radius_m": 6, "height_m": 4}]}, "intent": "the yard in front of the barn"}
{"command": "trigger.add", "params": {"id": "barn-reached", "when": {"event": "enter", "zone": "Barn yard", "who": "tag:player"}, "do": [{"command": "objective.set", "params": {"id": "barn", "status": "done"}}, {"command": "message.show", "params": {"text": "Barn reached.", "to": "$who", "seconds": 5}}]}, "intent": "complete it when the player arrives"}
{"command": "message.show", "params": {"text": "HQ: reach the barn.", "to": "tag:player", "seconds": 8}, "intent": "tell the player"}
```

**10. Take an enemy over.** Play the Village Guard yourself for a moment: it turns on the player
and fires, then its behaviour takes over again.

```jsonl gamecraft-gm
{"command": "sim.input", "params": {"entity": "Village Guard", "face_entity": "Player", "fire": true}, "intent": "the guard opens fire on my word"}
{"command": "sim.step", "params": {"seconds": 2}, "intent": "two seconds of it"}
{"command": "sim.release", "params": {"entity": "Village Guard"}, "intent": "back to its own behaviour"}
```

More: a medic reaches the player (`entity.set_component {"id": "Player", "component": {"type":
"health", "max": 100, "current": 100}}`), the sun comes up (`environment.set
{"time_of_day_h": 6}`), a guard is called away (`gm.order {"entity": "Hill Sentry", "order":
"move", "point": [60, -40]}`).

## The window's game master: a person at the keyboard

The same commands are on the mouse and the keys of the window, as an extension a world turns on
with its `view` rule (`view.set {game_master: true}`; off by default, so a world that says
nothing about it has no game master in its window and none of these keys bound). F10 switches
between playing and directing:

| Key or mouse | Does |
|---|---|
| F10 | play or direct. The free camera starts where the window looked; F10 again returns to your character |
| W A S D, Q E, Shift | fly (forward, back, left, right; down, up; faster). The wheel changes the speed |
| the right mouse button, dragged | look (the pointer stays free; the window keeps the cursor inside while you drag) |
| a double-click | travel to what is under the cursor |
| a click, Shift and a click | select a character or an entity; Shift adds it |
| a drag of the left button | select everything in the box (Shift adds) |
| the right mouse button, clicked on the ground | the selected characters move there (`gm.order`, order `move`; over the navigation mesh with `path: "nav"` where the world has ground) |
| H | the selected characters hold where they stand |
| T | a patrol: click the points on the ground, Enter (or T again) sends it, Esc calls it off |
| F | the next formation of the next move or patrol (none, line, wedge, column) |
| G | play the first selected character; G again gives it back to its behaviour (`sim.release`); your own character keeps the facing it had, and one without a behaviour of its own is asked to stand still, as nothing else would stop its last input |
| Delete | remove the selected entities (`entity.remove_many`) |
| Shift and a right-click on the ground | the move waits behind the orders the selected characters have (`gm.order` with `queue: true`); Shift with H or with the Enter that sends a patrol does the same for a hold and a patrol |
| a drag of a waypoint | the orders of the selected characters are drawn in the world: a square mark with a post at each point, joined by lines from where the group stands, one chain a group, the order followed in one colour and the ones that wait in another, a patrol's loop closed. Dragging a mark moves that order for the whole group (`gm.waypoint` with `by`) |
| Ctrl and a right-click on a waypoint | takes that order off (`gm.waypoint` with `remove`) |
| C | the selected characters become a group (`gm.group`, named `group-1`, `group-2`, ...); when they all are of one group already, they leave it. An order to characters whose group keeps a formation goes in that formation |
| a click on a group's mark | from 40 m over the ground the camera sees every group as one mark at its middle, as large as the height asks; a click on it selects the group (Shift adds it) |
| I | the next panel: the inspector, the world panel, none. The up and down arrows choose a row, the left and right arrows change it, Enter acts on it |
| a drag that starts on a selected entity | move the selection over the ground; rings show where it lands, and the release sends one `entity.set {id, at}` each |
| R, Shift and R (nothing being placed) | turn the selection by 90 or by 15 degrees, each about its own place (`entity.set {rotation_y_deg}`) |
| Ctrl and D | duplicate the selection: each entity is placed again beside itself (`prefab.spawn` with its components as `overrides` for an instance of a prefab, `entity.add` for any other) and the copies are selected |
| Z, Y | take the game master's last edit back, and do it again (below) |
| Tab | the catalog of what can be placed, a panel at the left of the picture: the world's prefabs in groups (vehicles, characters, items, objects, lights, zones, other). Type to search id, name or tags (while it is open the keys are the search's: P and the function keys wait, Esc closes it); the arrows or the wheel choose and Enter takes one, or click its row |
| the mouse (with a prefab taken) | its ghost follows the cursor on the ground: green where it can stand, red and crossed where the ground is too steep or something stands in the way. The wheel turns it by 15 degrees, R by 90 |
| a click, Shift and a click (with a ghost) | place it there (`prefab.spawn`) and stop; with Shift the ghost stays for the next one. Where it cannot stand nothing is placed and the panel says why. A click on another row of the catalog takes that prefab; Tab or Esc stops |
| P, F1, F5, F6, F9, Esc | pause, switch view, quick save, restart, quick load, release |

**The inspector** lists the selection as rows, and every change is a command: the name and the
health of one entity (a step is 10; `entity.set_component`), a character's side (walked through
the sides the world has; `entity.set_component` on its behaviour), its order (hold or guard;
`gm.order`), its alertness (`ai.set` with `state`), its stance and its group's formation
(`gm.group`), and its group. With several selected a row shows what they share, or `mixed`,
and changes them all. **The world panel** lists the time of day (a step is half an hour), the
rain, the mist, the clouds and the wind (`environment.set`), how far one sees, every objective
with its status (`objective.set`: open, done, failed) and every timer, which Enter starts or
stops (`timer.start`, `timer.stop`). The panels are controls grown from rows of data (a
label, a value, the command for less, for more and to act): sliders, segmented controls,
buttons, text fields and a dial, read again once a second and after every change. **The sides
panel** (the head's *sides* segment) lists every side with its colour and its up and down (a
click selects the characters of the side that are up), and under *Relations* every two sides
as a segmented control, friends · neutral · enemies, the one in use lit: a click sends
`side.relation`, on a running world too, and the journal says it in your words. A side and no
side is a readout: a character without a side is nobody's friend or enemy. The arrows
move the focus ring and change the focused control, Enter presses a button or opens a field
(Tab leaves the field and moves the ring on), and while a field is typed into every other key
of the mode is silent. While the order bar is open its keys are the bar's, and while the
catalog is shown the catalog's search takes the keys.

**Taking back.** A running world has no history (`edit.undo` is the document's and is refused
while a simulation runs), so the mode keeps its own last 64 edits, placing, moving, turning,
duplicating and removing, and Z reverses the last one with a command: what was placed is
removed, what was moved or turned is set back where it stood, what was removed is placed again
from its components. Y does it again. A removed entity comes back under a new id (a plain
entity without the entities that belonged to it; an instance of a prefab with the prefab's
children), and what an agent or the simulation changed in between is not taken back. Each
step is a command, so the journal holds it. While nothing plays, Z and Y are `edit.undo` and
`edit.redo`, sent by id; and once nothing of the mode's own is left while the world plays, they
still are, and the engine refuses them (a running world has no history): the journal line then
says in your language that a change of a control is not taken back while the world plays. No
path calls the session's own undo: everything the window does is a command.

A selected character's name, side, tags, health and order come from `gm.characters` (read again
once a second; the order is said as the one who gave it, `move` for a patrol of one point, the
word the inspector uses) and stand in the panel: the window's title names the mode, the console (the
browser's console, or stderr) prints the panel when the mode or the selection changes, and the
page shows it in the corner of the canvas. A character that is down and alive is "down, bleeds
out in N s" (or "down, stabilised" when nothing of its wounds bleeds); one that is dead is
"dead". The catalog is drawn in the picture, and since 2026-12-16 the rest of the panel
too, as lines down the left while the free camera is up, to the right of the catalog while
it is shown. Every move is the command of this guide, so the journal holds it and replays
it: what a person directs with the mouse and what an agent directs with `gm.order` are the same
journal entries. The keys are actions of the controls (`game_master`, `gm_hold`, ...): a pack's
`controls.json` or `input.bind` rebinds them (`docs/design/controls.md`, *A mode's layer*).

The next look of this screen is designed and not built (2026-12-18,
`docs/design/game-master-ui.md`): badges over every character that read from far up, an order
bar at the cursor on a held right button with the formation and its ways previewed before the
click, the panels as sliders, switches and buttons, a catalog of tiles with a picture, and the
reason a place is refused at the cursor.

## Fair and fun

- **Telegraph.** Announce a threat before it bites (a message, a sound, a patrol that is seen
  first). `gm.sight` from the player tells you what it can see.
- **Push, then breathe.** After a hard push (reinforcements, fog), give a lull (`hold`) or help
  (a medic, a lead).
- **Keep the count right.** When you add enemies, add them to the variables the triggers count
  (`var.set {"name": "enemies_left", "add": 2}`), or the game ends early.
- **Do not cheat the rules.** Change the world, not a hit's outcome: the simulation stays
  deterministic, and a journal of your game replays to the same hash.

## An example: a scripted game master

`apps/gamecraft-cli/tests/game_master.rs` directs the Skirmish while a scripted player plays it,
deciding only from `gm.overview`: when the player has downed two enemies it drops two
reinforcements behind the village (move 2), when the player falls below half health it rolls in
the fog (move 1), and when the player reaches the houses it turns the wind (move 4). Its journal
is `examples/skirmish/directed.journal.json`:

```sh
gamecraft-cli replay examples/skirmish/directed.journal.json --check
```

## An example: a scenario for a walking player

`examples/gm-scenario` is milestone M2's done-when (`../roadmap.md`): an agent runs a scenario
for a walking player. The whole game is one command script, `direct.json`: the game master's
commands and the scripted player's inputs in order, a test plays it and checks that its journal
replays to the same hash (`apps/gamecraft-cli/tests/m2_done.rs`). The world is a flat field with
one character, the player at `[0, 60]`; everything else is done while the game runs. These are
the game master's commands, in order (of the twelve `prefab.spawn` steps, the first of each
squad is shown):

```jsonl gamecraft-direct
{"command": "timer.add", "params": {"id": "bell", "duration_s": 40}}
{"command": "objective.add", "params": {"id": "crossing", "title": "Cross the gate"}}
{"command": "entity.add", "params": {"name": "Gate", "at": [0, 30], "components": [{"type": "zone", "shape": "circle", "height_m": 4, "radius_m": 4}]}}
{"command": "trigger.add", "params": {"id": "gate-passed", "when": {"event": "enter", "zone": "Gate", "who": "tag:player"}, "do": [{"command": "objective.set", "params": {"id": "crossing", "status": "done"}}, {"command": "objective.add", "params": {"id": "square", "title": "Reach the square before the bell rings"}}, {"command": "timer.start", "params": {"id": "bell"}}, {"command": "message.show", "params": {"text": "HQ: the gate is yours. The bell rings in 40 s: get to the square.", "to": "tag:player", "seconds": 8}}]}}
{"command": "entity.add", "params": {"name": "Square", "at": [0, -30], "components": [{"type": "zone", "shape": "circle", "height_m": 4, "radius_m": 6}]}}
{"command": "trigger.add", "params": {"id": "square-reached", "when": {"event": "enter", "zone": "Square", "who": "tag:player"}, "if": {"objective": "square", "status": "open"}, "do": [{"command": "objective.set", "params": {"id": "square", "status": "done"}}, {"command": "timer.stop", "params": {"id": "bell"}}, {"command": "message.show", "params": {"text": "HQ: well done, the square is yours.", "seconds": 8}}]}}
{"command": "trigger.add", "params": {"id": "bell-rung", "when": {"event": "timer", "timer": "bell"}, "if": {"objective": "square", "status": "open"}, "do": [{"command": "objective.set", "params": {"id": "square", "status": "failed"}}, {"command": "message.show", "params": {"text": "HQ: too late, the bell rang.", "seconds": 10}}]}}
{"command": "message.show", "params": {"text": "HQ: move north to the gate.", "to": "tag:player", "seconds": 8}}
{"command": "prefab.add", "params": {"id": "walker", "name": "Walker", "components": [{"type": "character"}, {"type": "behaviour", "mode": "idle"}]}}
{"command": "prefab.spawn", "params": {"prefab": "walker", "name": "West 0", "at": [-31, 0], "overrides": [{"type": "tags", "tags": ["squad-a"]}]}}
{"command": "prefab.spawn", "params": {"prefab": "walker", "name": "East 0", "at": [29, 0], "overrides": [{"type": "tags", "tags": ["squad-b"]}]}}
{"command": "sim.input", "params": {"entity": "Player", "face": [0, -60], "forward": 1}}
{"command": "gm.order", "params": {"entity": "tag:squad-a", "order": "move", "point": [-10, 20], "formation": "wedge", "spacing_m": 3, "facing_deg": 0}}
{"command": "gm.order", "params": {"entity": "tag:squad-b", "order": "move", "point": [15, -25], "formation": "column", "spacing_m": 3, "facing_deg": 0}}
{"command": "environment.set", "params": {"mist": 0.5, "rain": 0.4, "cloud_cover": 0.9, "time_of_day_h": 17.5}}
{"command": "sim.input", "params": {"entity": "West 0", "face_entity": "Player", "forward": 0}}
{"command": "sim.release", "params": {"entity": "West 0"}}
```

What happens, move by move:

1. **A clock and a first objective.** `timer.add` names a countdown of 40 s; `objective.add`
   opens "Cross the gate"; a zone `Gate` at `[0, 30]` and a trigger close it when the player
   enters, open the next objective ("Reach the square before the bell rings"), start the bell
   and tell the player. A second zone and trigger close that objective and stop the bell when
   the player reaches the square; a trigger on the `timer` event fails it if the bell rings
   first. The game master changes objectives and timers by hand nowhere: the scenario does it.
2. **Two squads.** A prefab `walker` (a character with an idle behaviour) is placed twelve
   times: six tagged `squad-a` in the west, six tagged `squad-b` in the east. The player starts
   walking north (`sim.input` with a held `face`), then one `gm.order` per squad: the west one
   takes a wedge facing north at `[-10, 20]`, the east one a column headed north at `[15, -25]`.
3. **The weather turns.** Ten seconds in, mist and rain come down and the afternoon ends.
4. **A take-over.** The game master plays the wedge's apex for two seconds (it turns to face the
   player), then `sim.release` hands it back: it walks on to its place.
5. **The end.** The player crosses the gate at about 16 s and reaches the square at about 52 s,
   before the bell: both objectives are `done`, the bell is `idle`, the squads stand in their
   formations.

```sh
gamecraft-cli play examples/gm-scenario/world.gamecraft \
    --script examples/gm-scenario/direct.json --seconds 0 --journal /tmp/directed.journal.json
gamecraft-cli replay /tmp/directed.journal.json --check
gamecraft-cli replay examples/gm-scenario/directed.journal.json --check
```

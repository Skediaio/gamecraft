# The game master's screen

Designed 2026-12-18 on `docs/gm-visual`. Its five cards are built: card 1, the frame (§7: the
strips, the chips, the journal line, the take-back chips and the keys panel), and card 2, the
badges (§2), on 2026-12-18; card 3, the orders (§3), on 2026-12-18; card 5, Placing (§5: the
catalog as tiles with the pictures the window draws of `prefab.picture`, the ghost's bold front
and arrowhead, the reason at the cursor), on 2026-12-18; and card 4, the controls (§4: the
inspector and the world panel as typed controls with a focus ring, the keys panel scrolling), on
2026-12-18, merged with the others on 2026-12-18 (batch18); the rest of card 4 (the head of the
left panel, the queue rows, the sides panel, the quick moves and the foot line) is built on
2026-12-19 and merged in batch19. It is the visual layer of the window's game master
(`guide/game-master.md`, *The window's game master*): what a person at the window sees and does
while players play. It is written against the two halves that exist on
branches, `feat/gm-direct` (49ce70f, steering, this worktree) and `feat/gm-place` (a0c9344,
placing, read in `gamecraft-gmplace`), as the one screen they make together; a path of the
second is named with `feat/gm-place` before it. Clean room (`AGENTS.md` rule 14): every layout,
mark and word below is derived from what a game master must do; nothing is taken from an
existing game.

## What a game master must do quickly

1. **See the field**: who is where, of which side, how hurt, doing what, in which group; the
   time, the weather, how far one sees.
2. **Point at a thing and know it** before touching it.
3. **Send units**: mostly *move*; now and then hold, patrol, guard, an order that waits; in a
   formation; seeing where they go before the click and after it.
4. **Change a thing**: health, side, stance, alertness, group; place, move, turn, copy, remove.
5. **Turn the world**: time, weather, objectives, timers.
6. **See that it took**: what was sent, what was refused, and take it back.
7. **Keep the players' world in sight** all the while.

The mode does all of it today with keys and clicks, but the window tells it in a column of words
down the left of the picture (`crates/gamecraft-gm/src/lib.rs:646-741`): a title, a flight
sentence, the selection as rows, the objectives and a paragraph of keys, wrapped to 46 characters
and 34 lines and drawn as text widgets over a black backing (`apps/gamecraft/src/game/gm.rs:20-31`,
`426-479`). In the world there are rings round the selected, the chains of waypoints and the
ghost, all thin lines that a tree hides, because they go with the depth-tested lines
(`lib.rs:1416-1470`, `crates/gamecraft-render/src/renderer.rs:5262-5301`). The placing half adds a
catalog of rows (`feat/gm-place` `crates/gamecraft-gm/src/catalog.rs:146-267`).

Four rules follow; every choice below is checked against them.

- **The world is the interface.** A mark sits on the thing it is about. A panel is for what has
  no place in the world (words, numbers, choices), and it lives at an edge.
- **The middle of the picture stays clear.** No panel enters the central half of the width and
  the central 60 % of the height (`KEEP_CLEAR`, a named rectangle). The game master directs a
  world that is being played; covering it is the one thing the screen must not do.
- **Nothing in colour alone.** Colour says a side or a meaning through the palette's roles
  (`design/locale.md`, *The palettes*); a shape or a glyph says it too, so the screen reads
  under every palette and in greyscale.
- **Every pixel is an answer, every gesture a command.** The screen shows what commands answer
  (the shown world, `gm.overview`, a command's answer) and sends what an agent could send
  (`AGENTS.md` rules 1 and 4). The window keeps the look and the selection, never a rule.

## Three decisions

**The screen is data the mode lays out and the renderer draws.** As a HUD profile is widgets and
a menu is items (`design/hud.md`, `design/ui.md`), the game master's screen is a list of placed
elements: strips, panels, controls, badges. `gamecraft-gm` lays them out in shares of the
picture, without egui, and hit-tests the same rectangles; `gamecraft-render` paints them with
egui, the interface's fonts, the palette and the text size. The placing half began exactly this
with `gamecraft_render::panel` (`feat/gm-place` `crates/gamecraft-render/src/panel.rs:1-8`,
`69-96`): a `PanelFrame` of rows the mode places and the renderer paints. It is grown, not
replaced. So the roadmap's *the panels as a side panel of the menu system* is closed the other
way round: the side panel exists since the placing half; what it borrows from the menus is their
rules, not their layout.

**Not a menu, and not a HUD profile.** A menu is centred, dims the rest and is one screen a
host (`design/ui.md`, *Menus as data*, *The window*), and a game master clicks the world with a
panel open; `decisions.md` (2026-12-16) said so already. A HUD profile's widgets bind to *one
character's* state (`design/hud.md`, *Bindings*); the strips read the world (the clock, the
weather) and the window's own state (the selection, what can be taken back), which no binding
names. The menu system's rules are kept where they apply: every word a key of the language in
use, every control says what it sends, a refusal in a foot line. Where menus as data does carry
into this screen is the pack's own quick moves (§8).

**Marks split by where they are read.** What lies on the ground (footprints, chains, the ghost,
the preview) is drawn in the world, depth-tested, so it stays on the terrain and behind what
stands on it. What must be read whatever stands before it (badges, numbers) is drawn over the
world at a world anchor. Today everything is the first kind, and that is why the oak hides a
chain.

## 1. The screen's layout

```text
+------------------------------------------------------------------------------+
| Game master · 4 selected | 17:30 · running | rain 40 % · mist 0 · sight 85 m |
|                          | 111 m · 20 m/s  |                        3f9c1a02 |
+------------------------------------------------------------------------------+
| | + Inspector +                                                  + Roster + ||
| | | rows and  |                                                 | teams   | ||
| | | controls  |       the world, clear in the middle            | groups  | ||
| | +-----------+                                                 +---------+ ||
|                                                                              |
|                  T4120 · gm.order · 2 characters move to (12, -48)           |
| [LMB select] [RMB move] [H hold] [T patrol] [F line] [C group] [G play]      |
|                                              [Z take back: 3 moved] [Y again]|
+------------------------------------------------------------------------------+
```

### Always visible while the camera is up

| Where | What | A click or a key sends |
|---|---|---|
| Top strip, left | the mode and what is under way: `free camera`, `4 selected`, `placing barrier`, `patrol, 2 points` (today's title) | a click opens the inspector, the catalog, or calls the patrol off |
| Top strip, middle | the world's clock as `17:30`, whether it runs, the weather in short (`rain 40 % · mist 0 · sight 85 m`), from `gm.overview`'s `weather` | a click opens the world panel at that row (§4); a click on `running` or `paused` is the window's pause (`P`) |
| Top strip, right | the camera's height over the ground and its speed (today's flight sentence); the first eight signs of the state hash, to compare with a replay's | nothing: the window's, like the camera |
| Bottom left | **chips**: a key cap and a verb for what can be done now, and only that | the chip's action, the same as its key |
| Bottom centre | the **journal line**: the last command as a sentence with its tick (§6) | nothing |
| Bottom right | **take back** and **again**: `Z` and `Y` with what the last edit was and how many can be taken back (`Arrange::depth`, `feat/gm-place` `crates/gamecraft-gm/src/place.rs:288`) | `gm_undo`, `gm_redo` |

Nothing else is permanent. The chips are the paragraph of keys (`lib.rs:734-741`) cut to what
applies: with nothing selected `Tab place · F10 play`; with a selection the row of the sketch;
with a ghost `LMB place · Shift keep · R turn 90° · wheel 15° · Esc`. (Copy beside is `Ctrl+D`
since batch15 settled the key, §7; it is in the keys panel.) A chip's key is the host's
own label for the action (`ActionMap::key_label`, `crates/gamecraft-engine/src/controls.rs:2850`),
so a rebound key shows; its verb is a short word by key (`gm.<action>`). A chip is drawn as the
HUD's `prompt` widget draws a key (`design/hud.md`, the kinds table).

### On demand

| Panel | Opens | Where |
|---|---|---|
| **Inspector** | `I`, a click on the *inspector* segment of the left panel's head, a double-click on a badge | left, under the top strip |
| **World panel** | `I` again, a click on the head's *world* segment, a click on the clock or the weather | left |
| **Sides** | a click on the head's *sides* segment (not in the `I` key's cycle), or the key the host binds | left: every side with a swatch in its colour and its up and down, then how every two sides stand to each other |
| **Catalog** | `Tab`, as today | left; it stands in for the inspector while open |
| **Keys** | a click on the chips' last chip (`gm_help`, unbound by default) or on the head's *keys* segment | left: every action of the game master's group and its key, read from `input.actions` |
| **Order bar** | the right button held on the ground (§3) | at the cursor |
| **Cursor card** | the pointer resting on a badge, a stop or a ghost | at the pointer |
| **Roster** (after the five cards, §7) | a key to bind | right: the teams with alive and down, the groups with counts; a click selects, a double-click travels |

One panel of the left at a time, as `Panel` cycles today (`crates/gamecraft-gm/src/direct.rs:25-50`).
A panel is as tall as its rows, at most 86 % of the height and 27 % wide (`feat/gm-place`
`catalog.rs:13-16`), and it does not dim the picture.

The left panel has a **head**: the four panels as segments (*inspector · world · sides · keys*),
the open one lit, each with the key the host binds its action (`I` for the inspector; the
others' actions are unbound by default, `docs/design/controls.md`), in the language in use and
in the strip's text size (the head is the panel's chrome). A click on a segment opens its panel,
or closes it when it is the one open. Each segment is a button of its own (`HEAD_LINE` is a
control's line, `HEAD_GAP` a segment's padding): as tall as a segment of a segmented control
and as a chip's key frame in the band, with a frame of its own and room between two, where
they stood in one strip, 1.7 capitals tall and touching (batch19, 2026-12-19). The segments
take as many lines as they need, two and two rather than three and one, and never leave the
window. With no panel open there is no left panel, as before: the picture is clear but for the
strips, `I` opens the inspector, and the sides panel opens from a panel's head or from a key the
host binds. Under the rows stands the **foot line** (`PanelRowKind::Foot`): what a hover over the
head or over a row would do (the row's label, its hint and the command it sends), else the last
refusal while it stands, in the `warning` role, else the panel's own hint. It is one line; a
longer sentence (a refusal, a hover's words, a text twice as tall) takes the room the last row
left, up to three lines, in whole sentences (the last of them cut after a clause where only
part of it fits, never a word); the panel's own hint shows only whole, so a panel whose rows
fill it has none. Under the pointer, where the foot says what a hover would do, the rows leave
it those three lines and the panel scrolls; the wheel and the ring scroll over that same room,
so what they bring into view is what is drawn (2026-12-19). The keys panel has no foot: its
rows want the room. At 200 % text the band of the chips shrinks its capitals so its three rows
stay inside the window.

Every word of the screen is measured with the fonts that draw it, not estimated (2026-12-19,
`feat/gm-readouts`): the renderer's measure, the menu's, which the window hands the mode with
its fonts (`Gm::set_measure`, `Game::gm_measure`), and a host that sizes a row itself asks the
same (`panel::line_lines`, `panel::control_lines`, `panel::tile_name_lines`). So a readout
that does not fit its row wraps onto a second line, the row grows, and an id or a number is
never cut; a label and its value stand beside each other where they fit and the value goes
under the label where they do not; a slider, a step, a cross or a button that does not fit
beside its label lies under it; the segments of a segmented control wrap onto the lines they
need, and stack at 640 x 360 rather than shrink under nine pixels; a chip is as wide as its
key, its verb and its note; the head's segments are as wide as their words and their keys; a
cursor card's row puts the value under the label where a small picture caps the card's width;
and the catalog's hint and a tile's name wrap, a tile a line taller for each. Only a field's
own text, what the player types, is cut at the row's end. A test paints every state of the
screen in English and nl-BE, at 960 x 540, 640 x 360 and 200 %, and walks every row: nothing
ends in an ellipsis, and every word is drawn.

### How it is drawn

Today the window has no toolkit of its own. egui paints the HUD's widgets, the inventory screen,
the menus and the placing half's panel (`design/hud.md`, *egui*; `design/ui.md`); the window feeds
them through its own pointer path and lays them out without egui, so a click, a test and a
`view.render` picture agree. The renderer's `hud.rs` already paints, in egui, a text with a
backing, an icon, a bar, a compass tape, a prompt (a key in a frame and its words) and a hit
marker (`crates/gamecraft-render/src/hud.rs:295-512`, `590-666`), under the palette and the
player's text size: the drawing of the controls below takes these over. The game master's text is
a `HudFrame` of text widgets
(`apps/gamecraft/src/game/gm.rs:426-479`) set in place of the player's HUD
(`apps/gamecraft/src/view.rs:487-492`); the same text goes to the window's title, the console and
the page's corner (`gm.rs:418`, `apps/gamecraft/src/web.rs:145-158`).

Tomorrow the column goes and three things take its place, all in the same egui pass:

1. **Panels** (`gamecraft_render::panel`): the strips, the chips, the inspector, the world panel,
   the catalog, the keys. Their element kinds grow from four (`panel.rs:25-37`: a heading, a line,
   a field, a row that takes a click) to the controls of §4.
2. **Badges** (new, `gamecraft_render::overlay`): pixel shapes and text at a world anchor,
   projected as the debug text is (`crates/gamecraft-render/src/debug_draw.rs:89-139`), but with
   the interface's fonts and sizes, not one-pixel spans.
3. **Lines** in the world: the mode's own segments with a width and an sRGB colour
   (`gamecraft_render::effects::Segment`, `crates/gamecraft-render/src/effects.rs:178-187`)
   instead of projectile tracers.

Capitals are shares of the frame's height, scaled by the player's text size (`Theme::scale`,
`crates/gamecraft-render/src/theme.rs:72-74`): strips and chips 0.018, panels 0.022, headings 0.8
of the panel's, badges 0.026 near and 0.02 far (§2), and never under 9 pixels: on a frame shorter
than 480 pixels the shares are raised to reach it. Colours are roles and chrome of the palette
(`theme.rs:52-64`); the mode holds no RGB of its own (today it does: `waypoints.rs:37-41`,
`feat/gm-place` `place.rs:45-46`).

`Hud` stays as the *text* of the screen (`crates/gamecraft-gm/src/hud.rs:13-28`): the top strip
and the journal line as lines, for the console, the page's corner and a test (§9).

## 2. Units in the world: badges

### What a badge shows

Every character in view carries a **badge** over its head, 0.35 m above the top of its volume
(`pick::volume`, `crates/gamecraft-gm/src/pick.rs:235`): a small outlined plate of a constant size
on the screen, so it reads the same from 25 m and from 150 m up. It says four things, none of
them by colour alone:

| It says | How |
|---|---|
| **Side** | the hue of its team through the palette: the player's team is the `friend` role, the next side the `foe` role; a third side and more take the next of six named hues. The **outline** tells sides apart where hues may look alike: round for the player's side, then a lozenge, a triangle, a square, a hexagon, a bar |
| **Order state** | a glyph inside, only for what the game master must act on: **nothing** when the order goes its way (walking, keeping a post, holding: the chain says it, §3); one **dot** when something is noticed (`alert`), two when it searches (`search`), a **star** of four strokes when it fights (`engage`), the brain's states (`crates/gamecraft-sim/src/behaviour.rs:229-231`); a **cross** when it is down and alive, with the seconds it has in its name line; a **slash** over a dim badge when it is dead; a small **triangle pointing right** while it is played |
| **Health** | a bar under the badge in the `health` role, shown only while it is not whole |
| **Facing** | a short **beak** on the outline's rim, the way the character faces: whether a sentry looks towards the player's approach |

A **group** has a badge of its own at the middle of its members (`waypoints::middle`,
`crates/gamecraft-gm/src/waypoints.rs:308-321`), with the group's name and how many of its
members are up, counted of their rows; a thin **spoke** joins it to each member's badge. It
replaces the nested green lozenges of today (`waypoints.rs:323-332`), which say neither.

### Near and far

The camera's height over the ground (`above_m`, `direct.rs:177-181`) picks the band; 40 m is the
edge, the height from which a group is one mark today (`GROUP_VIEW_HEIGHT_M`, `waypoints.rs:27`).

| | Near, up to 40 m | Far, over 40 m |
|---|---|---|
| Badge | 0.026 high, with its glyph, its health bar and its beak | 0.02 high, glyph and side only; health only under half |
| Name line | under the badge of every selected character and of the hovered one: `Bravo 2 · group-1 · move, 2 waiting` (today's row, `hud.rs:106-156`) | the selected and the hovered only |
| Group | its badge with a spoke to each member | its badge and a thin **box on the ground** round the members |
| Clicking | the body or the badge selects | the badge is the target: a soldier is four pixels at 150 m |
| Crowded | badges that would overlap move up in steps of their own height with a one-pixel stem to the head, at most four steps | the same |

Badges are placed in a fixed order (the hovered one, the selected in their order, then the rest
by distance from the camera and by id), so two windows of one state draw the same. What cannot
be placed after the cap is not drawn and is counted: the top strip says `+37 not marked`, never
a silent cut. At most 200 are drawn, the most `gm.overview` lists.

The screen's own rectangles (§1: the two strips, the catalog and the open panel) are in the way
before any badge is, since the two were merged (2026-12-18): the renderer paints them over the
badges and a press on one is the panel's, so a badge steps out of them as out of another badge,
with its stem to its head, and one that finds no room above them (a character behind the left
panel, or under the top strip) is counted as not marked like one past the cap.

### Hover and selection

- **Hover** on a character: its badge takes a white outline and its name line; the outline of
  what a click picks is drawn on the ground, thin and white (the whole prefab when the character
  is a child of one: `pick::root_of`, `pick.rs:300`); the **cursor card** at the pointer says the
  rest: name, side, health, order and queue, group, stance, alertness, and for an entity without
  a character what it is and how big.
- **Selected**: a second outline 2 pixels outside the badge, and the **footprint** on the ground,
  the disc of the volume's reach (`lib.rs:276-293`) with a white inner edge over the side's hue.
  The name line stays. With more than twelve selected the name lines hide except the hovered one.
- A drag of the left button selects a box (`pick::in_box`, `pick.rs:421`), as today.
- Badges send no command: a click, Shift and a box are the window's selection; what is sent from
  a selection is §3's orders and §4's controls.
- A key (`gm_badges`, unbound by default; a chip `badges`) hides every badge for a clean look at
  the scene.

### Where the data comes from

What the world holds is read from the shown world every frame, as the rings are (`gm_markers`,
`apps/gamecraft/src/game/gm.rs:484-487`): position, facing, side (the behaviour's `team` or a
`team:` tag, as the inspector reads it, `attributes.rs:167-180`), health, order, group, stance.
One scan a second lists the characters in view and reads what only the simulation knows from one
`gm.overview {near, radius_m}` ask: the brain's state, the target, whether an agent took the
character over, being down and the clock of it. The scan comes again at the first frame after the
picture's size arrives or changes (it reaches the mode with a cursor event), so the badges are
there from the first frame the window has a size. Today the panel asks once per selected character
(`read_panel`, `lib.rs:567-605`); this is one ask for all of them, refreshed as `PANEL_REFRESH_S`
says (`lib.rs:69`). A world with more characters than the answer lists says how many it does not.
Counted, as a hot path is (`AGENTS.md` rule 18): one ask a second, at most 200 badges of at most
three quads and eight lines each; the draws of the pass are recorded before and after.

## 3. Orders by mouse

### The order bar: a bar, not a wheel

A quick right-click stays what it is: the selected characters **move** to the point (`right_up`,
`lib.rs:1313-1345`; `gm.order`, with `path: "nav"` where there is ground). What was keys and
modifiers comes to the cursor when the right button is **held** still for 0.18 s
(`ORDER_BAR_S`): a bar of chips springs above the point, a thin leader from the point on the
ground to the bar's edge.

| Row | Chips | Sends |
|---|---|---|
| Orders | `Move` `Hold` `Patrol` `Guard` | `gm.order` with that `order`; `Patrol` starts the patrol tool with its first point at the press (`patrol_key`, `lib.rs:935-951`) |
| How | `Now` or `Waits` | `queue: true` when `Waits` (today Shift, `direct.rs:152-158`) |
| Shape | `none` `line` `wedge` `column`, each with three dots in that shape | the `formation` of the order (today F, `orders.rs:9-56`); a group's own wins (`formation_for`, `direct.rs:130-149`) |
| Gap | `3 m`, less and more | `spacing_m` |

Releasing outside the bar is a **move**, so a hold that changes its mind still does the common
thing; releasing on a chip sends it; Escape, or a release back at the point, sends nothing. Once
the bar is open the pointer steers its highlight and no longer turns the camera; before it opens,
motion is the look it is today (`cursor`, `lib.rs:1347-1365`). The arrows walk the chips and Enter
sends, so the bar is the keyboard's too, and the chips at the bottom (§1) are the keys of the
same actions.

Why a bar and not a wheel of sectors round the point: a wheel covers the destination, the one
place the game master is looking at, and its sectors shrink as it grows; a bar sits beside the
point and leaves it visible. A bar is one list, walked by the arrows and by the wheel, the same
list as the chips at the bottom, so there is one thing to learn. And it grows a row where a wheel
runs out of angles.

### The preview: where they will go

While the cursor rests on the ground (0.15 s without moving) with characters selected, the order
they would get is drawn before any click:

- one hollow disc on the ground per character at **its own place** of the formation around the
  point, and a thin line from the character to it: who goes where;
- **the way** to it as a dashed line where the world has ground: the corners of the path, round
  walls and through gates; or a **bar** across the disc and the reason when there is none.

The places and the ways are the engine's, not a copy of its maths in the window: a new command
answers them (below). One ask when the cursor comes to rest, asked again when the point under
the cursor has moved a metre, at most five times a second, at most sixteen characters; more get
their places without their ways. With the bar open the preview is the same.

**New command: `query.plan`**, the order `gm.order` would give, without giving it.

```json
{"command": "query.plan", "params": {"entity": ["Alpha 1", "Alpha 2"], "order": "move", "point": [12, -48], "formation": "line", "path": "nav"}}
```

`{places: [{id, name, at: [x, z], walk}], heading_deg, omitted?}`: `at` is where `gm.order` would
send that character (its slot of the formation; `slot_offset` and `formation_routes` are the
command's private helpers today, `crates/gamecraft-engine/src/gm_cmds.rs:893-960`) and `walk`
what `gm.order` answers for it (`{ok, stretches, corners, links, length_m}`, `{ok: false, reason}`,
or `{straight: true}` without ground). The parameters and the refusals are `gm.order`'s. It
changes nothing, and a world may be asked it while it plays or not. An agent asks it before it
commits a squad, as it asks `gm.sight` before it places a sniper.

### Waypoints: numbers, the way, the blocked end

The chains stay (`waypoints.rs:135-249`): a mark at each stop, joined from where the group stands,
a patrol's loop closed, the order followed and the orders that wait apart. Four changes:

1. **Numbers.** A stop of an order that waits carries its number as a small badge above the mark,
   the `index` of `gm.waypoint` (1 is the first that waits), so the screen and the journal say
   the same. The stops of the order followed carry its word (`move`, `patrol`).
2. **The way, not the straight line.** With `path: "nav"` characters walk corners (`gm.overview`'s
   `walk`); a leg is drawn along them, the first member's, else straight. Today the leg is always
   straight (`waypoints.rs:203-212`, `234-249`), which draws a line through a wall.
3. **Chevrons** along each leg every 40 pixels on the screen, pointing the way: direction and
   length at a glance. The legs that wait are dashed and half as bright.
4. **A blocked end.** Where `walk.blocked` or `steer.blocked` says there is no way, the leg ends
   in a bar in the `warning` role and the name line says why (`no way: a wall`).

A stop is dragged, and taken off with Ctrl and a right-click, as today (`direct.rs:357-404`,
`438-468`). Resting on it, the cursor card says `waypoint 2 · drag to move it · Ctrl and a
right-click takes it off`.

### What is built (2026-12-11)

Card 3 is built in `crates/gamecraft-gm/src/order_bar.rs` (the bar, the preview, the cursor
card), `waypoints.rs` (`tags`, `chevrons`) and `crates/gamecraft-engine/src/plan_cmds.rs`
(`query.plan`), with these choices:

- **The bar's time** is the controls' hold: the window hands `ActionMap::hold_ms` over
  (`Gm::set_hold_s`, 200 ms in the engine's defaults, a pack's or the player's `hold_ms` in a
  controls file); the mode's own `ORDER_BAR_S` is 0.18 s where no host says. The bar's keys are
  the chips' (`H` hold, `T` patrol); move is the right button's own and guard has no key. Its
  chips are laid out as a panel above the press with a leader to the point; a chosen chip is a
  `PanelRowKind::Chosen`, in the `objective` role. Enter on a how, shape or gap chip sends the
  chosen order in that way, as a release on it does. From `gmbadges-review.md`: `gm_badges` is an
  action of the game master's group, unbound by default, and the chips' `badges` chip (dim while
  the badges are hidden) is its key; the top strip's left segment ends in `+N not marked`.
- **The preview** is asked through `query.plan` with `gm.order`'s own parameters (`entity`,
  `order`, `point`, `formation`, `path`, `queue`, `spacing_m`): the same asks, the same refusals.
  Its answer is `{order, queue, heading_deg, places: [{id, name, mode, at, route, path, walk, way,
  eta_s}], ways_omitted}`: `at` is the character's slot, `walk` what `gm.order` would answer
  (`{ok, stretches, ...}`, `{ok: false, reason}` or `{straight: true}`), `way` the corners on
  the ground, `eta_s` the time at walking speed. Sixteen characters at most (`PREVIEW_MAX`; the
  command plans thirty-two), one ask when the cursor rests, again when the point moved a metre
  or the order changed, five times a second at most. The places are hollow discs in the dim ink
  with the way as dashes; a refused place is crossed in the `warning` role, and the cursor card
  (the one panel at the pointer, §5) names the character and the reason in the player's words
  (2026-12-18, batch17): a key per refusal kind (`gm.refusal.*`: no way there, no ground
  there, outside the world, it stands on no walkable ground; any other sentence keeps its first
  clause), one line for all when every character is refused the same way (`2 characters: no
  way there`), one per character otherwise, three at most and a count. The engine's sentence
  is not changed: it stays what `query.plan` answers an agent.
- **The cursor card** rests on a character's or a group's badge: name, side, health (`80 of
  100`), the order and how many wait, the group, the stance, from the `gm.overview` row and the
  world; over a waypoint, its number and how it is moved. It is the one card at the pointer,
  the ghost's while a prefab is placed (§5).
- **Waypoints**: a stop of an order that waits carries its number as a tag (`Tag`, a small plate
  in the `warning` role) above its mark, the order followed its word in the player's side's hue;
  the chevrons stand every forty pixels of each leg as it is drawn, at most twelve a leg, and
  a patrol's closing leg has one too. Open of this section: a leg drawn along the corners of
  the way, the legs that wait dashed and half as bright, and the blocked end of a leg.

## 4. The inspector and the world panel as controls

The rows are data already: a label, a value and the commands for less, for more and to act (`Row`,
`crates/gamecraft-gm/src/attributes.rs:43-65`; `world_panel.rs:70-177`). Drawn as text, a row says
`[left/right, Enter]` and the hand goes to the keys. Each kind of row becomes the control it is,
and the control sends the row's command:

| Row today | Control | Sends |
|---|---|---|
| a number with a step (health `95 of 100`, time of day, rain, wind) | a **slider**: a label, a track with a knob, the value at its right | one command when the knob is let go, not one per pixel: the journal stays short; the arrows step as today |
| a value walked through a list (side, order, alertness, stance, formation, an objective's status) | a **segmented control**: a segment per choice, the current one lit, a caption `mixed` and no segment lit when the selection differs | one click on a segment; a side sends one `entity.set_component` per character (the command takes one id, `attributes.rs:177-180`), the others one command for all |
| a row that acts (a timer) | a **button** | `timer.start`, `timer.stop` |
| a row that only says (name, group, sight, magazine) | a **readout**; the name's is a **field** | Enter edits the name: `entity.set {name}` |
| the keys' hint | the key in the row's caption where a key exists (`H`, `F`, `C`) | the action |

### The inspector

- **Head**: `1 character`, or `4 entities, 2 groups` (today's first rows,
  `attributes.rs:219-233`); the name as a field; four buttons: *Play* (`G`), *Turn* (`R`),
  *Copy beside* (`Ctrl+D`), *Remove* (`Delete`).
- **Character**: Health (a slider); Side; Order (segmented `Hold` `Guard`, and two buttons *Move
  to…* and *Patrol…* that start the tools); the **queue** as rows `1 move to (12, -48)`, each with
  a cross that sends `gm.waypoint {remove}`; Alertness; Stance; Group (a field to name a new
  group, a button to leave it); Formation.
- **Thing**: Position as a readout; *Turn* by 15° and by 90°; *Copy beside*; *Remove*.

### The world panel

- **Clock**: the time of day as a 24-hour slider that wraps (today half an hour an arrow press,
  `TIME_STEP_H`, `world_panel.rs:11`); the date as a field (`clock.set {date}`); the rate as a
  segmented control `frozen · real · 60×` (`clock.set {time_scale}`).
- **Weather**: sliders for rain, mist and clouds (`environment.set`); the wind's speed as a slider
  and its direction as a **dial**, a circle with an arrow the pointer turns, the degrees at its
  middle, the arrows stepping 10°; how far one sees as a readout.
- **Objectives**: each with a segmented `open · done · failed` (`objective.set`).
- **Timers**: each a row with a start or stop button and its time left as a thin bar that empties.
- **Quick moves** (§8): the pack's own buttons, the command buttons of the first screen of its
  `menus/game-master.json`, read once when the game master's mode opens (a pack gives none: no
  rows). The Skirmish example (`examples/skirmish/project/menus/game-master.json`) gives *Noon*
  and *Storm*, each one `environment.set`.

### The sides panel

- **Each side**: a row with a swatch in the side's colour (the player's side in the `friend`
  colour, another in `foe`, no side in `neutral`, each with its outline: round, a lozenge, a
  triangle, as the badges), its name as the world gives it, and `up · down` from `gm.overview`'s
  `teams` (`1 up · 0 down`). The player's side comes first (`set_players_side`).
- **A click on a side** selects its characters that are up, as a click on a badge does; it sends
  nothing.
- **Relations** (2026-12-19, with `side.relation`): for every two sides a **relation row**
  (`panel::Control::Relation`): its first line is the pair, each side a swatch in its colour
  and the shape of its outline and its name (their short names where the pair is long; a name
  is never cut), with the relation at the right of the line where it fits whole; under it a
  **segmented control**, friends · neutral · enemies, the one in use lit from the last
  `gm.overview`'s `relations`, its chips smaller than a segmented control's (0.8 of the row's
  capitals, `RELATION_CAPS`: the least at which the words are still nine pixels at 960 × 540),
  so that the three share one line at 960 × 540 and at 640 × 360 where the row is 132.5 wide
  (at 640 × 360 the chips are 7.2 pixels, under the mode's nine: three English words at nine
  pixels are 126 wide and a chip needs its padding; in Dutch the words are longer, and at
  640 × 360 the third takes a line of its own under the first two).
  A click on a segment sends `side.relation {a, b, relation}`, on the document and on a
  running world, and the segment is lit after; the arrows walk the choices. A side and no side
  is the pair alone, and takes no click (`none`): a character without a side is nobody's
  friend or enemy, so there is nothing to set, and the foot line says so. The console's line
  and the foot line say the pair as the language does (`blue and red: enemies`; the foot:
  `a click sets how they stand to each other. Sends side.relation.`), and the journal line is
  in the player's words (`blue and red are friends from now on`). Until batch19 the rows were
  read-only, with a swatch a side; the swatches were lost when the segmented controls came,
  and batch20 (2026-12-19) brought them back.

### Keyboard

Every control has its key. `I` cycles the panels as today (`direct.rs:273-278`); inside one the
**focus ring** moves with the arrows: up and down from control to control, left and right change
the focused one (a slider steps; a segmented control moves its lit segment and sends at once, as
today, `direct.rs:285-316`), Enter presses a button or opens a field, Escape leaves the panel. A
click focuses too, so the keys carry on from where the hand was. The focused control shows a
white ring: again not colour alone. A panel of the left **scrolls** when its rows do not all
fit (an inspector with a queue at 960 × 540; most at 640 × 360), as the keys panel does: the
wheel over it scrolls it, and in a panel with a ring the ring comes to the first row the notch
scrolls in, or to the last one shown, so that the keys keep acting on a row that is seen; up
and down walk the ring to the last row and the panel scrolls to show it. A row is shown whole
or not at all, and no panel says how many rows it hides (batch19, 2026-12-19). Two rules of
precedence between the cards (batch18, 2026-12-18): while the order bar is open its keys are
the bar's before the panels' (Enter and the arrows are both of theirs), and while the catalog
is shown it stands in for the left panel and its search takes the keys, so Enter opens no
field behind it and the arrows step no hidden
row. While a field is typed into, every other key of the mode is silent, the bar's and the
placing keys too. The world panel is read again once a second and at once after each change
(`read_world`, `direct.rs:190-208`), as now.

A refusal (a command's error) is the panel's **foot line** in the `warning` role, as a menu's
(`design/ui.md`, *Menus as data*), and the journal line (§6).

## 5. Placing

### The catalog with pictures

The catalog keeps its groups, its search and its hit-tested rows
(`feat/gm-place` `crates/gamecraft-gm/src/catalog.rs:122-267`), and its rows become **tiles**: a
square picture of the prefab, its name under it (centred inside the picture's inset, wrapped
over as many lines as the font needs it since 2026-12-19, a tile a line taller for each), the
count of its instances in a corner, four or five tiles across the 27 % panel, the
search above, the groups as headings. With five prefabs the panel is as short as five tiles
instead of a mostly empty column; with a hundred it scrolls. The arrows walk the tiles in reading
order.

The picture is **rendered by the engine**: the prefab alone, standing at the origin of an empty
world on a plain backdrop, seen from a fixed three-quarter view that frames its reach and height
(`spawn::extent`, `crates/gamecraft-gm/src/spawn.rs:119-156`), under one fixed light: the same
pixels on every machine for the same prefab. Until a tile's picture is there (one is made per
frame at the most, so opening the catalog never waits) the tile shows the **glyph of its kind**
(`catalog::Kind`: vehicles, characters, items, objects, lights, zones; `catalog.rs:31-85`), a
line drawing of the engine's own. A picture is kept by a hash of the prefab's components and
children, so an edit draws it again.

**New command: `prefab.picture`**, a picture of one prefab, as `view.render` gives pictures.

```json
{"command": "prefab.picture", "params": {"prefab": "barrier", "size": 96}}
```

`{mime, base64, width, height}`, or `{path, bytes, width, height}` with `path` inside the write
root, as `view.render` (`docs/control-protocol.md`). It needs a host that draws pictures
(`gamecraft_automation::Pictures`, `crates/gamecraft-automation/src/host.rs:1029-1040`; the CLI's
has one, `apps/gamecraft-cli/src/gpu.rs:795`); without one it is refused saying so, as
`view.render` is (`crates/gamecraft-automation/src/commands.rs:912`). The window's host gets one
on its own device; §9 says what is unsure on the page.

### The ghost's heading

Today the ghost is a ring, a post and a line from the centre to the rim (`lib.rs:1452-1468`;
`feat/gm-place` `crates/gamecraft-gm/src/place.rs:160-201`). Seen from the side, the post and the
line make a V: the report of the placing half says the heading reads poorly. The ghost becomes:

- the **ring** of its reach, thin, lifted as now (`place.rs:43`);
- the **front third of the ring, bold**, centred on the heading, a bright core over a dim glow
  (a line of two widths, as `TracerLook`, `effects.rs:51-56`);
- an **arrowhead** on the ground at the front, a filled triangle pointing outward, a sixth of the
  ring wide;
- for a thing whose volume is a box (`pick::Volume::Box`, `pick.rs:155-174`) the **turned
  rectangle** of its footprint instead of a ring, its front edge bold;
- **no post**. The height is in the cursor card (`1.9 m`) and in the tile's picture.

While the wheel or `R` turns it, the cursor card says `90°`.

### Why a place is refused, at the cursor

Whether the prefab can stand is asked of the engine (`query.placement`, since 2026-12-31;
`Session::placement_at`), in the frame after the ghost moved or was turned: no ground under a part of
it, water too deep, the ground too steep, or something solid where a part of it would stand. The
click sends `prefab.spawn` with `if_fits`, which asks the same. From the moment the ghost is red,
before any click:

- the **cursor card** at the pointer says it in the `warning` role: `Cannot stand here: Crate
  stands in the way`, the sentence of `Blocked::said` (`place.rs:67-82`), which today only the
  console hears (`place.rs:419-426`);
- the **blocker** is shown: its footprint outlined in the warning role and its badge in the hover
  style with its name, so the game master sees *what* stands in the way, not only its name.

A click there is refused, as now. Open: pointing out the nearest place where it can stand.

**One card follows the pointer** (2026-12-18, batch17): the ghost's while a prefab is being
placed, otherwise what the pointer rests on and the refusals of the preview (§3), beside and
below the pointer and turned back at the window's edges. Never both at once: the ghost has the
pointer while one is under it.

## 6. Feedback

### The journal line

Every command the screen sends shows at the bottom centre as one line: the tick, the command and
what it was, built as today's told sentences are (`send`, `lib.rs:1100-1119`):
`T4120 · gm.order · 2 characters move to (12.0, -48.0)`. It is the journal's own last entry
(`journal.get`: `tick`, `command`, `params`; `crates/gamecraft-engine/src/journal.rs:107-121`),
so what the person reads is what a replay reads. The line stays four seconds and fades as a HUD
notice does (`design/hud.md`, *Notices*); a refusal stays until the next command, in the
`warning` role. The page's corner and the console get the same line as text (§9).

### The pulse

A command's answer names what it touched (`ordered`, `grouped`, `changed`, `set`, the `id` of a
spawn): the badge of each pulses once, a bright ring growing and gone in 0.4 s. The ids come from
the answer where it has them and else from the ids the command was sent with, never from what the
window thinks changed. A removal's answer is a count (`lib.rs:980-1002`), so nothing pulses: the
badges go with their entities, and the journal line says how many.

### Take back, in sight

The two chips at the bottom right say what would be taken back and how many can be: `Z take
back · 3 moved`, `Y again · Crate placed`, dim when there is nothing (the depth of `Arrange`,
`place.rs:288-291`). A click on a chip is its key: the mode's own reversing commands while the
world plays, and `edit.undo` and `edit.redo` once nothing of the mode's own is left and while
it does not play (`take_back`, `place.rs:727-778`: the engine's own commands since 2026-12-11,
sent by id; no path calls the session's methods). While the world plays the engine refuses them,
since a running world has no history, and the journal line says so in the player's words
(`gm.take_back.playing`, 2026-12-18: a change of a control is not taken back while the world
plays, only the mode's own placing, moving, turning and removing); the console keeps the
engine's sentence.

## 7. The steps

Five cards, each a branch of its own with its stills, in an order where each is useful alone. They
start from the two halves **merged**: both change `crates/gamecraft-gm/src/lib.rs`, `controls.rs`
and `hud.rs`, and they disagreed on one key: `C` was *group* on the first and *copy beside* on
the second. Settled in batch15 (2026-12-18, `107f9d1`): `C` stays group, the more frequent act
while players play, and copy beside is `Ctrl+D`, a chord as in every editor; the chips and the
inspector's head say so.

| # | Card | Owns | Builds | Proves |
|---|---|---|---|---|
| 1 | **Frame** | `crates/gamecraft-gm/src/screen.rs` (new), `hud.rs`, `controls.rs`; `crates/gamecraft-render/src/panel.rs`; `apps/gamecraft/src/game/gm.rs`; `crates/gamecraft-project/src/lang/en.json`, `nl-BE.json` | the strips, the chips, the journal line, the take-back chips, the keys panel; the rows of the inspector and the world panel as plain rows of the left panel, no control yet; `Hud` as text | stills with nothing selected, with a selection, after an order; a test that a chip's click is its key's command |
| 2 | **Badges** | `crates/gamecraft-gm/src/badges.rs` (new), `lib.rs` (`markers`), `waypoints.rs` (`group_marks`); `crates/gamecraft-render/src/overlay.rs` (new) | badges with side, glyph, health and beak; name lines; spokes and the group's badge; the box far up; the decluttering; the mode's lines as segments; hover | stills 25 m and 150 m up with two sides, a group, a downed character and a hover; a test that a badge is as many pixels high at both heights, and one that far up the click target is the badge |
| 3 | **Orders** | `crates/gamecraft-gm/src/order_bar.rs` (new), `orders.rs`, `waypoints.rs`, `direct.rs`; `crates/gamecraft-engine/src/gm_cmds.rs` (`query.plan`); `docs/control-protocol.md` | the order bar; the preview; numbers on stops, the way round walls, chevrons, the blocked end | stills of the bar open over a squad, of the preview before release, of a chain with numbers round a wall; tests that a release on each chip sends its command; `query.plan`'s example and refusal |
| 4 | **Controls** | `crates/gamecraft-gm/src/attributes.rs`, `world_panel.rs`, `panels.rs` (new), `sides.rs` (new), `screen.rs` (the head, the foot line); `crates/gamecraft-render/src/panel.rs` | sliders, segmented controls, buttons, fields, the dial, the focus ring, the foot line; the head with the panels as segments; the queue rows with their crosses; the sides panel; the name field; the quick moves (§8) | stills of the inspector with a slider dragged and of the world panel with the dial, in English and in Flemish Dutch; stills of the head, the queue, the sides panel, the quick moves and the keys panel at 200 % (`gm_panels_pictures.rs`); tests that a click on a segment sends its command and that a drag sends one |
| 5 | **Placing** | `crates/gamecraft-gm/src/catalog.rs`, `place.rs`, `spawn.rs`; `crates/gamecraft-automation` and the window (`prefab.picture`, a `Pictures` of the window's own); `crates/gamecraft-render/src/panel.rs` | tiles with pictures and the glyph of a kind; the bold front and the arrowhead; the box footprint; the reason and the blocker at the cursor | stills of the catalog with pictures, of the ghost turned 90° from 25 m and from 150 m, of a blocked spot with the cursor card; a test that `prefab.picture` gives the same bytes twice |

1 first, then 2: 3 and 5 build on the badges and may run side by side (they meet only in
`controls.rs` and `panel.rs`). 4 needs the layout of 1 and shares `panel.rs` with 5: whichever
starts second takes the other's file as it stands.

Every card: `remote-build rcheck` after each round, the gm crate's tests, the window's `gm` tests,
its stills opened and described, `cargo xtask layers` and `cargo xtask wasm` (the crate is L4,
allowed beside `gamecraft-render`, `xtask/src/layers.rs:45`), and for a card with a command (3,
5) `panic_hunt` and a line in `docs/control-protocol.md`. Each new picture test is listed in
`xtask/src/gpu_tests.rs` (`AGENTS.md` §5). The full gate is the orchestrator's.

## 8. What is data and what is code

| In data | Where | Why |
|---|---|---|
| every word: the verbs of the chips, the names of the controls, the reasons, the verbs of the journal line | keys `gm.*` in the engine's language files (`crates/gamecraft-project/src/lang/en.json`, `nl-BE.json`; the actions' labels are there already, `en.json:14-25`) | the screen speaks the language in use (`design/locale.md`); today its sentences are English literals (`lib.rs`, `attributes.rs`, `place.rs`) |
| every colour | a role or a chrome of the palette (`design/locale.md`, *The palettes*) | a player who cannot tell red from green still reads sides and refusals |
| the keys | the mode's layer (`controls.rs:172-201`) | a game and a player rebind them (`design/controls.md`, *A mode's layer*) |
| **quick moves** | a pack's `menus/game-master.json`: items of kind `button` with `act: {op: "command", command, params}`, by the menu's rules (`design/ui.md`, *Menus as data*) | the ten moves of the guide (`guide/game-master.md`) one click each: a scenario's moves are the game's, not the engine's (`AGENTS.md` rule 16). The world panel lists them as buttons, the host sends each as an agent would, and a refusal is the foot line's. The menu's file format, its check at the open and its `command` operation are reused; only the place on the screen is the panel's |

Not data, and why not:

- **The layout** (where the strips and the panels are, their sizes): named constants of the
  crate in shares of the frame, as the HUD's widget sizes are. A pack has no reason to move the
  game master's screen, and a profile for it would be a style sheet (`decisions.md`, 2026-12-05,
  on fonts).
- **A HUD profile**: its bindings are one character's (*Three decisions*).
- **The commands' parameters**: built by the mode from the selection and the point, as today.
- **The badges**: derived from the world and `gm.overview`; the window's, in no hash and no
  journal.

## 9. What the web page shares

The page is the same window compiled to wasm: the strips, the panels, the badges and the lines
are drawn in its canvas by the same code, with the packs' fonts and the language in use, and
`cargo xtask wasm` keeps it so. What differs:

- **The corner.** The page keeps the text of the screen in the corner of the canvas (`gcHud`,
  `apps/gamecraft/index.html:63`; `apps/gamecraft/src/web.rs:145-158`): the top strip and the
  journal line as lines, for a test or a tool that reads the page, and for a page too small to
  read the picture.
- **The pointer.** A native window keeps the cursor inside while the right button looks
  (`confine_cursor`, `apps/gamecraft/src/app.rs:553-558`); the page cannot, and steers the look
  with the cursor's own motion as today (`lib.rs:1355-1365`). The order bar's hold is the same.
- **Keys.** A chip shows a key only where the host has one bound (`input.actions`); on a page
  without a keyboard every chip is a button.
- **Pictures.** The window draws `view.screenshot` offscreen natively only
  (`apps/gamecraft/src/app.rs:1148-1152`), so how the page gets a thumbnail is open: the tile
  shows the glyph of its kind until it does.
- **Small frames.** The shares of the height are raised so that no text is under 9 pixels (§1).

## Open

- Thumbnails on the page (§9).
- The roster (§1): the teams and the groups as a list to select from and travel to.
- The nearest free place for a blocked ghost (§5).
- `facing_deg` and the path style (`nav`, `straight`) in the order bar (§3); a hold for a time.
- Directing in slow motion: the window's pause is all there is; the simulation has no rate.
- The player's view as a small picture in a corner: a second render a frame, to count first.
- A touch screen: the order bar and the chips suit it, the flight does not.
- A game master over the network: the window's mode stays off while it is joined (`gm_joined`,
  `apps/gamecraft/src/game/gm.rs:67-70`); the same screen on a seat with the `game_master`
  role, over the control channel.

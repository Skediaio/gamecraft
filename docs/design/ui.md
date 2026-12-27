# The inventory screen

Slice 5 of the inventories (`design/inventory.md`): a generic two-pane screen over the
containers of `design/inventory.md`, drawn with egui through the layer the HUD uses
(`design/hud.md`), laid out by a pack, and driven only by the inventory commands an agent
sends. Status: built 2026-12-03.

## What it shows

Two panes side by side:

- **Own**: the container tree of the screen's character (`for`): its slots in tree order, a
  worn item's slots under it, each slot with its items. An item that is moving is shown in the
  moves under way, not in its slot.
- **Other**: an opened container (`other`: a down body, a crate, anything with a container the
  character may reach and take from), or, when none is given, the items lying on the ground
  within the character's reach (`inventory.find`).

Under the panes the moves under way of the character, each with a progress bar (from the
moment the screen saw it start to its `done_at_s`), and under those the last refusal.

**A container inside a container is folded** (2026-12-06): an item that holds items and sits in
a slot (a kit, a pouch, a box) is one row: a mark at its left that points right, its icon and
name, and at the right a count of what it holds before its mass (`7 items   1.60 kg`, or
`empty   1.60 kg`), as a magazine's row says its rounds; in a row too narrow for both the count
stays and the mass gives way, as any row keeps its detail. The containers around it and the
ground list stay on screen instead of being pushed behind `+N more`. A press unfolds it
in place, its slots and their items becoming rows under it, and folds it again: the key bound to
`inventory_fold` (a key, a mouse button or a pad button, as the screen's other keys), the right
mouse button on its row, or `ui.act {op: "fold", item}`. Whether a container starts folded is
data: the engine's default is folded, and an item kind may say otherwise with `starts_folded:
false` on its `item` component (`design/inventory.md`), as a vest or a pack with a few pockets
does whose slots are wanted in view. The fold is **the window's state**, per item id, like the
scroll: how a person looks, not what the world is, so it is in neither the document, the state
hash nor the journal, is forgotten when the screen closes, and says itself in `ui.state` (each
item's `folded` and `holds`, and `folded`, the ids shown folded). What is inside a folded
container is not on the screen until it is unfolded: `entity.get` and `inventory.get` say where
it is, and a screen operation on it is refused naming `item`, as for anything not shown.

An item shows its icon (the item's `icon`, a pack image), its name, its count and its mass. A
magazine's rounds are **never** shown unless the HUD profile in use sets `inventory_rounds`;
otherwise the screen shows the words of the profile's magazine bands, by feel (the builtin
profile: "MAGAZINE FULL" of a full magazine only, "MAGAZINE NEARLY FULL", "MAGAZINE LOW",
...). A profile without bands shows nothing.

`ui.state` reports all of this as JSON; the renderer draws exactly that (`view.render` with
`ui: "inventory"`).

**The lists.** A slot's row shows its label at the left and its state at the right, once:
`empty` for a slot without items, else `n/max` where the slot has a `max_count`; the label keeps
clear of the state, and a label too long for its room is cut between glyphs and ends in `...`
(2026-12-04). Every other line that does not fit its room ends the same way; nothing is ever cut
half a glyph. A folded container is one row of the budget: the list counts it as one, so
`+N more` comes only when the screen is really full, and a scroll after an unfold counts the
rows the unfold added.

**A pane's list scrolls** (2026-12-04). Each pane's list has a scroll offset in rows, the
window's like the screen (not in the world, the hash or the journal): row `scroll` is the first
one drawn, and when rows remain below the last one drawn that row says `+N more`. The wheel
over a pane scrolls its list three rows a notch, no further than the row that puts its last row
at the bottom of the pane. `ui.act {op: "scroll", pane, by}` scrolls the same way for a test or
an agent (`by` rows down, negative up) and stops at the same row; it sends nothing to the
world. `ui.state` reports `scroll: {own, other}`, `ui.act` answers it, and a picture of the
open screen (`view.render` with `ui`) draws the scrolled list.

**One rule for the end of the scroll** (2026-12-08; a game's request, 100: `ui.act` answered
45 for a list of 25 rows). A pane's scroll ends where its last row is the last one the pane
shows: the rows of *its own* list, counted as the picture counts them (one per slot in the
list and one per item in it; a slot the layout draws in a box is not in the list), minus the
rows the pane shows at once. How many rows a pane shows follows the layout's text size and the
player's text size, not the picture's size (the pane's room and a row are both shares of the
picture's height), so a window, a headless picture and the engine agree:
`gamecraft_project::inventory_ui::{rows_shown, scroll_max}` is the one place the engine's
`ui.act`, the window's wheel and the renderer's layout read. A list with fewer rows than the
pane shows does not scroll. A list that shrank under its scroll (items moved, a container
folded), or a text that grew, leaves the scroll it had only in memory: what `ui.act` answers,
what `ui.state` reports, the row a picture draws from and where the wheel goes on are the
scroll as kept to the list (`ScreenView::scroll_kept`).

**A slot in a box is a list of its own** (2026-12-08; a rucksack of forty items showed a
handful and nothing else). A slot the layout draws in a box shows as many item rows as its box
is tall, by the same rule as a pane's rows: `gamecraft_project::inventory_ui::box_rows` counts
them from the box's height, the layout's text size and the player's, never from the picture's
size, so the engine, a window and a headless picture agree. When the slot holds more than the
box shows, the box scrolls: the wheel over it moves its list three rows a notch, and
`ui.act {op: "scroll", pane, slot, by}` does the same for a test or an agent (`slot` names a
slot of the pane's top container that the layout draws in a box; anything else is refused
naming `slot`). The scroll is bounded to the box's own list, ending where its last row is its
last item, and a list that shrank under it is answered as it is. `ui.state` says what each box
shows: the slot carries `window: {first, total, fits}` (the first item drawn, counting from 0,
how many the slot holds and how many rows the box has), and nothing for a slot not in a box.
The picture draws a sign at the right of the box's name for what is left out: a small triangle
pointing up with the number of items above the first one drawn, and one pointing down with the
number below the last one. The pane's own list does not move with a box, and a box with the
pane's list.

**A stack splits** (2026-12-08; a stack of sixty rounds could not be halved to give some
away). The command is `inventory.move {item, count}` without `to`: `count` units come off the
stack into a new item beside it, in the stack's own slot (`design/inventory.md`, *Rules*). On
the screen a stack is split through its count entry: the key bound to
`inventory_split` over a stack, or the left button on it with Shift held, opens the entry at
half the stack (`Split 30 of 60: Rounds`, with a minus, a plus and a *Split* button, on the
band under the panes, where the moves under way show one row fewer while it is open); its minus,
plus and the wheel over the line move the count, kept from 1 to one less than the stack's
units; the *Split* button, the key again over the stack, Shift on the stack again or
`ui.act {op: "split", item}` a second time makes the split with the entry's count; `ui.act
{op: "split_count", by}` moves the count; Escape, `ui.act {op: "split_cancel"}` or anything
else that goes through the screen closes the entry. With its count the split is made at once:
`ui.act {op: "split", item, count}`. The entry is **the window's state**: nothing is sent until
the split is made, `ui.state` reports it as `split: {item, count, of}` (absent when none is
open), and a stack that has one unit left or left the screen ends it. The split itself is the
command: it becomes `inventory.move {who, item, count}` with `who` = the screen's character,
journaled as sent, and lands after the slot's access time while the simulation runs. A refusal
of the command is the screen's: `{"count": 30}` on a stack of thirty is refused with
"`count` is 30; item … is a stack of 30: without `to` a split takes 1 to 29 units off it (give
`to` to move the whole stack)", an item on the ground or a single unit naming `item`.

## Commands

| Command | What it does |
|---|---|
| `ui.open {screen: "inventory", for?, other?}` | Opens the screen. Refused, naming `for` or `other`, for a character that is down or has no container, or another it may not reach or take from |
| `ui.close {}` | Closes it |
| `ui.state {}` | What it shows, the oracle; `scroll` says how far each pane's list is scrolled, in rows; a slot in a box says `window` (what its box shows); each item that folds says `folded` and `holds`, and `folded` lists the containers shown folded; `split` is the count entry of a split while one is open |
| `ui.act {op, item?, to?, pane?, slot?, by?, count?}` | What a drag, a double click, a key or the wheel does on it (`scroll`: `pane` and `by`, and `slot` for the box of a slot; `fold`: `item`, which toggles; `split`: `item`, with `count` at once and without it through the count entry; `split_count`: `by`; `split_cancel`) |
| `view.render {ui: "inventory", for?, other?}` | A picture with the screen over it; the answer's `ui` says `{screen, drawn}` |

The screen is **window state**: it is in neither the document, the state hash nor the journal.
A host has one screen; opening another replaces it. It closes by itself after a tick that
leaves its character down or gone, or its other out of reach, gone, or no longer to be taken
from (`ui.state`'s `closed` says why).

## Every operation is a command

The screen has no door of its own into the world. A drag, a double click or a key becomes one
of these, with `who` = the screen's character:

| On the screen | Sent |
|---|---|
| An item dropped on a slot (its name, its box, an item in it) | `inventory.move {who, item, to}`; `inventory.pickup {who, item, to}` for an item on the ground |
| An item dropped on the other pane | the first slot of that pane that takes it (`inventory.move`), or `inventory.drop` for a ground pane |
| An item dropped on the own pane | `inventory.pickup` for a ground item (the character's `pickup_order`), else `inventory.move` to the first own slot that takes it |
| An item dropped outside both panes, or `inventory_drop` | `inventory.drop {who, item}` |
| A double click | the item to the other pane, as above |
| `inventory_take` | the item into the own pane |
| `inventory_take_all` | each item of the other pane into the own pane, one command each (at most 64) |
| An item dropped on the own pane, from a slot | `inventory.move` to the first slot that takes it among those the own container's `pickup_order` names: its own slots first, then those of what it wears (`design/inventory.md`) |
| The wheel over a pane | `ui.act {op: "scroll", pane, by}`: nothing is sent to the world |
| The wheel over the box of a slot | `ui.act {op: "scroll", pane, slot, by}`: nothing is sent to the world |
| `inventory_fold` over a container's row, or the right button on it | `ui.act {op: "fold", item}`: nothing is sent to the world |
| `inventory_split` over a stack, or the left button on it with Shift held | `ui.act {op: "split", item}`: the first opens the count entry (nothing is sent), the second sends `inventory.move {who, item, count}` with the entry's count |
| The minus, the plus or the wheel over the count entry | `ui.act {op: "split_count", by}`: nothing is sent to the world |
| The entry's *Split* button | `ui.act {op: "split", item}` with the entry's stack: `inventory.move {who, item, count}` |
| Escape while the entry is open | `ui.act {op: "split_cancel"}`: the entry closes and the screen stays |

Each command runs as if an agent sent it and is journaled as sent; `ui.act` itself is not
journaled. So a session driven through the screen and one driven by the same commands give the
same journal entries and the same state hash (tested in `gamecraft-engine`'s
`tests/it/ui_screen.rs`). A refused command is kept as the screen's `refusal`: its reason, the
engine's sentence and the pack's words for the reason.

## The pack's layout: `ui/inventory.json`

Optional. Without it the panes are plain lists of slots and items. With it:

```json
{
  "gamecraft_inventory": 1,
  "panes": {
    "own": {
      "background": "ui/inventory/figure.png",
      "slot_boxes": {"armour": [0.15, 0.25, 0.24, 0.22], "primary": [0.41, 0.40, 0.17, 0.10]}
    },
    "other": {"background": "ui/inventory/figure.png", "slot_boxes": {"rig": [0.15, 0.25, 0.24, 0.22]}}
  },
  "text_size": 0.018,
  "colors": {"panel": [0.06, 0.07, 0.07, 0.86], "highlight": [0.95, 0.8, 0.4, 1]},
  "reasons": {"not_accepted": "Does not fit there", "full_count": "No room left in that slot"}
}
```

- `background`: a pack image (under `assets/`) stretched over the pane's content area (at
  1280 x 720 that area is about 590 x 500 pixels: draw the image in that shape).
- `slot_boxes`: a slot's name to a box `[x, y, w, h]` as shares of the pane's content area
  (each inside 0..1, at most 32 per pane). A slot of the character's own container with a box is
  drawn as a frame on the background with its items in it; slots without a box are listed beside
  the boxes. A box shows as many item rows as it is tall (`box_rows`: a fifth of the pane is
  three rows, half of it nine) and is a list of its own when the slot holds more: it scrolls,
  and a sign above and below its name says what is left out (2026-12-08).
- `text_size`: the height of the text as a share of the picture's height (0.008 to 0.06).
- `colors`: `text`, `dim`, `panel`, `slot`, `highlight`, `refusal`, `progress`, each RGBA 0..1.
- `reasons`: the words for a refusal's reason: one for each of the twelve the engine names
  (`not_accepted`, `full_count`, `full_volume`, `full_mass`, `cycle`, `too_deep`, `out_of_reach`,
  `not_lootable`, `down`, `busy`, `moving`, `missing`); a reason without words shows the
  engine's sentence; by key (`{"key": "inventory.busy"}`) the words come from the language in
  use (`design/locale.md`). A test in `gamecraft-automation` keeps this list the parser's
  (`gamecraft_project::inventory_ui::REASONS`).

`gamecraft-project` parses and validates the file when the project loads: unknown keys, bad
boxes, colours out of range and images that do not exist are errors naming the field. The
last pack that has one lays the screen out.

## The window

- `inventory` (no default key) opens the screen of the player with the ground as the other
  pane, and closes it. `interact` on a body or crate with a container opens it on that
  container. Escape closes it, the count entry of a split first when one is open.
  `inventory_fold` (no default key) unfolds the container under the pointer or folds it again;
  the right mouse button does the same on its row (while the map and the game master's camera
  are not up, which have that button of their own). `inventory_split` (no default key) opens
  the count entry of a split on the stack under the pointer, and makes the split when the
  entry is open; the left button with Shift held opens it too. The wheel over a slot's box
  scrolls that box.
- While it is open the pointer is free, the character stands still and does not fire (the
  window sends a still input record), and the simulation runs on. This is window state: it
  changes no hash.
- The window does not use egui-winit: it feeds the screen through its own pointer path, the
  same as the map screen. `gamecraft_render::inventory::place` lays the screen out and
  `Placed::hit` says what is under the pointer, so the window and its tests need no egui
  context. A press on an item and a move of more than 4 pixels is a drag; two clicks within
  0.4 s on one item are a double click.

## Approximations and open points

- The text is the pack's font when its pack names one (*Fonts* below), else egui's default.
- Unfolding a container near the bottom of a full list does not scroll to bring its rows into
  view: the wheel does.
- A container on the ground (a pack lying there) is a plain row: the ground list shows no slots.
- A split goes into the stack's own slot. To put the units elsewhere, move the new stack: text
  input is open, so the count entry starts at half and has a plus and a minus, not a field.
- A slot in a box cannot be folded or unfolded as a row can: a container in a box shows one row.

# Menus

Every menu the window shows is a **file**: `menus/<id>.json` in a pack, or one of the engine's
own. A menu on Escape, the start menu and the settings menu are the engine's files
(`crates/gamecraft-project/src/menus/`); a pack replaces one by giving a menu of the same id,
or adds its own. The window, the CLI and an agent all read the same view of them (`ui.state`),
and one layout draws them all, on the same egui layer as the inventory screen and the HUD.
Status: the pause menu built 2026-12-04; menus as data, with the key bindings in the menu,
built 2026-12-05; a column that does not fit scrolls, a button's label wraps and save and load
are reached from a menu's data, built 2026-12-06; feedback (hover, pressed, selected, busy,
disabled, result lines, confirm dialogs, notices, sound cues, fades) and styles as data, built
2026-12-22.

## Menus as data

A menu is a document like a HUD profile or a language: text, in a stable order, read from a
pack and layered by id. What it says is what is drawn and what `ui.state` answers; nothing of
a menu is derived, so nothing of it is in the world, the state hash or the journal.

**The file**, `menus/<id>.json` (the file's name is the menu's id):

```json
{
  "gamecraft_menu": 1,
  "id": "settings",
  "screens": [
    {
      "id": "settings",
      "title": {"key": "menu.settings"},
      "columns": [
        {
          "width": 0.4,
          "items": [
            {"kind": "choice", "id": "text_size", "setting": "text_size", "heading": {"key": "menu.text_size"}},
            {"kind": "slider", "id": "master", "bus": "master", "heading": {"key": "menu.volume"}},
            {"kind": "button", "id": "back", "text": {"key": "menu.back"}, "act": {"op": "back"}}
          ]
        }
      ],
      "foot": {"refusal": false, "items": []}
    }
  ]
}
```

- A menu has up to 8 screens, each with an `id` (`main` when left out) and a `title` (a key),
  up to 4 columns of up to 96 items together, and a `foot`: whether the last refusal is shown
  over it (`refusal`) and its buttons. A column's `width` is its share of the panel (0.05 to 1;
  equal shares when left out).
- Every word is a **key** (`design/locale.md`), in `{"key": "..."}`; a `text` item's key may
  take `args`, each a plain value or `{"bind": "var.<name>"}` (the world variable's value at
  the time, `null` until it exists: a score on a game-over screen). A file is at most 64 KiB,
  a pack gives at most 16 menus, a list at most 64 rows.
- A menu may say **`pause`** (`true`): while it is open the game waits. The session has no
  pause of its own (a host asked for a tick gets one); the window holds its ticks until the
  menu closes, as for its Escape menu.
- A menu may say **`opens`**, a condition as a trigger's `if` reads it (`{var, op, value}`,
  `{objective, status}`, `{all: [...]}`, `{any: [...]}` or `{expr: "..."}`): the menu shows
  itself while it holds. After every command, and before the window steps or draws, the
  session brings the menus in line with the world: the first menu whose condition holds is
  opened when no menu is open, and the open menu is closed when its condition no longer holds
  (a start screen the game left, a game-over screen played away from). A condition that fails
  to read holds nothing. A pack's script opens its screens with one `var.set`
  (`examples/stackfall`: `phase` 0 is the start screen, 2 the game-over screen, 3 the won
  screen; the pause menu has no condition and is opened by Escape).
- A screen may be a **`card`** (`true`, 2026-12-19): drawn as a panel as tall as what it
  shows, centred on the picture (*A card, a tint and a score*), for a result or a game over.
- A menu may have **`tabs`** and a screen a **`help`** place (*Tabs* and *What a row means*,
  below; 2026-12-23).
- A screen may have a **`tint`**: `{"bind": "var.winner", "colors": {"Liese": [r, g, b],
  "Senne": [r, g, b]}, "else": [r, g, b]}`, the colour of its title band by the value of a
  world variable (the winner's colour; `else` the one of any other value, and without it the
  screen is not tinted then). At most 16 colours, named by values of at most 32 characters.
- An item's `id` is left out when no row need be found by it: it is then its kind and its
  place in the screen (`button2`, `text0`). A `heading` (a key) is a band in small capitals
  over the item; `space` (0 to 8 capitals) is the gap before it instead of the layout's.
- An item may have a **`when`** (2026-12-19), a condition as a menu's `opens` reads one: while
  it does not hold the item is not in the view at all (not drawn, not in `ui.state`, not
  hit). A result screen shows the line of a win or the one of a draw with two `text` items
  whose `when` is `{"var": "winner", "op": "!=", "value": "none"}` and `==`.

| Kind | Fields | What it shows, what a click sends |
|---|---|---|
| `button` | `text`, `act` | One row; a label too long for one line wraps in the column and its row is as tall as its lines (2026-12-06, like a `text` item's); a click sends `act` as `ui.act` |
| `choice` | `setting`: `hud_profile`, `language`, `text_size`, `palette`, `reduce_motion`, or one of *The player's settings in a menu*; `unavailable?`; `heading?`, `max_rows?`, `min_rows?` | One row per choice of the setting, the one in use marked; a click sends the choice's `act` (`{op: "hud", profile}`, `{op: "text_size", ui_scale}`, ...). The profiles and the languages are lists (`hud_profile` at most 5 rows, `language` the system's and 5 others; `max_rows` and `min_rows` cap and keep rows, a list's at least 1) |
| `slider` | `bus` (`master`, `music`, `effects`, `ui`) or `setting` (one that is a number); `unavailable?`, `text?` | The player's own volume of the bus: a press sends `{op: "volume", bus, volume}`; or the setting between its least and its most, by its steps: a press sends `{op: "setting", setting, value}` (2026-12-23) |
| `bindings` | `heading?`, `bound_only?`, `actions?` | Every action of the host's controls (`input.actions`) as a row, its label by key (`action.<id>`, in the pack's own language files for an action of a pack; else the action's own label), what is bound to it at the right; a click sends `{op: "rebind", action}`. With `bound_only: true` (2026-12-05) only the actions that have a binding are rows: a game that binds six of the engine's actions does not show the other ten as "not bound". A game's controls list names what the game uses: its `controls.json` unbinds the engine's actions the game has no use for (`examples/courier`: the weapons, the mouse look of its fixed camera, the map it has no sheet for), and its menus' `bindings` items say `bound_only` (`decisions.md`, 2026-12-05). `actions` (2026-12-23) names the rows and their order, so that a screen has a column for walking and one for the weapon: see *Which controls, and how a key is called* |
| `text` | `text` | Words, wrapped at the column's width (2026-12-05: a line that does not fit is wrapped, never cut; see *One layout*); a click does nothing |
| `field` | `label?`, `value?`, `max_chars?`, `placeholder?` | A text field (2026-12-20): one row, its label at the left and the box of its value from there to the row's end, a click sends `{op: "focus", field}`. `label` and `placeholder` are words by key (a literal is allowed), `value` the default until something is typed (text in one line, at most `max_chars` characters, 1 to 64 of them; 64 when left out), `placeholder` what the box shows, dim, while its value is empty. What is typed is the session's (*A text field*): never the file's, the world's or the journal's |
| `score` | `sides`, `of`, `lit`, `dark`; `heading?` | The score of a game's sides (2026-12-19), a row a side, one row tall: its name (by key) in its `color`, and at the right `of` marks (1 to 12: the points that win), lit one a point of the world variable the side `bind`s (`var.score_w`, rounded and kept to 0..of; a value that is not a number is no point). A lit mark is the pack's image `lit`, the others `dark` (paths inside `assets/`, as a HUD icon's); a picture whose host did not hand them over draws dots and says so in its `problems`. At most 8 sides. A click sends nothing |
| `saves` | `heading?`, `text?`, `max_rows?`, `min_rows?` | The host's saved games by slot (`design/save.md`), newest first (at most 5 rows unless `max_rows`): a row a slot, a click sends `{op: "command", "command": "sim.load", "params": {"slot": ...}}`. The words are the engine's (`menu.save_row`: `1 — 2026-12-06 09:41`, else `menu.save_row_tick`: `1 — tick 120` where the host has no clock), or a pack's own by key with the arguments `slot`, `tick`, `time_s` and `when`. With nothing saved the item is one row, `menu.no_saves` ("No saved games yet"), that sends nothing (2026-12-06) |

**The player's settings in a menu** (2026-12-23). A `choice` or a `slider` names one of the
settings of `ui.setting` (`locale.md`, *The player's settings*):

```json
{"kind": "slider", "id": "fov", "setting": "fov"},
{"kind": "choice", "id": "window", "setting": "window_mode", "unavailable": "disable"}
```

A slider takes the numbers (`fov`, `mouse_sensitivity`, `aim_sensitivity`, `optic_sensitivity`,
`render_scale`, `draw_distance`), a choice any of them; the name, the choices' words, the least,
the most and the step are the engine's, in the player's language. What cannot be changed here
(the browser's own window; a world that decides the view) is left out, or with `"unavailable":
"disable"` drawn dim with the reason under it (`fixed` in `ui.state`); a press on it says the
reason. A slider's element has `range` `{least, most, step, now}` and `shown`, its value in
words (`90°`). An element of a setting has `from`, whose its value is: `player`, `run` (the
command line's), `pack` (the game's own default, `locale.md`, *A game's own defaults*) or
`default`. When the game gives the setting a default, a line under the item (`<id>.from`) says it
in words: "Set by the game", or "Your own; the game's is 25 %" (2026-12-26).

**Which controls, and how a key is called** (2026-12-23):

```json
{"kind": "bindings", "id": "moving", "heading": {"key": "my.moving"}, "actions": [
  {"text": {"key": "my.walk"}, "actions": ["move_forward", "move_right"]}, "jump", "crouch"]}
```

An action by id is a row to bind; `{text, actions}` is one row of words for several, with their
keys together (`W A S D`), and is not bound from there. An id the controls lack is a problem of
`menu.check`. Everywhere in a menu a key has the name a person reads on it, by language
(`key.<input>`: Left Shift, Muis links), the way of a press in words (`tap C`, `hold C`), an
axis its keys and a stick one name. `ui.state`'s `actions` keep the raw names in `keys` and have
these in `names`, and an axis's sides in `axis` `{plus, minus, whole}`.

**The operations.** A row's `act` is the `ui.act` a click sends; the menu has no other door:

| `op` | Fields | What the host does |
|---|---|---|
| `resume` | | Closes the menu (`ui.close`) |
| `open` | `menu`, `screen?` | Opens that menu at that screen; it must be one the project has |
| `back` | | Returns to the menu this one replaced, at its screen; closes it when there was none |
| `command` | `command`, `params?`, `move?` | Sends it as an agent would; a refusal is the menu's. With `move: true` the host sends `sim.step {ticks: 1, move: true}` once the command went through (2026-12-07): the button's command is a move of a world played in turns (`turns.md`, *A move that is no player's control*), so the rules of the command run on that step (one may end the screen the button is on) and the tick comes with the click, under a menu that makes the game wait too |
| `setting` | `setting`, `value` | Changes one of the player's settings (`ui.setting`); null is the default, a number is put on its slider's steps |
| `hud`, `language`, `text_size`, `palette`, `reduce_motion` | `profile`, `lang`, `ui_scale`, `palette`, `on` | Chooses it (`hud.set`, `ui.setting`) |
| `rebind`, `cancel_rebind` | `action`, `key?`, `take?` | Makes the menu wait for the key of `action`, or calls it off; with a `key` another action has too, `take` says whether it goes off the other |
| `volume` | `bus`, `volume` | `audio.player.set` |
| `scroll` | `by` | Moves the bindings list by so many rows, and with the same counter the blocks of a column that does not fit (since 2026-12-06; see *One layout*) |
| `quit` | | Asks the window to close |
| `restart` | `then?` | Asks the game to play again from the document (a start menu whose condition holds there opens again: a "Main menu"). With `then`, a list of at most 8 `{command, params}`, those commands run on the new world before anything of it is shown, so a "Play again" that sets the variable the start menu opens on goes straight into play (`docs/menus.md`, *A start menu, and Play again*); each must change the world (`menu.check` and the op refuse another), and the first one refused ends it, said by the menu that is open then: the window restarts the simulation at its next frame, as its own restart does; a host that no window draws (the CLI, the MCP server) stops and starts it at once, and `ui.state` reads the menu as gone when a condition brought it up (`{sent: [{command: "sim.stop", ...}, {command: "sim.start", ...}]}`) |
| `type`, `focus` | `field`, `value` | A text field (*A text field*, 2026-12-20): `type` sets the whole text of the field `field` (a plain id, as `ui.state` lists it) and `focus` makes the window's keys go to it; `focus` without `field` leaves it. Nothing is sent: the value is the session's, and `ui.state` shows it (the field's row) and the focus (`focus`) |
| `press` | `action`, `for?` | Presses a declared action (`design/controls.md`, *A pack's own actions*) for the character the window plays (2026-12-19): in its input record, `actions` on (`sim.input`), as a tap of the action's key is, which a session of peers carries as every record does; the window's next record turns it off, so a press is a tick. `for` names the character (its id or name); left out, the window names its player (in a session of peers its seat's own), and a host no window draws takes the first character of the world. A result's *Rematch* is a script that reads the action inside a tick, so every peer makes the next round alike: `var.set` from a button would run on one peer only, and the engine refuses it in a session (`design/rollback.md`, *Limits and open*). An action nobody declared is the menu's refusal |

**Save and load are data** (2026-12-06, `design/save.md`, *Slots*): a button's `act` is
`{"op": "command", "command": "sim.save", "params": {"slot": "1"}}` or `"sim.load"` with the
slot, and a `saves` item lists the host's saved games to pick from. Nothing of it is code of
the menu: the host keeps the saves where the window or the embedder keeps them, hands the list
to the session whenever a save or a load may have changed it (`Host::sync_menu_saves`), and a
refusal (an empty slot, a broken save) is the menu's, as any `command` button's. The window's
quick save is the slot `quick` of the same list.

**A text field** (2026-12-20). A `field` item is a line a person types into and an agent sets,
and its value is the input of a button's command. The value is **the session's**: it is in
neither the world, the state hash nor the journal, and `ui.act` with `type` is not journaled
either. The window sends `type` with the whole value for each character typed (so a host has
no key state of its own), within the field's `max_chars`; a control character is refused, and
so is a value past the cap (the error names the parameter, the field and the cap). A click on
the row is `focus`; while a field is focused the keys are the field's (what they type goes
in, Backspace erases the last character, Enter and Escape leave the field and keep the menu
open) and the window's own actions wait, as they do for the game master's search; the mouse
stays the menu's. Any other operation on the menu leaves the field. `ui.state` shows each
field's value in its row (`columns[..][..].rows[0].text`) and the focused one in `focus`. A
`command` button reads a field with a parameter that is a bind and nothing else:
`{"bind": "field.<id>"}`; the menu is refused when it is read unless `id` is a `field` of the
same screen (a column's or the foot's), so a file never names one that is not there. At the
click the host replaces the bind by the field's value: the text, or the number the command's
parameter takes when it takes one (a whole number for an integer), and a text that is not
that number is an error naming the parameter. A bind of another store (`var.score`,
`record.best`) is the command's to read, as any menu's words are. What was typed is remembered
for the menu, its screen and the item until the menu closes, another screen or menu opens, or
the project's menus are handed over again (`set_menus`): a default is never written back to
the file. `examples/hud-demo` has a score card with two fields and the buttons that read them
(`menus/scorecard.json`); `examples/kindle-isle`'s start menu asks each player's name on a
**Host** screen and a **Join** screen (the joiner types the relay's address too), whose
buttons pass them to `net.open` and `net.join` (2026-12-20): a screen of the start menu, not a
menu of its own, because the window starts the world at a button of the start menu that opens
a session (`at_start_menu`).

**Layering** is the HUD profiles': the engine's menus are under the packs'; a later pack's menu
of the same id replaces one in its place, and a pack's own ids come after them. Every `open`
names a menu and a screen the project has: it is checked when the project is opened (and by
`menu.check`), and a `command` button too, against the host's commands.

**A broken menu file** never refuses the project (2026-12-22). A file that is no JSON, has a
wrong field or a missing word, is too long or is not named after its menu takes no menu's
place: the menu before it stays (an earlier pack's, else the engine's of that id), and with none
before it the menu is not there. One sentence says so, with the file, the field and the nearest
valid value: `mygame/menus/pause.json: screens[0].columns[0].items[0].confrim: is not a field of a
button; the fields are id, kind, ...; the closest is "confirm"; the engine's pause menu is shown
instead`. A button that opens a menu there is not, or sends a command nobody has, is a problem of
its own: the menu stays with its other rows, and the button says what is wrong under it when it is
pressed. The sentences are in `project.open`'s `warnings`, `file.open`'s `pack.menu_problems`,
`menu.list`'s `problems` and `menu.check`; the window prints them.

**One layout** for every menu (`gamecraft_render::menu::place`): the panel, the title, the
columns with their widths, the foot. Down a column, each item takes its gap, its heading band
and its rows; a slider is a short row (two lines where the column is narrower than 13
capitals). A column's **lists share the rows its other items leave** above the foot, in order:
a list that would get fewer rows than its `min_rows` gives way with its heading (the profiles
do, under three rows), and since 2026-12-23 `menu.check` and a picture's `problems` say which list
and what it needed; else it takes the least of its rows, its `max_rows`, and what is left
less the minimums of the lists after it. The `bindings` list is the one that fills the column:
it takes the height that is left to the pixel (its rows are of any height),
it is never dropped while it has a row, and it scrolls with the menu's `scroll` (its heading
says `3-14 of 66`). A **bindings row is measured**, not guessed (2026-12-05): the layout asks
the renderer's fonts (`gamecraft_render::menu::Measure`; a window measures with the renderer's
own context, the pack's fonts included, so its hit test is the picture's) how wide its label
and its keys are,
and the list takes the rows that fit by their height. A row whose label and keys fit side by
side is one row; one whose label does not (the engine's longest in Dutch at 150 %) takes the
label over more lines, wrapped at a word, and one whose keys do not (three keys at 150 %)
takes them over lines of their own below the label, wrapped at a key (`W / S /` over
`PadLeftStickY`, each line ending at the right edge of the row): a key's name is never split,
and a line but the last ends with ` /`, as the list goes on. Up to 150 % nothing of the
engine's own controls is cut, in English or in Dutch, in a window of 16:9 or 16:10; a 4:3 one
has no room at 150 % for its two widest keys (`PadRightTrigger2`, `PadLeftTrigger2`). The
label and the keys together take at
most the lines that fit the room of its list (`Placed::row_lines`, derived, not chosen): the
label the lines it needs first, the keys those that remain, so one row never fills the column
nor crosses into the foot. Beyond them (a sentence, or a long list of keys, at 200 %) the label
is cut on its last line with `...` and the keys on theirs, after a ` /`. A key wider than its
line, which cannot wrap (`PadRightTrigger2`, 284 px at 150 % in a row 271 px wide), is drawn
smaller to stay whole, down to three quarters of the capitals (`KEYS_SHRINK_MIN`), and one
still wider (most keys at 200 %) is cut between characters. The words of
each row are the placed ones (`gamecraft_render::menu::PlacedRow::text`, a `RowText` with its
label, its lines and its keys' lines): the picture draws them, and a window hit-tests the rows
they make.

**A text item wraps** (2026-12-05): its line is laid out by the same fonts at its column's
width, at a word, and takes as many lines as it needs (a row is as tall as its lines); it is
never cut. **A button's label wraps the same way** (2026-12-06), from where its words start
(a padding of 0.6 capitals at each side): one row when it fits a line, as tall as its lines
when it does not. The layout lays out the whole line, whatever its length (a file's literal is
at most 128 characters; a language file's message, 2000; a bound value's is not bounded), and
the rows under a wrapped one start below it. When the wrapped lines of a text item do not fit
above the foot the row ends at the foot and **its last line says how many more there are**
(`menu.more_lines`: `+6 more lines`, 2026-12-06; never a silent cut), and the picture's
`problems` name the menu, the screen, the item, how many lines it takes and how many pixels
were left at which text size, and what to do: scroll when the scroll reaches what is below,
else "shorten the line, or widen the column". A text item the scroll reaches but does not
draw (nothing was left above the foot) is said to be not drawn, the same way. Every sentence
of a picture is reported (before 2026-12-06 the renderer kept the first). A word wider than
its column (which cannot wrap) is a problem of the picture too, by name. Up to 150 %, in a window
of 16:9 or 16:10, every menu of the three example games draws every item with no problem, in
English and in Flemish Dutch; a line of 200 characters and a button's long label in a column
keep every glyph inside it at 1280 x 720, at 100 % and at 150 % (a test counts the glyphs).
**A column that does not fit scrolls** (2026-12-06; before, only a column without a list did,
and its lists gave way never to come back). The column shows everything from the top when it
fits, its lists giving way first as always. When even that does not fit, its items are
**blocks**: a block starts at the first item and at each item with a heading (a heading stays
over what it names, up to the next heading). From the top while the scroll is 0; else the
scroll moves them up to the first block from which all the rest fit, so the last block is
reached at every text size. A column of more than two pages moves by one block for each step of
the scroll and each notch of the wheel (2026-12-24; before, the first notch went to its end and
the blocks between were on no scroll); the bindings list and the columns share the one counter, and
`Placed::scroll_max` says how far it goes (the window's wheel stops there). **The row the keys or
the pad select is always drawn** (2026-12-25; before, `nav` could select a button below the foot):
the layout scrolls from the menu's scroll to the nearest one that shows it, in the window and in
`view.render`, and leaves a column that is drawn whole alone. On the first row of a column its top
is shown and on the last its end, as far as the row stays drawn, for the texts there hold nothing
to go to. The window keeps that scroll, so the next key and the wheel go on from what is seen. A
scroll by hand (the wheel, `scroll`) lets go of the selection until the keys move it again; without
a window the `scroll` of `ui.state` is the one last asked for. The first block
that does not fit has its items drawn one by one as far as the foot (a text item cut there as
above), so a column is never left empty and what is below is seen. What a block too tall for
the column even alone leaves below the foot, no scroll reaches: the picture's `problems` say
so, naming the items ("give the items below a heading each, or shorten what is above"). The foot's buttons
are stacked at the bottom of the last column, the last at the bottom; the refusal is one line
across the panel over them; nothing crosses into the foot.

**A card, a tint and a score** (2026-12-19, Kindle Isle's result screen,
`examples/kindle-isle/menus/result.json`). **A card** is laid out twice
(`gamecraft_render::menu::place`): once in a panel as tall as the standard one's, to measure
what its columns show whole (from under the title band to the lowest row of each), then in one
as tall as that, a foot's gap over the foot, centred on the picture both ways; its width is
`CARD_WIDTH` (0.8) times the picture's height, never wider than the standard panel
(`PANEL[2]` of its width). What did not fit even the tall panel keeps the tall panel: a card
is never cut to be short. At 1280 x 720 and 100 % the card of Kindle Isle (a line, two sides,
two buttons) is 238 px tall where the standard panel is 634. **A tint** colours the band of
the title, as tall as it (`TITLE_BAND` capitals), and the title takes a dark ink over a
colour whose luminance is over `TINT_LIGHT` (0.3) and the text's ink under it: Liese's blue
and Senne's red both take the dark ink, the grey of a draw the light one. **A score** is a
list of rows that is not a list: every side's row is drawn (up to 8), a row tall
(`ROW_OVER_CAPS`), the side's name at the left in its colour and its marks at the right,
squares of `SCORE_MARK` (0.82) of a row with `SCORE_MARK_GAP` (0.45) capitals between them,
each the pack's image fitted in its square (`gamecraft_render::menu::images` lists the images
a screen draws, for the host to hand over as a HUD icon's). The engine's own menus are no
cards, have no tint and no score.

**Commands** (`docs/control-protocol.md`): `menu.list` gives the menus of the project with
their screens and the pack each came from; `menu.get {id}` a menu as its file writes it;
`menu.check {id}` or `{menu}` (a menu as JSON) says what is wrong with one, as sentences
naming the field; `ui.open {menu, screen?}` opens one (`ui.open {screen: "pause"}` still opens
the pause menu, `{screen: "inventory"}` the inventory screen); `ui.state` answers `menu` with
the screen; `ui.act` takes the operations above; `view.render {ui: "<id>"}` draws a picture
with that menu over it, open or not, and `{ui, screen}` one screen of it by its id (the one a
person opened, of a menu of several: a game's Host and Join screens; with what the open menu
remembers when it is that menu on that screen); `menu.list` says of each menu whether it pauses
(`pause`) and what opens it (`opens`).

**The engine's menus.** `start`: Play (`resume`), Settings (`open settings`) and Quit. `pause`:
the pause menu below, at its screen `pause`. `settings`: the pause menu's settings column and
Back.

## The start menu

Built 2026-12-05: a window opens a game **on the start menu**, over the world shown from its
starting view, and the simulation waits for **Play** (`resume`: the menu closes and the
simulation starts). A pack's own start menu (2026-12-07) closes by the condition it opens on
once its Play's command changed the world (`var.set` for the phase).

**When a row's command runs** (2026-12-24): a command of the start menu, or of a menu opened from
it, that changes the world runs right after the simulation started, so triggers on `start` and
the first state see the world without the choice, and rules that wait for the change
(`{"event": "var", "name": "phase"}`) run on it. It is the same on a host without a window, and for
`ui.act` over a window's control channel (there the answer has the `sim.start` under `sent`). The
document stays as it was read, there is nothing to undo, and a plain `restart` asks again (one
with `then` can answer for the player). The game waits while the menu is open, so a row whose
command only a rule turns into the menu's end says `move: true`. When the
command is refused, or the simulation cannot start, nothing plays and the menu says why. A row
that loads a save or a world, or hosts or joins a session, keeps its own order. Before
2026-12-24 a window ran the command on the document and then started: no rule heard it, and
`restart` went straight into play.

The start menu makes the game wait whatever its `pause` says, and so does a menu opened from it.
While nothing plays, Escape and the keys of the inventory screen and the
map leave the start menu where it is (a game that does not play has no other screen), the
title does not say the game stopped, and **F5 plays** too. A start menu that its condition
opened stays for these keys over a running world as well (after a `restart`). Settings opens from it and comes
back to it; Quit closes the window. `gamecraft --play` (and the page's `?play=`) starts at
once, over the menu: what tests and automation ask for. A pack replaces the menu with its own
`menus/start.json` (the title, the rows and their words), as any menu.

## The pause menu

The engine's `pause` menu: a panel in the middle of the picture (8 % in from each side, 6 %
from the top and the bottom), the rest dimmed, with three columns under the title over a foot:
the left and the right 30 % of the panel, the settings in the middle 40 %.

- The left column: **Resume**, which closes the menu; **HUD profile**, one row per profile the
  world allows (`hud.list`'s `profiles`), the one in use marked, a row's name the profile's;
  and **Language** (`design/locale.md`), the system's language, then the ones the packs and
  the engine give (the chosen one first when it would fall off), the one in use marked. As
  many rows of profiles and languages as the text size leaves room for, the profiles at most
  five and the languages at most the system's and five others; with fewer than three rows
  left the profiles give way entirely.
- The middle column, the settings, a block with a heading each: **Text size**, **Colours**
  and **Reduce motion**, one row each, a click steps to the next choice (`ui.setting`); the
  colours row shows a swatch of what the palette makes of friend and foe. Then **Volume**: a
  slider per bus of the player's own volumes (`Master`, `Music`, `Effects`, `Interface`), one
  a short row each, its label by key in the language in use at the left, the percentage at
  the right and the knob where the volume is. A press on a slider sets its volume where the
  pointer is and, held, the slider follows the pointer (a change of a hundredth at least);
  let go, it stays. Each change is `audio.player.set` (`design/sound.md`, *The player's
  volumes*), and the window keeps the volumes with the player's own settings. The column fits
  at every text size of the menu but 200 %; there each slider takes two lines (the words
  above, the track across below) and the menu's `scroll` moves the column: from the top while
  the scroll is 0, else the first block from which all the rest fit, so the volumes are
  reached with one notch of the wheel whatever the controls list does.
- The right column: **Controls**, every action of the host's controls (`input.actions`) as a
  row, its label at the left and what is bound to it at the right as a person reads it (`W /
  S / PadLeftStickY`, `Ctrl+WheelUp`, `not bound`), the rows the list holds as far as it is
  scrolled (the heading says `3-14 of 66`). The action whose key is being pressed waits in a
  lit row that says `press a key`. The wheel scrolls it three rows a notch, no further than
  its last row.
- The foot: the last refusal, in red, in its own words across the panel (`hud.set: ...`,
  `input.bind: ...`, `ui.setting: ...`; nothing when there is none), and **Quit**, which asks
  the window to close, at the bottom of the right column.

The menu's own words are the engine's keys (`menu.*`, `palette.*`) in the language in use,
and its rows grow with the text size. `ui.state` reports all of this as JSON, `drawn` of a
picture is its count of rows ([`gamecraft_project::menu::MenuView::rows`]); the renderer
draws exactly that (`view.render` with `ui: "pause"`). The menu is **window state**: in
neither the document, the state hash nor the journal. A host has one screen: the menu and the
inventory screen replace each other.

## Commands

| Command | What it does |
|---|---|
| `ui.open {menu: "pause", screen?}`, or `{screen: "pause"}` | Opens the menu (`for` and `other` are refused there) |
| `ui.close {}` | Closes it |
| `ui.state {}` | What it shows, the oracle: `{open, menu: "pause", screen: "pause", screens, title, columns, foot, foot_refusal, profiles, current, default, mixer, actions, rebinding, refusal, scroll, quit, settings, texts, lang, source}`; `mixer` is `[{bus, label, volume}]` with the label in the language in use, `actions` the rows of the bindings list with their `label_key` |
| `ui.act {op, profile?, lang?, ui_scale?, palette?, on?, action?, key?, by?, bus?, volume?, menu?, screen?, command?, params?, move?, element?, row?, defer?, dir?, yes?, take?}` | `activate` (`element?`, `row?`, `defer?`), `nav` (`dir`), `hover` (`element?`, `row?`), `confirm` (`yes`, `defer?`, `take?`), `settle` (*Feedback*), `resume`, `open` (`menu`, `screen?`), `back`, `command` (`command`, `params?`, `move?`), `hud` (`profile`), `language` (`lang`), `text_size` (`ui_scale`), `palette` (`palette`), `reduce_motion` (`on`), `rebind` (`action`, `key?`, `take?`), `cancel_rebind`, `scroll` (`by`), `volume` (`bus`, `volume` 0 to 1), `quit` |
| `view.render {ui: "pause", screen?, menu_state?}` | A picture with that menu over it, open or not (`menu_state`: *A menu's style*, Previews) (`ui` is any menu's id; `screen` one of its screens by id, else its first: since 2026-12-20, for a menu of several screens); the answer's `ui` says `{screen, drawn}` |

## Every operation is a command

The menu has no door of its own into the world. Its operations are the host's, because the
controls are the host's (`gamecraft-automation/src/menu.rs`):

| On the menu | Sent |
|---|---|
| A profile's row | `hud.set {profile}` |
| A language's row, the text size, the colours, reduced motion | `ui.setting {lang \| ui_scale \| palette \| reduce_motion}` |
| A control's row, then a key or button pressed; or `key` given | `input.bind {action, binding: key, replace: "device"}` |
| A slider of the volumes | `audio.player.set {bus, volume}` |
| A `command` button | `command` with `params` |

Each is run through the host's own `execute`, as an agent would send it, and answered under
`sent` with its result or error; a refused one is the menu's `refusal`. `resume` is `ui.close`,
`back` the menu it came from; `open` and `scroll` send nothing; `quit` sets `ui.state`'s
`quit`, which the window takes once and closes.

**A picked key keeps the way the action had** (2026-12-27). The row says `Crouch` and `C`, and
in a pack that binds it so (Courier) C toggles the crouch; V picked for it toggles too, on the
keyboard and on the pad alike, and the row shows `V` just as bare. Before, the pick made the
action a plain press, a hold, where it was a toggle (`design/controls.md`, *A pick keeps the
way*). **A key picked for one device leaves the other alone** (2026-12-27): the list sends
`replace: "device"`, so the other device's key stands where it was on the row, and on a walking
axis the other side keeps its key (W picked away leaves S), the stick stands beside a picked
button, and S picked for forward swaps with W (`design/controls.md`, *A pick keeps the other
device's keys*). Before, each pick threw them away.

**A key another action has is asked about** (2026-12-24; before, it was refused). A pair can be
meant, so it is not forbidden, and it is never made unseen. When a press of the chosen key would
act on another action too (`design/controls.md`: a tap beside a hold is no such pair), nothing is
bound yet: the confirm dialog names the key and the other actions, "C is also the key of:
Crouch. One press then does both.", under the name of the action the key was chosen for, with
three answers. **Keep both** binds it as `shared`: without that a pack's or the engine's binding of
the key gives way to the player's (2026-12-25, `design/controls.md`).
**Only** with the action's name binds it and takes the key off the others (`input.unbind` after the
`input.bind`; their other keys stay). **Another key**, and Escape, binds nothing and waits again.
`ui.state` has the question as `confirm`, with `only`, the words of the second answer, and `clash:
{action, key, name, with: [id]}`. An agent answers with `ui.act {op: "confirm", yes, take?}`, or says
it at once: `{op: "rebind", action, key, take}`, `take` true for only, false for both.

**The list names every clash there is**, whoever made it: a pack's file, the player's own, or
`input.bind`. The key's text says so on both rows, `C (also: Crouch)`, in the colour of an error
(a name over 44 characters is cut at a word there, the question gives it whole), and the row has `clash: true` in `ui.state`; a row of `actions` there has `clashes: [{key, with}]`.
A key that gave way to the player's choice is named on the row that lost it, `C went to: Crouch`,
and in `gave_way: [{key, with}]` of its row of `actions`; it is no clash.
These are the pairs `input.conflicts` lists, without those a mode of the engine makes on purpose
(in a driver's seat W is the engine and walks nowhere): only a pack's or the player's own key on
one of a mode's is marked.

From the engine alone (`gamecraft_engine`) the menu's `ui.act` is an error that says the
operations are a host's, and `ui.state` lists no controls.

## Tabs

Since 2026-12-23. `"tabs": ["picture", "sound", "keys"]` on a menu makes those screens its tabs,
in that order (`true`: every screen). A screen that is one is drawn with a row of them under the
title, the open one marked; a tab's words are the screen's `tab`, else its `title`. A menu
without `tabs` is drawn as it always was.

- **Going from one to the next**: a click; `menu_tab_prev` and `menu_tab_next`, two bindable
  actions (Q and Page Up, E and Page Down, the pad's shoulders by default; round at the ends);
  or `ui.act {op: "tab", screen}` and `{op: "tab", dir: "next" | "prev"}`. The two actions act
  while such a menu is open and never together with the game's, so they are in no conflict with
  what the game does with the same keys, and the controls list shows them in a game that has a
  menu with tabs. Who moves by the keys stands on the first row of the tab that opens.
- **A change of tab is no step of `back`**, whether by a tab or by a button whose `open` names
  another tab. Escape and `back` leave the menu from any tab to where it was opened from. A
  screen that is no tab is a step as before: back from it goes to the tab it was opened from.
- **More tabs than fit**: the row shows the open one with as many beside it as there is room
  for, and an arrow at each end that has more; a click on it goes to the tab beside the open one.
  A tab whose words are wider than the whole row is a problem of the picture.
- `ui.state` has `tabs: [{screen, text, open}]`, only on a screen that is one. `menu.check` names
  a tab that is no screen of the menu, one named twice, and a `tab` on a screen that is none.
- A style's looks **`tab`** and **`tab_open`** give the tabs their colours (`fill`, `hover`,
  `text`, `text_hover`, `radius`); the mark under the open one is the `accent`.

## What a row means

Since 2026-12-23. Any item may have a **`help`** (words): what the row does or changes. A
screen says where it is shown, `"help": "foot"` (a band over the foot) or `"help": {"column": 1}`
(the end of a column, from 0, under the row's name). It is the help of the row a person is on:
the last one selected by the keys or the pad or under the pointer, whichever came last.

The band over the foot is as tall as the longest help of the screen (four lines at most), so no
row moves from one to the next; a longer one is cut with a line that says so and is a problem of
the picture. In a column it wraps and scrolls as a `text` item does.

`ui.state` has `help: {place, element, title, text}` on a screen with a place (`text` is empty on
a row without help), and each element its own `help`. `menu.check` names an item's help on a
screen that shows none, and a column the screen has not.

## A row with its value

Since 2026-12-23. A style with **`value_rows`** (`true`) draws a slider and a `choice` of one row
as **one row**: the name at the left, the value at the right (a slider's track before it). The menu
file need not change: a slider's name is its `text` (else the bus's), a choice's its `text`, else
its `heading` (which is then no band over it), else the engine's word for the setting. A name too
long for its half wraps, or has the value under it; nothing of it is cut. Without `value_rows` a
choice's `text` is the band over it, as its `heading` is.

## Pictures in a menu

Since 2026-12-23. An item of the kind **`image`** is a picture of the pack in its column: `{"kind":
"image", "id": "map", "image": "ui/map.png", "height": 12}`, a PNG or JPEG inside `assets/`,
whole at its own proportions and centred in a place `height` capitals tall (12 when left out, 1 to
60, and never taller than its column). There is nothing to press. An image no open pack has is a
problem of `menu.check` and of the picture, and its place is drawn empty.

A **backdrop per screen** is the screen's own style: `"style": {"backdrop_image": "ui/night.png"}`
on a screen lies over the menu's and the `default`'s. A `backdrop_image` **covers** the picture
whatever its shape: at its own proportions, cropped about its middle, never stretched (before
2026-12-23 it was stretched). Keep what matters in the middle of it. A `panel_image` is stretched
over the panel, as before.

## See what you write

Since 2026-12-23. While a window runs, the files of the open packs' `menus/` (menus and styles)
and `lang/` folders are read again within half a second of being written, and the open menu is
drawn from them on the screen it shows. A file that cannot be read leaves the last one that
could be, and the window says over the picture which file and what is wrong (`ui.state`'s
`file_problem`) until it can be read. `menu.reload` reads them at once, for an agent and for a
host without a window. The world is not touched. An image of the open packs is drawn as soon as a
menu names it; an image file that is new on the disk is known after `project.open`. A page of the
browser has no files to read again.

## The window

- Escape opens the pause menu and closes whatever menu is open. Escape closes one thing at a
  time: the game master's
  camera or placing, the map, the inventory screen, then the menu; with none open it opens the
  menu. The inventory key closes the menu (the screen replaces it) and vice versa.
- While a rebind waits, the next key or button pressed is bound to its action (`MouseRight` is
  a key too); when another action has it the menu asks first (*A key another action has is asked
  about*). Escape calls the rebind off and keeps the menu open; the same row again too.
- While a text field is focused (a click on its row) the keys are the field's (*A text field*,
  2026-12-20): what they type goes into it, Backspace erases, Enter and Escape leave it and
  keep the menu open, the window's own keys wait, and the mouse stays the menu's.
- While the menu is open the pointer is free, the character stands still and does not fire
  (the window sends a still input record), and the simulation runs on: **the session has no
  pause**, so the menu lies over a running world. The window's own pause (`P`,
  `Game::is_paused`) is separate and is not used by the menu.
- A click on a row sends the row's `act` as `ui.state` gives it; the wheel scrolls the
  bindings list three rows a notch, no further than its end (and a column that moves by
  blocks). `gamecraft_render::menu::place` lays the menu out and `Placed::hit` says which
  element and row is under the pointer, as the inventory screen does; the window and its tests
  need no egui context.

## Feedback

Since 2026-12-22 a menu answers every press, as a well-made game's does: the player sees which
row the pointer or the keys are on, that a press was taken, that it is still running, what went
wrong and what went well. Every state is in `ui.state` and is driven through `ui.act`, so an
agent sees and does what a player does; the window draws the same view.

| State | What the player sees | In `ui.state` | Through `ui.act` |
|---|---|---|---|
| Hover | the row under the pointer lit in the style's `hover` fill | `hover: {element, row}` | `hover {element, row}` |
| Pressed | the row held down in the `pressed` fill while the button is held | (the window's; `view.render`'s `menu_state.pressed`) | |
| Selected | a ring in the `accent` round the row the keys or the pad are on | `selected: {element, row}` | `nav {dir}` |
| Busy | the row's label followed by dots, drawn for a frame before its operation runs | `busy: {element, row}` | `activate {defer: true}`, then `settle` |
| Disabled | the row's words dim; a press says why under it | `columns[..][..].disabled` | |
| Result | a line under the row that failed, in the style's `error` colour | `result: {element, ok, text}` | |
| Confirm | a card over the menu with the question and two buttons, the safe one selected | `confirm: {element, row, title?, text, yes, no}` | `confirm {yes}` |
| Notice | a toast at the top of the picture, over no button, ("Saved in slot 2") for the style's `notice_s` | `notice: {text, ok, seq}` | |
| Cues | the sounds the window plays | `cues: [cue]`, taken once by the window | |

**Items.** Four optional fields of a `button` (and of a `saves` list, the last two):

- `enabled`: a condition as `opens` reads it; while it does not hold, the row is drawn dim and
  a press is refused with `menu.disabled` ("{label} cannot be used now") under it.
- `confirm`: `{"text": words, "yes": words, "no": words}`; a press opens the dialog and only
  its yes runs the row; that yes takes the row's `look` (`primary` without one). `yes` and `no` default to the engine's `menu.confirm_yes` and
  `menu.confirm_no`. The engine's pause menu asks before Quit.
- `done`: words shown as a notice when the row went through.
- `look`: a named look of the style (`primary`, `danger`, any name the style gives).

**The keys and the pad.** Up and Down (or the pad's cross) move the ring over a column, round
at its ends; Left and Right move to the next column, to the row nearest in height (on a
selected slider they move its volume by a tenth); Tab and Shift+Tab go in reading order over
the columns and the foot. Enter, Space or the pad's south button press the selected row; the
east button and Escape go back to the menu this one was opened from, or call an open confirm
dialog off. Nothing is selected until a key is used, so the pointer alone sees no ring.

**A press waits a frame.** The window turns a click or Enter into `activate` with `defer`:
the host marks the row busy, the frame draws it so, and the next frame settles it: it runs the
row's operation by the same path an agent's `activate` takes. A slow command (a save, a load,
joining a session) is therefore never a frozen button. Before a deferred row that loads a world
(`sim.load`, `file.open`, `net.join`, `net.open`, `project.open`) runs, the window calls
`Game::loading_begins` with what loads: the one entry point of the loading screen
(`design/hud.md`, *Loading screens*), which the next frame shows at once, also over a world that
is shown already. A load that is refused shows none: the menu stays, with the reason under the
row.

**Sound cues.** The session queues `click`, `hover`, `back`, `confirm`, `error`, `open` and
`notice`; the window plays each as the pack's sound event `ui.<cue>` (or the name the style's
`sounds` gives it), and nothing when the pack has no such event: the engine ships no sound.

**Fades.** A screen fades in over the style's `fade_s` (0.12 s by default, 0 for none), and
not at all with reduced motion (`ui.setting {reduce_motion}`).

## A menu's style

A menu's look is data too. A **style file** lies in the menus folder beside the menus:
`menus/<id>.json` with `"gamecraft_menu_style": 1`. It is layered by id like a menu (a mod's
style replaces the game's of its id), and it is carried by everything that carries menus:
packs, exports, bundles and the browser. A menu names one by `"style": "<id>"`, or gives its
own fields in place (`"style": {...}`); a screen may too. The fields are resolved in this order,
the first that has a field wins:

1. the screen's `style`;
2. the menu's `style`, then each style it `extends` (8 at most; a ring stops);
3. the style file `default`, which styles every menu without one of its own, the engine's
   included;
4. the engine's theme and palette.

Every field is optional:

| Field | What |
|---|---|
| `extends` | a style this one lies over |
| `text`, `dim`, `title`, `accent`, `error`, `success` | colours of the words, the dim words, the title, the ring and the slider, the error line, a notice that went well |
| `panel`, `panel_edge`, `backdrop` | colours of the panel, its edge and what lies over the world behind it |
| `panel_rect` | `[x, y, w, h]` of the panel, shares of the picture (0 to 1) |
| `panel_radius` | the panel's corner, a share of a line's height |
| `confirm_panel`, `notice_panel` | the fill of the confirm dialog's card (always opaque) and of a notice; left out, the panel's colour made opaque |
| `value_rows` | `true`: a slider and a one-row choice are one row, name left, value right (*A row with its value*) |
| `panel_image`, `backdrop_image` | a pack's PNG drawn over the panel, and over the whole picture (a path inside `assets/`, handed to the renderer when the project opens; one no pack has is a problem of `project.open` and `menu.check`) |
| `title_align` | `left` or `center` |
| `title_size`, `text_size` | the title's size in lines, and a factor of every word (0.5 to 2) |
| `focus_width` | the ring's width in pixels of a 720-pixel picture |
| `button` | the look of every button: `fill`, `hover`, `pressed`, `selected`, `disabled`, `edge`, `text`, `text_disabled`, `text_hover`, `text_selected`, `selected_fill` (colours), `radius`, `edge_width` |
| `looks` | named looks, each with the fields of `button`, over it: what an item's `look` names (16 at most) |
| `sounds` | a cue's sound event, `{"click": "pack.ui.click"}` |
| `fade_s`, `notice_s` | how long a screen fades in (0 to 2 s), and how long a notice stays (0 to 30 s) |

`text_hover` is the colour of the words under the pointer and `text_selected` of the row the keys
are on, for a light `hover` or `selected_fill` under dark words; `selected` is the ring's colour
and `selected_fill` the fill within it. Each is left as at rest when a look does not give it.

**A dialog and a notice are opaque** (since 2026-12-23): they lie over a menu's words, so where a
`panel` lets the world through, their fill is the same colour without its alpha. This changed the
pictures of a dialog and a notice in a style with such a panel, on purpose; a `notice_panel` with
an alpha of its own brings it back. A dialog's card is opaque always (since 2026-12-24), over the
engine's own panel too, and the alpha of a `confirm_panel` is ignored. A dialog's card draws neither
`backdrop_image` nor `panel_image` again.

**A title that is cut is said** (since 2026-12-23): one wider than its panel is a problem of
`view.render` and of `menu.check`, as a line that does not fit is.

A colour is `[r, g, b]` or `[r, g, b, a]` from 0 to 1, or `"#rrggbb"` / `"#rrggbbaa"`. High
contrast (`ui.setting {palette: "high_contrast"}`) keeps the engine's colours over a style's.

**Bad fields never refuse.** A field a style lacks, a colour that is none, a number out of its
range or a style that is not in the menus folder is left out with a sentence that names the
file and the field (`spoilbank/menus/default.json: accent: a colour is [r, g, b] or [r, g, b, a], each 0 to 1,
or "#rrggbb" or "#rrggbbaa", got "#zz0000"; the engine's default stands in`), and the engine's look stands in. `menu.check` lists the sentences, and
`view.render` says them under `problems`. A style file without an `id` is left out, because
nothing could name it.

**Previews.** `view.render {ui: "<menu>", screen?, menu_state: {...}}` draws any menu of the
project in any state, open or not, without touching the open one: `selected`, `hover`,
`pressed` and `busy` take an element's id (or `{element, row}`), `confirm` the element whose
dialog is open, `result` `{element, ok, text}` and `notice` `{text, ok}`. A field the preview
lacks is an error naming `menu_state.<field>`.

## Make your own menu

A pack's menu is a file of its `menus` folder; nothing else is needed. A minimal one:

```json
{
  "gamecraft_menu": 1,
  "id": "start",
  "screens": [{
    "title": {"key": "mygame.title"},
    "columns": [{"items": [
      {"kind": "button", "id": "play", "text": {"key": "mygame.play"}, "look": "primary",
       "act": {"op": "command", "command": "var.set", "params": {"name": "phase", "value": 1}}},
      {"kind": "button", "id": "settings", "text": {"key": "menu.settings"},
       "act": {"op": "open", "menu": "settings"}},
      {"kind": "button", "id": "quit", "text": {"key": "menu.quit"}, "act": {"op": "quit"},
       "confirm": {"text": {"key": "mygame.sure"}}}
    ]}]
  }]
}
```

with its words in `lang/en.json` and the other languages. Its id `start` puts it in the place
of the engine's start menu. Then the look, in `menus/default.json`, which every menu of the
game takes (the engine's pause and settings menus too):

```json
{
  "gamecraft_menu_style": 1,
  "id": "default",
  "text": "#f4efe6", "dim": "#bdb29c", "title": "#f2b400", "accent": "#ffcc1a",
  "panel": "#1d1b17f2", "panel_edge": "#f2b400", "backdrop": "#0d0b0899",
  "panel_rect": [0.3, 0.12, 0.4, 0.76], "panel_radius": 0.12,
  "title_align": "center", "title_size": 1.7, "fade_s": 0.15,
  "button": {"fill": "#2b2924", "hover": "#403c33", "pressed": "#15130f", "edge": "#5f584b"},
  "looks": {
    "primary": {"fill": "#f2b400", "hover": "#ffcb2e", "text": "#1b1810"},
    "danger": {"fill": "#3b211b", "edge": "#c4573f", "text": "#ffb8a6"}
  },
  "sounds": {"click": "mygame.click"}
}
```

To iterate, render it in the states you care about, and look at the pictures:

```sh
gamecraft-cli run mygame/worlds/main.json --script - <<'JSON'
{"command": "view.render", "params": {"ui": "start", "width": 1280, "height": 720, "path": "start.png"}}
{"command": "view.render", "params": {"ui": "start", "width": 1280, "height": 720, "path": "start-quit.png", "menu_state": {"selected": "quit", "confirm": "quit"}}}
{"command": "menu.check", "params": {"id": "start"}}
JSON
```

`examples/spoilbank` is restyled this way through data alone (its `menus/default.json`; its
`menus/settings.json` has tabs, help and rows with their value).

**A settings menu from nothing in ten minutes**, step by step and run by a test: `docs/menus.md`.

## Approximations and open points

- A refusal is cut to one line with `...`; the whole sentence is in `ui.state`.
- `menu.check` measures at 1280x720 and the text size in use, and leaves out what only scrolls;
  another size is `view.render`'s to say.
- A menu's sound cue plays on the effects path at the listener, not on a `ui` bus of its own.
- The menu does not pause: a pause in the session would be a decision of its own (the
  simulation is deterministic and shared; see `docs/decisions.md`).
- Quit closes the window; a browser page cannot close itself, so there it only ends the loop.

# Fonts

The words of the screens (the HUD's, the inventory's, the menus') are written in the engine's
own fonts unless a pack gives its interface fonts: egui's bundled ones (Ubuntu Light for the
body, Hack for monospace, Noto Emoji and two icon fonts; free licences, `docs/decisions.md`,
2026-11-29) otherwise. A font committed to this repository is CC0 or CC-BY (`AGENTS.md`,
rule 15; `docs/decisions.md`, 2026-12-05); a pack outside it may carry any licence its
records allow. Status: built 2026-12-05.

## What a pack names

In its `pack.json`: `"fonts": {"body": "<id>", "title": "<id>"}`. An id is the name of a
font file under its `assets/fonts/` without the extension (`aileron-regular` is
`assets/fonts/aileron-regular.ttf` or `.otf`), as a menu's id is the name of its file: a
plain name, 1 to 64 ASCII letters, digits, `-` and `_`. The file is an asset like any other,
with its licence record beside it (`aileron-regular.ttf.license.json`). **The body's font**
writes the words of the body: every line of the HUD, the rows and the headings of the menus,
the texts of the inventory screen. **The titles' font** writes the title of a screen (a menu's
title); left out, the body's font does. The last pack in load order that names fonts gives them
all (a mod's replace the game's, as its layout of the inventory screen does).

One font for the body and one for the titles is the smallest design that serves both: a title
is set apart by its weight more than by its letterforms, and one family in two weights is what
a free font foundry publishes as a matter of course (Skyllop takes Aileron regular and bold).
A font per widget, a size or a colour per text, would be a style sheet, which the HUD profile
and the menu files are not (`docs/decisions.md`, 2026-12-05).

## The check

A font is checked whole before anything draws with it, at the open of the project
(`gamecraft_project::fonts::check`): the file is a TrueType or OpenType font (its table
directory, every table inside the file, none twice; `head` with its magic number and 16 to
16384 units per em; `maxp` with 1 to 65535 glyphs; `hhea` and `hmtx`; `loca` and `glyf`, or
`CFF `; and a character map with a Unicode subtable), it is under 4 MiB, and it has its
licence record. The check is pure and reads the file's structure as any font parser does: what
passes it is parsed by the renderer's library (epaint, through skrifa), which panics on a font
it cannot read, so nothing reaches it that was not checked first. An error names the pack and
the file: `` `skyllop/pack.json`: fonts: no file under assets/fonts/ is named "round"; a font
is assets/fonts/<id>.ttf or .otf (the pack has `aileron-regular`, `aileron-bold`) ``,
`` `skyllop/assets/fonts/round.ttf`: is not a TrueType or OpenType font: its first four bytes
are 89 50 4e 47, and a .ttf starts with 00 01 00 00 and an .otf with `OTTO` ``, or `` is 5120
KB; a font of the interface may be at most 4096 KB ``. A collection (`.ttc`) and a web font
(`.woff`, `.woff2`) are not fonts of a pack: give one font's `.ttf` or `.otf`.

## Drawing, and what a font lacks

The renderer (`gamecraft_render::WorldRenderer::set_fonts`) installs the two files in front of
egui's own: the body's font is the first of egui's proportional family, the titles' font the
first of a family of the titles' own, and egui's follow each. So a character the pack's font
lacks (a letter of a language the font does not cover, a symbol) is drawn by egui's font, per
glyph: the localisation of a pack keeps working with a font that covers less than every
language it ships. Each such character is **told once**, as a sentence among the problems of
the pictures (`view.render`) and the window's console: `` The font `aileron-bold` has no glyph
for 'Ж' (U+0416): the engine's font is used for it ``. A character no font has is drawn as a
box and told as such: `` ... for '中' (U+4E2D): neither has the engine's font, so it is drawn
as a box; give the pack a font that has it ``. Never a box without a warning. A file that was
not handed over yet leaves the engine's fonts in place and the frames say so.

A font file egui itself cannot read (though the check passed it) is refused with the reason,
and the engine's fonts stay: the renderer tries the file on a context of its own before it
configures the real one.

## Commands

- `asset.list` gives a font file `kind` `font`, with what the check read of it (`font`:
  `glyphs`, `characters`, `units_per_em`, `outlines` `truetype` or `postscript`, `tables`) or,
  for a file that is no font, that as its `problem`. A font the manifest names was already
  refused at the open; this is one it does not name.
- `project.info` lists the font files of the project's packs in `fonts`: `path`, `pack`,
  `license`, `author`, `source_url`, `title`, `bytes` and `use` (`body`, `title` or `null` for
  one no manifest names).
- `project.export` names the fonts beside the file in `fonts` (`body`, `title`), and with
  `with_assets` copies them and their records into `assets/` beside the world file.
- `asset.credits` credits a CC-BY font as it credits any CC-BY asset; a CC0 one is listed by
  `project.info` only.

## Bundles and the browser

`cargo xtask export` copies a pack's whole `assets/` (the fonts and their records with them,
`docs/releasing.md`), and the marker of a web export names the game's fonts (`fonts`, its
`body` and `title`; `design/formats.md`): the page fetches them beside the world file
(`assets/fonts/<file>`) and hands them to the window as it hands the models' files. A native
bundle that opens a world file reads the same files beside it; one that opens a project reads
them through the project.

## Approximations and open points

- One font for the body and one for the titles: no italics, no size or colour per text, no
  third place (a HUD's numbers, a map's labels) and no chain of pack fonts. egui's monospace
  and icon fonts stay egui's.
- `asset.import` takes no font file yet: a font is put under `assets/fonts/` by hand, with its
  record, and is checked at the next open.
- A character that falls back to the engine's font stands out by its letterforms; the
  developer is told, the fix is a font that covers the pack's languages.

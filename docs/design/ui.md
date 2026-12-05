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

An item shows its icon (the item's `icon`, a pack image), its name, its count and its mass. A
magazine's rounds are **never** shown unless the HUD profile in use sets `inventory_rounds`;
otherwise the screen shows the words of the profile's magazine bands, by feel (the builtin
profile: "MAGAZINE FULL", "MAGAZINE LIGHT", ...). A profile without bands shows nothing.

`ui.state` reports all of this as JSON; the renderer draws exactly that (`view.render` with
`ui: "inventory"`).

**The lists.** A slot's row shows its label at the left and its state at the right, once:
`empty` for a slot without items, else `n/max` where the slot has a `max_count`; the label keeps
clear of the state, and a label too long for its room is cut between glyphs and ends in `...`
(2026-12-04). Every other line that does not fit its room ends the same way; nothing is ever cut
half a glyph.

**A pane's list scrolls** (2026-12-04). Each pane's list has a scroll offset in rows, the
window's like the screen (not in the world, the hash or the journal): row `scroll` is the first
one drawn, and when rows remain below the last one drawn that row says `+N more`. The wheel
over a pane scrolls its list three rows a notch, no further than the row that puts its last row
at the bottom of the pane. `ui.act {op: "scroll", pane, by}` scrolls the same way for a test or
an agent (`by` rows down, negative up), kept to the rows the list has, so its last row can be
the first one drawn and no further; it sends nothing to the world. `ui.state` reports `scroll:
{own, other}`, `ui.act` answers it, and a picture of the open screen (`view.render` with `ui`)
draws the scrolled list.

## Commands

| Command | What it does |
|---|---|
| `ui.open {screen: "inventory", for?, other?}` | Opens the screen. Refused, naming `for` or `other`, for a character that is down or has no container, or another it may not reach or take from |
| `ui.close {}` | Closes it |
| `ui.state {}` | What it shows, the oracle; `scroll` says how far each pane's list is scrolled, in rows |
| `ui.act {op, item?, to?, pane?, by?}` | What a drag, a double click, a key or the wheel does on it (`scroll`: `pane` and `by`) |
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
  the boxes.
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
  container. Escape closes it.
- While it is open the pointer is free, the character stands still and does not fire (the
  window sends a still input record), and the simulation runs on. This is window state: it
  changes no hash.
- The window does not use egui-winit: it feeds the screen through its own pointer path, the
  same as the map screen. `gamecraft_render::inventory::place` lays the screen out and
  `Placed::hit` says what is under the pointer, so the window and its tests need no egui
  context. A press on an item and a move of more than 4 pixels is a drag; two clicks within
  0.4 s on one item are a double click.

## Approximations and open points

- The text is egui's default font; a pack font comes later.
- A slot box with more items than fit in the box shows only those that fit; the lists scroll,
  the boxes do not.
- A stack is moved whole; splitting a stack on the screen is not built.

# The pause menu

A small menu on Escape, on the same egui layer as the inventory
screen and the HUD, driven only by commands an agent can send. Status: built 2026-12-04.

## What it shows

A panel in the middle of the picture, the rest dimmed:

A panel in the middle of the picture (8 % in from each side, 6 % from the top and the
bottom), the rest dimmed, with three columns under the title over a foot: the left and the
right 30 % of the panel, the settings in the middle 40 %.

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
picture is its count of rows ([`gamecraft_project::pause_ui::PauseView::rows`]); the renderer
draws exactly that (`view.render` with `ui: "pause"`). The menu is **window state**: in
neither the document, the state hash nor the journal. A host has one screen: the menu and the
inventory screen replace each other.

## Commands

| Command | What it does |
|---|---|
| `ui.open {screen: "pause"}` | Opens the menu (`for` and `other` are refused there) |
| `ui.close {}` | Closes it |
| `ui.state {}` | What it shows, the oracle: `{open, screen: "pause", profiles, current, default, mixer, actions, rebinding, refusal, scroll, quit, settings, texts, lang, source}`; `mixer` is `[{bus, label, volume}]` with the label in the language in use |
| `ui.act {op, profile?, lang?, ui_scale?, palette?, on?, action?, key?, by?, bus?, volume?}` | `resume`, `hud` (`profile`), `language` (`lang`), `text_size` (`ui_scale`), `palette` (`palette`), `reduce_motion` (`on`), `rebind` (`action`, `key?`), `cancel_rebind`, `scroll` (`by`), `volume` (`bus`, `volume` 0 to 1), `quit` |
| `view.render {ui: "pause"}` | A picture with the menu over it, open or not; the answer's `ui` says `{screen: "pause", drawn}` |

## Every operation is a command

The menu has no door of its own into the world. Its operations are the host's, because the
controls are the host's (`gamecraft-automation/src/pause.rs`):

| On the menu | Sent |
|---|---|
| A profile's row | `hud.set {profile}` |
| A language's row, the text size, the colours, reduced motion | `ui.setting {lang \| ui_scale \| palette \| reduce_motion}` |
| A control's row, then a key or button pressed; or `key` given | `input.bind {action, binding: key, replace: true}` |
| A slider of the volumes | `audio.player.set {bus, volume}` |

Each is run through the host's own `execute`, as an agent would send it, and answered under
`sent` with its result or error; a refused one is the menu's `refusal`. `resume` is `ui.close`;
`scroll` sends nothing; `quit` sets `ui.state`'s `quit`, which the window takes once and closes.
From the engine alone (`gamecraft_engine`) the menu's `ui.act` is an error that says the
operations are a host's, and `ui.state` lists no controls.

## The window

- Escape opens the menu and closes it. Escape closes one thing at a time: the game master's
  camera or placing, the map, the inventory screen, then the menu; with none open it opens the
  menu. The inventory key closes the menu (the screen replaces it) and vice versa.
- While a rebind waits, the next key or button pressed is bound to its action (`MouseRight` is
  a key too); Escape calls the rebind off and keeps the menu open; the same row again too.
- While the menu is open the pointer is free, the character stands still and does not fire
  (the window sends a still input record), and the simulation runs on: **the session has no
  pause**, so the menu lies over a running world. The window's own pause (`P`,
  `Game::is_paused`) is separate and is not used by the menu.
- A click on a row is the row's operation; the wheel scrolls the controls list three rows a
  notch, no further than its end. `gamecraft_render::pause::place` lays the menu out and
  `Placed::hit` says what is under the pointer, as the inventory screen does; the window and
  its tests need no egui context.

## Approximations and open points

- A refusal is cut to one line with `...`; the whole sentence is in `ui.state`.
- The menu does not pause: a pause in the session would be a decision of its own (the
  simulation is deterministic and shared; see `docs/decisions.md`).
- Quit closes the window; a browser page cannot close itself, so there it only ends the loop.

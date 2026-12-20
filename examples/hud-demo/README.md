# HUD demo

A flat range of 128 m with a shooter (30 rounds, three fire modes, 100 health), a supply crate
one and a half metres in front of it that can be searched (an `interactable` with a prompt) and
two far crates. The pack ships two HUD profiles (`docs/design/hud.md`), generic on purpose:

| File | What it is |
|---|---|
| `hud/sparse.json` | The default. Stance and fire mode as icons, the magazine only by feel (words, for a few seconds after a shot, a reload or a check), the interact prompt, a red vignette while bleeding and a flash when hit |
| `hud/assisted.json` | Everything sparse shows plus a compass tape, the exact round count, a health bar and a hit marker, and the screen turning grey as health falls (`inventory_rounds` is on) |
| `assets/ui/hud/*.png` | The icons (CC0, with licence records), drawn by `tools/make_icons.py` (standard library only) |
| `assets/models/crate.glb` | The crate of `../assets-demo` |

The world has two scripts and a trigger, so the interface reads what they do
(`docs/design/hud.md`, *Bindings* and *Notices*; `docs/design/scenarios.md`, *Scripts*):

- `welcome` runs at the start and shows a notice, "Search the supply crate ahead of you.", for
  six seconds in the objective colour (`message.show` with `role: "objective"`);
- `count-hits` adds 1 to the variable `hits` each time a shot of the shooter hits something
  (aim down at the crate to hit it: `sim.input {entity: "Shooter", pitch_deg: -45, fire: true}`);
- the trigger `crate-searched` counts the searches of the crate in `searches` and tells whoever
  searched it, as a warning, that the crate is empty.

Both profiles show `hits` and `searches` (widgets bound to `var.hits` and `var.searches`: null,
so not drawn, until a script sets them) and the notices (a `notices` widget, top centre).

```sh
gamecraft-cli run examples/hud-demo --cmd hud.list
gamecraft-cli run examples/hud-demo --cmd sim.start --cmd hud.state --params '{"profile": "assisted"}'
gamecraft-cli render examples/hud-demo --out range.png --size 1280x720   # without a HUD
gamecraft-cli run examples/hud-demo --cmd sim.start --cmd hud.state         # the welcome notice
```

The `view.render` command draws a profile over a picture (`{"hud": "assisted", "follow":
{"entity": "Shooter", "view": "first_person"}}`).

## The score card: a menu with text fields

The pack's own start menu (`menus/start.json`: the engine's with one more button) opens a
**score card** (`menus/scorecard.json`; `docs/design/ui.md`, *A text field*): two text fields
and the button under each that reads it.

| Item | What it does |
|---|---|
| `field` `callsign` | Your callsign, "Shooter" until you type one (at most 16 characters; the dim words are its placeholder) |
| `button` `remember` | `var.set {name: "callsign", value: {"bind": "field.callsign"}}`: the world's variable `callsign` becomes what the field holds |
| `field` `hits` | How many hits to add, "1" until you type a number (at most 3 characters) |
| `button` `add` | `var.set {name: "hits", "add": {"bind": "field.hits"}}`: the field's text, read as the number `add` takes, is added to the score both profiles show |

In the window: click the field, type, press Enter or Escape to leave it (the menu stays open),
then click the button. An agent sets the same value with the operation the window sends for
each character, and reads it back from `ui.state`:

```sh
gamecraft-cli run examples/hud-demo --script examples/hud-demo/evidence.json --out out/range.gamecraft
gamecraft-cli run examples/hud-demo --cmd ui.open --params '{"menu": "scorecard"}' \
  --cmd ui.act --params '{"op": "type", "field": "hits", "value": "3"}' \
  --cmd ui.act --params '{"op": "command", "command": "var.set", "params": {"name": "hits", "add": {"bind": "field.hits"}}}' \
  --cmd world.inspect --params '{"entities": false}' --out out/range.gamecraft
gamecraft-cli run examples/hud-demo --cmd ui.open --params '{"menu": "scorecard"}' \
  --cmd ui.act --params '{"op": "type", "field": "callsign", "value": "Raven"}' \
  --cmd ui.act --params '{"op": "focus", "field": "callsign"}' \
  --cmd view.render --params '{"width": 1280, "height": 720, "path": "scorecard.png", "ui": "scorecard"}' \
  --out out/range.gamecraft   # writes out/scorecard.png
```

A field's value is the session's: in no file, no state hash and no journal entry, and gone
when the menu closes.

# The HUD as data

What the player sees laid over the world (ammunition, stance, a compass, a prompt, a hit marker,
the screen turning red) is not code of the window. It is a **profile**: a JSON file of a pack that
lists widgets, each bound to a named value of the player character. A pack ships profiles, the
player or the window chooses one, and a picture (`view.render {hud}`) draws exactly what the
window draws. The engine ships one profile of its own, `builtin`.

## Where things live

| Layer | What |
|---|---|
| `gamecraft-project` (L2) | the profile types, parsing and validation (`hud.rs`), the evaluation of widgets against binding values (pure), the built-in profile (`hud_builtin.json`), the `hud` key of `pack.json` |
| `gamecraft-engine` (L3) | the bindings (`hud_cmds.rs`: the character's state by name), what the HUD remembers of the last seconds, the commands `hud.list`, `hud.set`, `hud.state`, `hud.check` |
| `gamecraft-render` (L4) | `hud.rs`: paints the evaluated widgets with egui over the frame and draws the screen effects as full-frame sprite quads under them; `ui.rs`: the small egui layer the HUD and the inventory screen share: a context per frame, pack images as textures, egui-wgpu painting into a live frame or a picture |
| the window, `view.render` | hand the renderer `HudFrame` (profile + what each widget shows) every frame or picture |

The chosen profile and the memory of the bindings are **outside the world, the state hash and the
journal**: they are the window's (the session's), like the camera. No world changes its hash.

## The pack

`pack.json`:

```json
"hud": {"profiles": ["hud/sparse.json", "hud/assisted.json"], "default": "sparse"}
```

A later pack replaces a profile of the same id. A pack without profiles gets `builtin`.
`view.set {hud_profiles: ["sparse"]}` narrows the profiles a world allows (empty allows all);
`hud.set` refuses another one and names the allowed ones. The profile in use is the choice if
allowed, else the default if allowed, else the first allowed, else `builtin`.

## A profile file

```json
{"gamecraft_hud": 1, "id": "sparse", "name": "Sparse", "inventory_rounds": false,
 "widgets": [ {"kind": "text", "anchor": "bottom_right", "offset": [-0.02, -0.03],
               "size": 0.022, "bind": "weapon.mode", "format": "{upper}"} ]}
```

Every widget has `kind`, `anchor` (`top_left`, `top`, `top_right`, `left`, `center`, `right`,
`bottom_left`, `bottom`, `bottom_right`), `offset` `[x, y]` and `size`, **as shares of the frame's
height** (so the HUD scales with the picture), `bind` (a binding name), `when` (a condition),
`views` (`first`, `third`). The widget leans on its anchor: a right anchor puts its right edge
there.

| Kind | Draws | Own fields |
|---|---|---|
| `text` | the bound value as words | `format`, `bands`, `color`, `role`, `backing` |
| `icon` | a pack image picked by the value | `images` (value to path), `image`, `color`, `role` |
| `bar` | a share as a filled bar | `range`, `length`, `vertical`, `color`, `role`, `back_color` |
| `compass_tape` | a strip of headings with the heading under a mark | `span_deg`, `length`, `labels`, `color`, `role` |
| `prompt` | the bound key's name in a frame and the bound words | `key_action`, `image` (a key frame image behind the key name), `color`, `role` |
| `marker` | a hit marker fading over `fade_s` | `image`, `fade_s`, `color`, `role` |
| `screen_effect` | `vignette`, `veil`, `desaturate`, `blur`, `flash` over the frame | `effect`, `color`, `role`, `curve` |

**`format`**: `{}` the value, `{upper}`, `{0}` to `{6}` the value with that many decimals,
`{name}` another binding, `{{` and `}}` braces. Or a text **by key**: `{"key": "hud.dead",
"args": {"partly": {"bind": "weapon.pouch.partly"}}}` (`design/locale.md`), resolved in the
language in use with the bound value as `{value}` and each argument a value or a binding's; a
band's words and the profile's `name` take the same. The built-in profile names keys only, so it
speaks every language the engine ships. **`role`**: what the colour is for, `friend`, `foe`,
`warning`, `objective` or `health`; under a palette other than the default the palette's colour
for the role replaces the pack's (`design/locale.md`, *The palettes*). **`bands`**: `[[from, "words"], ...]` the first
band whose lower bound the number reaches (for "magazine by feel"). **`curve`**: points
`[[value, strength], ...]` the bound number is mapped through, linearly between points.
**`when`**: `{bind, op, value}` (`==`, `!=`, `<`, `<=`, `>`, `>=`) or `{all: [...]}` or
`{any: [...]}`, compared as scenario conditions are (null equals null).

A widget bound to a binding that reads `null`, or whose `when` fails, or whose view is not the
camera's, is not drawn.

Profile files are hostile input: every error names the file, the widget index, the field and the
valid values. Caps: 16 profiles, 64 widgets, 256 KiB a file, 16 bands, 32 images, 128 characters
of text.

## Bindings

| Binding | Reads |
|---|---|
| `weapon.name`, `weapon.mode` | the weapon in the hands (`null` without `weapons` or a launcher), its fire mode |
| `weapon.magazine.rounds`, `.capacity`, `.share`, `.round_top` | the magazine the weapon in the hands fires from: a fed weapon's is the item in its well (`rounds` what is left, a chambered round included; `capacity` the magazine's own, `null` with an empty well, and then no `share`); a plain launcher's or a weapon slot's is its own; `round_top` the next round's ammunition |
| `weapon.reloading`, `weapon.switching`, `weapon.checking` | booleans; `checking` is true for 3 s after `hud.check` |
| `weapon.recent` | true for 3 s after a shot, reload, mode change or check (what the old HUD used to show the ammunition) |
| `stance` | `stand`, `crouch`, `prone` |
| `health.share`, `health.down`, `health.bleeding` | 0 to 1; bleeding is the rate over 500 ml/min, 0 when not bleeding |
| `health.dead`, `health.down_dies_in_s` | dead is health 0 without a record of being down and alive (`design/ballistics.md`, *Down, revive and die*: a world without the `incapacitation` block, a death while down, the document while editing); the clock is how long a character down and alive has before it bleeds out, whole seconds rounded up, `null` when it is stabilised or not down and alive. The built-in profile says "YOU ARE DOWN" with the clock (or that it is stabilised) for the one, "YOU ARE DEAD" for the other |
| `heading_deg` | 0 to 360, north 0, clockwise |
| `interact.prompt` | the prompt of the interactable the character would reach and face now, the one `interact` acts on: an `interactable`'s own, a lootable body's `loot_prompt`, an item on the ground's `pickup_prompt` (`design/inventory.md`); `null` when there is none |
| `hit.marker_s` | seconds since a shot of this character hit something |
| `damage.flash_s` | counts down 0.4 s after the character was hit |
| `death.killer`, `death.killer_m`, `death.s` | who brought the character down, how far, and seconds since |
| `weapon.chambered`, `weapon.pouch.full`, `weapon.pouch.partly`, `load.counted_kg`, `held.item`, `held.view` | **read `null` until the mechanisms exist** (chamber, pouch by feel, counted load, held item: items and containers, slice 1 and 5) |

A world that is not played reads the document: the document's launcher and health, no memory of
shots or hits, no interactable. For a character with weapon slots the document's weapon in its
hands is read too: the well's magazine as written (its rounds over its capacity).

## Pictures and `hud.state`

`hud.state {for?, profile?, view?}` answers, per widget, its kind, binding, value, text, image,
strength, key and whether it is **drawn**: it is the oracle tests read, and what the renderer
draws is exactly this list. `view.render {hud: "<id>"}` draws that profile for the followed
character and answers `hud: {profile, drawn}`.

The key name on a prompt comes from the host's controls (`ActionMap::key_label`): `interact`
bound to `KeyE` shows `E`.

## egui

The widgets are painted with egui (0.38; MIT/Apache-2.0), not a toolkit of our own. `ui.rs` runs
an `egui::Context` headless (no window, no input) for one frame at one point to the pixel, and
`egui-wgpu` paints the result over the live frame or over a picture's pixels; egui blends
in gamma space, so a still is painted through a non-sRGB view of its texture, and egui-wgpu
converts in its shader on the window's sRGB surface. The window and `view.render` run the same code. The window feeds the
inventory screen through its own pointer path, not egui-winit (`design/ui.md`). Screen effects stay renderer
passes.

## Approximations

- `desaturate` is drawn as a grey veil: it lowers colour and contrast, it does not convert to
  luminance.
- `blur` is drawn as a haze with a soft edge; the frame is not filtered.
- `vignette`, `veil` and `flash` are drawn as they say (the vignette is nested edge strips).
- The text is egui's default font (every glyph, lower case included); a pack font comes later.
  A text widget's `size` is the height of its capitals as a share of the frame's height; the
  font's em size is 1.4 times that.

## Input actions

`check_magazine` (calls `hud.check`) and `inventory` (opens and closes the inventory screen,
`design/ui.md`) are bindable actions in the controls (`design/controls.md`), with
no default key.

## Built-in profile

`builtin` reproduces the old window HUD by its design: fire mode, magazine and pouch by feel
(shown for 3 s after a shot, reload, mode change or check), the empty and reloading warnings, the
hit vignette, the death screen (veil, "YOU ARE DEAD", killer and distance, restart line). The
base this slice was built on no longer held the old hard-coded drawing, and the letters are
egui's now, so the profile follows its design and thresholds and the tests check **layout and
content** (`hud.state` values; positions and sizes of the painted shapes within a tolerance; the
text), not pixels against the old drawing.

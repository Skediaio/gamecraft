# Localisation and accessibility

The interface speaks the player's language, at the size the player wants, in colours the player
can tell apart, with only the motion the player wants. All of it is data and commands: a pack
gives its words by key, the engine's own words are keys too, a host hands the player's settings
to the session, and the pause menu changes them while the world runs.

**Nothing of it is in the world.** A language, a text size, a palette and reduced motion are a
person's own, as the controls' bindings are: kept by the host beside them (the config folder
`gamecraft/settings.json` natively, the page's local storage in the browser), never in the
document, the state hash or the journal. A message shown by key is resolved when it is listed,
in the language in use then.

## Language files

A pack gives a language as `lang/<bcp47>.json` ([BCP 47](https://www.rfc-editor.org/rfc/rfc5646)
tag, canonical: the language in small letters, the region in capitals, `nl-BE`): a flat map from
a key to its text.

```json
{
  "gamecraft_lang": 1,
  "lang": "nl-BE",
  "messages": {
    "hud.dead": "JE BENT DOOD",
    "hud.magazine.full": "MAGAZIJN VOL",
    "notice.message": "Melding: {text}",
    "inventory.more": "+{count} meer",
    "hud.pouch.full_partly": "{value} VOL, {partly} DEELS GEBRUIKT"
  }
}
```

- **Keys** are 1 to 128 ASCII letters, digits, `.`, `_`, `-` and `:`, by namespace: the engine's
  own are `hud.*`, `menu.*`, `action.*`, `palette.*`, `inventory.*`, `notice.*` and
  `report.*` (what was seen, `ai.md`, *Teams*, *Reporting what was seen*); a pack's name its
  own things (`mymod.quest.oak`).
- **Placeholders** are `{name}`: named, filled from the arguments. A placeholder a text names
  that the caller gives no value stays as written.
- **Plurals** are a small subset of ICU's: `{name, plural, one {...} other {...}}`, with the
  categories of the language by CLDR (`zero`, `one`, `two`, `few`, `many`, `other`; English has
  `one` and `other`, Dutch the same, French `one` for 0 and 1, Russian and Polish four, Arabic
  six). `other` is required. The number itself is `#` inside an option. `=0 {...}` and `select`
  are not in the subset: the file is refused, naming the key.
- **Quoting** is ICU's: `'` before `{`, `}` or `#` opens a literal closed by the next `'`;
  `''` is an apostrophe (`It''s over`).
- A file is at most 256 KiB, 4096 messages of 2000 characters; a project has at most 32
  languages. Unknown fields are refused. The engine ships `en` (the reference every key is
  written for first) and `nl-BE` of its own strings.
- **Layers**: a later pack's key overrides an earlier one's, and the engine's own files are the
  lowest layer. A pack may reword an engine key (`hud.dead`) in its own `en.json`.

## A bundle

An exported game carries its languages, as it carries its fonts and its sounds
(`releasing.md`, *Exporting a game*; 2026-12-11):

- **Linux and Windows** mirror the project's packs, each with its `lang/` folder, and the
  window opens the project as a window of the repository does: the packs' files are layered
  over the engine's own.
- **The Web** is one world file. `project.export {with_assets: true}` writes the project's
  languages beside it, one `lang/<tag>.json` a language: every pack's texts layered (a later
  pack's key over an earlier one's, as the catalog layers them), the engine's own strings left
  out because they are the engine's. The bundle's marker names the tags (`languages`), the
  page fetches each file beside the world file and hands them to the session as one layer over
  the engine's own; a file that cannot be read is told on the console and left out, and its
  keys show as themselves. The answer's `languages` is `{dir, files, written}`.
- **A world file finds its languages through its pack** (`file.open`: the window, `run`,
  `render`, `play`): the pack given, the host's own or the one above the file is read for its
  language files too, and the folder an export wrote beside the file (`assets/` with its
  marker, or the `pack.json` of the sounds) stands for a pack whose `lang/` is the export's.
  So `locale.list` of an exported world file counts what the project's does, a message by key
  (`message.show`) speaks the pack's words, and the HUD's texts by key are translated.
  `file.open`'s `pack.languages` names the tags. A page joined to a server shows a message the
  server sent by key in its own language, whatever the server's (`design/networking.md`,
  *As built: step 2*): a server opened without the game's pack shows the key itself.

A layered language can hold more texts than one file may (4096 messages, 256 KiB): the export
is then refused, naming the language and the limit, and nothing is written. The export is
checked: the languages the exported world file finds are compared with the project's, as its
sounds are.

## Where keys are used

Wherever a pack's file or a command takes words for the interface, it takes either a literal or
`{"key": "...", "args": {...}}`:

- a HUD profile's `name`, a text widget's `format`, a band's words (`design/hud.md`); the bound
  value is the argument `value`, and an argument may be `{"bind": "<binding>"}` for another
  binding's value;
- the inventory layout's `reasons` (`design/ui.md`);
- every word of a menu: its screens' titles, its items' words and headings
  (`design/ui.md`, *Menus as data*);
- `message.show`'s `text`: the arguments are plain values; the message is resolved in each
  player's language whenever `sim.state` lists it (its `key` and `args` are listed too).

A key the language in use lacks falls back to the language alone (`nl` for `nl-BE`), then to
`en`, then to the key itself; which one served is reported (`locale.get`'s `found`), each key
that fell back is remembered once (`locale.get`'s `missing`, `hud.state`'s) and `project.open`
warns with what `locale.check` finds. Never a panic.

## The language in use

`ui.state`'s `lang` and `source` say it and how it was chosen:

1. the player's setting (`lang` in the settings file, `ui.setting`, the window's `--lang`, the
   page's `?lang=`), when there is one;
2. else the system's language: natively `LC_ALL`, `LC_MESSAGES`, `LANG`; in the browser
   `navigator.language`;
3. else `en`.

A language none of the files has falls back to `en` for every key.

## The player's settings

| Setting | Values | Where |
|---|---|---|
| `lang` | a tag, or null for the system's | `ui.setting`, the pause menu, `--lang`, `?lang=` |
| `ui_scale` | 0.75 to 2.0 (the menu steps 0.75, 1, 1.25, 1.5, 2); 1 is the pack's own sizes | `ui.setting`, the pause menu, `--ui-scale`, `?ui_scale=` |
| `palette` | `default`, `deuteranopia`, `protanopia`, `tritanopia`, `high_contrast` | `ui.setting`, the pause menu, `--palette`, `?palette=` |
| `reduce_motion` | on or off: a shot does not kick the camera for effect (the simulation's aim is unchanged) | `ui.setting`, the pause menu, `--reduce-motion`, `?reduce_motion=` |

And since 2026-12-23 those of the view, the mouse and the picture, by `ui.setting` and by a menu's
`choice` and `slider` (`ui.md`, *The player's settings in a menu*); null is the default (the
game's own when its pack gives one, *A game's own defaults* below; else the one here):

| Setting | Values | What it does |
|---|---|---|
| `fov` | 30 to 120 degrees, by 1; the world's | The vertical field of view of a player's view, unless the world's camera has its own (`--fov`, `?fov=`) |
| `view` | `first`, `third`; the world's | The person, unless the world decides it (`--view`); the key that switches the view does not change it |
| `mouse_sensitivity` | 0.1 to 5, by 0.05; 1 | Times the mouse's way |
| `aim_sensitivity`, `optic_sensitivity` | 0.1 to 2, by 0.05; 1 | Times it again while aiming, or while aiming through what magnifies (over the slowing of *Through a sight that magnifies*), as far as the weapon is at the eye |
| `invert_look` | on, off; off | Up is down, for the mouse and the pads (`--invert-look` is the pads' alone) |
| `window_mode` | `windowed`, `borderless`, `fullscreen` | How the window lies on the display |
| `resolution` | `"1920x1080"`; as the display | The window's size, or the display mode's in full screen |
| `vsync` | on, off; on | A frame waits for the display |
| `frame_limit` | `none`, 30, 60, 90, 120, 144, 165, 240; `none` | Frames a second at most |
| `render_scale` | 0.5 to 1, by 0.05; the quality's | The share of the window's size the frames are drawn at |
| `quality` | `low`, `medium`, `high`; medium | The effects (`--quality`, `?quality=`) |
| `shadows` | `low`, `medium`, `high`; the quality's | The sun's shadow maps: 2 of 1024, 3 of 2048, 4 of 2048 with a soft filter |
| `plants` | `low`, `medium`, `high` | Kept, and said to be fixed by a window: the renderer has one detail for plants and things alike (`roadmap.md`) |
| `draw_distance` | 0.5 to 2, by 0.1; 1 | Times every distance of detail |

They touch nothing the simulation reads. The mouse's settings change the way of the mouse before
the input record is made of it, so a replay needs no setting; pictures (`view.render`) are drawn
without them. A flag or a page's address lies over the kept setting for the run and is not kept;
changing the setting takes it away. What a host cannot change (a page: `window_mode`,
`resolution`, `vsync`, `frame_limit`) it says to the session (`Session::set_host_settings`), and
`ui.setting` refuses it with the reason.

### Through a sight that magnifies

Through a sight that magnifies (a lens's `magnification` or `field_of_view_deg`, a mount's
`aim_zoom`) the mouse turns the view by what the picture shows (2026-12-26). The way of the mouse
is first multiplied by `tan(half the field seen) / tan(half the plain aimed field)`
(`gamecraft_render::held::turn_share`), so a pixel of the mouse moves the middle of the picture by
the same share of the screen as aimed over plain sights: 0.12 degrees at 1x, 0.08 through 1.5x,
0.03 through 4x. `optic_sensitivity` is a factor over that, 1 when nobody chose. The slowing
comes in as the weapon comes to the eye, and the focus held through the sight narrows the picture
and slows the mouse with it. The hip, plain sights and the third person magnify nothing and are as
they were.

What the player carries and raises to look through (`held-weapon.md`, *Held view*) and the
first-person camera of a seat (`camera.md`, *A camera per seat*) count as a sight too when their
field is narrower than the plain aimed view: the same share, `optic_sensitivity` over it, coming
in as the view is raised, and all of it at the seat. Binoculars of 8 degrees over a view of 70
turn 0.014 degrees a pixel. A compass held up, a seat's wide view, and a seat's camera that looks
on from behind or stands fixed slow nothing.

### A game's own defaults

A pack may say what a setting is in its game until the player chooses (2026-12-26), in its
`pack.json`:

```json
"settings": {"optic_sensitivity": 0.8, "vsync": false}
```

It takes every setting of the second table, by name and with the values there, but `fov` and
`view`, which each world gives itself (`view.set`). A wrong name or value is refused when the pack
is read. A later pack in the load order has the last word on a setting, setting by setting. The
order is: what the command line asked for this run, what the player chose, what the packs say,
what the host says it is, the engine's own. A pack's default is no choice of the player's: it is
not written in the player's file, `ui.setting` with null returns to it, and another game does not
see it. An export carries it. A menu says whose the value is (`ui.md`).

Each language file names itself (`language.name`: English, Nederlands (België)); the menu's
list of languages shows those names, and a language without one its tag.

The file a host keeps is `gamecraft/settings.json` in the config folder, version 1, every
setting optional (left out is the default), the defaults removing the file:

```json
{
  "gamecraft_settings": 1,
  "lang": "nl-BE",
  "ui_scale": 1.25
}
```

The command line and the page's address lay over the file for that run only; the pause menu
changes the file (the host keeps them as it keeps the bindings). `--lang system` takes the
language back to the system's.

## The palettes

A widget's colour may name its **role** beside its raw colour (`"role": "foe"`): `friend`, `foe`,
`warning`, `objective` or `health`. Under the default palette every colour is the pack's own;
under another, the palette's colour for the role replaces it (with the pack's alpha), so a
player who cannot tell red from green still tells friend from foe. The built-in profile names
the roles of its widgets. A notice shown with a `role` (`message.show`, `design/hud.md`,
*Notices*) takes the palette's colour for the role under every palette, the default's too: a
warning is orange whatever the profile's own words are.

The palettes are chosen so that friend and foe, and warning and health, keep a contrast of at
least 3:1 (WCAG's, on the sRGB colours) under the colour-blindness each is made for, simulated
with the severity-1.0 matrices of Machado, Oliveira and Fernandes (2009) (`ATTRIBUTION.md`);
`gamecraft-project`'s tests check it. The high-contrast palette also gives the menus their
words (white), their dim words and their panel (near black); the colour-blind palettes leave the
menus' chrome to the packs.

| Palette | Friend | Foe | Warning | Health |
|---|---|---|---|---|
| default | light green | red | dark orange | lime |
| deuteranopia (no green) | blue | yellow | dark orange | cyan |
| protanopia (no red) | blue | yellow | orange | cyan |
| tritanopia (no blue) | yellow-green | purple | dark orange | yellow-green |
| high_contrast | yellow-green | red | yellow | dark green |

## The pause menu

The menu (`design/ui.md`) lists, in three columns: Resume, the HUD profiles and the languages
(the system's first, then the chosen one when it would fall off, then the others; as many rows as
the text size leaves room for, and the profiles give way entirely when fewer than three rows
remain); the text size, the colours (with a swatch of what the palette
makes of friend and foe) and reduced motion, each one row a click steps to the next choice of,
then the player's volumes (`menu.volume.*`), a slider a bus in the language in use too; the
controls, the refusal line and Quit. Its words are the engine's keys (`menu.*`,
`palette.*`) in the language in use; its rows grow with the text size. Every operation is a
`ui.act` op: `language`, `text_size`, `palette` and `reduce_motion` are `ui.setting`.

**The controls' labels are keys too**: every action the engine declares has `action.<id>` in
`en` and `nl-BE` (the English is the action's own label), and a menu's `bindings` list shows
the action under that key in the language in use. An action a pack declares keeps the label it
was declared with (its `label_key` is null). `locale.check` counts the `action.*` keys as used
when a menu shows the bindings.

## The commands

| Command | What |
|---|---|
| `locale.list` | the languages the packs and the engine give, how complete each is against `en`, the one in use and how it was chosen |
| `locale.get` | a key's text in a language with its arguments, how it was found, in every language, and the keys that fell back |
| `locale.check` | the keys of `en` a language lacks, the keys nothing uses, the placeholders that differ from `en`'s, each as a sentence |
| `ui.setting` | changes the language, the text size, the palette or reduced motion while the world runs |
| `ui.state`, `hud.state` | report the language, the settings, the engine's words for the screens by key, each widget's `text_key`, and each control's `label_key` |
| `project.open` | warns with `locale.check`'s sentences |

## What is left open

- Objectives' titles are the world's (hashed) and stay literal; the lines the window tells
  around them (`Objective done: {title}`) are by key.
- The font is egui's default, with the `default_fonts` feature: a language whose script it has
  no glyphs for (Arabic, Hebrew, most of Asia) shows squares. A pack font with its licence
  record is the next step, as `design/ui.md` says.
- No text is right-to-left yet: the layout does not mirror.

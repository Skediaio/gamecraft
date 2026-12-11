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

# A settings menu from nothing, in ten minutes

This page builds the settings menu of a game: tabs, a row per setting with its value beside it,
a line that says what the row you are on means, and the game's own colours. It is data alone: no
code, no build. Every file and every command on it is run by a test
(`crates/gamecraft-automation/tests/it/menu_guide.rs`), so what is here works as it stands.

All that a menu file can hold is in `docs/design/ui.md`, *Menus as data*.

## 1. A game to put it in (one minute)

A game is a folder with a manifest and a world. Skip this step when you have one.

`mygame/pack.json`:

```json gamecraft-file=pack.json
{"gamecraft_pack": 1, "id": "mygame", "name": "My game", "worlds": ["main"]}
```

`mygame/worlds/main/world.json`:

```json gamecraft-file=worlds/main/world.json
{"gamecraft_world": 1, "name": "Main"}
```

## 2. The menu (three minutes)

A menu is a file in `menus/`; its name is its id. A menu with the id `settings` takes the place
of the engine's own, so every Settings button there is opens yours.

`mygame/menus/settings.json`:

```json gamecraft-file=menus/settings.json
{
  "gamecraft_menu": 1,
  "id": "settings",
  "tabs": ["picture", "sound", "keys"],
  "style": "settings-look",
  "screens": [
    {
      "id": "picture",
      "title": {"key": "menu.settings"},
      "tab": {"key": "mygame.tab_picture"},
      "help": "foot",
      "columns": [{"items": [
        {"kind": "choice", "id": "text_size", "setting": "text_size",
         "text": {"key": "menu.text_size"}, "help": {"key": "mygame.help_text_size"}},
        {"kind": "choice", "id": "colours", "setting": "palette",
         "text": {"key": "menu.colours"}, "help": {"key": "mygame.help_colours"}},
        {"kind": "choice", "id": "motion", "setting": "reduce_motion",
         "text": {"key": "menu.reduce_motion"}, "help": {"key": "mygame.help_motion"}}
      ]}],
      "foot": {"items": [
        {"kind": "button", "id": "back", "text": {"key": "menu.back"}, "act": {"op": "back"}}
      ]}
    },
    {
      "id": "sound",
      "title": {"key": "menu.settings"},
      "tab": {"key": "mygame.tab_sound"},
      "help": "foot",
      "columns": [{"items": [
        {"kind": "slider", "id": "master", "bus": "master", "help": {"key": "mygame.help_master"}},
        {"kind": "slider", "id": "music", "bus": "music", "help": {"key": "mygame.help_music"}}
      ]}],
      "foot": {"items": [
        {"kind": "button", "id": "back", "text": {"key": "menu.back"}, "act": {"op": "back"}}
      ]}
    },
    {
      "id": "keys",
      "title": {"key": "menu.settings"},
      "tab": {"key": "mygame.tab_keys"},
      "columns": [{"items": [{"kind": "bindings", "id": "keys", "bound_only": true}]}],
      "foot": {"refusal": true, "items": [
        {"kind": "button", "id": "back", "text": {"key": "menu.back"}, "act": {"op": "back"}}
      ]}
    }
  ]
}
```

- `tabs` names the screens that are tabs, in order. They stand in one row under the title; the
  pointer, Q and E, Page Up and Page Down or the pad's shoulders go from one to the next.
  Escape leaves the menu from any of them.
- `help` on an item is what it means. `help` on a screen says where that is shown: `"foot"`, or
  `{"column": 1}` for the end of a column (counted from 0).
- Every word is a key of the language files, so the menu speaks every language you write one for.

The settings of the view, the mouse and the picture need no words of yours: name one, and the
engine has its name, its choices or its least and most, and keeps what the player picks
(`design/ui.md`, *The player's settings in a menu*, lists them):

```json
{"kind": "slider", "id": "fov", "setting": "fov"},
{"kind": "choice", "id": "vsync", "setting": "vsync", "unavailable": "disable"},
{"kind": "bindings", "id": "moving", "actions": [
  {"text": {"key": "mygame.walk"}, "actions": ["move_forward", "move_right"]}, "jump"]}
```

What the player's machine or browser cannot change is left out, or with `"unavailable":
"disable"` drawn dim with the reason. `actions` picks the controls a list shows, in your order;
several in one row show their keys together (W A S D).

## 3. The words (one minute)

`mygame/lang/en.json` (another language is another file beside it, `nl-BE.json`):

```json gamecraft-file=lang/en.json
{
  "gamecraft_lang": 1,
  "lang": "en",
  "messages": {
    "mygame.help_colours": "The colours that tell friend from foe.",
    "mygame.help_master": "Everything you hear, together.",
    "mygame.help_motion": "Leaves out what moves without need.",
    "mygame.help_music": "The music alone.",
    "mygame.help_text_size": "How large the words are. Press for the next size.",
    "mygame.tab_keys": "Keys",
    "mygame.tab_picture": "Picture",
    "mygame.tab_sound": "Sound"
  }
}
```

The keys that begin with `menu.` are the engine's: it has them in its own languages.

## 4. The look (three minutes)

A style is a file in the same folder; the menu names it with `style`. Call it `default` and
every menu of the game takes it.

`mygame/menus/settings-look.json`:

```json gamecraft-file=menus/settings-look.json
{
  "gamecraft_menu_style": 1,
  "id": "settings-look",
  "value_rows": true,
  "text": "#eef2f5", "dim": "#9aa7b2", "title": "#7fd1ff", "accent": "#7fd1ff",
  "panel": "#10202ce6", "backdrop": "#00000080", "confirm_panel": "#1a3040",
  "panel_rect": [0.2, 0.1, 0.6, 0.8],
  "button": {
    "fill": "#1a3040",
    "hover": "#7fd1ff", "text_hover": "#08202c",
    "selected_fill": "#bfe8ff", "text_selected": "#08202c"
  },
  "looks": {
    "tab": {"text": "#9aa7b2"},
    "tab_open": {"fill": "#1a3040", "text": "#7fd1ff"}
  }
}
```

- `value_rows` draws a setting as one row: its name at the left, its value at the right.
- `text_hover` and `text_selected` are the words under the pointer and on the row the keys are
  on: dark ones here, for the fill under them is light.

## 5. See it (two minutes)

Open the game in the window and the menu with it. **Leave the window open and edit the files**:
a change is on the screen within half a second. A file you broke leaves the menu as it was and
the window says, over the picture, which file and which field.

Or ask for it by command, as an agent does. The check says everything that is wrong, the state
is what a player sees, and the last lines walk through the menu:

```jsonl gamecraft-example
{"id": 1, "method": "engine.execute", "params": {"command": "project.open", "params": {"path": "mygame"}}}
{"id": 2, "method": "engine.execute", "params": {"command": "menu.check", "params": {"id": "settings"}}}
{"id": 3, "method": "engine.execute", "params": {"command": "ui.open", "params": {"menu": "settings"}}}
{"id": 4, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "nav", "dir": "down"}}}
{"id": 5, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "activate", "element": "text_size"}}}
{"id": 6, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "tab", "dir": "next"}}}
{"id": 7, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "volume", "bus": "music", "volume": 0.4}}}
{"id": 8, "method": "engine.execute", "params": {"command": "menu.reload", "params": {}}}
{"id": 9, "method": "engine.execute", "params": {"command": "ui.act", "params": {"op": "back"}}}
{"id": 10, "method": "engine.execute", "params": {"command": "ui.state", "params": {}}}
```

A picture of any screen in any state, without opening it:

```json
{"command": "view.render", "params": {"ui": "settings", "screen": "sound", "width": 1280, "height": 720, "path": "sound.png", "menu_state": {"selected": "music"}}}
```

Its answer's `problems` say what does not fit: a title or a tab that is cut, a help that is too
long, a value wider than its column. Look at the smallest and the largest text size (`ui.setting
{"ui_scale": 0.75}` and `1.5`) and at a wide picture before you call it done.

## A start menu, and Play again

A menu with the id `start` is the one a window opens a game on. Give it a condition and let its
Play end it: `"opens": {"var": "phase", "op": "==", "value": 0}` with
`"act": {"op": "command", "command": "var.set", "params": {"name": "phase", "value": 1}}`. The
simulation starts, then the command runs on it, so your rules that wait for `phase` hear it.

The game waits while the start menu is open, so no rule runs. When a row sets something else (the
weather) and a rule of yours sets `phase` for it, add `"move": true` to its `act`: one tick follows
the command, and the rule runs in it.

A `restart` begins again from the world's file. On a game-over screen, a pause menu or a second
main menu it does either of these:

```json
[
  {"kind": "button", "id": "again", "text": "Play again",
   "act": {"op": "restart", "then": [
     {"command": "var.set", "params": {"name": "phase", "value": 1}}]}},
  {"kind": "button", "id": "main", "text": "Quit to main menu", "act": {"op": "restart"}}
]
```

- **Play again** goes straight into play. The commands of `then` (at most 8, each one that changes
  the world) run on the new world before anything of it is shown, so the start menu is not seen,
  and your rules hear the change as they do after Play. `menu.check` checks them.
- **Quit to main menu** is the plain `restart`: `phase` is 0 in the world's file, so the start menu
  opens again.

A start menu without `opens`, whose Play is `{"op": "resume"}`, shows once, when a window opens the
game: every `restart` goes straight into play, and what must happen at the start waits for
`{"event": "start"}`. A host without a window does not open such a menu by itself.

**While the game starts** the window shows your loading screen, `loading/default.json` in the pack,
the same one as when the game opens (`docs/design/hud.md`, *A loading screen file*). There is
nothing to turn on. To say something else at a start, give a widget a `when` on `loading.stage_id`:
it is `start` while the rules that wait for the start run. Look at it without starting anything:
`view.render {"loading": {"stage": "start", "fraction": 0.4}}`.

A choice made in the start menu (a level, the weather) is the running game's, and a `restart`
forgets it, unless its `then` sets it again.

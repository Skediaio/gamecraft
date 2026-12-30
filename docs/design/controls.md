# Controls as data: actions, bindings, layered defaults

The controls are data. A person or an agent asks for an *action* by name (`jump`, `fire`,
`move_forward`, `stance_adjust`), and an *action map* says which device input does it: the
engine's built-in defaults, a pack's `controls.json`, and the user's own overrides, in that
order. The same commands read and change the map for the window, for the key-binding list of
its menus (`design/ui.md`, *Menus as data*), and for an agent. Decided 2026-11-28
(`decisions.md`, *Controls are data*).

## Actions

An action is a **button** (on or off: `jump`, `fire`), a **held axis** (a value from -1 to 1
while it is held: `move_forward`) or a **relative axis** (a change per event, added up between
two ticks: `look_x`, `stance_adjust`, `pace_adjust`). Each has a label, a group, and says who
acts on it: `input` (a field of `sim.input`) or `window` (the window itself: pause, restart,
the view, the pointer, the focus of the view). `input.actions` lists them all with their
bindings, and says how long a hold is (`hold_ms`).

The actions are the engine's, and the ones a controls file declares (*A pack's own
actions*): a pack or a user binds both, and a pack declares its own for what the engine has no
action for (the radio, the inventory, a gesture). An unknown name is an error that names the
nearest. The actions marked *not yet in `sim.input`* are in the map already and passed to
`sim.input` only once the engine lists the field; until then the engine does not know them,
and nothing else moves.

**From the actions to the simulation's fields.** The simulation's input has fields of its own
for most actions (`forward`, `run`, `fire`, `aiming`, ...), and the window turns the stance, the
lean and the free look into theirs (`gamecraft-app`'s `input.rs`): crouch and prone name the
stance (`stance`: `crouch`, `prone`, `stand` once both are let go; prone while both are held)
in the one record after they changed; a press of `jump` while crouch or prone is on names the
stance `stand` in that record and is no jump (the character straightens up; a toggled crouch
or prone is turned off with it, so one press crouches again; the key held on says no jump
until it is let go); a press of `stance_up` or `stance_down` and every whole
notch of `stance_adjust` are a stance step (`stance_adjust`: one notch a tick, however many
were asked for at once, the rest follow in the ticks after); every whole step of `pace_adjust`
is a pace step, the same way (`pace_adjust`: `design/stance.md`, *The pace*); `lean_left`, `lean_right` and
`lean_adjust` lean on (`lean_adjust`: -1 left, 1 right, 0 back to the lean set); while
`free_look` is held the look turns the head (`head_yaw_deg`, `head_pitch_deg`), not the body,
and the view follows the head. The aim button is one button with two actions: a *click*
toggles `aiming` (on the release of a short press) and *holding* it is the window's `focus`
(*A click and a hold on one button*). What a tap or a long press asked of the stance stands:
the tick that sees a tap shorter than a tick, or a long press that fired, names the stance
once, and the ticks after do not ask what the other buttons name (2026-12-01, from a play
test: holding the crouch key past the long press's time asked prone, and the tick after asked
the crouch back). `vault` is a tap of one tick in the record's `extra` (as
`reload` is held there) and goes with a record when the engine's `sim.input` lists the field
(it does: `design/vault.md`). These go with a record only when the engine's `sim.input` lists
the field. `raise_held` is the window's own: whether it is on is read every frame
(`Controls::held`), and while it is the record carries no `fire`, no `aiming` and no `run`
(`design/held-weapon.md`, *Held view*); with a weapon in the hands and no view item it is a
press of the record's `extra` instead, and the simulation lowers the weapon on a toggle
(`held-weapon.md`, *Lowered on a toggle*). `map`, `map_tool` and `map_erase` are the map
screen's (`design/map.md`): the window's own, and while the screen is open the record carries
no `fire`, no `aiming` and no `run` either. The weapon presses (*Carried weapons*) are a field
of the record's own too: one `weapon` ask a tick, a slot's press first.

**The camera says how much of the look is taken** (`design/camera.md`, *Look*;
`decisions.md`, 2026-12-06). `look_x`, `look_y` and `free_look` stay bound as the engine binds
them; a camera the world places (`fixed`, `follow`, `top_down`) takes none of the look unless
its block opts it in, and a player rig takes every look unless it opts out. What the camera
does not take reaches no view, no body, no head and no aim, the pointer is not locked for it,
and a menu's list leaves it out. A pack no longer unbinds the three to keep its view still.

| Action | Kind | Acts on | Group | Default bindings |
|---|---|---|---|---|
| `move_forward` | held axis | `sim.input` (`forward`) | Movement | `KeyW` +1, `KeyS` -1, `PadLeftStickY` +1 |
| `move_right` | held axis | `sim.input` (`right`) | Movement | `KeyD` +1, `KeyA` -1, `PadLeftStickX` +1 |
| `run` | button | `sim.input` (`run`) | Movement | `ShiftLeft`, `ShiftRight`, `PadLeftThumb` |
| `jump` | button | `sim.input` (`jump`) | Movement | `Space`, `PadSouth`; pressed while crouch or prone is on it stands the character up instead |
| `vault` | button | `sim.input` (`vault`) | Movement | `KeyV` |
| `crouch` | button | `sim.input` (`stance`) | Movement | none |
| `prone` | button | `sim.input` (`stance`) | Movement | none |
| `stance_cycle` | button | `sim.input` (`stance`) | Movement | none; one key handles taps and holds |
| `stance_up` | button | `sim.input` (`stance_adjust`) | Movement | none |
| `stance_down` | button | `sim.input` (`stance_adjust`) | Movement | none |
| `stance_adjust` | relative axis | `sim.input` (`stance_adjust`) | Movement | none |
| `pace_adjust` | relative axis | `sim.input` (`pace_adjust`) | Movement | `WheelUp` 1, `WheelDown` -1 |
| `lean_left` | button | `sim.input` (`lean_adjust`) | Movement | none |
| `lean_right` | button | `sim.input` (`lean_adjust`) | Movement | none |
| `lean_adjust` | held axis | `sim.input` (`lean_adjust`) | Movement | none |
| `fire` | button | `sim.input` (`fire`) | Combat | `MouseLeft`, `PadRightTrigger2` |
| `aim` | button | `sim.input` (`aiming`) | Combat | `MouseRight` click, `PadLeftTrigger2` |
| `focus` | button | window (the view's field of view and the steadiness of what it holds, `held-weapon.md`) | Combat | `MouseRight` hold |
| `raise_held` | button | window (the held view: `design/held-weapon.md`, *Held view*) and the simulation (the weapon lowered on a toggle: *Lowered on a toggle*) | Combat | `KeyB`, `PadNorth`; a `toggle` where a pack or the user binds it so |
| `reload` | button | not yet in `sim.input` | Combat | none |
| `fire_mode` | button | `sim.input` (`fire_mode`): a press steps the launcher's fire mode to the next it declares, around to the first (`ballistics.md`, *Fire modes and zeroes*); a launcher without modes changes nothing | Combat | none |
| `zero_up`, `zero_down` | button | `sim.input` (`zero_adjust`: 1 further, -1 nearer): one setting a tick while on, through the launcher's `zeros_m` (`ballistics.md`) | Combat | none |
| `hold_breath` | button | `sim.input` (`hold_breath`): held, the aim steadies while it aims for a limit, then sways worse until the breath is back (`ballistics.md`, *Hold breath*) | Combat | none |
| `flashlight` | button | `sim.input` (`flashlight`): a press switches the `light` the character carries on or off (*The flashlight*) | Combat | `KeyL` |
| `weapon_switch` | button | `sim.input`: a press draws the next weapon the character carries, around to the first: `weapon: "next"` for a `weapons` component, `weapon_switch` for a character whose `container` has weapon slots (*Carried weapons*) | Combat | `KeyQ` |
| `weapon_previous` | button | `sim.input`: the weapon before this one (`weapon: "previous"`, around to the last) for a `weapons` component; the one held before the last switch (`weapon_previous`) for a character with weapon slots (*Carried weapons*) | Combat | none |
| `weapon_slot_1` … `weapon_slot_8` | button | `sim.input`: the weapon of that slot: `weapon` (the slot's index, 0 to 7) for a `weapons` component, `weapon_slot` (the slot's key, 1 to 8) for a character with weapon slots (*Carried weapons*) | Combat | `Digit1` … `Digit8` |
| `look_x` | relative axis (pixels right) | `sim.input` (`yaw_deg`) | View | `MouseX` 1, `PadRightStickX` 1 |
| `look_y` | relative axis (pixels down) | `sim.input` (`pitch_deg`) | View | `MouseY` 1, `PadRightStickY` 1 |
| `free_look` | button | `sim.input` (`head_yaw_deg`, `head_pitch_deg`) | View | `AltLeft` hold, `AltLeft` double tap, `AltRight` hold, `AltRight` double tap |
| `toggle_view` | button | window | View | `F1`, `PadSelect` |
| `grab` | button | `sim.input` (`grab`) | Interface | `KeyO`, `PadDpadUp` (since 2026-12-29: takes hold of the nearest body that is down within reach and in front of the character, or lets go of the one it drags; `design/physics.md`, *Dragging a body*) |
| `interact` | button | `sim.input` (`interact`) | Interface | `KeyE`, `KeyF` (since 2026-12-08: gets in and out of a vehicle), `PadWest` |
| `pause` | button | window | Interface | `KeyP`, `PadStart` |
| `map` | button | window (the map screen: `design/map.md`) | Interface | `KeyM`, `PadEast` |
| `map_tool` | button | window (while the map is open, its next tool; silent otherwise: `design/map.md`, *The tools*) | Interface | `Tab`, `PadDpadRight` |
| `map_erase` | button | window (while the map is open, its last line or marker: `design/map.md`, *The tools*) | Interface | `Delete`, `PadDpadLeft` |
| `check_magazine` | button | window (feels the magazine's weight: `hud.check`, the HUD's `weapon.checking` and `weapon.recent` for 3 seconds: `design/hud.md`) | Combat | none by default (a pack or the player binds it) |
| `inventory` | button | window (opens and closes the inventory screen: `ui.open`, `ui.close`, `design/ui.md`) | Interface | none by default |
| `menu_tab_prev`, `menu_tab_next` | button | window (in an open menu with tabs: the tab before, the next one; `ui.act tab`; in no conflict with the game's use of the key, and listed where a menu has tabs; 2026-12-23) | Interface | `KeyQ`, `PageUp`, `PadLeftTrigger`; `KeyE`, `PageDown`, `PadRightTrigger` |
| `inventory_take` | button | window (on the inventory screen: the item under the pointer into the own pane) | Interface | none by default |
| `inventory_take_all` | button | window (on the inventory screen: everything of the other pane) | Interface | none by default |
| `inventory_drop` | button | window (on the inventory screen: the item under the pointer onto the ground) | Interface | none by default |
| `inventory_fold` | button | window (on the inventory screen: the container under the pointer unfolds, or folds again; `ui.act fold`; the right mouse button does the same) | Interface | none by default |
| `inventory_split` | button | window (on the inventory screen: the stack under the pointer opens the count entry of a split at half of it, and with the entry open the split is made; `ui.act split`; the left mouse button with Shift held opens the entry too; 2026-12-08) | Interface | none by default |
| `mute` | button | window (the sound of what the listener hears, `sound.md`) | Interface | `ctrl+KeyM` (the plain `KeyM` is the map's; a binding with its modifier wins) |
| `quick_save` | button | window | Interface | `F5` |
| `quick_load` | button | window | Interface | `F9` |
| `restart` | button | window | Interface | `F6` |
| `release` | button | window | Interface | `Escape` |
| `game_master` | button | window (the game master's mode) | Game master | none; `F10` while the mode is on |
| `gm_up`, `gm_down` | button | window (the game master's mode) | Game master | none; `KeyE`, `KeyQ` while the mode is on |
| `gm_hold`, `gm_patrol`, `gm_formation` | button | window (the game master's mode) | Game master | none; `KeyH`, `KeyT`, `KeyF` while the mode is on |
| `gm_take_over` | button | window (the game master's mode) | Game master | none; `KeyG` while the mode is on |
| `gm_delete` | button | window (the game master's mode) | Game master | none; `Delete` while the mode is on |
| `gm_place`, `gm_rotate`, `gm_confirm` | button | window (the game master's mode) | Game master | none; `Tab`, `KeyR`, `Enter` and `NumpadEnter` while the mode is on |
| `gm_duplicate`, `gm_undo`, `gm_redo` | button | window (the game master's mode) | Game master | none; `ctrl+KeyD`, `KeyZ`, `KeyY` while the mode is on (`KeyC` is `gm_group`'s) |
| `gm_list_up`, `gm_list_down`, `gm_erase` | button | window (the game master's mode) | Game master | none; `ArrowUp`, `ArrowDown`, `Backspace` while the mode is on |
| `gm_panel`, `gm_less`, `gm_more`, `gm_group` | button | window (the game master's mode) | Game master | none; `KeyI`, `ArrowLeft`, `ArrowRight`, `KeyC` while the mode is on |
| `gm_help` | button | window (the game master's mode: the keys panel, every action of the mode and its key, `design/game-master-ui.md`, *On demand*; a click on the chips' last chip opens it too) | Game master | none by default (2026-12-18; a pack or the player binds it) |
| `gm_badges` | button | window (the game master's mode: show or hide the badges over the characters, `design/game-master-ui.md`, §2; the chips' `badges` chip does the same) | Game master | none by default (2026-12-11; a pack or the player binds it) |
| `gm_panel_inspector`, `gm_panel_world`, `gm_panel_sides` | button | window (the game master's mode: one panel of the left, open or closed, as a click on its segment of the panel's head does; `design/game-master-ui.md`, §4) | Game master | none by default (2026-12-19; a pack or the player binds them) |
| `throttle` | held axis | `sim.input` (`throttle`), while the character sits in a driver's seat (*Driving*) | Vehicles | none; `KeyW` +1, `KeyS` -1, `PadLeftStickY` +1 while the mode is on |
| `steer` | held axis | `sim.input` (`steer`), while the character sits in a driver's seat (*Driving*) | Vehicles | none; `KeyA` +1, `KeyD` -1, `PadLeftStickX` -1 while the mode is on |
| `brake` | held axis | `sim.input` (`brake`), while the character sits in a driver's seat (*Driving*) | Vehicles | none; `KeyS` +1 (the back pedal, since 2026-12-08), `PadSouth` +1, `PadLeftStickY` -1 while the mode is on |
| `seat_next`, `seat_previous` | button | `sim.input` (`seat_next`, `seat_previous`), while the character sits in any seat | Vehicles | none; `KeyR`, `KeyT` while the mode is on (since 2026-12-08) |

The defaults are the window's keys of before, unchanged, and one binding added 2026-11-30 to
an input nothing was on: the plain wheel steps the walking pace (`pace_adjust`). So nothing
moves for anybody who never turns the wheel while walking; a pack or a user who wants the plain
wheel for something else (reload) takes the pace off it (`input.unbind {action:
"pace_adjust"}`) or binds the pace elsewhere. Until then a pack's binding and the pace both act and
`input.conflicts` reports the two; a user's takes the notch from the pace. The driving keys are the same keys again, but bound only while the
character sits in a seat (*Driving*).

### A mode's layer

A mode of the window that a world turns on (the game master's, `gamecraft-gm`, with the `view`
rule's `game_master`) brings its own bindings, as a fourth layer **between a pack's and the
defaults**: `ActionMap::set_mode` installs it while the rule is on and takes it off when the rule
goes off, so a world without the mode binds nothing of its keys (`input.actions` lists its
actions, bound to nothing). A pack's `controls.json` and the user's overrides sit over it as
over the defaults, so a game and a player rebind the mode's keys like any other. The mode's
actions are the engine's (the table above, group *game master*), output `window`: the window
hands what fired of them to the mode (`Controls::take_mode_fired`) and reads their held levels
itself (`gm_up`, `gm_down`: `Controls::held`). The free camera's flight is not bound there: it
reuses `move_forward`, `move_right` and `run`. `KeyE` is `interact` by default, so with the mode
on `input.conflicts` reports the two: both act, and nothing comes of `interact` while the
window's own character stands parked. A mode installed again keeps its place among others; of two
modes that bind the same action, the one installed later gives its list.


### Driving

A character seated in a vehicle (`vehicle.enter`; `design/physics.md`, *Seats*) drives with
the walking keys: the window installs the **driving mode's layer**
(`gamecraft_engine::controls::install_driving`) in the host's map when the character it plays
sits down in any seat and takes it off when it gets out, a mode like the game master's (a
fourth layer between a pack's and the defaults, so a game and a player rebind it like any
other). The layer binds the actions of the group *vehicles*, which the defaults leave unbound:
`throttle` (W +1 and S -1, the pad's left stick +1), `steer` (A +1, D -1, the pad's left stick
-1: left is +1, as `steer` counts), `brake` (S +1, the pad's south button and its left stick
back +1) and, for a car with a drivetrain (`design/vehicle-dynamics.md`, *Step 3*), `handbrake`
(Space +1, the pad's right stick pressed +1), `clutch` (X +1), `gear_up` (Arrow Up, the pad's
cross up) and `gear_down` (Arrow Down, the pad's cross down), once a press each, and `diff_lock`
(G), a toggle once a press. Two buttons change seats from any seat: `seat_next` (R) and
`seat_previous` (T), once a press. Getting in and out is `interact`: E, F or the pad's west
button, the same key that acts on foot.

**The back pedal (2026-12-08).** S is the brake and the reverse in one key: the window sends
it as `brake` 1 with `throttle` -1, and the simulation keeps the brake above 0.5 m/s and the
reverse throttle under it (`PEDAL_STOP_MPS`; `design/physics.md`, *Seats*). So S stops the car
and backs it once it stands, and W with S sends no throttle and the brake. (Until 2026-12-08 S
was the reverse alone, Space the brake and H the handbrake, the layer came only in a driver's
seat, and `interact` was E.)

The three pedals are sent with every record while the character sits in a driver's seat, zeros
included (`sim.input` holds what it was given), and nothing of them is sent on foot; the
simulation lets them go when the character gets out. The seat buttons go with every record
while it sits in any seat. The rest go with every record that lists them, as the extra actions
do: off, they are nothing, so they reach a car without a drivetrain or with a gearbox that
shifts by itself without harm, and on, the simulation refuses them, by name, for a vehicle
without what they need. The clutch and the lock have no pad button by default: a pack or a
player binds them where its cars need them. A character in a passenger's seat is given none of
the pedals: the simulation refuses them, by name, for one on foot or in another seat.

On foot the three actions are bound to nothing, so `input.conflicts` is quiet; while the mode is
on it reports the walking keys shared, as it does for the game master's `KeyE`: both act, and
nothing comes of walking while the character sits. A pack or a player who wants other keys
binds `throttle`, `steer`, `brake` or a seat button in the usual layers, over the mode's. With
the game master's mode on at the same time, F, R and T are its keys too (`gm_formation`,
`gm_rotate`, `gm_patrol`), as E has been: both act, and nothing comes of them while the
window's own character stands parked.

The view turns with the seat. While the character drives the body's facing is the seat's (the
window keeps `yaw_deg` at the pose the simulation gives the seated character each frame), the
mouse turns the head apart from it as far round as it likes (`head_yaw_deg` goes to the
simulation within its limits; the view turns the whole way), and the tilt stays the aim's. The
seated player's camera is the seat's (`design/camera.md`, *A camera per seat*): in the first
person the seat's `eye`, in the third an orbit around the vehicle. `interact` gets the seated
character out, as it got it in.

## Inputs

A device input is named as a file names it, the same whoever reads the key:

- **Keys** by their physical name, as winit names them: `KeyW`, `Digit1`, `F1`, `ShiftLeft`,
  `Space`, `Escape`, `ArrowUp`, `NumpadAdd`. Physical, so a keyboard layout never changes
  what a key does. An unknown name is an error with the nearest one.
- **The mouse**: `MouseLeft`, `MouseRight`, `MouseMiddle`, `MouseBack`, `MouseForward`, the
  wheel's notches `WheelUp` and `WheelDown`, and its motion `MouseX`, `MouseY` (pixels, right
  and down positive).
- **A gamepad** (gilrs's names): `PadSouth`, `PadEast`, `PadNorth`, `PadWest`, `PadSelect`,
  `PadStart`, `PadMode`, `PadLeftThumb`, `PadRightThumb`, the bumpers `PadLeftTrigger` and
  `PadRightTrigger`, the triggers `PadLeftTrigger2` and `PadRightTrigger2` (pressed past a
  threshold), the direction pad `PadDpadUp` to `PadDpadRight`, and the sticks `PadLeftStickX`,
  `PadLeftStickY`, `PadRightStickX`, `PadRightStickY` (-1 to 1, right and up positive).

## Bindings

A binding is an input, the modifiers it wants, a trigger and, for an axis, a scale:

- **Modifiers**: `ctrl`, `shift`, `alt` (either key). A binding with modifiers wins over the
  same input without them, so where a pack binds Ctrl and the wheel to `stance_adjust` (the
  example below), that notch is the stance's alone and the pace's plain-wheel binding hears
  nothing of it. A binding's modifiers must all be held; extra ones held do it no harm (Shift+W
  still walks). The release of a key goes to the binding that won its press,
  whatever is held by then.
- **Triggers** (buttons only): `press` (the default, in a file and for a binding a command adds:
  on while held, fires when pressed), `release` (fires when let go), `hold` (on from 200 ms after
  the press until it is let go; a
  shorter tap does nothing), `click` (a press let go within those 200 ms flips it on or off,
  on its release; a longer press is no click: it is a `hold`'s), `toggle` (each press flips it
  on or off), `double_tap` (two presses within 300 ms flip it on or off), `long_press` (fires
  once after 500 ms, for one tick, held on or not), `tap` (fires once, on the release, when
  the press was let go within those 200 ms; a longer press is no tap and does nothing). The
  200 ms of the `hold`, the `click` and the `tap` is the map's `hold_ms` (*The file*): one
  number, so that every press is one of them.
  What a `click`, a `toggle` or a `double_tap` latched stays on until the next such press
  flips it off; `release_all` (the window lost the focus) lets a latch go too.
- **Scale** (axes only): what the binding adds. A key gives -1 or +1, a stick its deflection
  times the scale, the wheel one step per notch, the mouse its pixels. A relative axis takes
  the wheel, the mouse's motion and a stick; a held axis takes keys and sticks; a button takes
  keys, mouse buttons, the wheel and pad buttons.

A button that turns on is *tapped* until the next tick, so a tap shorter than a tick (at 60
ticks per second) still reaches one, for the actions a tap must do (`jump`, `interact`,
`reload`, the stance and leaning); what is held follows the key at once (`run`, and `fire` but
for a click shorter than a frame, below). A held axis is what is held: a tap of a walking key
moves nothing. The last device used owns a group's held axes: a stick moved off centre takes the
walking axes from the keys, a walking key pressed takes them back, and a stick at rest leaves
them to the keys.

**A press lasts as long as it lasted, not as many frames.** The time of a tap, a hold, a double
tap, a long press and a double click is the events' own, from the window; the simulation still
hears of the controls once a tick, as data. Three rules (2026-12-24, from a play test at 7 to 10
frames a second, where short taps of the stance key lay the character down):

- An event with a time of its own is placed at that time: a gamepad's natively, and a key's or
  a mouse button's on a page (a page's gamepad is read once a frame and has none). A hold that began and ended within one slow frame still acts.
- A desktop window gives its keys and mouse buttons no time, and hands over what came during a
  frame once that frame is done. Such an event happened somewhere between that frame's start and
  its end, and what is measured from it is **the shortest it can have been**: a tap is never taken
  for a hold, and a hold turns on up to a frame later than the key was down for it.
- A press and its release within one frame are both seen, in their order. `fire` follows the key,
  and a click of it that no tick saw held still fires its shot on the next one; a click made on a
  menu, the map or the inventory, or while the game is paused, does not.

**A key does what the player chose for it** (2026-12-25, from a play test: a pack cycled the
stance with C, the player chose C to crouch, and the two undid each other). Where one press would
act on two actions, a binding of a pack, a mode or the engine **gives way** to one the player made:
it does nothing, `input.actions` lists it under `gave_way` with the action it went to, the menu's
list says "C went to: Crouch", and it is back as soon as the player's is reset or moved. Nothing is
written over, and a player's file from before is read by the same rule. What counts:

- **A choice** is a binding of the user's layer that the layers below do not give that action
  already: the first change to an action copies the list below it, and nobody chose those keys.
- **Both keep it** where the player says so: `"shared": true` in the player's binding, what "Keep
  both" in the menu writes (*The file*).
- Only within one part of the game. Driving (`vehicles`) and the game master's mode are parts of
  their own: a crouch on Space takes the jump, and leaves the handbrake.
- Two of the player's own choices, or two of a pack's, do not give way to each other.

The two actions of a press that are left on one input with the same modifiers **both act** when it
is pressed: `input.conflicts` reports it, and nothing is overwritten. Two bindings of one action
on one input (`AltLeft` hold and `AltLeft` double tap) are not a conflict, and neither is a
`click` of one action beside a `hold` of another on one input: a press is one or the other,
never both (*A click and a hold on one button*). A third action on a plain press of the same
input is a conflict with each of the two, and is reported with both.

### A click and a hold on one button

One button can do two things, by time: the engine's own aim button does (2026-12-01, from a
play test; `decisions.md`). By default the right mouse button is bound twice: `aim` with the
`click` trigger and `focus` with the `hold` trigger.

1. **A click** (pressed and let go within `hold_ms`, 200 ms by default) toggles the aim: the
   character aims down its sights from the **release** of the press, until a second click. The
   press alone does nothing, so a press that will be a hold never toggles.
2. **A hold** (still down at `hold_ms`) is the window's `focus` action: on from that moment
   until the release. The view's field of view eases to the focus's share of it and back, and
   the weapon's sway is steadied (`held-weapon.md`, *Focus*); the aim is never toggled by it,
   and the simulation hears nothing of it: the record's `aiming` is the toggled state, and
   `focus` has no field of `sim.input`.

The pad's left trigger stays a plain `press`: it aims while it is held, as before, and
focuses nothing; a pack or a player binds `focus` where they want it on a pad (a bumper, or
the trigger's own hold).

The threshold is one number for both triggers, `hold_ms`, so that every press is exactly one
of the two: a controls file says it (`"hold_ms": 200`) and the layers stack as for an action,
the user's over a pack's over the defaults.

**One key for stance.** A pack can bind `"stance_cycle": ["KeyC"]` (a button with the
plain `press` trigger). It uses the same `hold_ms`: a tap from standing or prone asks for
crouch, a tap from crouch asks for stand; a hold from standing or crouch asks for prone,
and a hold from prone asks for stand. A tap acts on release, a hold at the threshold, and
neither is undone on release. The requested stance, not the body's interpolated posture,
determines the next transition. The default bindings are unchanged.

**The latch.** What a `click` toggled on stays on: the simulation keeps `aiming` until a
second click, a `restart`, or the window losing the focus (`release_all`). While the game
master's camera has the mouse a click of the right button orders and selects, and does not
latch the aim: the window lets that latch go there. When the map moves (`input.bind`,
`input.unbind`, `input.reset`) the resolver starts over, as for every latch: what was
latched is let go, a key held stays held.

**What a tap or a long press asked stands.** The same rule for the stance: a tap of a crouch
key shorter than a tick reaches one tick (as ever), and the stance it named stands; a
`long_press` fires once, and the stance it named stands after it, though the crouch key that
was held with it is still held: the window names the stance when the buttons change, and a
tap or a pulse that is over is not a change. Before 2026-12-01 the tick after a long press
asked the other buttons' stance back (holding the crouch key past the threshold asked prone
and the character sprang back to the crouch one tick later, from a play test).

## The layers

For each action, the top layer that has it gives its **whole list** of bindings:

1. **The defaults** of the engine (the table above).
2. **A pack's `controls.json`**: a game sets its own (R reloads, Ctrl and the wheel
   adjust the stance, Q and E lean; a pack that wants the plain wheel unbinds `pace_adjust`
   from it). When a project is opened (`project.open`) or a world file
   with a pack (`file.open`: the pack the open names, the one above the file, or the host's
   own, a command line's `--pack DIR`), the `controls.json` of every pack in load order is
   read; a later pack's list of an action replaces an earlier one's. A world file without a
   pack has none of them. A file with an error adds nothing and is
   a warning in the answer that names the pack and the entry.
3. **The user's own overrides**: what `input.bind`, `input.unbind` and `input.reset` change.
   The first time an action is touched, its list starts as a copy of the one below, so binding
   one key moves nothing else; `input.reset` gives the action back to the layers below. A list
   the user touched is theirs as a whole: a later pack that changes it does not reach them for
   that action until they reset it.

Natively the window keeps the user's layer in the config folder:
`$XDG_CONFIG_HOME/gamecraft/controls.json` (else `$HOME/.config/...`; `%APPDATA%\gamecraft\`
on Windows). In the browser the page keeps it in its local storage, under
`gamecraft.controls`. A file that cannot be used is told once, and the defaults stand for it.

## The file

A controls file (a pack's or the user's) is JSON with a stable order, so it diffs clean:

```json
{
  "gamecraft_controls": 1,
  "hold_ms": 200,
  "bindings": {
    "reload": ["KeyR"],
    "stance_adjust": ["ctrl+WheelUp", {"input": "WheelDown", "modifiers": ["ctrl"], "scale": -1}],
    "lean_left": [{"input": "KeyQ", "trigger": "hold"}],
    "aim": [{"input": "MouseRight", "trigger": "click"}, "PadLeftTrigger2"],
    "focus": [{"input": "MouseRight", "trigger": "hold"}, {"input": "PadLeftTrigger", "trigger": "hold"}],
    "interact": [],
    "pace_adjust": []
  }
}
```

(That pack lets Ctrl and the wheel adjust the stance and takes the pace off the plain wheel:
`[]` binds an action to nothing. With the pace still on it, a `reload` bound to `WheelUp` would
both reload and step the pace.)
- `gamecraft_controls` is the version of the file (1).
- `hold_ms` (left out: 200) is how long a press must last to be a `hold`, and past which it is
  no `click`: a number of milliseconds above 0 and at most 5000. It is written only when a
  layer says it, and the top layer that says it gives it. A file with it and no binding is a
  layer too.
- `bindings` is by action; each is a list of bindings, and `[]` binds an action to nothing.
- A binding is the **short form**, a string whose last item is the input and the ones before it
  are modifiers (`KeyR`, `ctrl+WheelUp`), or an **object** `{input, modifiers: [names],
  trigger, scale, shared}` with what differs from a plain press (`shared` says something in the
  player's own file alone: the key stays the other action's too). A file is written in the short form
  wherever it can be.

Every entry is checked before anything is taken from a file; an error names it:
`bindings.jump[1]: unknown input \`Spce\`; did you mean \`Space\`?`,
`bindings.jmp: unknown action \`jmp\`; did you mean \`jump\`?`,
`bindings.crouch[0]: \`trigger\` \`tap\` is not known; did you mean \`double_tap\`?`,
`\`hold_ms\` is 0, not a number of milliseconds above 0 and at most 5000`.

## The commands

`input.actions`, `input.bind {action, binding, replace?}`, `input.unbind {action, binding?}`,
`input.reset {action?}` and `input.conflicts` are host commands (`control-protocol.md`, *The
host's commands*): the map is the host's, not the document's, so it is never written into a
world, never hashed and never in a journal. `input.actions` says the hold's time too
(`hold_ms`) and the rules that hold (`rules`); no command changes it yet: a file does, and no menu either. An agent
drives them over a window's control
channel (`gamecraft --stdin` or `--control`), and the window's keys follow at once. In the
browser the page keeps the map it is given: rebinding there through the menu is not tried
yet. The window's menu changes the map only through `input.bind` and `input.unbind`. It names the
other actions of a key it is given and asks whether both keep it, and its list marks every pair
`input.conflicts` lists but those a mode makes with the engine's own keys (`design/ui.md`, *A key another action has is asked about*).

**A pick keeps the way** (2026-12-27). A key picked for an action in the controls list is
`input.bind {action, binding: key, replace: "device"}`, a pick: a binding that names no trigger
and the action's only one on its own device. Such a binding keeps the trigger the action had:
that of its binding on the same device as the picked key (the way it acts there), else that of
its first binding, else a press, for an action that was bound to nothing. **The pick changes the
key, never the trigger.**
A crouch that toggles on C and on the pad's north button, as Courier's does, toggles still on V
and on the pad's button picked for it; `aim`, a click on the mouse and a press on the pad,
stays a click under the mouse button picked for it and a press under the pad's. What a person
or a pack writes out in full still wins: a binding that names a trigger, `press` included, gets
it, with `replace` true or added, and one added, or made the only one with `replace: true`, that
names none is a plain press. A file is read as it was written, always: the plain binding the
list wrote for a toggle action before this day is a press still, for that is what the player
saved.

**A pick keeps the other device's keys** (2026-12-27). **A key picked for one device leaves the
others alone.** The keyboard and the mouse are one pair of hands (a player has both on the desk:
`fire` on MouseLeft picked to a key must not stay on the mouse too), the pad is the other. A pick
replaces the bindings of the picked key's own hands, and every binding of the other hands stands,
to the letter and in its place: who picks V for a crouch that was on C and on the pad's north
button has V and the north button; who then picks the pad's Mode button has V and Mode. The
picked key takes the place of the first binding it replaced, so the row keeps its order, and
picking the key an action has already leaves the row as it was. Two keys on one device
(`interact` on E and F) are both replaced, as a player who gives Interact one key means. A
trigger or a scale the binding names wins; one it does not name is kept from the action.

**On an axis a pick replaces what is of its own shape** (held or relative). An input that gives
one side (a key, a button, a wheel notch) and one that gives both (a stick, the mouse's motion)
do not replace each other: a pad button picked for walking is added beside the left stick, and
the stick stands, so backward on the pad stays; a key picked for the look is added beside the
mouse's motion, and the player can still turn. A stick picked replaces the stick of its hands
and leaves the keys. A key takes the axis's "on" side (+1) when the binding names no scale, and
replaces the keys of that side on its own hands: W picked away leaves S. **A key of the other
side, picked, swaps the two**: S picked for walking forward becomes +1 and W becomes -1, each
in its place, so no side is ever left without a key and the character walks. So after any pick
every side an axis had still has an input on the same hands. **The command keeps its words**:
`replace: true` is still the action's *only* binding, on every device, as written; the list sends
`replace: "device"` for a pick, and both end in the same place (`ActionMap::pick`), so a command
and the list cannot drift apart.

**The wheel has no length** (2026-12-27). A notch is a press and a release at one instant
(`Resolver::wheel`). Through the resolver a `press` is on for a tick, a `release` and a `tap`
fire once, a `click` and a `toggle` flip on every notch and a `double_tap` on the second notch
within its time; a `hold` and a `long_press` need the key to stay down and never act. So a way
of a hold or a long press, kept on the wheel, would be a key that does nothing: picked on the
wheel it becomes what a notch can do, a `toggle` where the action has a way that stays on (a
`click`, a `toggle` or a `double_tap` among its bindings, as `free_look` has), else a `press`.
`focus` (a hold) is fired once by a notch; `free_look` (a hold and a double tap) is toggled by
one. A way that acts on a notch stays as it is: `aim` keeps its click on the wheel too.

### A pack's own actions

A game's layout needs about twenty actions the engine has none for (radio, voice, inventory,
inspect weapon, low ready, melee, a grenade, a watch, ...). The engine's answer is the one
other engines give: **a controls file declares its own actions, and the few with engine meaning
are engine actions** (the table above). A declaration lives under `actions` in a pack's
`controls.json` (or the user's), with its bindings:

```json
{
  "gamecraft_controls": 1,
  "actions": [
    {"name": "radio_talk", "kind": "button", "label": "Talk on the radio", "group": "equipment",
     "bindings": [{"input": "KeyT"}]},
    {"name": "lean_axis", "kind": "axis", "label": "Lean", "bindings": [{"input": "PadLeftStickX"}]},
    {"name": "map_zoom", "kind": "relative", "label": "Zoom the map",
     "bindings": [{"input": "WheelUp"}]}
  ],
  "bindings": {"reload": ["KeyR"]}
}
```

- `name` is the action's name everywhere: in `bindings`, in the input record (`actions`), in
  an `action` event and in an expression. 1 to 64 characters, a lowercase letter, then lowercase
  letters, digits and `_`. **Never an engine action's id**: a file that declares `jump` again is
  refused (`actions[0].name` is `jump`: an engine action, which a file cannot declare again),
  so a pack can never shadow the engine. A name declared twice in one file is refused too.
- `kind` is `button`, `axis` (held: -1 to 1) or `relative` (a change per event); a bad kind is
  refused naming `actions[i].kind`. `label` is 1 to 64 characters. `group` is one of the
  engine's by name (`movement`, `combat`, ...) or the pack's own (left out: `other`): where the
  listing shows it. Unknown keys are refused.
- `bindings` are the action's own, in the forms above. A declared action is bound in its
  declaration, never under `bindings` too (refused). At most 64 actions a file.
- A declared action feeds `sim.input`, as every action the simulation knows: the window turns its
  bindings into the record, and a tap of its button reaches one tick.

**The layers** apply as to the engine's actions: the top layer that has a declared action gives
its whole list of bindings; a later pack's declaration of a name starts the action over (its
label, its kind and its bindings), and the user's file may rebind it knowing what it is (the
pack's layer says of a name whether it is a button or an axis). `input.actions` lists the
declared actions after the engine's with `owner: "pack"` (the engine's have `owner: "engine"`);
`input.bind`, `input.unbind` and `input.reset` take them by name.

**The record.** What is on reaches the simulation in the input record as `actions`, a set by
name with a value: a button that is on is `true` (1 to the simulation), a held axis its value,
a relative axis its change over the tick; one that is off is absent, and the whole set replaces
the one before (`{}` turns them all off), as every field of the record:

```json
{"entity": "Scout", "actions": {"radio_talk": true, "lean_axis": 0.5}}
```

`sim.input` refuses a name that is not an action's name and a value that is not `true`,
`false` or a number, naming `actions.<name>`; at most 32 actions are on at a time. What is on
is **simulation state** (`sim.state` lists a character's `actions` while any is on), so other
characters, the journal and a replay see it. It is part of the state hash **only while any is
on**: every world without declared actions keeps its hashes, and a world where all are turned
off hashes as one that never had one.

**Triggers and scripts** read a declared action without engine code (`scenarios.md`): the
event `action` (who, name, on, value) on every turn, `{"event": "action", "name": "radio_talk",
"on": true, "who"?}` as a trigger's `when`; the expression `action(entity, "name")` gives the
value (0 when off) and `action_went_on(entity, "name")` 1 in the tick it turned on, else 0.
So a game makes "inspect weapon" play a clip with a trigger on `{"event": "action", "name":
"inspect_weapon"}` that starts the clip on `$who`, and shows a sign while `radio_talk` is on
with a trigger whose `do` sets a variable from `action($who, "radio_talk")` and one on the turn
off that clears it. A menu button can press one for the player (2026-12-19, `ui.act` with
`press`, `design/ui.md`): it is in the player's next record as a tap of the key is, which is how
a button of a game played in two windows changes the world on every peer alike.

**A pack action is not an engine action.** It has no engine meaning: the simulation keeps what
is on and tells the world, nothing more. A capability (to switch a fire mode, to hold one's
breath, to light a lamp) is an engine action with engine meaning; a thing in a game (the radio)
stays in the pack, and moves into the engine only when a second, unrelated pack needs it
(`AGENTS.md`, *Mechanisms in the engine*).

### The flashlight

A `light` component (`entity.set_component`, `{"type": "light"}`) on a character or an item is
a point light, or with `cone_deg` (the full angle of the cone, above 1 and at most 179) a
**spot** that shines along the entity's facing; on a character while the world plays, along its
look. `offset_m` says where it sits from the entity's position in its own axes (x right, y up,
-z forward); left out, a spot on a character sits at its eye height, anything else as the
renderer places a point light (a lantern at the hand, over the top of a shape, a metre over the
base).

**Its strength is given one way.** `intensity_cd` is the luminous intensity in candela: for a
point light over the whole sphere, for a spot along the middle of its beam. `lumens` is the flux
instead (`Light::candela`, `Light::flux_lm`): over the whole sphere for a point light, inside its
cone for a spot, where the candela along the beam are the flux over the cone's solid angle
(`cone_solid_angle`, as the renderer weighs the cone, its edge squared: 0.012 sr for 10 degrees).
Both at once are refused, naming the field; a light in lumens is written in lumens. Typical
values: a weapon light or a hand torch of the 6 V incandescent class is 60 to 80 lm in a cone of
about 10 degrees (a hot spot 1.2 m across at 10 m, 5400 cd); a lantern is about 60 cd as a point
light; a street lamp is thousands of candela. Until 2026-12-02 a spot's `intensity_cd` was drawn
`4 pi` over the cone's solid angle times too bright (`decisions.md`, 2026-12-02).

The `flashlight` action (a button, `KeyL` by default; a pack binds it as a `press` or a
`toggle` as it likes) switches the `light` the character carries: on to off, off to on. The
document's `on` is the start value; **on and off is simulation state from the first press**:
`sim.state` says `lamp_on` for a character that carries a light, an `action`-like event `lamp`
(who, target: the character, on) tells the turn, `{"event": "lamp", "on": true}` is a trigger's
`when`, the journal replays it and everybody in the world sees the same light. The simulation's
word is hashed only where it differs from the document's: a lamp the document says is off and
nobody switched hashes as before. The renderer draws the spot from the socket along the look
(`gamecraft-render`'s `light.rs`): VisionCraft's spot light, full intensity inside half the
cone's half angle, fading to nothing at its edge.

### Carried weapons

A character carries its weapons one of two ways: a `launcher` or a `weapons` component
(named slots, each with its own launcher, an optional model and the sockets it is held at and
stowed on, and `active`, the slot in its hands; `held-weapon.md`, *Carried in slots*), or as
items in the slots of its `container` (`inventory.md`, *Weapons*: a slot with a `weapon_key`).
Three engine actions switch them, each a press the simulation spends on its tick:

- `weapon_switch` draws the **next** weapon, around to the first. `KeyQ` by default: the wheel
  is the pace's (*above*), and Q is where the usual layouts keep the last-weapon key.
- `weapon_previous` draws the one **before**: for a `weapons` component the slot before this
  one in its list, around to the last (`weapon: "previous"`); for a `container`'s slots the
  slot held before the last switch (`weapon_previous`), and nothing while a switch runs.
- `weapon_slot_1` to `weapon_slot_8` draw the weapon of that **slot**, on the number keys
  `Digit1` to `Digit8` by default: the index 0 to 7 of a `weapons` component, the key 1 to 8
  of a `container`'s slot.

The window takes one ask a tick, a slot's press over the next and that over the previous; a
key held on is one press, not one a tick; a press let go and made again within a tick is a new
one, sent again as the lamp's is. Which fields of `sim.input` carry the ask is decided in one
place from what the character it plays has (`WeaponCarry::of`): `weapon` for a `weapons`
component, `weapon_slot`, `weapon_switch` and `weapon_previous` for a character whose
`container` has weapon slots (with both, the slots: the items it carries), and nothing for a
character with neither. A character with a plain `launcher` carries nothing to switch: nothing
is sent and nothing happens. Until 2026-12-30 the window always sent `weapon`, which the
simulation refuses for a character without `weapons`: the number keys did nothing for a
character whose weapons sit in its container's slots, and an error was shown. The switch takes the
slot drawn's `switch_s` (0.8 s by default; an estimate to be matched by a play test), during
which the character fires nothing; a slot's model is drawn in the first person once the
renderer draws a slot's model (`held-weapon.md`, *Open*).

## The modifier keys

The window hears a modifier key (Ctrl, Shift, Alt) from two events of the platform: the key's
own event, and the platform's word that the modifiers changed (winit's `ModifiersChanged`).
Not every desktop forwards the first for a lone modifier: in a play test on KDE Plasma
(2026-12-01) neither a held Alt nor a double tap did anything in the native window, while the
resolver handles a lone Alt (its tests do). So the window presses a modifier the controls do
not see held yet, by its left key (the event does not say which of the two it was), and lets
one go that they still see held when the platform says it is not. When both events come for
one press the second says nothing new: a key held is not pressed again, a key let go is not
let go twice, so a `toggle` or a `click` flips once, and a binding with a modifier (Alt and a
key) works from either.

## Where the code is

- `gamecraft-engine/src/controls.rs` (layer L3, pure data and logic): the actions, the inputs,
  the bindings, the layers, the file, the conflicts, and the `Resolver` that turns device
  events and a time into levels, edges and values. No device, no window, no file and no clock:
  the window maps its device library's codes onto `Input`, and time is handed in by the caller,
  which makes every trigger testable with a fake clock.
- `gamecraft-automation/src/controls.rs` (L4): the `input.*` commands, the pack's layer when a
  project or a world file is opened, and the user's file.
- `crates/gamecraft-gm/src/controls.rs` (L4, an extension): the game master's layer of bindings,
  installed by the window while the world turns the mode on.
- `apps/gamecraft/src/input.rs` (the window): `Controls` feeds keys, mouse and pad into the
  resolver and reads the record and the window's actions back; `focusing` is the `focus`
  action's level.
- `apps/gamecraft/src/keys.rs` (the window): what a key event and a change of the modifiers do,
  without a window, so a test drives the window's own path.

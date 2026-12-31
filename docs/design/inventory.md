# Items and containers

Status: slice 1 of the inventory built 2026-12-03 (M5). What a game world carries, as data:
`item`, `magazine` and `container` components, named slots with accept rules and capacities,
and four commands for a game master. Weapons and switching, moves by a character with reach and
time, carried weight and the screens are later slices; a dropped item as a rigid body is slice
6 (2026-12-07); a container whose stock does not run out is slice 7 (2026-12-08).

## Components (`gamecraft-world/src/inventory.rs`)

- `item {mass_kg, volume_l, tags, stack_max, count, icon?, hold?, pickup_prompt?, starts_folded?,
  held_view?}`: what a thing is as something to carry. Mass and volume are per unit. Tags are free labels
  (`a-z 0-9 . _ -`, at most 32, each once). An item definition is a prefab; an instance differs by
  overrides. `starts_folded` (2026-12-06) says whether the inventory screen opens with the item's
  slots folded when the item is also a container inside one: `true`, or left out, is folded (one
  row with a count of what it holds) until a press unfolds it; `false` shows its slots from the
  start (`design/ui.md`). Written only when set; nothing in the state hash. `held_view`
  (2026-12-31) is a view of its own to look through while the item is in the hands, taken from
  a weapon slot: the same `HeldView` an attachment declares (`design/held-weapon.md`, *Held
  view*), with the same checks under `item.held_view.*`. The mount the pictures hold the item by
  carries it, so `raise_held` raises it and the map lays its compass with no code of their own;
  when the item and a model mounted on it both declare one, the item's own is the one raised.
  `inventory.spawn`'s `overrides` and `entity.set_component` give it as any component:
  `{"type": "item", "mass_kg": 0.65, "volume_l": 0.9, "tags": ["optic"], "held_view": {"fov_deg": 8.0,
  "overlay": "ui/binocular_reticle.png"}}` (the example of `component.list`). Written only when
  set; nothing in the state hash.
- `magazine {capacity, rounds?, feed, pattern?}`: ordered rounds as a run list `[{ammo, n}]`, the
  first entry fires first. `pattern` is repeated to `capacity` and written into `rounds` by
  `inventory.spawn`. Put into the `well` slot of a weapon item it is what the launcher fires from
  (*Weapons*).
- `container {slots, lootable?, stock?}`: each slot has a name, an accept rule `{all, any, none}`
  over tags, limits `max_count`, `max_volume_l`, `max_mass_kg`, `access_s`, `worn`, `weapon_key`,
  `hidden`, and `items`, the ordered ids of what is in it. `stock` is `limited` (the default) or
  `endless` (*Endless stock*). `access_s` is the seconds a character needs to take an item out of
  the slot or to put one in: a transfer, a reload from it and, since 2026-12-09, a treatment with
  an item out of it take that time (`design/ballistics.md`, *Treatment and healing*).
- An ammunition card may give `cartridge_mass_kg` (0 to 1 kg).

Every number and string is validated when read; errors name the field and the nearest valid
value.

## One source of truth

A slot lists the ids of its items. Where an item is (`inside {container, slot, index}`) is
derived from that, never stored twice: `EntityMap` keeps a derived `Placement` index (shared by
`Arc`, refreshed when entities change) that `World::inside`, `is_stowed` and the stowage
mutators use. `check()` refuses a document that lists an item twice or a missing one.

An item in a slot has no position in the world: the renderer (`WorldRenderer::sync` draws
`world.without_stowed()`), the sim index, every ray, line of sight and projectile test
(`cast_among`), character collision, the game master's picking and `entity.find` with `near`
all skip it. Changes to a container add its items (before and after) to `Changes`, so derived
caches re-derive a moved item. One exception, for the pictures alone: the item in the weapon
slot a character's `held` names is drawn in its hands, mounted on its model's `hand_r`
(`held-weapon.md`, *Which weapon*, since 2026-12-03); it stays stowed for everything else.

## Rules (`gamecraft-world/src/stowage.rs`)

`check_stow` refuses, in this order, with the reason first and then the item, the slot and the
rule (`not_accepted: item 4113 (prefab, tags a, b) does not match slot well of 4021 (prefab): all
[mag.stanag]`): `cycle`, `too_deep`, `not_accepted`, `full_count`, `full_volume`, `full_mass`.

- Mass is recursive: an item's mass times count, plus its magazine's rounds
  (`cartridge_mass_kg` from the catalog), plus everything in its slots, summed in slot order then
  index as `f64`. Volume is not recursive.
- Nesting is at most 4 containers from the root (the root counts as 1); a leaf item may sit in
  the fourth.
- Stacks do not merge; each stack is its own entity, and `count` on a move splits one. Without
  `to`, `count` splits a stack in its own slot (2026-12-08, `World::split_in_place`): the units
  become a new item beside it, for the game master's hand at once and, with `who`, as the
  character's timed move. The slot must hold the stack whole, which changes nothing it holds
  in units, volume and mass. Refused, naming `count` and the nearest valid value: the whole
  stack, a single unit, an item on the ground, and a stack out of endless stock (a copy would
  land and grow the stock); `to` moves a whole stack or part of one elsewhere.
- Removing a container removes what it holds; removing an item leaves its slot.

## Commands (`gamecraft-engine/src/inventory_cmds.rs`)

`inventory.get`, `inventory.spawn`, `inventory.move`, `inventory.remove`, all acting on the
running world while a simulation runs and on the document otherwise. `who` on `inventory.move`
makes a move the character's (slice 3, below). `entity.get` gains `inside` and `inventory`;
`entity.find` gains `in`. See `control-protocol.md`.

## Weapons (slice 2)

A weapon is an item with `launcher` and a `container` whose hidden slot `well` (`max_count` 1)
takes magazines. A character with weapon slots (slots with a `weapon_key` 1 to 8 on its
container) holds one of them: `held` on the container names it (null: empty hands). A character
with a plain `launcher` or `weapons` and no weapon slots behaves and hashes as before; having both
is refused, naming both. Only fed launchers (on an item with a well) use `chamber` and
`reload_empty_s`, and refuse their own `magazine`.

- **Firing** takes the front round of the well's magazine and the shot flies with that round's
  card; `round_top` follows the next one. With `chamber: true` the first round is the chambered
  one, and it is fed from the magazine after every shot (`chambered` in `sim.step`): a full
  30-round magazine gives 30 shots, and a reload while a round is chambered keeps that round, so
  a fresh full magazine then gives 30 + 1 = 31 (decided 2026-12-04). The last round gives
  `emptied` and starts a reload; a pull on an empty weapon does too.
- **Switching** (`weapon_slot`, `weapon_switch`, `weapon_previous`) takes the holster time of the
  item held and the draw time of the item drawn (`hold`, 0.5 s each by default) in whole ticks.
  `held` changes when it ends (`weapon_switched`, whose `from_slot` is the slot that was in the
  hands, null only from empty hands); until then nothing fires and `ads` is false. A new
  `weapon_slot` or `weapon_switch` press replaces the target and cancels a reload. While a switch
  runs, pressing the slot in the hands or the slot being drawn does nothing (no cancel, no
  event), and neither does `weapon_previous` (decided 2026-12-04). A trigger held through a
  switch fires nothing when it lands: the weapon drawn fires on a press that starts after the
  switch.
- **Replay.** A shot of a fed weapon flies with the card of the ammunition catalog the host
  handed over, which the world's text does not hold. The journal embeds that catalog, so
  `journal.save` and `gamecraft-cli replay --check` pass with fed shots (`design/journal.md`,
  2026-12-04).
- **Reloading** (the `reload` press, an empty weapon by itself) takes the fullest accepted
  magazine of the slots in `reload_from`, ties to the first found; it takes `reload_s` (or
  `reload_empty_s`) plus the source slot's `access_s`. The old magazine goes back to the slot the
  new one came from, else the first `reload_from` slot with room, else the ground; an empty one
  follows `reload_empty` (`drop` default). A dropped magazine is an item with `rounds: []` placed
  on the ground at the feet, or, where the launcher declares `drops`, where its loose part comes
  to rest.
- **State in the hash** only where these exist: the held slot, a switch or reload under way, the
  chamber, the well's magazine (its rounds) and a trigger held through a switch.
- **The HUD** (`design/hud.md`) reads the well's magazine: `weapon.magazine.rounds` is what is
  left (a chambered round included), `weapon.magazine.capacity` and `.share` the magazine item's
  `capacity` (30 in the kits), never the launcher's default; with an empty well the capacity is
  `null` and there is no share. The weapon item in the hands is found by one rule
  (`World::held_weapon_of`), the same the simulation's launcher follows.

## Transfer, loot and weight (slice 3)

**Moves by a character.** `inventory.move` with `who`, `inventory.pickup`, `inventory.drop`
and `inventory.find`. A move is checked when received and again when it lands: reach (the
character's `reach_m`, default 2 m, from its standing eye to the nearest point of the target's
upright extent), state (a down character acts on nothing) and the rules of slice 1. Another's
container needs its `lootable` (`down` for a character by default); a worn slot of a body needs
`lootable_slot`; what a worn item holds is free. Reasons added: `out_of_reach`, `not_lootable`,
`down`, `busy`, `moving`.

**Time and queue.** The queue is the character's `transfers`, stored in the world with an
absolute `done_tick`, so a replay, a save and a take-over need nothing extra and the journal
records the command like any other. A move lands after the source slot's plus the target slot's
`access_s`, in whole ticks (at least 1), after the ones queued before it. At most 8 are under
way. At the start of a tick the simulation lands the first due transfer of each character
(`finish_transfers`), checks it again, and takes the world over as after a command. Events:
`item_moved`, `item_picked`, `item_dropped`, `inventory_failed {reason, message}`. Meanwhile the
item stays in its slot list but is hidden from `items` and shown under `moving`; it still counts
in mass and slot use. A character with a transfer under way does not fire, aim down the sights
or reload (the reload countdown stands still).

**Interactables.** A down character with a lootable container (`loot_prompt`) and an item on the
ground (`pickup_prompt`) are interactable without an `interactable` component; `interact` emits
the usual event. One rule in the simulation says what is one now (`events.rs`: reach and
prompt): the HUD binding `interact.prompt` reads the prompt of the very target `interact` would
act on, so a lootable body shows its `loot_prompt` and an item on the ground its `pickup_prompt`;
an explicit `interactable` wins (2026-12-04).

**Load.** The character's optional `load {exclude_tags, curve}`: a piecewise linear curve of
`counted_kg` (carried mass minus the own mass of items with an excluded tag) clamped at its ends,
giving `speed` (multiplies walk and run speeds), `sway` (the spread) and `fatigue` (the breath
wears faster: `handling.fatigue` does not exist in this tree). Worked out when what a character
carries changes, kept in the simulation only where not all 1; a world without a curve hashes
as before. Every character reports `load` in `sim.step`, `sim.state` and `entity.get`.

**`pickup_order` across worn containers.** A pick up without `to` tries the names of the
character container's `pickup_order` in order and goes into the first slot that takes the item
(with no `pickup_order`: the container's own slots in order). A name is looked up in the
character's own container first, then in each container worn in its slots, in slot order and by
the item's place in the slot, and so on down the worn tree to the nesting limit; the first match
wins (`World::slots_named_in_tree`, the lookup `reload_from` uses too). So a body may name
`["main", "hand"]` with `main` the assault pack's slot: the pack worn, a pick up lands in it;
the pack taken off, the name matches nothing now, drops out of the search, and the hand takes
the item. The same names are what the screen's own pane tries (`design/ui.md`). A world is
refused whose `pickup_order` names a slot nobody has (a typo): the error names the field, the
slots of the container, those of what it wears, and the nearest. A name that is a slot of another
container of the world or of the prefabs (the pack's, before the pack is worn) is valid, so a
body can be written before its pack is put on (2026-12-04).

**Decisions.** Reach uses the standing eye whatever the stance. The drop lands 0.8 m ahead (a
game master needs `at`). `inventory.find` is capped at the reach. The pickup default slot comes
from the container's `pickup_order`.

## The inventory screen (slice 5)

A two-pane screen over these containers, laid out by a pack and driven only by
`inventory.move`, `inventory.pickup` and `inventory.drop` with `who` = its character:
`design/ui.md`. A container inside a container is shown folded there, one row with a count of
what it holds, until a press unfolds it (2026-12-06); `item.starts_folded` says how a kind
starts, and the fold is the window's state, never the world's. A slot the layout draws in a box
is a list of its own that scrolls, and a stack splits through the screen's count entry into
`inventory.move {who, item, count}` (2026-12-08).

## A dropped item falls (slice 6)

**A loose item is a rigid body.** When a drop or a throw lands, after the slot's access time,
the item is let go at arm's length (ahead of the capsule by its radius, 0.25 m
(`LET_GO_AHEAD_M`) and the radius of the smallest ball round the item, a fixed distance under
the eye: where the hand held a body before 2026-12-19; a body taken in the hands hangs nearer
since then, `design/physics.md`, *Pick up and throw*), turned as the character faces, with a `body` of what it weighs: its `mass_kg` times
its `count`, never less than the least mass a body has. Its collider is its `shape` or the box
of its `model` when it has either, else a cube of its `volume_l` a side from 1 cm to 2 m
(`item_collider`), standing on the entity's base and sized by its `scale`. It falls, tumbles,
slides and sleeps like any body. The tick it lies still it is an item on the ground again: the
same id, pickable, its `body` gone, its resting pose kept, said with `item_landed`. An item in
a slot is never a rigid body: `stow` takes the `body` off, and a document that puts one back is
refused (`an item in a slot is not a rigid body`). A `body` on an item that gives no mass
weighs the item.

**A drop** (`inventory.drop`) keeps the vertical motion of the hand and replaces its horizontal
motion by what brings the item to `at` in the time of its fall, in closed form; an `at` at or
above the hand, or not a place, keeps the hand's motion. A thrown one lands on a table when a
table stands in the way: it starts at the hand, not at the ground.

**A throw** is `inventory.throw {who, item, speed_mps, toward?}`: the hand's velocity plus
`speed_mps` (0.1 to 60 m/s) along the line from the hand to `toward`, a point at least 0.5 m
from the entity, or along the look without it. It is checked and queued like a move and lands
out of the slot at the character's feet. It needs a running simulation, since nothing falls on
a document: there it is refused. Events `item_thrown {who, item, from, velocity, speed_mps}`
when it leaves the hand and `item_landed {who?, item, position, speed_mps}` (the fastest it
went) when it lies still; `item_dropped` carries `from` and `velocity` too. A trigger waits for
`item_thrown` and `item_landed` as for `item_picked`. The character that let go may be gone by
the landing: `who` is then null. A jointed item is refused every move, pick up, drop and throw
with the reason `attached`.

**A fuze** (`item.fuze {after_s: [min, max], on_drop?, burst}`, since 2026-12-31): the item goes
off that long after it left the hand by a throw, or by a drop when `on_drop` is true, wherever it
is by then, and is gone (`design/burst.md`). `sim.state` lists what runs in `bursts.fuzes`. Such an
item does not stack (`stack_max` 1).

**Picking up while it moves** is allowed, out of the air too (decided 2026-12-07): the item
leaves the loose items and never lands; no `item_landed` follows.

**What a character passes over.** `physics.loose_items.pass_over_kg`, 0 to 100, 5 unless the
world says so (`physics.set {pass_over_kg}`; `layers` may then be left out). A loose item
without a `collision` component that weighs at most that is passed over by walking characters:
its body is kept from their capsules, so it is something to step over, not an obstacle. A
heavier one is met. A plain item on the ground never was an obstacle, and a loose one is again
one once it lies still.

**State.** `sim.state` lists `loose_items: [{item, who, ticks, speed_mps, fastest_mps}]`, the
items still moving, in id order. In the state hash the loose items follow a mark of their own,
each its id, who let go, the tick and its fastest speed, only while any is loose: a world
without one hashes as before. The `item-tumble` scenario of `gamecraft-wasmcheck` drops a
magazine onto a table, throws one over it and slides a crate off a ramp, natively and as wasm.

## Endless stock (slice 7)

**A container whose stock does not run out.** `stock` on a `container` component is `limited`
(the default: taking an item out moves it) or `endless`: a supply crate, a shop, an arsenal the
game master places with every weapon and magazine to try in play. It is a capability, not a
thing, so it is the engine's (`AGENTS.md`, rule 16). Decided 2026-12-08 (`decisions.md`).

**Copy on take.** A transfer that takes an item out of a slot of an endless container does not
move it, by whoever asks and however it lands (`inventory.move` with or without `who`, a drop,
a throw, a reload's magazine out of an endless pouch): a copy of the item lands where the item
was going, and the original stays in its slot with all its units. So the crate's contents and
their order never change, and a screen that lists the crate shows the same thing before and
after. The original never leaves its slot, so there is nothing to put back when the target
refuses the move as it lands. `crates/gamecraft-world/src/stock.rs`.

**The copy** is the item entity with all its components, and everything it holds: a weapon's
magazine with its rounds, its attachments, a pouch's contents, a box inside with what the box
holds. What belongs to an entity is copied with it (a prefab's children). Every entity gets a
fresh id from the world's allocator, in a fixed order: the item, then its children in id order
with everything under each, then what it holds, in slot order and by index, with everything
under each. A copy of `count` units of a stack gets that many units; the stack keeps them all.
A slot of a copy lists the copies of what the original's slot listed. A child of a copy is a
child of the copy of its parent when that is copied too, and belongs to nothing otherwise (then
it is no prefab child either). A copy is in no slot and lies where the original does until the
transfer puts it where it goes. From then on it is an item like any other: taking it out of a
container with limited stock moves it, and its id is what the events and the answers name.

**The container decides, not the item.** A container nested inside an endless one (a box in the
crate) is endless only if its own `stock` says so: what sits in the box's slot is taken out of
the box, and moves.

**Putting in** stores the item as any container does: the rules of the slot hold, and the item
leaves where it was. The crate then holds one more thing, which is copied from then on.

**Caps.** A copy is at most `STOCK_COPY_MAX_ENTITIES` entities (256), the item and everything
under it counted; the nesting caps hold as for any move. A larger copy is refused with
`too_large`, a sentence that names the item, and nothing changes: not the crate, not the
target, not the world's ids. The check runs when a transfer is planned (so a character's move
is refused at once) and again when it lands. The world must have room for the copy
(`MAX_ENTITIES`) and the ids to give.

**Shown.** `inventory.get` and `entity.get` give a container's `stock`, and an item that is a
container says its own. The file writes `stock` only where it is `endless`, so a world without
it is byte for byte as before and keeps its hash (*Hashes*). `component.list` names the field.

**Never panic.** An endless container inside itself (a document that lists it in its own slot,
or a loop of containers) is refused when the document is read and by every move, with `cycle`;
an item that is gone while its transfer is under way lands nothing (`missing`) and no copy is
left behind; a target that is full, does not accept the item or lies inside the item is refused
as for any move, and no copy is made.

## Hashes

The state hash includes the whole world text, so placement, counts and `rounds` are in it only
where the components exist. A world without them hashes as before; three scenario hashes are
pinned in `crates/gamecraft-engine/tests/hash_pins.rs`.

## Open

- `lootable` defaults to `never`; a character's default `down` is resolved on read.
- Setting a `container` component with fewer slots orphans the items to the ground.

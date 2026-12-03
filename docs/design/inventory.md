# Items and containers

Status: slice 1 of the inventory built 2026-12-03 (M5). What a game world carries, as data:
`item`, `magazine` and `container` components, named slots with accept rules and capacities,
and four commands for a game master. Weapons and switching, moves by a character with reach and
time, carried weight and the screens are later slices.

## Components (`gamecraft-world/src/inventory.rs`)

- `item {mass_kg, volume_l, tags, stack_max, count, icon?, hold?}`: what a thing is as something to
  carry. Mass and volume are per unit. Tags are free labels (`a-z 0-9 . _ -`, at most 32, each
  once). An item definition is a prefab; an instance differs by overrides.
- `magazine {capacity, rounds?, feed, pattern?}`: ordered rounds as a run list `[{ammo, n}]`, the
  first entry fires first. `pattern` is repeated to `capacity` and written into `rounds` by
  `inventory.spawn`. Not yet connected to the launcher's own magazine (slice 2).
- `container {slots, lootable?}`: each slot has a name, an accept rule `{all, any, none}` over
  tags, limits `max_count`, `max_volume_l`, `max_mass_kg`, `access_s`, `worn`, `weapon_key`,
  `hidden`, and `items`, the ordered ids of what is in it.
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
caches re-derive a moved item.

## Rules (`gamecraft-world/src/stowage.rs`)

`check_stow` refuses, in this order, with the reason first and then the item, the slot and the
rule (`not_accepted: item 4113 (prefab, tags a, b) does not match slot well of 4021 (prefab): all
[mag.stanag]`): `cycle`, `too_deep`, `not_accepted`, `full_count`, `full_volume`, `full_mass`.

- Mass is recursive: an item's mass times count, plus its magazine's rounds
  (`cartridge_mass_kg` from the catalog), plus everything in its slots, summed in slot order then
  index as `f64`. Volume is not recursive.
- Nesting is at most 4 containers from the root (the root counts as 1); a leaf item may sit in
  the fourth.
- Stacks do not merge; each stack is its own entity, and `count` on a move splits one.
- Removing a container removes what it holds; removing an item leaves its slot.

## Commands (`gamecraft-engine/src/inventory_cmds.rs`)

`inventory.get`, `inventory.spawn`, `inventory.move`, `inventory.remove`, all acting on the
running world while a simulation runs and on the document otherwise. `who` on `inventory.move`
is declared and answers an unsupported error. `entity.get` gains `inside` and `inventory`;
`entity.find` gains `in`. See `control-protocol.md`.

## Hashes

The state hash includes the whole world text, so placement, counts and `rounds` are in it only
where the components exist. A world without them hashes as before; three scenario hashes are
pinned in `crates/gamecraft-engine/tests/hash_pins.rs`.

## Open

- `inventory.get` has no `as` (a character's view) yet.
- `lootable` defaults to `never`; a character's default `down` is resolved on read.
- Setting a `container` component with fewer slots orphans the items to the ground.

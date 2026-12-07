# Vaulting: over a wall, onto a block

Status: built 2026-11-29 in the simulation (M10, the owner's play test, item 1); the numbers
became the character's and `jump` asks for a vault on 2026-12-06. A character walks up to a
wall it could step over with its hands, presses `vault` (V in the window) or `jump` (Space),
and is over it or on top of it in about a second. The move is state of the simulation, not of
the document; `gamecraft-sim/src/vault.rs` holds the move, the character's `vault` block the
numbers.

## The press

`sim.input {vault: true}` is a press ([`stance.md`](stance.md) has the other fields). It is
true for one tick: the tick that tries it clears the field, whether or not a vault started,
so a press held on does nothing more until it is true again, and nothing of a refused press
stays in the state hash. The window's `vault` action is a tap (a key pressed shorter than a
tick still reaches one), bound to `KeyV` by default and to no pad button.

The press finds an obstacle when the character:

- stands on the ground (not in a jump, not already vaulting);
- is not prone (a crouch may vault: the body stands up as it goes);
- has, along the facing of that tick, within the **reach** of its circle (0.8 m unless its
  `vault` block says otherwise), a solid whose top is **more than a step (0.35 m) and at most
  the height its block allows** (1.3 m unless it says otherwise) above its feet and whose body
  the standing character spans. A tipped box is not vaulted. Nothing else may stand in the way up to it: a
  higher wall in front of a low one, a ramp, anything the standing circle would have to walk
  through, refuses the press.

Otherwise nothing happens: a 2 m wall, a wall out of reach, a wall beside the character, a
press in the air or prone. A ledge grab for higher walls may come later; it is not here.

**A jump asks for the same** (2026-12-06, from the owner's keys: one key, Space, for jumping
and for taking what is ahead, as most current shooters do). `sim.input {jump: true}` first
looks for a vault exactly as the press does, along the facing of the tick: an obstacle it may
take is taken instead of the jump; none, and it jumps. A `jump` held on keeps asking, as a
held jump keeps jumping. `vault` and `jump` on one input therefore do one thing, not two; a
pack that wants the old two keys binds them apart.

## The numbers

A character's `vault` block gives what its body takes. Each field is written only when it is
not the engine's own number; a character without the block takes what it always did:

| Field | Meaning | Range | Default |
|---|---|---|---|
| `max_height_m` | The highest top it takes, metres, above its feet | `VAULT_HEIGHT_MIN_M` 0.1 to `VAULT_HEIGHT_MAX_M` 3.0 (a door's height) | `VAULT_HEIGHT_DEFAULT_M` 1.3 |
| `reach_m` | How far ahead of its circle it looks for the obstacle, metres | `VAULT_REACH_MIN_M` 0.1 to `VAULT_REACH_MAX_M` 5.0 | `VAULT_REACH_DEFAULT_M` 0.8 |
| `room_beyond_m` | How far beyond the far side it looks for standing room to go **over** to; nearer than that it climbs **onto** the top | `VAULT_ROOM_MIN_M` 0.1 to `VAULT_ROOM_MAX_M` 20.0 | `VAULT_ROOM_DEFAULT_M` 1.5 |

A short reach makes a press in front of a wall too far for its circle do nothing; a low
`max_height_m` makes a chest-high wall a wall and not a vault; a small `room_beyond_m` makes a
narrow gap beyond a wall standing room. The time of the move follows the height of the top as
below, whatever the block says.

## Over it, or onto it

- **Over** it when there is standing room beyond: the nearest place from a circle's radius
  (0.3 m) to `room_beyond_m` (1.5 m unless the block says otherwise) beyond the obstacle's
  far side, in steps of 0.1 m, where the character stands whole (its circle free, full head
  room) on ground that is level with the obstacle's top or lower by at most that much (no
  cliff), with the way on from the far side free at
  the obstacle's top; and the body a vault lifts (the feet 0.25 m over the top) fits whole,
  with room above it, over the obstacle's middle. A low crate beyond the wall is a step, not
  a wall: it is landed on.
- Else **onto** it, when its top can be walked (a box's or a cylinder's): the landing is a
  circle's radius and the clearance in from the near side, or the middle of a top narrower
  than that, with the way across the top free and the character whole there.

Else the press is refused.

## The move

A vault is a path of a fixed length and a fixed time, walked tick by tick
([`gamecraft_sim::Vault`]). Its time grows with the height of the obstacle's top over the
feet:

| Top above the feet | Time | Ticks |
|---|---|---|
| 0.35 m (a step, and just above) | 0.60 s | 36 |
| 0.5 m | 0.69 s | 42 |
| 1.0 m | 1.01 s | 61 |
| 1.3 m | 1.20 s | 72 |

The path has two parts:

1. **The take-off** (a third of the ticks): the feet rise from the ground to the peak, the
   obstacle's top plus 0.25 m (0.10 m of clearance and a 0.15 m hump), along a half cosine,
   while the body moves as far as the obstacle's near side and no further. A character that
   touches the wall rises straight up; one at a distance approaches it as it rises. So the
   eye never enters what it vaults.
2. **The crossing** (the rest): the body goes on to the landing at an even pace, the feet at
   the peak until the body is past the obstacle (or over the last half of the way across its
   top), then easing down the same half cosine to the landing. The feet are never below the
   top while the body is over the obstacle, and they land exactly on the landing.

The facing follows the input as usual: a player may look around on the way, and the path stays
where it started. The body is off the ground for the whole move, takes no walking, running or
jumping, and fires nothing: a trigger held fires again on the tick it lands, and the aim gives
no narrower dispersion on the way. The posture stands up while it goes, whatever stance is
asked for (asked for a crouch all along, it crouches again after it lands). A character that
goes down on the way (the game master's hand) ends its move where it stands and falls from
there. Whatever stands at the landing when the feet come down pushes the body out of it.

In the window the camera follows the arc (the eye is the body's), and what the character
holds is lowered for the move and comes back when it lands
([`held-weapon.md`](held-weapon.md)).

## The event and the hash

A vault that starts is an event for triggers: `{"tick", "event": "vault", "who", "target",
"kind": "over" | "onto", "height_m"}`, with `who` the character and `target` the entity the
obstacle is on; `{"event": "vault", "who"?, "target"?}` waits for it, and `$who` and `$target`
are its entities. There is one event per vault: the landing is in the state (`sim.state` shows
each character's `vault: {kind, height_m, ticks, done, from, to}` while it is on one, `null`
otherwise).

The vault in progress is in the state hash under its own mark, with the whole of its path:
a world where nobody vaults keeps the hash it had, and a refused press never shows in it.
`cargo xtask wasm-hash` walks one over a wall and one onto a block (`vault-wall`).

## Tests

`gamecraft-sim/tests/it/recoil.rs`: a jump in front of a wall takes it and a jump where there
is none jumps; a reach too short for the wall in front takes nothing; a block that allows
less height than the wall takes nothing. `gamecraft-sim/tests/vault.rs`: a 1.0 m wall with room beyond goes over in 61 ticks and ends
on the far side; a 1.0 m block with a wall behind is climbed onto; a 2 m wall, a higher wall in
front of a low one, a wall out of reach, a wall beside the character, prone and the air are
refused and nothing moves; a crouched character stands up as it vaults; nothing fires on the
way; the same input twice gives the same hash every tick; a refused press leaves the hash of a
world that never pressed; a thin wall with a wall behind is stood on by its middle; a drop of
2 m beyond is no room, one of 1 m is. `gamecraft-engine/tests/vault.rs`: the commands, the
event, `sim.state`, and a trigger.

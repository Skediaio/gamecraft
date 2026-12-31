# Burst: something goes off at a point

One mechanism for a charge, a mine, a shell or a barrel that goes off: a **burst** at a point
hurts by pressure, throws fragments, sounds, pushes, and is said by one event. What goes off, what
it looks like and what it is called belong to a pack; the engine has the mechanism.

## The data

A `burst` object, the same wherever it is written (an item's `fuze`, a round's card, the command):

| Field | Meaning |
|---|---|
| `pressure` | `charge_kg` (TNT equivalent), `damage` (at full, default 100), `none_kpa` and `full_kpa` (default 207 and 1379), `end_m` (nothing beyond) |
| `fragments` | `count` (0 to 512), `mass_kg`, `speed_mps`, `ballistic_coefficient`, `damage_per_joule`, and as a round's: `diameter_mm`, `penetrator`, `tissue_depth_m`, `penetration_mm` with `penetration_ref_mps`, `max_flight_s` |
| `effect` | the effect preset at the point |
| `sound` | `level_db`, `event` (the pack's sound event), `ai_hears` (default true) |
| `by_surface` | per material of the surface it went off on (`body` for a character): another `effect`, another `sound_event` |

The command refuses an effect preset the world does not have; of a fuze or a round it is said once
as a problem (`sim.state`, `problems`) when it goes off.

Either half may be left out: pressure alone, fragments alone, or neither (a flash and a bang).

## Three ways to set it off

- **A fuze on an item**: `item.fuze {after_s: [min, max], on_drop, burst}`. It runs from the tick
  the item leaves a hand by `inventory.throw`, and by a drop only with `on_drop`. It runs on
  while the item flies, rolls, lies, is picked up or is carried. A second throw does not wind it
  again. At its end the item leaves the world and the burst is where it was: at the middle of the
  item, or before the one who carries it.
- **A round**: a card's `burst` with `arm_m: [min, max]`. The first thing the round meets further
  than its arming distance from the muzzle stops it: its `hit`, then the burst just off that
  surface. It does not go through, bounce or fly on. What it meets nearer makes it an ordinary
  round for good.
- **The command** `burst.set_off`, for a game master, a trigger or a script: `at` a point or at an
  `entity`, with a `burst` of its own or that of a `round`. An item with a fuze goes off as itself.

A range `[min, max]` is drawn from the world's seed, once per item or shot.

## The damage

**Pressure.** The peak overpressure of a charge of `W` kg at `R` metres is the published fit of
Kinney and Graham (*Explosive Shocks in Air*, 2nd ed., 1985), with `Z = R / W^(1/3)`:

```text
P / P0 = 808 (1 + (Z/4.5)^2) / ( sqrt(1 + (Z/0.048)^2) sqrt(1 + (Z/0.32)^2) sqrt(1 + (Z/1.35)^2) )
```

`P0` is 101.325 kPa. The damage rises linearly from nothing at `none_kpa` to `damage` at
`full_kpa`. The default of `none_kpa`, 30 psi, is the published threshold of lung damage by a short
blast (UFC 3-340-02, table 1-1). That of `full_kpa`, 200 psi, is a choice for play of about where
hardly anybody lives, and not a figure checked against a source. `R` is taken to the nearest point
of the body, which its stance shapes. **Nothing goes behind a solid**: five points of the body, from its
feet to its head, are looked at from the burst, and the damage is times the share that is seen.
`health.armor` is taken off once. Anything else with `health` is looked at in its middle. The
zones of a vehicle take nothing from pressure (fragments do hurt them). There is no reflection off
walls and no build-up in a room.

**Fragments** are rounds. Each leaves the point in a direction drawn evenly over the sphere, and
from there it is a `projectile` like any other: drag, hit zones, plates, materials, ricochets,
bleeding. A body is hit by its solid angle: one of silhouette `A` at `R` metres takes on average
`N A / (4 pi R^2)` fragments, so one who lies takes fewer than one who stands. They make no crack and
no impact sound of their own, may hit the one who threw, and never burst again.

**The push.** A dynamic body in line of sight takes the impulse `P t / 2` over the front of its
bounding sphere, with the duration `t` of the same source.

## The event

`burst {burst, by, who, point, item?, item_name?, item_prefab?, projectile?, round?, target?,
surface?, fragments, fragments_dropped?, effect?, level_db?, sound_event?, ai_hears?, hurt:
[{target, distance_m, exposed, pressure_kpa, damage}]}`. `by` is `fuze`, `round` or `command`;
`who` is the thrower, the shooter, the one the command names, or null. Whoever goes down
of it gets a `down` with that `who`. The hits of the fragments are ordinary `hit` events with the
`burst` they came of. A trigger waits with `when: {"event": "burst"}` for a `who`, an `item` or a
`target`. The sound is of the kind `burst`: it travels, is damped and is heard as any.

## Order, limits, determinism

Whatever sets a burst off puts it in one queue; the queue goes off after the rounds flew, so a
burst sees the world of the end of the tick, and its fragments fly from the next. A tick sets off
at most 16; the rest wait for the next tick in order. At most 256 wait: a command beyond that is
refused, a round beyond that is counted (`sim.state`, `bursts.dropped`) and said as a problem, and
a fuze that finds the tick full stays lit and goes off in the next. At most 1,024 fragments fly in
the whole world: those of a burst that find no room are not thrown, the last drawn first, and its
event says how many (`fragments_dropped`). Nothing sets another burst off by being hurt, so a
chain is bounded.

What it costs (release, one core of a busy 2.6 GHz server processor of 2012, 1,140 ticks after a
warm-up, `the_worst_tick_of_bursts`): among 100 characters with hit zones and 100 walls, 500
fragments of one burst take 10 ms in the tick they set out in, half of it the rays against the
ground and the solids, and 6 ms in the next, when half of them have hit; the worst tick was 12 ms,
and one without a burst takes 0.8 ms. With the queue kept full (1,024 fragments in the air at all
times) the median is 15 ms and the worst 30 ms, over the 16.7 ms of a tick: sixteen heavy bursts a
tick, tick after tick, is more than this one core keeps up with.

Every draw is keyed by what caused the burst (the item; the shooter and shot; the number of the
command), never by a count of the whole world. The fuzes that run, the queue and the number of the
last burst are state: hashed only when there are any, so a world without one keeps its hash. A
rollback restores them with the simulation and a save replays the commands that made them. The
items that go off in a tick leave the world together, in one take-over.

A client of a server is sent the event (kind `burst`: the point, `by`, `who`, `effect`, `event`,
`level_db`, `surface`, `round`, `prefab`), the thrower as well; it flies no fragments of its own.
**A window that is the client of a server does not show it yet**: no window reads the events a
server sends (`shot`, `sound`, `burst`) so far. In
a session of peers each one simulates the burst, so the protocol is version 6: a build of 5 reads
every message, has no bursts and would part from the others.

## Known limits

- The pressure does nothing to the zones of a vehicle; fragments do.
- A burst sets no other off: neither its pressure nor its fragments end a fuze. A trigger can.
- A round that meets something before it is armed does its ordinary hit there, and never bursts.
- The first who lets an item go is its `who` for good; a second throw does not wind it again.
- A fragment does not meet what the burst went off in (`entity` of the command, the crate an item
  lay in), so a barrel is no shield of itself.
- The surface of water is no contact: a round bursts on the bottom, or on what it meets there.
- Fragments leave marks and dust on bodies only.

## What stays outside

Marks on the ground, smoke that hides, a crater, a fire, a sympathetic explosion, a cook-off, the
lever and the pin: a pack, or a later slice.

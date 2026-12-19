# Rollback: a small session of peers over the engine's determinism

Decided 2026-12-19 (`decisions.md`, *Small sessions play peer to peer with rollback*). It is the
second network mode of the engine, beside the authoritative server of `design/networking.md`,
and the capability behind the ninth example, **Tidecourt** (`roadmap.md`): two players in
browsers drop weighted blocks on a see-saw island, and whoever tips it into the sea loses. The
design is built headless; what does not exist yet is *(planned)*.

## The target

Two to four peers, each a whole engine session of the same world, small enough that every peer
simulates all of it: a board, an arena, an island. Every player's own input acts in the next
tick whatever the latency, as it does offline; nobody waits for the slowest; and what the
others do arrives a round trip late and is corrected, not waited for. This is the model the
public record documents at 2 to 8 players (GGPO was made for two; Fiedler counts on 2 to 4),
and it is the model the server of `networking.md` was chosen over for a world of 64 to 128
players, for the reasons written there. **A session chooses one mode**: a host that serves a
large world runs `net.host`; peers who each hold the whole world open a session with
`net.open`.

What the mode asks of the engine it already has: a deterministic simulation whose state hash
is its oracle (AGENTS.md rule 3, `cargo xtask wasm-hash`), input as data that whoever wrote it
drives a character the same way (rule 5), and a snapshot of the running simulation that goes
back exactly (`design/turns.md`, *Why a snapshot*).

## The model in six lines

1. **Peers exchange inputs only.** Each tick, a peer sends the others the input records of the
   characters it plays, for the ticks they have not acknowledged, and nothing of the world:
   the world follows from the document and the inputs, on every peer, to the bit (Fiedler:
   bandwidth in proportion to the input, not to the number of objects).
2. **The local input acts at once, less a delay of two ticks.** A record sent with `sim.input`
   at tick *t* is for tick *t + 1 + d*, `d` the input delay ([`INPUT_DELAY_TICKS`], 2). The
   delay is what lets a peer's input reach the others before its tick on a short link, so that
   nothing has to be predicted; on a long link it shortens the rollback by *d* ticks.
3. **A missing input is predicted: the same as the tick before.** When a peer steps a tick
   whose input from another peer has not come, the other's characters keep the record they
   had (GGPO: "predict that the user will do the same thing they did last time"). In this
   engine that is free: the record is stored in the simulation, and nothing is written.
4. **A late input rolls the world back.** When the real input of a tick already stepped differs
   from what was used, the snapshot before that tick is put back, the real input is written,
   and the ticks since are stepped again with the inputs known by then (GGPO's *rollback*,
   Gambetta's reconciliation over a whole world).
5. **The confirmed tick is hashed, and the hashes are compared.** A tick is *confirmed* once
   every peer's input for it is known, so it cannot change again. A peer sends the state hash
   of its newest confirmed tick with every packet; a peer that holds the same tick compares.
   Equal is the usual case; different is a **desync**, reported and never repaired here.
6. **Nobody runs ahead of the others by more than the window.** A peer whose inputs are
   known only up to *window* ticks back makes the others wait (GGPO's *prediction barrier*):
   a later input would fall outside the ring, and a peer that ran on would desync by design.

## The frame loop

A peer is an engine [`Session`] that plays (`sim.start`), with a [`Rollback`] beside it. The
host steps it once per frame, as a window steps its own session once per frame: `sim.step
{ticks: 1}` is one frame. `ticks` above one and `seconds` are refused, as in a world that
steps on its input. One frame, in this order:

1. **The inbox is read.** The host delivered the packets that came since the last frame
   ([`Session::rollback_deliver`]); each is checked (a packet that is not one is counted and
   dropped, never a panic), its inputs are recorded, and the first tick is found whose real
   input differs from what was stepped.
2. **A late input rolls back.** For that tick *u*: the snapshot of *u − 1* is put back
   ([`Session::restore_simulation`]), and ticks *u* to the present are stepped again, each
   with the changes known for it: this peer's own, and each other peer's (a change that came,
   or nothing, which is the prediction). One frame rolls back at most once, however many
   peers were late, and at most [`RESIM_BUDGET_TICKS`] ticks; the window bounds the depth.
3. **The tick steps.** The own records sampled *d* frames ago are written for the tick, the
   peers' changes that came for it are written, and the tick runs as any tick does: the
   simulation, the triggers, the scripts, the orders. After it a snapshot is taken.
4. **The confirmed tick is hashed and compared**, and the packets go out
   ([`Session::take_rollback_outbox`]): the inputs of the ticks each peer has not acknowledged,
   the acknowledgement of what came from it, and the hash of the confirmed tick.

`ticks: 0` reads the inbox, compares and sends, and steps nothing: a host that waits for the
others pumps with it.

**Input delay.** `sim.input` is unchanged as a command. In a session of peers its record is
not written into the running simulation at once but kept for tick *t + 1 + d*, and a second
`sim.input` for the same character patches that kept record, as it would patch the stored one.
A tick's own record is therefore what the player held *d + 1* ticks ago; the player who
changes nothing holds the same record (the simulation's own rule), and the presses a tick
consumes (a vault, a fire mode) are consumed on every peer alike, since every peer steps the
same record. The delay is a setting of the session ([`RollbackSettings::input_delay_ticks`],
0 to [`MAX_INPUT_DELAY_TICKS`]) and must be the same on every peer: the handshake carries it
*(planned)*.

**The prediction barrier.** Before a tick steps, every peer must be joined and its inputs
must be known to within [`ROLLBACK_WINDOW_TICKS`] (8: 133 ms at sixty ticks a second, GGPO's
`MAX_PREDICTION_FRAMES`) of the tick, or `sim.step` is refused with a sentence that names the
peer and both ticks. The sentence is the way a host knows to wait: the next frames bring the
peer's packets, or `net.leave` ends the session. So a late input is never more than the window
deep, the ring never needs more than the window and two snapshots (GGPO keeps
`MAX_PREDICTION_FRAMES + 2`), and a rollback never costs more than the window's ticks.

**Who plays what.** A peer plays characters: the entities it names when it opens or joins, or
the first free one (the first character in id order that is a `player`'s and no peer plays; a
world tags its players' characters `player`). A character no peer plays is the world's own:
behaviours, scripts and triggers move it, the same on every peer. A vehicle is driven through
its driver's record (`throttle`, `steer`, the gears), so a peer names characters only.

**Starting together.** Every peer starts its simulation from the same document at tick 0
(`sim.start` before `net.open` or `net.join`), and no tick steps before all the peers are
joined. The handshake that refuses another world, another engine build or another delay is
*(planned)* with the sockets; until then the hosts that test the mode open the same world.

## How a snapshot is taken

**The simulation whole, as `sim.undo` keeps a turn** (`design/turns.md`): after every tick
the running [`Sim`] is cloned into a ring of [`RING_TICKS`] copies, the oldest going first,
and the state at tick 0 is the oldest. A copy holds the running world with its variables and
the state of its triggers, the tick, every character's body and input record, the timers, the
projectiles and the rigid bodies, with the physics solver's own state behind the adapter. It
is put back as a load puts a saved run back ([`Session::restore_simulation`], the way
`sim.undo` gives a turn back), and what the host derived from the later ticks is made again.

**Snapshots are derived state.** They follow from the document and the inputs, they are
rebuilt by stepping, they are never written into a document or a save, and they are in no
hash. Their cost is measured before it is relied on (rule 18): a copy of the example world's
simulation is a few hundred kilobytes and takes a few hundred microseconds natively, and the
ring holds ten (*As built*).

**What a snapshot does not hold is not taken back.** The marks and dust of the ticks, the
sounds heard, the particles, the shots the launchers fired, the messages shown and the notes
the HUD took: the picture's, in no state hash (`design/turns.md`). A resimulated tick runs
the triggers and scripts again, as it must (their state is the world's), but the notes it
leaves the second time are dropped and the first pass's stay: a frame is drawn after its
step, so the first pass's notes are the ones a window showed, and a rollback mostly redraws
the same tick. A hit that only the second pass made is a mark a window misses, and one it
took back is a mark it keeps; smoothing a rollback on the picture is *(planned)*, as every
rollback netcode's is.

## The desync check

**The confirmed tick** of a peer is the newest tick for which it holds every peer's input
(GGPO's `last_confirmed_frame`): its own it has by construction, and each other peer's newest
tick came in its last packet. A tick past it was stepped on a prediction and may still change;
a tick at or before it is final, so its hash is worth comparing.

**What is compared.** After each frame the peer takes its confirmed tick *c*, hashes the
snapshot of *c* (the running simulation when *c* is the current tick) and keeps the hash for
[`HASH_KEEP_TICKS`] (60) ticks. Every packet carries the sender's newest confirmed tick and
the hash of it. The receiver compares a hash the moment it holds both: when the peer's hash
of *c* arrives and its own is there, or when it confirms *c* itself and the peer's hash of *c*
came before. Each comparison is counted (`hash_checks`, `hash_matched`). A peer's hash of a
tick older than its own hashes is counted `hash_unverified` and changes nothing: it is late,
not wrong.

**A desync is final.** Two hashes of one confirmed tick that differ mean the two simulations
parted: a modified peer, a bug in the engine's determinism, or a command that ran on one peer
only (none can, below). The peer sets `desync: {tick, peer, mine, theirs}`, counts it once and
goes on: it cannot know which of the two is right, and the repair a server model has (send the
client its entities whole) has no counterpart between equals. A host ends such a session
(`net.leave`) and reports it; an agent reads it (`sim.state`, `net.state`). GGPO's published
code keeps a checksum with every saved frame for its logs and verifies its peers with a random
number exchanged at the start (five sync packets); comparing a hash per confirmed tick at run
time is this engine's own, and it has the state hash for it.

## What a peer sends

One packet per frame to every peer, over a link that may lose, repeat or overtake it
(`gamecraft_net::Link`: the loopback of the tests today, a socket *(planned)*). A packet is
[`PeerPacket`]:

- `tick`: the tick the sender has stepped to. Every tick up to it is now known to the
  receiver, changed or not.
- `inputs`: the sender's records for its characters, for the ticks the receiver has not
  acknowledged: a list of `(tick, changes)` for the ticks whose record differs from the tick
  before, each change the whole record of one character; a tick left out means "the same as the
  tick before" (Fiedler's one bit for an unchanged input, at the tick's granularity). A
  record is [`gamecraft_sim::Input`] as it stands: its fields, bit for bit.
- `ack`: the newest tick of the *receiver's* inputs the sender holds, so the receiver stops
  repeating them (Fiedler's ack; the sliding window of Ford's talk).
- `confirmed`: the sender's newest confirmed tick and the state hash of it, once there is one.

A lost packet costs nothing: the next carries the same ticks again, from the acknowledgement.
A packet over [`MAX_INPUT_TICKS_PER_PACKET`] (128, GGPO's input queue) carries the newest
128: a peer that far behind is beyond the barrier anyway. The packets are repeated until
acknowledged and never resent, as the server model's state is (newer, not again). The bytes
are measured (*As built*): a frame of unchanged input is a packet of a few dozen bytes.

## What a command is

The mode is reached through commands only (AGENTS.md rule 1). The host commands are
`gamecraft-automation`'s, behind `NetBackend` as `net.host` is, so a window, the control
channel and MCP reach them; the engine's commands change meaning in the session, not shape.

| Command | In a session of peers |
|---|---|
| `net.open {peers? = 2, entities?, input_delay_ticks? = 2}` | Opens the session: this host is peer 0 and plays `entities` (default: the first free character); `peers` (2 to 4) others are waited for. The world plays already (`sim.start`), and nothing steps until every peer joined. A host in a session, or a host whose world steps on its input, refuses it. |
| `net.join {url, seat?}` | Joins the session at `url` as its next peer, playing the next free character. The answer is the peer's first `net.state`. The handshake that tells a peer session from a server's *(planned)* with the sockets; a host without sockets refuses it, saying so. |
| `net.leave` | Ends the session here: the links go, and the world goes on playing here alone from where it stands. The other peers wait for this one's inputs within the window, then refuse to step, naming it (a peer that is told of a leave *(planned)*). |
| `net.state`, `net.profile` | What the peer knows: its seat, the tick, the confirmed tick, each peer's known tick, the ticks stepped on prediction, the rollbacks and the ticks stepped again, the hash checks, the last desync, and the link's packets and bytes. |
| `sim.input` | Unchanged. The record is kept for tick *t + 1 + d* and answered as kept. Refused for a character another peer plays or nobody does (it would desync), and `treat` is refused in the session *(planned)*. |
| `sim.step` | One tick a frame (`ticks: 1`; `ticks: 0` pumps without stepping; `seconds` and more ticks are refused). Refused, naming the peer and the ticks, while a peer is not joined or is beyond the window. |
| `sim.state` | Gains `rollback` in the session: the same readings as `net.state`'s, from the simulation itself. |
| `sim.stop`, `sim.save` | As ever: stopping ends the session; a save is of this peer's world and resumes alone. |
| `sim.load`, `sim.start` | Refused in a session: `net.leave` first. |
| a world command, `sim.fire`, `sim.release`, `vehicle.enter`, `body.pick_up`, ... | Refused at the host's level while the session runs: the peers would not hear of it, and each peer simulates the whole world. A trigger's or a script's commands run inside the tick on every peer alike and are not refused. A game master's command that travels with a tick *(planned)*. |
| a query, the HUD, the menus, the music | As ever: they read, or are the player's own. |

## What an agent can ask (rule 4)

Everything above is JSON, in `sim.state` under `rollback` and in `net.state` of a peer:

```
{seat, peers, input_delay_ticks, window_ticks, tick, confirmed_tick, own: [ids],
 links: [{seat, joined, entities, known_tick, acked_tick, confirmed_tick}],
 waiting_for: [seats],                          // empty while the session steps
 predicted_ticks, rollbacks, resimulated_ticks, late_inputs,
 last_rollback: null | {to_tick, ticks},
 hash_checks, hash_matched, hash_unverified,
 desync: null | {tick, peer, mine, theirs},
 packets_sent, packets_received, bytes_sent, bytes_received, bad_packets, stale_packets}
```

`predicted_ticks` counts the ticks stepped while some peer's input for them was not known;
`rollbacks` the frames that rolled back, and `resimulated_ticks` the ticks stepped again after
one (the work, counted: rule 18); `late_inputs` the changes that came for a tick already
stepped; `waiting_for` the peers a step waits for; `desync` the first difference found, with
both hashes as 16 hex digits.

## Oracles

All headless, all a pure function of the seeds (so they are pinned), native and in wasm:

| Oracle | Where |
|---|---|
| two peers over a loopback of 0 ms, and over one of 120 ms with 5 % loss, run one input script and end on the state hash one session reaches running every input locally | `gamecraft-net` `rollback` |
| an input held back on purpose arrives 12 ticks late: the peer rolls back (counted), steps the ticks again (counted), and ends on the same hash | `gamecraft-net` `rollback` |
| a peer that moves a body by hand after a tick: the hashes of the first confirmed tick after it differ, on both peers, and each names the other | `gamecraft-net` `rollback` |
| a see-saw on a hinge with blocks dropped, walked on by two players over a cable with latency and loss, and the same alone: every second the same hash on the two peers and alone, native and as wasm | `gamecraft-wasmcheck` `rollback-seesaw` |
| the frame loop's rules: the delay, the prediction, the window, the ring, the refusals | `gamecraft-engine` `rollback` unit, `it` |
| a packet of any bytes whatever is read or refused, never a panic | `gamecraft-net` `rollback` unit |

## Limits and open

- **Sockets and the handshake** *(planned)*: `net.open` listening, `net.join` connecting, the
  hello that states the engine, the build, the project's fingerprint and the delay, the
  welcome that seats, and the start once all are there (GGPO exchanges a random number five
  times before it starts). The link is the same `Link`, and the packets above it do not change.
- **A late peer cannot join.** It would need the state at the current tick, which is a
  snapshot transfer (the server model's join); not built.
- **A peer that leaves** is missed after the window and stops the others. Being told of a
  leave (and the absent rule of the world's `network` block, applied alike on every peer at a
  tick) *(planned)*.
- **A game master's command** does not travel: a command that changes the world at a tick,
  ordered with the inputs, is the way (the server model has it by being the one simulation).
- **The packet** is JSON of the typed records today: a few hundred bytes when a record
  changes. The compact record of `networking.md` (`gamecraft-net`'s `input`) is the next form.
- **The picture** over a rollback: the second pass's notes are dropped; a window has no
  interpolation of a corrected pose yet (`networking.md`'s smoothing of a correction).
- **A world that steps on its input** (`view.turn_based`) does not open a session: its ticks
  are moves, not frames.
- **A treatment** (`sim.input {treat}`) is refused in a session until it travels with the
  record.
- **The journal** of a peer records what it ran, and does not replay the session alone: the
  inputs of the others are missing. A journal of every peer's confirmed input, which one
  session replays to the same hash (the oracle above, as a file), is the natural next step.

[`Session`]: ../../crates/gamecraft-engine/src/session.rs
[`Rollback`]: ../../crates/gamecraft-engine/src/rollback.rs
[`Sim`]: ../../crates/gamecraft-sim/src/lib.rs
[`PeerPacket`]: ../../crates/gamecraft-engine/src/rollback.rs
[`RollbackSettings::input_delay_ticks`]: ../../crates/gamecraft-engine/src/rollback.rs
[`INPUT_DELAY_TICKS`]: ../../crates/gamecraft-engine/src/rollback.rs
[`MAX_INPUT_DELAY_TICKS`]: ../../crates/gamecraft-engine/src/rollback.rs
[`ROLLBACK_WINDOW_TICKS`]: ../../crates/gamecraft-engine/src/rollback.rs
[`RESIM_BUDGET_TICKS`]: ../../crates/gamecraft-engine/src/rollback.rs
[`RING_TICKS`]: ../../crates/gamecraft-engine/src/rollback.rs
[`HASH_KEEP_TICKS`]: ../../crates/gamecraft-engine/src/rollback.rs
[`MAX_INPUT_TICKS_PER_PACKET`]: ../../crates/gamecraft-engine/src/rollback.rs
[`Session::rollback_deliver`]: ../../crates/gamecraft-engine/src/session.rs
[`Session::take_rollback_outbox`]: ../../crates/gamecraft-engine/src/session.rs
[`Session::restore_simulation`]: ../../crates/gamecraft-engine/src/session.rs
[`gamecraft_sim::Input`]: ../../crates/gamecraft-sim/src/lib.rs

## Sources

Public descriptions and the public source of the middleware, read for the model and the
numbers; no game's code or data was consulted (AGENTS.md rule 14).

- Tony Cannon, GGPO: the rollback networking middleware, its site's description (*How Does It
  Work?*: prediction of the remote inputs, comparison when they arrive, resimulation from the
  point of divergence; "save your game state, load it back up, and execute a frame without
  rendering"). <https://www.ggpo.net/>
- GGPO SDK, public source (MIT), read for its constants and its loop, not ported:
  `include/ggponet.h` (`GGPO_MAX_PLAYERS` 4, `GGPO_MAX_PREDICTION_FRAMES` 8,
  `ggpo_set_frame_delay`), `lib/ggpo/sync.h` and `sync.cpp` (a ring of `MAX_PREDICTION_FRAMES
  + 2` saved frames with a checksum each; `AddLocalInput` refusing an input at the
  "prediction barrier"; `_last_confirmed_frame`; `AdjustSimulation` loading a frame and
  advancing frame by frame), `lib/ggpo/input_queue.cpp` (a queue of 128 frames; the frame
  delay padding with the last frame; "Predict that the user will do the same thing they did
  last time"), `lib/ggpo/backends/p2p.cpp` (`DEFAULT_DISCONNECT_TIMEOUT` 5000 ms),
  `lib/ggpo/network/udp_proto.cpp` (five sync packets exchanging a random number).
  <https://github.com/pond3r/ggpo>
- Patrick Miller, *Fight the Lag! The Trick Behind GGPO's Low Latency Netcode*, Game Developer
  Magazine, September 2012 (listed on ggpo.net; the article itself was not opened).
- Glenn Fiedler, *Deterministic Lockstep* (2014) and *Networked Physics in Virtual Reality*
  (2018), *State Synchronization* (2015): inputs sent redundantly until acknowledged with one
  bit for an unchanged one, the acknowledgement that trims them, at most four frames stepped
  per render frame; the cost of a rollback in steps (25 a frame at 250 ms "simply not
  realistic" for a heavy simulation); "2-4 players at most".
  <https://gafferongames.com/post/deterministic_lockstep/>,
  <https://gafferongames.com/post/networked_physics_in_virtual_reality/>,
  <https://gafferongames.com/post/state_synchronization/>
- Gabriel Gambetta, *Client-Side Prediction and Server Reconciliation*: the reconciliation
  over a whole world instead of a character.
  <https://www.gabrielgambetta.com/client-side-prediction-server-reconciliation.html>

## As built (2026-12-19)

Filled in below as the oracles pass; the numbers are from the reports of the tests.

# Many players: the network design for M9

A proposal of 2026-12-05 for the open decision *Networking model* (`decisions.md`). Nothing of
it is built: roadmap M9 says the design comes first. Every fork is written here as options
with a recommendation; the ones only the developer can settle are under *Open* at the end and
in `decisions.md`. Everything named here that does not exist yet is *(planned)*: the crate, its
commands, `journal.epoch`, `Session::restore_live`, `project.fingerprint`, the `right` of a
command and the `network` rule of the document.

## The recommendation

**One authoritative journal, simulated by everyone.** A headless server owns the tick and the
order of every command, and journals them as a session already does. Every client receives
that journal and runs the same deterministic simulation itself, so its world is exact and
whole, not a copy that lags. A client predicts its own character by running ahead on its own
input and rolling back when the server's entries differ. Every 60 ticks the server's state
hash is compared with each client's. Whoever joins late, comes back or disagrees receives a
snapshot (a save) and the entries since. The transport is WebSocket, carrying JSON lines in
the control protocol's envelope, behind a link trait so that WebTransport can replace it
later.

In the words of the literature it is *input-authoritative, with prediction, rollback, hash
checks and snapshot resync*: deterministic lockstep (only inputs travel, everybody simulates,
the hash is the oracle) with the lockstep's wait taken out of the player's own hands.

## What the engine already has

M9 was left for last because it sits on everything else. What the engine has today, and this
design only wires together:

- **A deterministic simulation with a state hash**, the same bits natively and as wasm
  (`cargo xtask wasm-hash`; `architecture.md`, *Determinism*). Rule 3: a replay that ends on
  another hash is a bug.
- **Input as data.** `sim.input` stores one record per entity; it stays until replaced, and it
  is in the state hash from the moment it is set (`architecture.md`, *Play*).
- **The journal**: every command that reaches a running world, as `{tick, command, params,
  end_tick?, hash}` (`journal.md`). A replay runs them again and compares the tick and the
  hash after each.
- **A save**: the document, the tick, the inputs and the journal through that tick; loading
  replays the journal and checks the hash (`save.md`).
- **The game master's hand**: a world command sent while the world plays is taken over between
  two ticks and journaled (rule 6).
- **An exact copy of a running simulation.** `Sim` is `Clone`, and the physics adapter's
  `Clone` copies the rigid-body world field by field, its contact pairs included, "so a copy
  steps exactly as its original" (`gamecraft-sim/src/physics.rs`). `Session::transaction`
  relies on it to put a running world back when a trigger or an atomic batch fails.
- **The fixed step and the window's loop**: 60 ticks a second; the window steps one tick per
  call with `sim.step {ticks: 1, hash: false}` and interpolates the picture between ticks.
- **The control protocol**: JSON lines, `{id, method, params}`, on stdin, a socket and MCP; a
  reader thread that never touches the session; a clock the host hands the session.

What it lacks is a second party. There is no seat, no right (who may send which command is open
since `scenarios.md`), no clock that steps a headless host by itself, no link, and no way to
say what content a host hands a simulation.

Three numbers are measured and matter here, all in `design/physics.md`, *Risks*: the wasm
build takes about twice the native time; 200 rigid bodies step in 1.2 ms a tick in Node, and a
falling pile of 2000 in 20 ms. What a tick of characters and behaviours costs in a browser is
not measured, and the plan measures it first.

## The model

Three models are on the table.

**(A) An authoritative server with state snapshots and prediction on the client.** The server
simulates and sends each client what changed, every so often; the client shows the past,
interpolated, and predicts only its own character, correcting it when the server's answer
disagrees. Quake 3 and Source work this way (Sanglard; Valve Developer Community), the talk on
Halo: Reach describes its prediction and lag compensation (Aldridge), and Gambetta's series is
the standard introduction.

**(B) Deterministic lockstep on inputs.** Only inputs travel; everybody simulates everything;
the hash is the oracle without effort. So Age of Empires networked its players on dial-up
modems (Bettner and Terrano), it is Fiedler's first strategy, and so the battlefield actors of the
talk by Doll and Guilbeault stay synchronized with no network traffic at all.

**(C) Input-authoritative, with prediction, rollback, hash checks and snapshot resync.** The
server does not wait for anybody. At each tick it applies the newest input each seat has sent
(the record stays until replaced, which is what the engine does with a character nobody feeds)
and the commands of the seats, journals them and steps. A client applies its own input at once,
marks the ticks it simulated beyond the server's confirmation as predicted, and rolls back
when the confirmed entries differ. Rollback is GGPO's idea (Cannon) applied to a whole world
with a server in the middle; the talk by Ford shows prediction by simulating ahead and
simulating again from the authoritative state. It is (B) with prediction on top: as an engineer
says in infil's interview, switch the prediction and the rollback off and a delay-based game
remains.

| | (A) snapshots and prediction | (B) lockstep | (C) input-authoritative with rollback |
|---|---|---|---|
| The player's own input | at once, corrected rarely | a round trip and a buffer late | at once, corrected when a prediction was wrong |
| What travels | state: every field that moves, for every client | inputs only | inputs only, and a snapshot at join |
| The client's processor | small: what is visible | the whole world | the whole world, and it again on a rollback |
| A hash on the client | none of its own | yes, exact | yes, exact at every confirmed tick |
| Joining late | one snapshot | a snapshot of the whole state | a save, replayed, and the entries since |
| What a new feature costs | its fields in a second format | nothing | nothing |
| Hidden information | possible: send less | none: every client knows all | none: every client knows all |
| Waits for a slow peer | never | yes, unless a server collects | never: the server holds the input instead |

**Why (C).** Weighed against what the engine is:

1. *The journal is already the replication.* What changes a world is a command, and every
   command is journaled with its tick. Replicating commands needs no new format, and a feature
   built next month replicates the day it is a command.
2. *The client's world is the truth, whole.* Rule 4 (nothing is hidden) holds on a client as on
   a server: `world.inspect`, `sim.state`, the queries and the HUD's bindings read an exact
   world, and its hash is a hash worth comparing, which is what M9's *Done when* asks for
   ("agrees with the server's state hash").
3. *The predictor is the simulation.* A stance, a vault, a reload or a weapon switch cannot be
   predicted by anything smaller than the simulation itself. (A) would need a second, partial
   character simulation that disagrees with the first: the rubber-banding prediction exists to
   hide, and a second way in against rule 1.
4. *Bandwidth is inputs.* A seat that turns sends under 5 kB/s; in play it is a few hundred
   bytes a second.
5. *It degrades to (B), and to a spectator.* A client that cannot afford the resimulation
   switches prediction off and follows the server's tick with its own input delayed, which is
   lockstep for one player; an agent or a spectator follows without input at all. One
   mechanism and a knob.

**What (A) does better**, said plainly: the client's processor does not grow with the world, a
client can be told less than everything, and joining is one message. The second is the one
that matters: in (B) and (C) every client holds the whole world in memory, and in a browser
the player can read it. Rule 4 is the promise, and here it is the price. That rules (C) out
for ranked competition against strangers. It is the developer's call (*Open*).

**Had (A) been chosen**, this is what it would cost, so that the choice is informed: a
versioned format for everything that moves and decides (what `Sim::state_hash` names: poses,
velocities, health, wounds, magazines, behaviour state, timers, projectiles, the rigid bodies),
sent 10 to 20 times a second as the difference from the last snapshot each client
acknowledged, quantised for the others and exact for the player's own character, ordered by
distance to the eye; a character simulation on the client for the prediction; lag compensation
so that what a player hits is what the player saw; and with every feature, a line in that
format. None of it is built, and none of it is needed for (C).

**Not considered further**: peer-to-peer between browsers (a page cannot listen on a socket
without a signalling service and relays, every pair needs a link, and several game masters
would have to agree on an order) and a second authoritative server for failover.

## What travels

**The entries of the server's journal.** With every notification the server sends what its
journal gained since the previous one, in order, to every seat:

- `sim.input`, `sim.fire`, `sim.release`, `launcher.part` and `launcher.charge`: what a player
  does with a character, or with a vehicle it sits in. An input is recorded when a seat's
  newest input differs from the record the character has; an unchanged input is not sent
  again, because the record stays until replaced.
- Every world command of a game master (`entity.add`, `prefab.spawn`, `gm.order`,
  `environment.set`, ...) and the other recorded play commands (`message.show`,
  `timer.start`, `sound.emit`, `body.*`, `plate.*`): the game master's hand, replicated as the
  commands it is made of.
- The state hash every `check_ticks` (60).
- The **frontier**: the server's tick, in every notification and at least every 10 ticks,
  meaning that no entry with a smaller tick will ever arrive.

**Entities and components replicate as the commands that change them** (rule 2: the document
is the source of truth) and once, whole, in the snapshot at join. There are no periodic state
snapshots.

**What is not sent, because it follows**: `sim.step` (a client steps itself, between the
entries), the events of a step (each client's own simulation raises them), what triggers and
scripts do (they run inside the step, the same everywhere) and the answer of a query (a
client's session answers from its own world).

**What is nobody else's**: the player's interface. `music.play`, `hud.set`, `ui.*`, `locale.*`
and the player's volumes are neither state nor journaled (`decisions.md`, *Music is not
simulation state*); a client runs them on its own session and they do not travel. What
everyone must see or hear is a command of the journal or follows from the world.

**On the wire.** Version 1 is JSON lines, the control protocol's envelope, so that whatever
can talk to `gamecraft-cli serve` can join a game:

```
{"id":1,"method":"net.hello","params":{"protocol":1,"engine":"0.1.0","build":"…","target":"wasm32","name":"Kim"}}
{"id":2,"method":"net.act","params":{"command":"sim.input","params":{"entity":17,"forward":1},"from_tick":12055,"seq":4712}}
```

```
{"net":"entries","params":{"entries":[{"tick":12054,"command":"sim.input","params":{"entity":17,"forward":1},"seat":3,"seq":4712}],"frontier":12057}}
{"net":"hash","params":{"tick":12060,"hash":"0221de111eb7dd5d"}}
{"id":2,"ok":true,"result":{"applied":12055,"waited":0}}
```

- A seat's acting command goes as `net.act {command, params, from_tick, seq}`. The server
  runs it as that command when its tick reaches `from_tick`, or at once when it arrived late,
  and never drops it. The entry the other seats receive is the same command at the tick it took
  effect; `seq` lets its sender find its own entries among them.
- A game master's request is the usual `engine.execute` or `batch`. The server runs it at a
  tick boundary, and the reply goes to the sender alone.
- An input carries only the fields that changed, which is what `sim.input` means ("fields left
  out keep their value"). A seat sends when its input changes and at least every
  `keepalive_ticks` (10).
- Numbers travel as JSON decimals, and `serde_json` reads them back bit for bit
  (`float_roundtrip`), so an input is the same input everywhere. The per-message compression
  of WebSocket, which a browser negotiates where it supports it, does the rest in this
  version. A binary encoding (`postcard`, already a dependency) and quantisation at the source
  are later bandwidth work, behind the same link.
- An unknown notification is skipped and counted in `net.state` (a newer server and an older
  client); an unknown method or key is refused as the control protocol refuses it. A frame
  over `MAX_NET_MESSAGE_BYTES` (1 MiB, the request limit of the control protocol) closes the
  link with a sentence. The snapshot has a cap of its own (`MAX_SNAPSHOT_BYTES`, 512 MiB): it
  is the one large message.

An entry is 60 to 350 bytes. Sixteen seats make under 80 kB/s a second downstream at the very
worst and a few kilobytes in play.

## Prediction and reconciliation

### The ticks of a client

A client that predicts runs **ahead** of the server. Its own tick `L` is the server's tick plus
a **lead** of a few ticks. The **frontier** `F` is the last tick the server has sent everything
for. Ticks below `F` are confirmed; the ticks from `F` to `L` are predicted.

```
the server   … 12054 ── 12055 ── 12056 ── 12057 ── …   steps when its clock says
                   │        │        │        │
entries        sim.input  step     step    frontier ─── sent, arriving half a round trip later
                   │                           │
a client      … 12054 ── 12055 ── 12056 ── 12057 ── 12058 ── 12059 ── 12060 ── …  L
               confirmed ────────────────── F ┴──── predicted ────────────┤
                                                   about a round trip
```

- **The lead** makes the player's own input arrive in time. A client sends `from_tick = L + 1`;
  the packet reaches the server half a round trip later, when the server's tick is about
  `L - lead` plus half a round trip's worth of ticks. So the lead is half a round trip in ticks
  plus a margin: at least `LEAD_MIN_TICKS` (2), at most `LEAD_MAX_TICKS` (30). The replies
  tune it: an input the server had to apply late (`applied` above `from_tick`) raises it by
  one, replies that always show the server waiting (`waited`) longer than the margin lower it
  by one. The fighting games in infil's interview add three frames before any rollback
  happens; the principle is the same.
- **The span** is `L - F`: the lead, the one-way delay and the batching of the notifications,
  together about a round trip plus a few ticks; with a round trip of 60 ms, 7 to 8 ticks, some
  130 ms. Over the span the other characters are simulated with the input they had: they walk
  on and keep aiming where they aimed. That is *extrapolation*, not interpolation: they are
  where they would be now if nothing changed, and the truth arrives a round trip later.
- **The client steers its own tick** towards the server's tick plus the lead, at most a tenth
  fast or slow, so that no tick is doubled or skipped, as its picture interpolates between
  ticks.

### Rollback

Each frame, before it steps, a client:

1. drains the link; entries with a tick above `L` are kept for when the client reaches their
   tick, for they need no prediction;
2. compares the entries between `F` and `L` with what it predicted for those ticks (its own
   inputs with their `seq`, and nothing else); an entry that is missing from what it predicted,
   or differs, marks its tick as the first to redo;
3. **rolls back** if there is one: it puts the newest copy of the simulation at or before that
   tick back (`Sim::clone` copies kept in a ring, one per tick for the last `RING_MAX_TICKS`,
   40), runs the confirmed entries again, predicts on to `L`, and the window's buffers drop
   what they kept for the ticks that were redone;
4. restores at the frontier instead, if the rollback would be deeper than the client can pay
   for (below), and lets its own clock catch up: its time slows for a moment rather than the
   frame hitching;
5. steps the ticks the frame is due, with the newest input, and sends what changed.

A rollback moves the own character only when something it could not know touched it: another
player who really stopped in its way, or its own packet that arrived late. A small move is
smoothed over a tenth of a second and a large one snaps, as a teleport is more honest than a
slide. The window does that on its display poses, as it interpolates, and nothing of it is in
the hash.

**What it costs.** A rollback is the span in ticks, and the span is redone whenever another
player changed an input, which while somebody aims is every confirmation. So:

```
a frame's simulation ≈ ticks due + (another input changed ? the span : 0), times the cost of a tick
```

With a tick of 0.5 ms and a span of 8 that is 4 or 5 ms a frame; with a tick of 2 ms it is the
whole frame. The server sends its notifications every `confirm_every_ticks` (2), which trades
a longer span against fewer rollbacks. The client measures its own tick (an average of its
steps) and may spend `FRAME_BUDGET_MS` (8) of a frame on simulation: prediction stays on while
`ticks due + the span` ticks fit in it, and goes off otherwise.

**Follow mode is the floor.** The client runs at the frontier and shows the picture two ticks
behind it (`INTERP_TICKS`, so that there is a tick on either side to interpolate). The other
characters are then interpolated, half a round trip and those two ticks behind, and never
corrected; the player's own input takes effect a round trip later. The window may still turn
the view with the mouse at once, which is presentation. A client that cannot predict is
slower to play, never wrong.

### What the hash check catches

Every `check_ticks` the server sends its state hash at that tick. When a client's frontier
passes the tick, it takes its own hash there, from the copy of the ring, and compares. Equal:
nothing to do, and more is proven than a replay ever could, because this state was reached
through prediction and rollbacks. Not equal: the client is **desynced**, and it:

1. stops predicting and asks for a snapshot;
2. loads it (`sim.load`: the server's save, checked by its own hash), applies the entries after
   it and follows again, with prediction off for a while;
3. reports it: `net.state` counts the `desyncs` with their ticks, the server shows the seat as
   `unstable`, and the sentence names what to look at: another build (the handshake should have
   refused it), a browser whose arithmetic differs (the first on an engine other than V8), a
   world changed by hand, or a bug. A journal that replays differently is a bug (rule 3), and a
   desync is how it is found from a distance.

A client that desyncs again within a minute stays in follow mode and says so. What happens to a
seat that keeps desyncing is the host's (`net.host {unstable: "follow"}` is the default;
`"kick"` is the other).

What the check does not catch: anything outside the hash (the interface, music) and a client
that lies about its hash. It is an oracle for honest clients, not an anti-cheat.

### Events of predicted ticks

A shot fired in a predicted tick sounds at once and its round flies. If the tick is redone and
the shot did not happen, it is reported as retracted (`net.state` lists the ticks, and the
window drops the marks and the notices it kept from them), but a sound is never unplayed. The
rule is simple and honest: **the picture follows the state; transient effects stay**. A game
that cannot live with a hit shown and then taken back holds its irreversible presentation until
the tick is confirmed, a round trip later: that is a game's choice and a later option of the
HUD, not of M9.

## Joining late and coming back

**The handshake.** The client says which protocol, engine version, build and target it is, and
who it is; the server answers with its own, the seat, the tick and the snapshot. A client of
another protocol or engine version is refused with a sentence naming both. The same version
with another build is let in and marked, for a developer's own builds: the hash check is the
real gate. The server also states a **fingerprint** of what it hands the simulation beyond the
document: the measured models, the ammunition catalog, the heightmap samples and the files of
the packs. A client with another fingerprint is refused at once ("open the same game") instead
of desyncing at the first check. The fingerprint does not exist yet; `project.fingerprint`
*(planned)* is a small host command of step 3 (the export already walks the files a world
uses). A page that cannot compute it from its bundle trusts the bundle's marker, and the hash
check decides.

**The snapshot is a save.** Version 1 of `sim.save` is the document, the tick and the journal
through it; loading replays the journal and checks the hash (`save.md`; `decisions.md`,
2026-12-04: the checkpoint reconstructs the state from the journal, and load cost grows with
play time). It is exact, it exists, and it needs no second description of the simulation's
state. The server sends it, then the entries after its tick, and the client predicts from
there. The cost is the replay, so the server keeps its journal short: **epochs**. Every
`epoch_s` (600) it saves to disk and begins a new journal at that tick whose `started_from`
names the save. That is one small engine command, `journal.epoch` *(planned)*: a journal
already records `started_from` after a load, and `gamecraft-cli replay --from SAVE --check`
already checks the entries after a checkpoint, but a loaded journal keeps its prefix, and a
server stepping 60 times a second fills the journal's 1,000,000 entries in four hours and a
half and could then save no more. With epochs a snapshot holds at most ten minutes of entries,
and the saves on disk are a persistent server's history (`decisions.md`, 2026-11-18:
operational data, not the game's source). Step 5 measures the join: the replay of ten minutes
of the example must take seconds, not minutes. If it does not, the epochs shorten, and only
then is a binary state snapshot worth its price (every field of `Sim` in a versioned format,
the solver's contact state included), which the decision of 2026-12-04 chose to avoid.

**A seat and its token.** The server gives each seat a random token; the client keeps it with
its settings. `net.join {token}` returns to the same seat and the same character.

**A player who drops.** No packet for `TIMEOUT_S` (10), or a closed link, makes the seat
`absent`, and its character follows the document's `absent` rule:

- `neutral` (the default): the server gives it a neutral input once, standing and facing where
  it faced;
- `hold`: the input stays, as it does for a character nobody feeds, so it walks on and keeps
  firing;
- `release`: `sim.release` hands it to its behaviour, if it has one, and is neutral otherwise.

The rule is journaled like any input, so every client does the same. On return the seat gets
its character back if it still exists, and a new one by the join rule if not.

**How a player gets a character.** The `network` rule *(planned)* of the server's document
says:

| Field | Meaning | Default |
|---|---|---|
| `join` | `claim`: the first character tagged `player` that no seat plays; `spawn`: `prefab.spawn` of `spawn_prefab` at the entities named by `spawn_at`, in turn | `claim` |
| `spawn_prefab`, `spawn_at` | for `spawn` | none |
| `max_players` | seats with a character | 16 |
| `absent` | what becomes of an absent seat's character: `neutral`, `hold` or `release` | `neutral` |
| `check_ticks` | the interval of the hash check | 60 |
| `epoch_s` | the server's checkpoint interval | 600 |

`net.host` takes the same names as parameters and overrides the document. A seat without a
character is a spectator.

**A host who leaves** stops the server. Its last save is the handover: another host loads it
and calls `net.host`, and the seats rejoin. Electing a peer to take over is not in M9.

## Transport

**A link is a trait.** `gamecraft-net` speaks to a `Link`: frames out, frames in, closed with a
reason, and nothing else. Three implementations: a **loopback** in one process (queues and a
scripted profile of latency, jitter and stalls; the tests and the window's preview use it),
the **native WebSocket** (a thread per connection, as the control socket is: the reader never
touches the session and hands each frame to the owner between two ticks), and the **browser's
WebSocket** (`web-sys`; the page's event loop pumps it, as a line of the control socket wakes
the window).

**WebSocket first.** It is in every browser (RFC 6455, 2011) with one API call, over one TCP
connection that is reliable and ordered, which is what a journal needs: an entry must arrive
once, in order, and nothing sent supersedes anything. It needs no signalling and no NAT
traversal (a dedicated server is reachable by construction), it is encrypted and proxied by
any web server (`wss://`), so the game server sits behind the same infrastructure as the page,
and any WebSocket client can join to test. Its weakness is TCP's head-of-line blocking: a lost
segment delays everything behind it until it is retransmitted. Prediction absorbs a stall of
the span; a longer one puts the client in follow mode until the burst arrives. Nothing is sent
that could be dropped instead, so nothing needs an unreliable datagram in this version.

**WebTransport later**, behind the same trait: HTTP/3 over QUIC (RFC 9297 for its datagrams;
the API of the W3C Working Group), which gives unreliable datagrams for inputs (the latest
wins), streams that do not block one another and faster loss recovery than TCP. MDN notes that
parts of it have varying support across browsers, it needs an HTTP/3 server (a large native
dependency) and certificates. It is the upgrade when a measured profile shows stalls the
window cannot absorb.

**WebRTC data channels: no** for a client-server game. They are for peers (ICE, STUN and TURN,
DTLS, and a signalling channel, which would be the WebSocket anyway), and their server side is
the heaviest stack of the three (RFC 8825 for the overview).

**What the engine owns and what a host owns.** Layers L0 to L3 keep their invariant (no
socket, no thread, no clock) and gain three small things: `journal.epoch`, a way to put a copy
back as the running simulation (`Session::restore_live` *(planned)*: a rewind drops the journal
entries from that tick on, as a failed transaction does), and the right of each command
(below). `gamecraft-net` (L4) owns the protocol: the wire types (serde, versioned), the server
and the client state machines, which are pure (time and links are data), the loopback link, and
the sockets behind `cfg`, native and wasm, as `gamecraft-automation` keeps its socket native
and Unix only. The hosts (L5) own the clock, the threads, TLS and the bind address:
`gamecraft-cli serve --net PORT` *(planned)* (the headless server; an agent on its stdin is
seat 0), the window (`net.host` from its start menu; a page joins with `?net=wss://…` as it
opens `?world=`), and `gamecraft-cli mcp --net URL` *(planned)* (an agent's tools on the
joined session).

**The server's clock.** Sixty ticks a second of the host's time, an accumulator as the window
has, with at most `MAX_CATCHUP_TICKS` (8) after a wake: after a stall the world runs slow for a
moment rather than spiralling, and the stall is in `net.state`. Each tick, in this order:
drain the seats' inboxes in seat order, run the acting commands that are due and the game
masters' requests, journal them, send the entries, take the hash at a check tick, step. A
window that hosts steps between its frames as it does for a person; a window the system
throttles is a poor server for others, and the headless one is the server.

## Game masters and rights

**Seats and roles.** A seat is `{id, name, roles, characters, state, since_tick, rtt_ms,
client}` with the roles `host` (seat 0: the process that runs the server; every right),
`game_master`, `player` and `spectator`. Roles are a set: a game master may play.

**Rights come from the scopes.** Every command has a scope (`control-protocol.md`), and a
right is derived from it in one place of the engine, published with the command
(`engine.commands` gains a `right` *(planned)*), so that an agent can ask who may run what
(rule 4). The `play` scope splits four ways, by a list in the spec:

| Scope | Who sends it to the server | Examples |
|---|---|---|
| `query` | every seat | `world.inspect`, `gm.overview`, `query.raycast` |
| `world` | `game_master`, `host` | `entity.add`, `prefab.spawn`, `gm.order`, `ai.set`, `inventory.move` |
| `play`, acting | the character's player, for its own characters and a vehicle one of them sits in; a `game_master` for any | `sim.input`, `sim.fire`, `sim.release`, `launcher.part`, `launcher.charge` |
| `play`, directing | `game_master`, `host` | `body.impulse`, `plate.set_wear`, `timer.start`, `message.show`, `sound.emit` |
| `play`, session | `host` | `sim.start`, `sim.stop`, `sim.step`, `sim.save`, `sim.load` |
| `play`, the player's own | nobody: it stays on the client | `sim.listen`, `hud.set`, `ui.open`, `music.play`, `audio.player.set` |

A refusal names the command, the seat and the way out: `entity.add: this seat is a player
(seat 3, "Kim"); a world command needs the game_master role: ask the host (net.role {seat: 3,
add: ["game_master"]})`.

**What stays local.** A joined session answers from its own world what it can answer truly:
queries (in prediction, marked `predicted` with how many ticks are unconfirmed), pictures, the
interface, the settings. What changes the shared world, or steps it, it forwards. An agent on
a client's control socket or MCP needs nothing new: its `entity.add` travels to the server and
the reply comes back; its `sim.step` is refused ("this session follows a server, tick 12,400
confirmed; leave with net.leave to step it yourself").

**Several masters, one order.** At a tick boundary the server drains the inboxes in seat order
and runs each seat's requests in the order they came. So the journal is one total order, every
client replays it the same, and two masters who move the same entity in the same tick see each
other's result: the second command runs on the world the first left. A game master's command is
not predicted: its id is the server's to give, and its echo arrives with the entries a round
trip later. A master in the server's own process (seat 0) waits only for the next tick. An
atomic batch stays atomic on the server.

**Rule 6 holds unchanged.** A master's command is the same command through the same
`Session::run`, journaled and replayed between the same ticks. The server is the session;
every client is a replay that predicts.

## Crates, layers and commands

**`gamecraft-net`, layer 4** *(planned)*, registered in `xtask/src/layers.rs`. It follows the
extension pattern (`architecture.md`, *Extensions*): its own crate, a cargo feature of the
window (`net`, on by default, checked both ways by `cargo xtask wasm`), and a rule of the
document (the server's `network` block). It depends only downwards: `gamecraft-engine`,
`gamecraft-sim`, `gamecraft-world`, `gamecraft-math` and serde; natively a WebSocket crate
(chosen in step 3: small, blocking, a thread per connection, as the control socket is); for
wasm `web-sys` behind `cfg`, which no layer rule forbids (`gamecraft-wasmcheck`, also at L4,
depends on `wasm-bindgen`). It depends on neither `gamecraft-render` nor
`gamecraft-automation`.

**The commands are host commands.** They open sockets and read links, which the engine (L3)
must not, and every door must reach them (rule 1). `gamecraft-automation` owns the specs of
the host's commands, so it owns the `net.*` specs and a trait, `NetBackend` *(planned)*, as it
owns `Pictures` and `Frame`. `gamecraft-net` depends on neither it nor the renderer (peers
do not depend on each other) and offers its server and client with plain methods; the hosts
implement the trait over them, as the CLI implements `Pictures` over `gamecraft-render` and
the window implements `Frame`. A host without a network lists the commands disabled with the
reason "this host has no network", as `view.render` is disabled without a renderer. The
alternative, a same-layer dependency of `gamecraft-net` on `gamecraft-automation` (an entry
in `layers::SAME_LAYER_ALLOWED`), would spare the two hosts their adapter; it was not chosen:
the layer table stays as it is.

All of these are *(planned)*:

| Command | Params | Result |
|---|---|---|
| `net.host` | `{address? = "127.0.0.1", port? = 0, max_players?, join?, spawn_prefab?, spawn_at?, absent?, check_ticks?, epoch_s?, unstable? = "follow", profile?}` | `{address, port, tick, seats: [{id: 0, roles: ["host"]}]}`; publishes the running world and starts the server's clock; the document's `network` rule gives the defaults; refused while nothing plays ("start one with sim.start") and in a browser (a page cannot listen on a socket) |
| `net.join` | `{url, name?, token?, character?}` | `{seat, tick, hash, snapshot: {kind, tick, bytes}, seats}`; connects, checks the handshake, loads the snapshot and follows; prediction comes on by itself once the lead is measured |
| `net.leave` | `{}` | `{left: true, was}`; a host stops the server and its seats are told; a client lets go of its seat |
| `net.state` | `{}` | `{mode: "off" \| "host" \| "client", address?, url?, tick, frontier_tick?, lead_ticks?, span_ticks?, rollbacks, rolled_back_ticks, retracted: [{tick}], desyncs: [{tick, at_s}], unstable, prediction: {mode: "predict" \| "follow", tick_ms?, budget_ms}, snapshot: {kind, tick, bytes, progress?}, profile, stalled_s, skipped, sent: {messages, bytes}, received: {messages, bytes}, seats: [{id, name, roles, characters, state, since_tick, rtt_ms, client: {engine, build, target}, rollbacks, desyncs}]}`; everything the link knows, as JSON |
| `net.role` | `{seat, add?: [roles], remove?: [roles]}` | `{seats}`; the host only |
| `net.kick` | `{seat, reason?}` | `{seats}`; the seat is told why; the host only |
| `net.profile` | `{latency_ms?, jitter_ms?, stall_ms?}` | `{profile}`; the simulated network of the loopback and of a native host's own links (tests, previews); what a browser's link really does is in `net.state` |
| `net.save` | `{path?, overwrite? = false}` | `{path, tick, hash, epoch}`; saves now and begins a new epoch; the host only |

Each comes with its example, its tests and a line in `docs/control-protocol.md` (*Network*),
as every command does.

**How an agent uses it.** An agent plays as it plays alone: `sim.input` for its character,
`sim.state` for what it sees. An agent directs with the world commands, if the host gave it
the role. An agent hosts: `net.host`, then the loop of the game master's guide. An agent joins
from outside with `gamecraft-cli mcp --net`, which puts the tools on the joined session, or a
script speaks the JSON lines over the socket itself.

## Tests and oracles

The oracle is the hash, as everywhere. Two or more clients and a server in one process over
the loopback, with latency, jitter and stalls as data and a virtual clock instead of wall
time: the whole run is a pure function, so it is a scenario of `gamecraft-wasmcheck`, pinned
natively and compared in Node. That proves two things at once: the clients agree with the
server, and the network logic itself (the order of the inboxes, the rule for a late input, a
rollback) gives the same bits on both targets.

| Test | Oracle |
|---|---|
| `net-loopback` (a scenario of `gamecraft-wasmcheck`): a server, two predicting players and a game master over 80 ms ± 20 ms; both walk, turn and fire; a prefab spawns midway | every client's hash at each check tick and at the end equals the server's; the rolled-back ticks, the entries and the bytes are counted and equal on both targets |
| `clone_mid_run_steps_as_the_original` | a copy taken at ticks 120, 300 and 450 of each scenario family (characters, rigid bodies, a vehicle, behaviours) continues to the same hashes at 600; and the cost: the milliseconds and the bytes of a copy, for N characters and bodies, in Node and natively |
| `prediction_applies_own_input_at_once` | with 100 ms one way, the own character has moved in the tick after the press while the server has nothing yet |
| `rollback_corrects_a_remote_character` | the other player stops; the span is redone; the hash equals the server's; the own character's path is unchanged |
| `a_hash_mismatch_resyncs_from_a_snapshot` | a test hook moves one entity of a client a little; the next check reports it, the snapshot repairs it, `desyncs` counts it |
| `a_player_joins_late_and_agrees` | joins at tick 3000 and at tick 100,000, after epochs; its hash equals the server's at the next check; the time is reported |
| `a_dropped_player_comes_back` | the link dies at tick 600: the character goes neutral, journaled; the same token returns at tick 2400 to the same character and an equal hash |
| `two_masters_are_ordered_by_seat` | both send in the same tick; the journal's order is the seats'; every client's hash is equal |
| `a_player_cannot_run_a_world_command` | the sentence names the command, the seat and `net.role` |
| `a_bad_frame_never_panics` | random bytes, a frame too long, a save that is not one, an unknown notification: errors and a closed link, counted in `net.state` |
| the socket | `gamecraft-cli serve --net` and a client window agree on the hash over a real socket, as the control socket's test does |
| `panic_hunt` | every `net.*` command with adversarial parameters |

The browser check of M9's *Done when* (two pages in Chromium and a master) is a smoke script
beside the page's own, over a local server.

## The step plan

Six steps, each small enough for one worker, each with its tests first and the tree
releasable. A world that uses nothing of a step keeps its file text and its hash.

1. **The oracle and the core, without a socket.** `gamecraft-net` at L4, in the layer table;
   the wire types of version 1; the server and the client over `Link`, with time as data; the
   loopback and its profile; follow mode only; the feed of new journal entries; the
   `NetBackend` trait in `gamecraft-automation` and the hosts' adapters over it, with the
   shape of `net.state`; the scenario `net-loopback` in follow mode; the copy oracle and its
   costs; the replay speed of a save. **Done when** `cargo xtask wasm-hash` shows
   `net-loopback` with the same hashes natively and in Node, the copy oracle is green on every
   scenario family, and the two measurements (a copy's time and bytes, a save's replay in ticks
   a second) are in the report.
2. **Prediction and rollback.** The lead and its tuning; the ring of copies; the comparison of
   predicted entries; the resimulation; `Session::restore_live`; the frontier in every
   notification; the replies that name the tick of an input; the budget and the follow floor;
   retracted events; the smoothing of display poses. **Done when** both players predict over
   the 80 ms profile (their own input acts in the tick after the press), every hash equals the
   server's, the rolled-back ticks a second are reported and within the budget, and a client
   made slow by a heavy world or a throttled clock falls to follow mode by itself and comes
   back.
3. **Sockets, seats and the handshake.** The native WebSocket listener and its threads; the
   browser's link; the handshake; seats, the join rule, the absent rule, tokens, kicks and
   timeouts; `net.host`, `net.join`, `net.leave`, `net.profile`; `project.fingerprint`;
   `gamecraft-cli serve --net` and `mcp --net`; the page's `?net=` and the start menu's item.
   **Done when** a native window and a Chromium page join a headless server on the example
   world, walk, see each other (a picture looked at) and show equal hashes in `net.state`; a
   closed tab leaves a neutral character; the same token returns to the same seat; another
   fingerprint is refused with the sentence.
4. **Rights and several game masters.** The right of every command, derived from its scope and
   published; the server's check for each seat; the order by seat; the reply to the sender; an
   agent's game master over MCP; `net.role`, `net.kick`; the game master's guide. **Done when**
   two masters and a player direct and play one scenario in the loopback with commands in the
   same tick, every client's hash is equal, a player's world command is refused by its
   sentence, `engine.commands` shows the `right`, and `panic_hunt` is green.
5. **Late join, return and epochs.** `journal.epoch`; the server's epochs and `net.save`; the
   snapshot with the entries since; the join measured; the `network` rule of the document.
   **Done when** a client joins at tick 100,000 in a bounded time (the number is in the
   report) with an equal hash, a dropped client returns to its character, and a server run
   past the old cap of the journal saves and its saves replay whole.
6. **The networked example and the desync path.** Relay (the roadmap's fifth example) played by
   two pages and a master to the end over a local server, with pinned hashes; the injected
   desync reported, repaired and counted; a sweep of latency profiles (50, 100 and 200 ms) as
   data, with the rolled-back ticks of each recorded; the ticks a second of the example in
   Chromium. **Done when** M9's *Done when* holds.

How that *Done when* is met, clause by clause:

| M9's *Done when* | Where |
|---|---|
| a headless server runs a world for two players in browsers and a game master | steps 3 and 4 (`gamecraft-cli serve --net`) |
| entities and components replicate | *What travels*: as the commands that change them, and once in the snapshot |
| each client predicts its own character and agrees with the server's state hash | step 2 (prediction and rollback), the hash check every `check_ticks` |
| a player joins late and one who dropped comes back | step 5 (a save and the entries since; the token) |
| the networked example plays to the end | step 6 (Relay) |

## Risks

- **The client's processor.** Every client simulates the world and simulates it again on a
  rollback. Only the physics numbers are measured; what characters and behaviours cost in a
  browser is not. Step 1 measures it, and follow mode is the floor.
- **The copy oracle is as good as its coverage.** A rollback is exact while `Clone` copies
  everything a step reads. A field added later and left out of a copy would make a copy step
  differently from its original, and the ring oracle must run on every scenario family to
  catch it.
- **Everyone knows everything.** In a browser the player can read the whole world. Not for
  ranked competition against strangers (*Open*).
- **Stalls on TCP.** A stall longer than the span puts a client in follow mode until the burst
  arrives; WebTransport is the upgrade if profiles show it matters.
- **Effects that were retracted.** A sound is never unplayed; the rule keeps it to transient
  effects.
- **The journal's growth** on a server that steps 60 times a second: epochs.
- **The snapshot's size**: the save of a large world as JSON is megabytes; the join is measured
  in step 5, and a binary state snapshot is the answer only if the measurement demands it.
- **The hash is self-reported.** A modified client can lie. This design is for cooperative and
  directed play.
- **Never crash.** Every frame is hostile input: lengths, counts, UTF-8 and nesting within the
  control protocol's limits, and a snapshot within its cap.

## Open

For `decisions.md`, *Open*. Each is the developer's.

1. **The model**: (C), input-authoritative with prediction and rollback (recommended); (A),
   state snapshots and prediction, if clients must not hold the whole world or must stay light;
   (B), lockstep, if a round trip of input delay is acceptable for the games built first.
2. **The whole world on every client** (a browser can read it all): accepted for M9
   (recommended: cooperative and directed play), or (A) for games with hidden information.
3. **Who simulates the behaviours**: everybody, as part of the world (recommended; no traffic
   for them, as in the talk by Doll and Guilbeault), or the server alone, with its decisions
   sent as commands, for worlds too heavy for a browser.
4. **The transport for browsers**: WebSocket first, WebTransport later behind the same trait
   (recommended); WebRTC data channels for peers only.
5. **The snapshot**: a save, replayed, with epochs (recommended; the decision of 2026-12-04),
   or a binary state snapshot now, at the price of a third description of the simulation's
   state.
6. **An absent player's character**: neutral (recommended), or its last input held.
7. **The bind address**: `127.0.0.1` by default, opened on purpose by the host (recommended).

## Sources

Public talks, papers, specifications and articles, read for the models and nothing else; no
code of any of them was consulted (AGENTS.md rule 14).

- Paul Bettner and Mark Terrano, *1500 Archers on a 28.8: Network Programming in Age of
  Empires and Beyond*, GDC 2001.
  <https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond>
- Glenn Fiedler, *Networked Physics* (2014): *Deterministic Lockstep*, *Snapshot
  Interpolation*, *Snapshot Compression* and *State Synchronization*.
  <https://gafferongames.com/post/deterministic_lockstep/>,
  <https://gafferongames.com/post/state_synchronization/>
- Gabriel Gambetta, *Fast-Paced Multiplayer*: *Client-Server Game Architecture*, *Client-Side
  Prediction and Server Reconciliation*, *Entity Interpolation* and *Lag Compensation*.
  <https://www.gabrielgambetta.com/client-side-prediction-server-reconciliation.html>
- Valve Developer Community, *Source Multiplayer Networking*.
  <https://developer.valvesoftware.com/wiki/Source_Multiplayer_Networking>
- Fabien Sanglard, *Quake 3 Source Code Review: Network Model* (2012), a description of
  released source. <https://fabiensanglard.net/quake3/network.php>
- David Aldridge, *I Shot You First: Networking the Gameplay of Halo: Reach*, GDC 2011.
  <https://www.gdcvault.com/play/1014345/i-shot-you-first-networking>
- Timothy Ford, *Overwatch Gameplay Architecture and Netcode*, GDC 2017.
  <https://www.gdcvault.com/play/1024001/-Overwatch-Gameplay-Architecture-and>
- Frederic Doll and Xavier Guilbeault, *Deterministic vs. Replicated AI: Building the
  Battlefield of 'For Honor'*, GDC 2017.
  <https://www.gdcvault.com/play/1024035/Deterministic-vs-Replicated-AI-Building>
- Tony Cannon, GGPO, the rollback networking middleware.
  <https://en.wikipedia.org/wiki/GGPO>
- infil, *Netcode, part 6: Fightin' Words* (2019), an interview on delay-based and rollback
  networking. <https://words.infil.net/w02-netcode-p6.html>
- IETF: RFC 6455, *The WebSocket Protocol* (2011); RFC 8825, *Overview: Real-Time Protocols
  for Browser-Based Applications*; RFC 9297, *HTTP Datagrams and the Capsule Protocol*.
  <https://www.rfc-editor.org/info/rfc6455>, <https://www.rfc-editor.org/info/rfc8825>
- W3C WebTransport Working Group, *WebTransport API* (work in progress), and MDN's
  *WebTransport API*. <https://www.w3.org/TR/webtransport/>,
  <https://developer.mozilla.org/en-US/docs/Web/API/WebTransport_API>

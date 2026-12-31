# Many players: the network design for M9

Decided 2026-12-09 (`decisions.md`, *The network model*). It replaces the proposal of
2026-12-05, which had every client simulate the whole world from the server's journal. That
proposal was written before the target was known; what it got right is kept and named below.
Steps 1 to 4 of the plan are built (`crates/gamecraft-net`); everything else named here that
does not exist yet is *(planned)*.

## The target

Given by the developer on 2026-12-09: one large open world, tens of kilometres wide, with many
entities, AI, vehicles, physics props and weather; tens of players on a server, up to about 64
to 128, and game masters, people or agents, who steer the running world with the same commands
(AGENTS.md rule 6); players who join late, drop and come back, in sessions of hours; native
clients and browser clients (WebGPU, wasm) in one session; a server and its clients running the
same layered project; and a player's own character and vehicle that answer at once at 50 to
200 ms of latency. It is the scale of the large open-world sandbox games, reached from public
sources only (rule 14).

## The model in five lines

1. **One authoritative server simulates the world**: the deterministic simulation, the
   journal, the saves and the state hash are the server's, as they are a single player's today.
2. **Clients are told state, not inputs**: for each client the server picks the entities that
   are *relevant* to it (near what it plays or watches) and sends their quantised state as
   acknowledged differences, most urgent first, within a byte budget per packet.
3. **A client predicts only what it plays**: its own character and the vehicle it drives, by
   running the same simulation code on its own input over its small part of the world, and
   correcting itself when the server's answer differs. Everything else is shown a little in
   the past, interpolated.
4. **The document travels reliably, the motion as state**: what a game master changes is a
   journaled command whose result (the records it changed) is sent reliably and in journal
   order; what moves 60 times a second is state that may be lost and is simply sent again,
   newer.
5. **One link, made of datagrams**: every packet may be lost, repeated or late, and the
   protocol is built for that. WebSocket carries it first, in every browser; WebTransport's
   datagrams carry the same packets later without a change above the link.

## Why not the proposal of 2026-12-05

The proposal ("one authoritative journal, simulated by everyone", its model C) has real
strengths: inputs are all that travels, a feature replicates the day it is a command, and
every client holds an exact world with a hash. Against the target it fails on four counts:

- **The client's processor grows with the world.** Every client would step every character,
  behaviour, vehicle and body of a world tens of kilometres wide, in a browser where a tick
  costs about twice the native time (`design/physics.md`, *Risks*), and step it *again* on
  every correction. The cost of a correction is the latency in ticks: Cone counts "200 ms
  ping, 120 Hz = 24 correction frames" for a game of eight cars and a ball, and Fiedler calls
  25 resimulated steps a frame to hide 250 ms unrealistic. With 128 players somebody's input
  changes in every tick, so every tick is a correction.
- **Nobody has shipped it at this scale.** Lockstep and its rollback variants are documented
  at 2 to 8 players (Bettner and Terrano: 8; Fiedler: "2-4 players at most"). An authoritative
  server with relevancy is what is documented at 64 to 100 and more (Epic's Replication Graph:
  100 players and about 50,000 replicated actors). The research found no source that reports
  the first model at 64 players, and none that proves it impossible: the evidence is the
  absence of an example and the arithmetic above.
- **Joining costs the session's length.** A journal replays from its start or from a
  checkpoint, so a join after three hours pays for minutes of play, and the proposal needed
  epochs to bound it. With state replication a join costs the document and the entities near
  the player, whatever the hour.
- **Everybody knows everything.** Every client would hold the whole world, readable in a
  browser. The proposal said so itself and ruled itself out for play against strangers.

Its cross-platform demand is also total: one differing bit on one browser desyncs the
session, where under a server it is a correction of one character. The engine has that
determinism today (`cargo xtask wasm-hash`) and keeps it, but no longer stakes the session on
it.

**What is kept from it**: the server's journal as the order of everything that changes the
document; seats, roles and rights derived from command scopes; the handshake with a project
fingerprint; the token that returns a player to a seat; the absent rule; the link as a trait
with a loopback whose latency is data; the virtual clock in tests; the hosts' split (the
engine has no socket); the `net.*` commands as host commands behind a trait of
`gamecraft-automation`; rollback over a ring of copies, now over the client's small part of
the world only; follow mode as the floor for a slow client; and epochs for a persistent
server's saves.

## What determinism is still for

The simulation stays deterministic and the state hash stays its oracle (rule 3). It is used
where it pays:

- **On the server**: the journal replays to the same hash, a save resumes to it, and a run is
  a test.
- **For prediction**: the client predicts with the same code the server runs, bit for bit on
  both targets, so a prediction is wrong only when something the client could not know touched
  its character. Fast games under a server do the same (Ford; Cone): determinism makes
  corrections rare, it does not carry the session.
- **In tests**: the whole of a server and its clients over the loopback is a pure function of
  its seeds, so its counts and bytes are pinned.

What a client can no longer have is the server's state hash: it does not hold the server's
state. Three smaller oracles replace it, all exact:

- **A replica is equal, not close.** State is quantised to integers on the server before it
  is sent, so a client's replica of an entity is bit for bit the server's quantised state of
  the tick it is labelled with. The tests of step 1 check exactly that, in every tick.
- **The interest hash** (built in step 7, *As built: step 7*): every `check_ticks` the server hashes, per
  client, the replicas that client has acknowledged, and the client hashes what it holds; a
  difference is a protocol bug, counted in `net.state` and repaired by sending that client's
  entities whole.
- **The predicted character is exact** *(planned, step 4)*: the server sends the owner its
  own character's state unquantised with the number of the last input it applied; the client
  compares it with what it predicted for that input, bit for bit.

## Who owns what

| What | Who simulates it | What a client holds |
|---|---|---|
| The static document: terrain, roads, plants, buildings, entities nothing moves | nobody; it is data | all of it, from the project both sides open and the server's edits since |
| The environment: time of day, weather | the server | all of it; it is small and global |
| A player's own character, and the vehicle it drives | the server, authoritatively; the owner's client predicts it | the exact state, with the input it answers |
| Other players' characters, AI characters, vehicles, rigid bodies | the server alone | a quantised replica while it is relevant; nothing otherwise |
| Behaviours, triggers, scripts, timers, damage, inventories | the server alone | their results: state, document edits and events |
| Projectiles | the server alone | the events of a shot and its hits near the client; the shooter's client draws its own round at once |
| The interface: HUD, menus, music, the listener | each client | its own; it does not travel |

**The server is the only authority.** No client is trusted with a position, a hit or the
ownership of a body. Fiedler's authority scheme for shared physics and the client-owned
entities of the OneSync documentation are the alternative, and Fiedler says what it costs: his
is for "co-operative play only", because it is not secure. With game masters and strangers in
one world the server decides. "Owner" here means only: the seat whose input moves the entity
and whose client predicts it.

**Behaviours run on the server only.** A client that ran them would need every input they
read, which is the whole world again.

## What travels

Three kinds of traffic, after the three channels Aldridge describes (state with eventual
delivery of the latest value, events, and control), each built on the same datagrams:

**State, eventually.** For every entity that moves (a character, a rigid body, a vehicle: what
`gamecraft_net::capture` reads off the simulation) the server holds a *replica*: its position
in millimetres, its yaw, pitch and roll in 65536ths of a turn, its velocity in centimetres a
second and its flags, all integers. A millimetre holds over the whole range, so a world tens
of kilometres wide costs a longer first record and no precision (rule 8). Every
`send_every_ticks` (3: twenty packets a second, the rate Source defaults to) each client gets
one packet of at most `packet_budget_bytes` (1200, under the 1400 at which Quake 3 fragments
and under a common path's MTU): the records of the relevant entities whose state it has not
yet acknowledged, most urgent first. A record is a *difference* from the newest state of that
entity the client acknowledged (a byte of what changed, then small integers, a byte each for a
step of a walk), or the state whole when there is no such baseline. Nothing is resent because
it was lost: the next packet carries the entity's state of *then*, against the same baseline.
That is Fiedler's state synchronisation and the Quake 3 delta against an acknowledged
snapshot, per entity instead of per snapshot, because with a budget not every entity is in
every packet.

**The document, reliably and in order** (built in step 2, *As built: step 2*). A world
command that reaches the server's running world is journaled, as today, and what it changed of
what every client holds (the static document and the environment; the rules later) is sent to
every seat in journal order over a small reliable channel of the protocol: numbered,
acknowledged, resent. It travels as the records the command changed, not as the command, so a
client that holds only part of the world never runs a command against it. Such changes are
rare (a game master's hand, a script's action) and must arrive. An entity that moves is not
announced to everyone: its document record (its components) travels with its first replica,
to the clients it is relevant to, and is dropped by them when it leaves. So a client's
document is what is near: since 2026-12-11 the records of the cells round its view points and
what is relevant, and not the static world whole (*As built: a client's resident set*). The
ground a tool or a wheel moves travels the same way, as a difference of the samples that
changed, reliably and in order with the document (*As built: moved ground and tools*). So
does the ground a game master sculpts: the terrain is a recipe (where its heights come from,
its layers and its strokes), and what travels is the strokes as a difference and the recipe
when it changed, never the height field, which every client rebuilds (*As built: sculpted
ground*).

**Events, once** (built in step 8, *As built: step 8*). A shot, an impact, a sound, a notice: what the
simulation raises in a tick and nobody can ask for later. The server sends an event to the
clients it is relevant to (by its place and its reach: a sound by its audible radius), in the
next packet and not again. A lost muzzle flash is not worth a resend; an event a game must not
lose (an objective) is a document command instead. A message on the HUD is neither: since
2026-12-10 it travels the reliable channel, for it is in no document and in no hash (*As
built: messages and a seat's role*).

**Input, redundantly** (built in steps 1 and 2). A client sends its input record with the tick it is for, thirty to sixty
times a second, and with it the acknowledgement of the state packets it received (the newest
number and a mask of the 64 before it). An input packet repeats the inputs the server has not
yet acknowledged (the sliding window of Ford's talk), so a lost packet costs nothing. The
server buffers a few ticks of each client's inputs and, when the buffer runs dry or fills,
tells the client to run a little faster or slower (Cone's upstream throttle; the time dilation
of Ford's talk) rather than waiting for anybody.

A world command of a game master, a query and every other request go over the reliable
channel as the control protocol's `{id, method, params}`, and the reply comes back the same
way.

## Relevancy

**What a client is told** is decided per client, every time a packet is built
(`gamecraft_net::Server::send`):

- Its **view points**: where its own entities are, and any extra points it was given (a game
  master's free camera, a spectator's). When its character is gone the last points hold.
- An entity **enters** when it is within `enter_m` (1000) of a view point and **leaves** only
  beyond `leave_m` (1100): the band between them is hysteresis, so an entity at the edge does
  not flap, each flap costing a whole record. Classic relevancy is the same distance test
  (Epic, *Actor Relevancy*). The default is a first number for long sight lines, larger than
  the 424 units the OneSync documentation gives as its culling radius; a world chooses its own
  in its `network` rule.
- Its **own entities are always relevant** and are written first, outside the budget.
- At most `max_entities` (4096) at once, the nearest first.
- A client is told an entity **left**, in every packet until it acknowledges one; an entity
  removed from the world leaves the same way.

**What goes first** is a priority accumulator (Fiedler; Aldridge): every relevant entity with
news gains priority each packet by its closeness (inverse-square beyond `near_m`, 50, so an
entity twice as far is updated a quarter as often when the budget binds), the highest are
written until the budget is full, and what was written starts again from zero. Nothing
starves: what waits keeps gaining. "Never fully reliable" is what allows this (Aldridge).

**Later, by measurement** (the grid built in step 9, *As built: step 9*; the rest
*(planned)*): per-entity radii (a vehicle is seen further than a prop), direction and size in
the priority, a spatial grid instead of a test of every entity for every client (Epic built the Replication Graph because exactly that test saturated
a server at 100 players and 50,000 actors), dormancy for what sleeps, and a wider, slower ring
for what is far.

**Hidden information** follows: a client never receives what is not relevant to it. What is
relevant it does receive, also behind a wall; sight-based relevancy is not in M9.

**What a player may read** is the same set, on the server (`gamecraft-net`'s `knowledge`,
*As built: what a player may read*): a reading a player seat sends is answered only of what
that seat's client holds, which is every entity that does not move, the moving entities
relevant to it, its own, and what hangs on those. A reading that names a moving entity outside
that set is refused with a sentence an agent can act on, and a reading that lists is cut down
to it. Two decisions are taken there and not left to a reading: how many rows were left out is
never said, for a count of what is hidden is a radar (ask the count within a disc, move the
disc), and a ray that met what the seat does not hold is answered as a ray that met nothing,
for a hit on something unnamed still says where something stands. A game master, a spectator,
the host and a local session read the whole world.

## Prediction and reconciliation (built in step 4, *As built: step 4*)

**The client's world is small.** It holds the static document and the entities relevant to it,
in a `Sim` of its own. Each client tick:

1. the replicas of the others are written into that simulation at the interpolated state of
   the *render tick*, which is `interp_ticks` (6: two packets, the 100 ms Source defaults to,
   enough to bridge one lost packet) behind the newest state received; they are proxies:
   placed, never stepped by a behaviour or an input;
2. the client's own character, and the vehicle it drives, take the newest local input and the
   simulation steps, so the player's own input acts in the next tick whatever the latency;
3. the input is sent with its number and its tick.

**Reconciliation** is Gambetta's: when the server's exact state of the own character arrives
with the number of the last input applied, the client compares it with what it predicted for
that input. Equal, bit for bit, is the usual case. Different, it puts back the copy of its
simulation at that tick (a ring of `Sim::clone` copies, the proposal's idea, now of a world of
hundreds of entities instead of all of them), writes the server's state into it, and steps
again through the inputs sent since. At 100 ms each way and 60 ticks a second that is about 12
ticks of a small world, and only on a real surprise. A small correction is smoothed on the
display pose over a tenth of a second and a large one snaps; neither is in any state.

**The client leads the server** by half a round trip plus the server's input buffer, and
steers its own tick by at most a tenth to keep it there.

**What is predicted**: the own character's movement, stance, vault and the like, and the
vehicle a player drives, with its passengers carried as its children. **What is not**: other
characters, bodies the player pushes (they are corrected by the server's state a moment
later), damage, and anything a behaviour decides. A game that is a ball and eight cars
predicts every body (Cone); an open world of thousands cannot, and Epic's documentation
offers the same split (resimulation for a physics pawn, interpolation for the rest).

**The cost is measured before it is relied on.** `Sim::clone` copies the world it holds, and
a client's world still holds the whole static document. Step 4 measures a copy of a client's
simulation, in milliseconds and bytes, natively and in Node; if it is too dear the ring keeps
the state of the predicted entities alone, which is a narrower `Sim` interface, not another
model.

**Follow mode is the floor**: a client that cannot afford to predict, or an agent that does
not need to, shows its own character as it shows the others, a round trip late and never
wrong.

## Lag compensation (built in step 8, *As built: step 8*)

A player aims at what the client shows, which is the past: the others are `interp_ticks`
behind the newest packet, which is itself half a round trip old. So that a hit on the screen
is a hit, the server keeps the poses of every character for the last `rewind_s` (1, as Source
does) and, when a shot of a client arrives, places the round where the shooter was and tests
its first flight against the others *as the shooter saw them*: at the server's tick minus the
client's latency minus its interpolation delay (Bernier's formula), by at most
`max_rewind_ticks` (24, 400 ms, built; the 250 of the first plan refused every shot at 100 ms, *As built: step 8*; Ford's talk as reported disables it near 220). Rounds here fly as
projectiles with drop and time of flight, so the rewind covers the stretch the round flew
while the packet travelled; from there on it is an ordinary round of the server's tick.

The price is Bernier's: a player who has just reached cover can still be hit by one who saw
them in the open a quarter of a second ago. The cap bounds it, and it favours the one who
aimed well. A game changes the cap, or turns it off, in its `network` rule.

## Joining late, dropping, coming back (built in steps 2 and 7, *As built: step 7*)

**The handshake.** A client states its protocol version, its engine version and build, its
target and the **fingerprint** of its project (the packs' files and what the host hands the
simulation beyond the document). Another protocol or engine version is refused with a sentence
naming both, another fingerprint with "open the same game". A peer at a relay states it too,
in its hello, and reads it in the relay's card and welcome: another version is refused by the
relay at the hello and by the peer at the card or the welcome, with the same sentence
(*As built: the protocol version at a relay*, 2026-12-30).

**A join costs the document and the neighbourhood.** The server sends what its document
differs by from the project both opened (the edits of the session, as one compacted
document rather than the commands that made it), over the reliable channel in chunks, then the
environment, and gives the client a seat and a character. From the first state packet on the
client is like any other: it has no baselines, so what is relevant comes whole, nearest first.
Nothing is replayed, and the cost does not grow with the hours played.

**A seat and its token.** The server gives each seat a token, a draw from the system's
randomness (`gamecraft-net/src/token.rs`; since 2026-12-28: until then a number of the engine's
seeded generator, seed 1, the same first token on every server and computable from any
other); `net.join {token}` returns a player to its seat and its character. Neither a state
hash nor a replay depends on a token. A hello that is refused (a token no seat has, a full
server, another world) leaves the connection open for a better one until its fifth: then the
connection is let go and the host closes it (`MAX_REFUSED_HELLOS`). Neither a state hash nor a
replay depends on a token.

**A player who drops.** No packet for `timeout_s` (10) makes the seat `absent`, and its
character follows the document's `absent` rule: `neutral` (the default: a neutral input once,
standing where it stood), `hold` (the input stays), `release` (its behaviour takes it) or
`remove`. The seat is kept for `absent_keep_s` (300). Both are the world's (`network.set`,
since step 10), the server's configuration where the world says nothing.

**How a player gets a character**: the `network` rule of the server's document, `join`:
`claim` (the first character tagged `player` nobody plays) or `spawn` (a prefab at named
entities, in turn).

**A persistent server** saves as a single player does (`sim.save`), every `epoch_s` (600),
and starts a new journal at each save (`journal.epoch`, `net.save`), so its journal stays
short and its saves are its history. That is the server's own recovery; no client depends
on it.

## Game masters and rights (built in step 6, *As built: step 6*)

**Seats and roles.** A seat is `{id, name, roles, characters, state, rtt_ms, client}` with
the roles `host` (seat 0: the process that runs the server), `game_master`, `player` and
`spectator`. Roles are a list without repeats: a game master may play.

**Rights come from the scopes.** Every command has a scope (`control-protocol.md`), and a
right is derived from it in one place and published with the command (`engine.commands` gains
a `right`), so an agent can ask who may run what (rule 4):

| Scope | Who may send it | Examples |
|---|---|---|
| `query` | every seat, answered by the server from the whole world for a game master and from the seat's own relevant entities for a player | `world.inspect`, `gm.overview`, `query.raycast` |
| `world` | `game_master`, `host` | `entity.add`, `prefab.spawn`, `gm.order`, `environment.set` |
| `play`, acting | the character's player, for its own characters and the vehicle one of them drives; a `game_master` for any | `sim.input`, `sim.fire`, `sim.release` |
| `play`, directing | `game_master`, `host` | `body.impulse`, `timer.start`, `message.show`, `sound.emit` |
| `play`, session | `host` | `sim.start`, `sim.stop`, `sim.save`, `sim.load` |
| the player's own | nobody: it stays on the client | `hud.set`, `ui.open`, `music.play` |

A refusal names the command, the seat and the way out.

**A game master sees more.** Its view points are its camera's, wherever it flies, and it may
have several (`MAX_VIEW_POINTS`, 8); `gm.overview` and the queries are answered by the server,
which has the whole world, so a game master directs places it is not looking at.

**Rule 6 holds unchanged.** A master's command runs on the server's session between two
ticks, through the same `Session::run`, journaled; several masters are ordered by seat within
a tick, so the journal is one order. Nobody predicts a master's command: its result arrives
as state and as document edits a round trip later.

## Transport

**A link carries datagrams** (`gamecraft_net::Link`): a frame goes out, a frame may come in,
and it may have been lost, repeated or overtaken. Everything above is built for that: state
is acknowledged and sent newer, inputs are repeated, and the reliable channel numbers and
resends. So one protocol runs on every transport, and the transport is chosen per client.

- **The loopback** (built): a queue in one process whose latency, jitter, loss and
  duplication are data and whose time is the tick it is handed. The tests and a window's local
  preview use it.
- **WebSocket, first** (native side built in step 5): binary frames over `wss://`. It is in every
  browser, needs no signalling, and sits behind the same web server as the page. On it a
  frame is never lost, only late: TCP's head-of-line blocking delays everything behind a lost
  segment, which a client sees as a stall and bridges with its interpolation delay.
- **WebTransport, second** *(planned, step 9)*: datagrams over HTTP/3. A lost datagram is
  simply lost, which is what this protocol wants. It is in Chrome 97, Firefox 114 and Safari
  26.4 and later (MDN: Baseline since March 2026; W3C Candidate Recommendation of 2026-07-30),
  so it is no longer a bet, but a browser before those and a network that blocks UDP still
  need the WebSocket; a client tries WebTransport and falls back. A native client uses the
  same two.
- **WebRTC data channels: no.** They offer unreliable delivery too, at the price of ICE, STUN,
  TURN, DTLS and a signalling channel, which Fiedler calls heavy for a client and a server.

**What the engine owns and what a host owns.** L0 to L3 keep their invariant: no socket, no
thread, no clock. `gamecraft-net` (L4) owns the protocol and its state machines, pure, with
time and links as data, and later the sockets behind `cfg`. The hosts (L5) own the clock, the
threads, TLS and the bind address: `gamecraft-cli serve --net ADDR` and `gamecraft-cli join URL`
(built 2026-12-09), and the window's `net.host` and `net.join`, a page that joins with
`?net=ws://…` and `gamecraft-cli mcp --net URL` (built 2026-12-10). **The bind address is
`127.0.0.1` by default** and is opened on purpose.

**The commands are host commands** (built, 2026-12-10: `gamecraft-automation`'s `NetBackend`
and `Remote`): `net.host`, `net.join`, `net.leave`, `net.state`, `net.role`, `net.kick`,
`net.profile` and `net.save`, their specs owned by `gamecraft-automation` behind a trait as
`Pictures` is, so every door reaches them (rule 1) and a host without a network lists them
disabled with the reason. `net.state` reports
everything the link knows as JSON: per seat the round trip, the packets and bytes each way,
the relevant entities, what was deferred by the budget, and the bad packets (rule 4).

## The budget

What the defaults come to, per client, at the worst (a packet full every time):
1200 bytes x 20 a second = **24 kB/s, 192 kbit/s** down, and a few kB/s up. A server of 128
clients sends at most 3.1 MB/s. For comparison, from the sources: Source's defaults were 4.5
to 10 kB/s; Fiedler's demos budget 256 kbit/s a player; Aldridge reports 45 kbit/s to a
client, about 1 kbit/s for each character at the quality of combat. Step 1 measures what the
protocol really uses (*As built*).

## As built: step 1 (2026-12-09)

`crates/gamecraft-net`, layer 4, depending on `gamecraft-sim`, `gamecraft-world` and
`gamecraft-math` only, with no socket, clock or thread:

- `wire`: bytes and variable-length integers; a reader that never indexes.
- `replica`: the quantised replica, its difference (`Delta`), and `capture`, which reads the
  replicas of every character and rigid body off a running `Sim`.
- `packet`: the two packets of version 1, a state packet and an input packet, with their
  caps.
- `server`: relevancy with hysteresis, the priority accumulator, the byte budget, the
  per-entity baselines moved by acknowledgements, leaves, and the counters of its work.
- `client`: the replicas a client holds, each with the tick it is of, a short history to
  apply differences to, and the acknowledgement it sends.
- `link`: the `Link` trait and the loopback.

Its oracles, all over the loopback with time as data:

| Test | Oracle |
|---|---|
| a server and two clients, no loss | in every tick, every replica a client holds equals the server's replica of the tick it is labelled with; an entity that was never within `leave_m` was never sent |
| the same with loss, jitter and duplicates | the same equality in every tick; when the world stops, each client holds exactly the server's relevant entities, in their final state |
| a crowd larger than the budget | no packet above the budget; every entity is updated; everything converges when the world stops |
| an entity at the edge | enters once and does not leave within the band |
| a running `Sim`, two characters walking on inputs sent as packets, a third far away | each client's replica of the other equals the quantised state of the server's simulation at its tick; the far one is never sent |
| bad packets | random bytes, every truncation of a valid packet and wild counts are errors, never panics |
| the measurement | bytes a tick per client for 128 players, spread over 8 km and crowded, pinned |

**Measured** (the pinned test; 128 clients, the defaults, 3 ticks of latency, no loss, the
second 300 ticks of 600; scripted walkers at 1.5 m/s that also turn, in integers):

| | Spread: 2128 entities over 8 km, 1128 of them walking | A crowd: 628 entities within 200 m, all walking |
|---|---|---|
| Relevant to a client, on average | 93 | 628 (all) |
| Down, per client | 214 bytes a tick: 12.8 kB/s, 103 kbit/s | 398 bytes a tick: 23.9 kB/s, 191 kbit/s (the budget) |
| Down, the busiest client | 309 bytes a tick: 18.5 kB/s | 398 bytes a tick: 23.9 kB/s |
| Largest packet | 1199 bytes | 1199 bytes |
| Records that waited for a later packet | 0 | 536 of 628 a packet: an entity is updated about 3 times a second on average, the near ones more often |
| Up, per client (acknowledgements only) | 9.4 bytes a tick: 0.56 kB/s | the same |
| Distances computed per send | 272,384: every client against every entity | 80,384 |

A record of a walker that moved and turned is about 13 bytes. The server of the spread world
sends 1.6 MB/s in all, that of the crowd 3.1 MB/s. Two things the numbers say for later
steps: a crowd is bound by the budget, so the priority decides what a fight looks like (step
9: direction, size, and a slower rate for what is far); and the all-pairs test is what the
grid of step 9 replaces.

**Found by the first run**: under loss and jitter an overtaken record named a baseline that
the newer record had already let go, and was counted as a missing baseline (362 in the run),
which also kept its packet from being acknowledged. Such a record is stale: the newer state
is held. It is now counted so, and a baseline truly missing stays an error of the protocol
that the tests hold at zero.

It does not yet apply a replica to a client's world, send a document, order inputs by tick,
or open a socket.

## As built: step 2 (2026-12-09)

The session over the core, in `crates/gamecraft-net` still without a socket, a clock or a
session of the engine: [`NetServer`] and [`NetClient`] are state machines a host drives with
the tick and the bytes, and the host runs what they ask on its own `Session`.

- **The handshake** (`control`): a client says hello (its engine version, its target, the
  fingerprint of its project, its name, the role it asks for and, to return, its token) every
  30 ticks until the server answers. Another engine or another fingerprint is refused with a
  sentence that names both ("open the same game, with the same packs, on both"). A player is
  given the first character, in id order, that stands on its own and nobody plays; a spectator
  and a game master are given none. The welcome carries the seat, a token drawn from the
  system's randomness (`token.rs`; `SessionConfig::seed` names one for tests only), the
  server's tick and the entities.
- **The reliable channel** (`reliable`): messages cut into numbered units of at most 1000
  bytes, sent in a session packet within its budget, acknowledged by one cumulative number and
  sent again after `resend_ticks` (12). An inbox puts them back in order and hands each message
  out once; a sender never runs more than 512 units ahead. Every size is capped: a message at
  8 MiB, what waits at 64 MiB; a client that cannot keep up goes absent.
- **The messages** (`message`, JSON, for they are rare): a request and its reply (the control
  protocol's command, for the server's session), an edit of the document, and the records of
  moving entities.
- **The document stream.** What travels is the *result* of each journaled command, not the
  command: the records of the entities that do not move and changed (`[id, entity]`, or
  `[id, null]` for one that went), the environment when it changed, the next entity id, and
  the journal's length after the command, which orders the edits. A client holds part of the
  world, so running the command again on its copy could come out otherwise (a place on a
  ground it has, a reference to an entity it has not); a record is exact. The host calls
  `sync_document` after each command it ran, so edits go out in journal order; every send it
  is called again for what the ticks changed, the environment at most every
  `environment_every_ticks` (60), since a clock that runs changes it every tick. A joining
  client is sent, in one edit, what the shown document differs by from the one both opened,
  and is told to drop the moving entities of the opened one: a join costs the difference, not
  the hours played (step 7 builds on this).
- **Moving entities' records.** The entities that move (a `character` or a `body`, and what
  hangs on them) are not in the edits. Each client is sent the record of those relevant to it
  when they become relevant or their record changes, without their pose (the replicas carry
  it), and is told when they leave.
- **The input record** (`input`): the parameters of `sim.input` without the entity, as a list
  of fields: a known key is one byte, an unknown one is written out, a number keeps its exact
  bits. A walk is under 16 bytes. The input packet now carries the inputs of the ticks up to its
  newest that the server has not yet acknowledged (at most 16), so a lost packet costs nothing;
  an acknowledgement alone is as long as in step 1, so the pinned bytes of step 1 hold.
- **The server's input buffer.** Inputs wait by tick; `take_inputs(tick)` hands the host each
  seat's input for that tick, which the host applies with `sim.input` before the step. A tick
  whose input had not arrived is counted (`inputs_missing`) and the character keeps its last
  input; an input for a tick that passed is dropped, one too far ahead (`max_input_ahead_ticks`,
  120) too. Every session packet tells the client the server's tick and how far ahead its
  inputs are buffered (`depth`), which step 4's steering of the client's lead reads.
- **Absent seats.** A seat not heard from for `timeout_ticks` (600) goes absent: the
  replication forgets its client whole, so a client that never acknowledged leaves nothing
  behind (step 1's open `leaving` list). The seat keeps its token and its characters; a hello
  with the token returns to it and is sent the document afresh. The server closes the seat's
  socket with a close frame that says why (code 1000; *As built: a seat let go is told*, below),
  and a window that named its session returns with its token.
- **`net.state`** (`gamecraft-automation`): a host command behind the trait `NetBackend`, as
  pictures are behind `Pictures`; a host without a session lists it disabled with the reason.
  `NetServer::state_json` and `NetClient::state_json` are what a backend answers.

Its oracles (`tests/session.rs`, a real engine session as the server, two players and a game
master, every link at 3 ticks of latency, 2 of jitter, 10 % loss and 5 % duplicates):

| Test | Oracle |
|---|---|
| a game master and two players share one world | the master's `entity.add`, `environment.set` and `entity.add` succeed and reach every client in journal order; each client's document equals the server's for every entity that does not move, and for the records of the moving entities relevant to it; the far character never reaches it; every input a player sent acts on the server in its tick, exactly as sent, though input packets were lost; no tick's input is missing; `net.state` reports seats, roles, inputs, edits and the replication |
| another game or engine | refused with a sentence naming both |
| a client that falls silent | goes absent after the timeout; the replication forgets it; its packets are errors |
| hostile packets | 30,000 random packets to an unseated connection, a seated spectator and a client: errors, never panics; the player beside them plays on with no bad packet and no missing input |

[`NetServer`]: ../../crates/gamecraft-net/src/session.rs
[`NetClient`]: ../../crates/gamecraft-net/src/session.rs

## As built: step 3 (2026-12-09)

A client's world, in `gamecraft-net`'s `view` module and `NetClient`:

- **The timeline.** After every state packet the client keeps, per entity it holds, the
  states it received with the server's tick each is of (at most 32 each). An entity it no
  longer holds is forgotten.
- **The render tick** is `interp_ticks` (6 by default, at most 600) behind the newest state
  received. At six, with a state every third tick, one lost packet is bridged: the render
  tick still lies between two states.
- **The pose** at the render tick is the state of that tick when one arrived, exactly (the
  millimetres back to metres, as the server's replica); between two states, on the straight
  line between them, each angle the shorter way round. Before the first state it is the first,
  past the newest the newest: a proxy is never extrapolated, never somewhere the server did not
  put it.
- **`NetClient::shown_world`** (and `world_at(tick)`) is the document the client holds with
  every moving entity placed at its pose: a `World`, so an engine session over it answers
  `world.inspect` and `entity.get`, and a renderer draws it. Nothing in it is stepped; no
  behaviour or input moves a proxy. `net.state` of a client gives `render_tick` and
  `interp_ticks`.

The design's *`Sim` of its own* on the client is left to step 4, which needs it for the
prediction of the client's own character; for the others a world placed at the render tick is
the whole of it.

| Test | Oracle |
|---|---|
| `tests/session.rs`: a client shows the other player where the server had it | over links that lose 10 % and duplicate 5 %, after every tick and for each client, the other player's shown pose equals the server's replica of the render tick wherever a state of that tick arrived, and is within 5 cm of it where the render tick fell between states; the render tick follows the server's at `interp_ticks` plus the latency; `entity.get` through an engine session over the client's world answers the server's replica of that tick to the millimetre |
| `apps/gamecraft-cli/tests/net_view.rs` | a picture of a client's world from over its own character's shoulder shows the other player: drawn without that proxy, the picture differs by thousands of pixels centred where the shown pose projects (`net-view-client.png`) |

## As built: step 4 (2026-12-09)

Prediction and reconciliation, in `gamecraft-net`'s `predict` module, over two small
additions below it: `Sim::character_state` and `Sim::set_character_state` (`gamecraft-sim`:
what a tick of a character's movement reads and writes, its entity's position and yaw and its
`Body`) and `Session::set_character_state` (`gamecraft-engine`, not a command: the server's
state written into a client's copy).

- **The exact owner state** (`Exact`): position, yaw, velocity, posture, limbs, the ticks off
  the ground and three flags, as their bits (125 bytes at most). After each step the host
  calls `NetServer::note_owners`; every session packet of the send cadence carries the states
  of the characters its seat plays, labelled with their tick. Inputs act by tick, so that tick
  is also the last input applied. A client's session packet that carries one is refused.
- **The predictor** (`Predictor`) runs an engine session of its own over the world the client
  shows and steps it with the engine's own commands (`sim.input`, `sim.step`), so an input does
  on the client what it does on the server, to the bit. It starts from the first owner state
  and steps to the tick of the newest input sent. Every tick it places the others where the
  client shows them, applies the own input, steps, and keeps a copy of the session (a ring of
  120 ticks). A server state is compared with the prediction of its tick: equal, nothing
  happens; different, the copy of that tick takes it and the ticks since are stepped again with
  the inputs sent. When the client's world changes (an edit, a record that came or went), the
  predictor starts again from the newest server state and steps back to where it was
  (`NetClient::world_version`).
- **Follow mode is the default**: a client without a predictor shows its own character as it
  shows the others.

**Open**: the steering of the client's lead (the session packet's `depth` is there to read;
the tests stamp a fixed lead of the latency plus four ticks); the smoothing of a correction on
the display pose; the cost of a copy in Node (natively it is printed by the first test); a
vehicle the player drives. The engine has no shove of one character by another (characters
walk through each other, `gamecraft-sim`), so the correction is proven with a move the client
cannot foresee: the server puts the character two metres aside, as a game master's
`entity.set` does.

| Test (`tests/session.rs`) | Oracle |
|---|---|
| a player predicts its own walk to the bit at 100 ms each way | the prediction made as a key is pressed already walks and equals the server's state of that tick; every server state equals the prediction of its tick, bit for bit, and nothing is ever corrected |
| a move the client cannot foresee | is corrected within a round trip (12 ticks); before it and from a round trip after it every prediction is the server's state of its tick, to the bit |
| the sweep of 50, 100 and 200 ms | eight moves of a walking player: one or two corrections each, the ticks stepped again a second reported, growing with the latency, no input missing |
| `gamecraft-sim`: a state written into another simulation | goes on as the original, to the bit; a state that is not a character's or not finite is refused and changes nothing |

## As built: step 5, the native half (2026-12-09)

- **WebSocket framing** (`gamecraft-net`'s `ws`, pure): the opening handshake of both sides
  (RFC 6455, with SHA-1 and base64 written out, checked against the published values) and
  binary frames, read from a stream's bytes as they come. Refused, each with a sentence: a
  request that is not an upgrade to version 13 (a plain HTTP request is answered 400), a header
  block over 8 KiB, a message over 64 KiB, an unmasked frame from a client or a masked one from
  a server, a fragmented or text message, reserved bits.
- **`gamecraft-cli serve --file WORLD --net ADDR [--ticks N]`**: the world played at sixty
  ticks a second and served. One thread accepts, one reads each connection, one reads standard
  input; the game loop owns the engine's session and the network session and is handed bytes
  through a channel. Standard input still takes the JSON-lines protocol between two ticks, and
  what a command changed goes to the clients in journal order. `net.state` answers the session's
  report. A port alone binds `127.0.0.1`; the address is printed on stderr. What the server
  prints there is a diagnostic nobody has to read: since 2026-12-18 a write to it that fails is
  let go, and a server whose standard error is a pipe nobody reads keeps serving (`eprintln!`
  panicked on the broken pipe, which made the socket tests flaky on a slow runner: one had
  read the address line and dropped the pipe).
- **`gamecraft-cli join ws://HOST:PORT/ --file WORLD`**: a headless client that plays for a
  number of ticks (walking with `--walk YAW`) and prints its `net.state` and the world it shows.
- **The fingerprint** of a project is FNV-1a over its document's JSON, the engine's name is
  `gamecraft` and the crate's version: another world or another build is refused.

~~**Open, the rest of step 5**: the window's `net.host` and `net.join`, the browser's link and
the page's `?net=` (a `web-sys` WebSocket), `mcp --net`, `net.leave` and `net.profile`~~: built
2026-12-10 (*As built: step 5, the rest*). Still open there: two windows and a page in one
picture. `wss://` is not spoken: TLS ends in a proxy in front.

| Test | Oracle |
|---|---|
| `gamecraft-net` `ws` | SHA-1 and base64 give FIPS 180-4's and RFC 4648's values and the accept key RFC 6455's example; frames of every length class come back whole, read in pieces; what is refused is an error, and 2000 random byte strings are frames or errors, never a panic |
| `apps/gamecraft-cli/tests/net_play.rs` | a server on a port of this machine and two `join` clients: both are seated, each sees the other where it walked (north and south, more than 2 m) and itself; a crate an agent adds on the server's standard input while they play reaches both; a client of another world is refused; a plain HTTP request is answered 400; a server whose standard error is a pipe nobody reads keeps serving and seats a client (its address is asked with `net.state`, 2026-12-18) |

## As built: step 6, rights and game masters (2026-12-09)

- **The right of a command** (`gamecraft-engine`'s `rights`): one function of the command's
  scope and id. A query is `anyone`'s, a world command `game_master`'s; a play command is
  `host` (`sim.start`, `sim.stop`, `sim.step`, `sim.undo`, `sim.save`, `sim.load`), `own` (acts
  for a character: `sim.input`, `sim.fire`, `sim.release`, `vehicle.enter`, `vehicle.exit`,
  `body.pick_up`, `body.put_down`, `body.throw` by their `entity`, `vehicle.aim` by the
  `vehicle` one of the player's characters sits in, and since 2026-12-22 `vehicle.park` by
  the `entity`, a vehicle one of them sits in), `anyone` when it only reads
  (`sim.state`, the inspections, the physics queries) and `game_master` otherwise; what is the
  player's own (`hud.*`, `ui.*`, `music.*`, `audio.player.set`, `record.*`) is `local`.
  `engine.commands` gives `right` with every command; the host's own commands are `host`'s.
- **The server's check** (`gamecraft-net`'s `rights::check`, run by
  `NetServer::run_requests`): a game master may send `anyone`, `own` and `game_master`
  commands; a player `anyone`'s and `own` for the characters it plays; a spectator `anyone`'s;
  nobody over the network `host` or `local`. A refusal is the reply, a sentence that names the
  command, the seat, the right and the way out, and is counted (`refused_requests`).
- **One order.** `run_requests` runs the requests of a tick in seat order, each seat's in the
  order it sent them, so several masters in one tick make one journal order; what a command
  changed goes out in journal order as before.
- **A master's eyes**: `net.view {points}`, a request to the session itself, gives a game
  master's or a spectator's seat up to eight view points of a free camera; a player sees from
  its characters and is refused.
- **Roles are the host's to give.** A hello that asks for `game_master` is refused unless the
  server's `open_game_master` is on; the host's `net.role {seat, role}` gives a role (a seat
  made a player that plays nothing is given the first free character), `net.kick {seat,
  reason}` sends a seat away (its client is refused with the reason, its token is dead, its
  characters stay). `gamecraft-cli serve` answers both on its standard input; the window and
  MCP come with the rest of step 5.
- ~~**Open**: a player's queries are answered from the whole world, not only from what is
  relevant to it (a modified client may ask where everyone is)~~ (answered only of what its
  client holds since 2026-12-10, *As built: what a player may read*); ~~a seat whose role
  changes is not told until its next refusal~~ (told the moment it changes since 2026-12-10,
  *As built: messages and a seat's role*); `mcp --net`.

| Test | Oracle |
|---|---|
| `gamecraft-net` `session` | two masters and a player in one scenario: the masters' commands of one tick run in seat order though they arrived the other way; the player's world, host and local commands and its act for another's character are refused with sentences naming the command and the seat, its own act and its query run, and the simulation still runs; a master's view point makes the far character relevant to it; the host makes a spectator a master and sends the player away, whose client is told; a hello asking to be a master is refused by a closed server |
| `gamecraft-engine` `rights` | every command the lists name exists with the scope its list needs; every world command is `game_master`'s |
| `gamecraft-automation` `protocol` | `net.role` and `net.kick` are disabled without a session, name their parameters, and are refused by a client's session; `engine.commands` gives `right` |

## As built: step 7, late join, return and the long run (2026-12-09)

- **A late join costs the document's difference.** The join edit was already the compacted
  difference of step 2; step 7 measures it. A server whose master added 120 crates and turned
  the weather, joined at tick 1,000 and at tick 100,000: the player's document equals the
  server's after the same number of ticks and the same reliable bytes (the numbers are in the
  report of the test, `a_join_at_tick_100000_costs_what_a_join_at_tick_1000_does`).
- **The absent rule** (`SessionConfig::absent`, `AbsentRule`): `neutral` (default: one input
  that stops walking, running, firing and aiming), `hold`, `release` (`sim.release`) or `remove`
  (`entity.remove`), run by `NetServer::run_requests` as the server's own journaled commands,
  so the clients see the result. A seat that waits longer than `absent_keep_ticks` (18,000,
  five minutes) is given up (`Event::Gone`) and its token returns nobody. A seat that returns
  with its token is seated on its own seat with its characters; one whose character was
  removed is given a free one. The rule is the server's configuration, not yet a rule of the
  document (`network` in the document is for a later step).
- **Epochs** (`gamecraft-engine`: `Journal::epoch`, `Session::begin_epoch`,
  `Journal::replay_epochs`; host commands `journal.epoch` and `net.save`;
  `gamecraft-cli serve --epoch-dir DIR`; `gamecraft-cli replay EPOCH0 EPOCH1 ...`). A server
  records every seat's input every tick, so its journal reached the old cap of a million
  entries in minutes; it now ends an epoch every ten minutes and before the journal is three
  quarters full, and its save is the folder of its epochs, which replay in order to the run's
  hash (`design/journal.md`, *Epochs*). An epoch is not a snapshot: the solver's own state is
  in no file, so recovery replays from tick 0.
- **The interest hash** (`interest`, `Server::interest`, `Client::interest`,
  `SessionPacket::check`): every `check_ticks` (120) the server hashes, per client, each
  baseline (the newest acknowledged state of a relevant entity, with its packet's number) as
  of the newest packet the client acknowledged, and sends the hash in that seat's session
  packet; the client hashes the same of what it holds and answers. Replicas are integers, so
  equal is bit for bit. An acknowledgement still on its way, or a leave not yet received, makes
  one check differ for a moment, so two answers in a row that differ count as a difference
  found, and the server repairs it by sending that client's entities whole
  (`Server::resend_whole`). `net.state` counts the checks per seat.

| Test | Oracle |
|---|---|
| `session` `a_join_at_tick_100000_costs_what_a_join_at_tick_1000_does` | the same ticks to a document equal to the server's and the same bytes at both ticks |
| `session` `a_dropped_player_returns_by_its_token_to_its_standing_character` | a silent player goes absent; the neutral rule stops its character, journaled; a made-up token is refused; the player's own token seats it on its seat with its character, which walks again |
| `session` `an_absent_seat_is_given_up_after_its_keep_and_the_remove_rule_frees_a_character` | the remove rule takes the character out on the server and on the other client; the returning player is given the free character; a seat past its keep is given up and its token refused |
| `session` `the_interest_hash_finds_a_difference_nothing_else_would_and_repairs_it` | over clean links every check matches; a held state put five metres off by hand (of a character that stands, so no packet would ever correct it) is found by two checks and repaired once; the checks agree again |
| `session` `over_lossy_links_the_interest_checks_agree_or_repair_without_harm` | with loss, jitter and duplicates most checks match; the counts are printed |
| `gamecraft-automation` `journal` `a_run_past_the_journals_cap_is_cut_into_epochs_that_replay_to_its_hash` | with a cap of 8 the run is cut short and cannot be saved; cut into five epochs (four by `journal.epoch`, one by `net.save`) it replays to its hash; epochs out of order are refused and a tampered start is a divergence |

## As built: step 8, events and lag compensation (2026-12-09)

- **Events** (`NetEvent`, `SessionPacket::events`, flag 8; `NetServer::emit`, `note_shots`;
  `NetClient::take_events`): a shot (each launcher that fired in the tick, at its muzzle,
  reaching `shot_reach_m`, 2000 by default) and a sound (`sound.emit` run by a seat, at the
  entity or the point, reaching where its level falls to 30 dB, `audible_reach_m`) go once, in the next
  session packet, to each seat with a view point within reach. The seat whose entity it is is
  not told: its client shows its own character's shot from its own prediction. At most 32 a
  packet and 1024 waiting; more are dropped and counted.
  The `heard` events of the simulation never travel: a client is sent the sound itself, when
  the command ran, not by the simulation's kind. A `sound.emit` with `kind: "voice"`
  (2026-12-30) goes as the same `sound` event, with `"kind": "voice"` in its `data`, so a
  client tells a cry from a bell (`sound.md`, *A voice*); a signal's `data` is as it was.
- **Lag compensation** (`lagcomp`: `PoseHistory`, `trace`, `placement`;
  `NetServer::compensate`; the engine's `projectile.place` and `Sim::place_projectile`). An
  input may carry `view_tick`, the tick its client showed; the server takes it out before
  `sim.input`. After the step a fire press acts in, each new round of that shooter is traced
  against upright capsules of the characters as they stood from the shown tick on, one tick of
  flight per tick of history; a round that meets one is placed half a metre before the same
  point of that character now, with the velocity it had there, by `projectile.place`, which is
  journaled, so the run still replays to its hash, and the simulation's hit zones decide the
  hit. **The cap is 24 ticks (400 ms), not the 250 ms of the plan**: in this protocol a
  client's input acts on the server a buffer after it arrives, so at 100 ms each way the shown
  tick is a one-way latency, an interpolation delay and the input buffer behind the tick the
  shot acts in, 18 to 22 ticks; 250 ms would refuse every shot at 100 ms. A game sets its own
  (`max_rewind_ticks`, 0 off).
- Open: the trace is a capsule without drag over the rewound stretch; stance and vehicles are
  not in the history; the client's drawing of its own shot is the predictor's, not checked by a
  picture.

| Test | Oracle |
|---|---|
| `session` `a_shot_at_a_running_character_hits_as_the_shooter_saw_it_and_only_within_the_cap` | at 100 ms each way a shot aimed at where the shooter's screen showed a running character is rewound and hits it (its health falls), and the run replays to its hash; without the rewind the same shot misses; at 200 ms each way the shown tick is beyond the cap: not rewound, and it misses |
| `session` `a_shot_and_a_sound_reach_only_the_clients_within_their_reach` | a shot is heard once by the near player, not by the far one nor by the shooter; a game master's bell at 60 dB (about 32 m) reaches the two players near it and not the far one |
| `lagcomp` unit | a round meets a walking character where it stood, not where it stands; non-finite numbers meet nobody |

## As built: step 9, scale (2026-12-09)

- **The spatial grid** (`grid`: `Grid`, `CELLS_PER_RADIUS`). Each packet tick the server sorts
  the replicas into square cells on the ground plane a quarter of the leave radius wide (275 m
  by default); a client's relevancy tests only the entities in the cells within the leave
  radius of its view points, plus its own and what is relevant to it now. An entity outside
  those cells is beyond the leave radius of every view point, so the decision is the same as
  testing every entity: the pinned bytes of the 128-player measurement did not move by one
  byte, only its distance tests (spread: 27,238,400 to 2,214,236; the crowd, all within 200 m,
  keeps its 8,038,400, since every entity there is a candidate).
- **The work of a packet tick** is counted (`Server::work`, `Work`: entities, clients,
  distance tests, what all pairs would cost, cells looked at, bytes), and per client
  (`PeerStats::{all_pairs, cells_looked}`).
- Measured, 128 clients and 5000 walking entities over sixteen kilometres, 300 ticks: 1,395,045
  distance tests of 64,000,000 pairs (2.2 %); the busiest packet tick 13,969 tests of 640,000,
  7,320 cells looked at, 146,856 bytes built; the largest packet 1199 bytes (the budget is
  1200); 15,316 bytes a client a second.
- Not built, left for when a game needs them: per-entity radii, the far ring at a slower rate,
  dormancy (a still entity already costs no bytes, only its test), direction and size in the
  priority, and the WebTransport link (the browser half of the link is step 5's rest).

| Test | Oracle |
|---|---|
| `loopback` `a_server_of_128_clients_and_5000_moving_entities_tests_a_tenth_of_the_pairs` | every packet tick tests at most a tenth of the pairs; every client's packets stay within the budget and its own entity |
| `loopback` `the_bytes_of_128_players_are_measured` | the bytes pinned before the grid, unchanged with it |
| `grid` unit | every entity within reach of a view point is found, fewer than a tenth of the world beyond; hostile numbers fall back to every cell |

## As built: step 10, the networked example (2026-12-09)

- **Hearthward** (`examples/hearthward`, the roadmap's fifth example; it was planned as
  *Relay*): two keepers and a warden on a heath at dusk. The warden (a game master) sets an
  ember down; one keeper takes it (`body.pick_up`), carries it to the handing stone and puts it
  down, the other takes it on and carries it into the hearth, whose `enter` trigger wins the
  round; the hearth takes it only from a keeper who was handed it (a script on `picked_up`
  counts the hand-offs), and two minutes after it was set down it goes cold. The rules are
  the world's (five variables, two timers, a script and six triggers), run by the server;
  a warden who places nothing is stood in for after fifteen seconds.
- **A seat's plan** (`gamecraft_net::plan`, `Plan`): what an agent playing over the network
  does, as data: `walk_to` a point or an entity, `take` a body (walk up, face it, ask
  `body.pick_up` until the server says yes), `put_down`, `wait_near`, `wait`, `request` any
  command. It is carried out against what its client shows (its own character at the render
  tick, the others where the server had them) and learns what ran from the replies, so the
  same plan drives a client in one process and `gamecraft-cli join --plan FILE` over a
  socket. A game master's plan sends commands and waits.
- **The scenario travels with the document**: an edit of the document carries the
  scenario's variables and objectives, whole, whenever one changed (`ScenarioState`; the join
  edit too), so a client's HUD and menus see a score and a round's end. ~~Messages
  (`message.show`) are still the session's presentation and do not travel yet.~~ They travel
  since 2026-12-10: *As built: messages and a seat's role*.
- **Rights, corrected**: `body.pick_up` names the body in `entity` and the character in
  `by`, so its right is checked on `by`; `body.put_down` and `body.throw` name only the body,
  so a player may send them for a body one of its own characters holds
  (`gamecraft_engine::own_target`, `Acts`). Before, the body was checked as if it were the
  character, and no player could pick anything up.
- **The absent rule is the world's** (`network` in the document, `network.set {absent,
  absent_keep_s}`): the server follows the world's rules from its next tick (`NetServer::follow`),
  so a game master changes them while the world is played; what the world leaves out is the
  server's configuration (`SessionConfig::absent`, `absent_keep_ticks`).
- **A server without `--epoch-dir`** says at its start that a run long enough to fill the
  journal drops its oldest epoch, warns each time it does, and counts the drops in
  `net.state`'s `epochs: {dir, dropped}`.
- Measured: over lossy links (latency 3 ticks, jitter 2, 10 % loss, 5 % duplicates) the
  round ends at tick 1559 (26 s); over sockets on one machine both keepers' plans finish in
  about 19 s of wall time, the second keeper takes the ember at its first request.
- ~~Left for a host with a GPU and Chromium: the round played by two pages and a window
  (step 5's rest: `net.host`, `net.join`, `?net=`) and the stills of the exported bundle;~~
  (played 2026-12-11, *As built: the example in two pages and a window*; the stills are
  `hearthpages-report.md` of the handover's briefs)
  ~~and messages over the network~~ (they travel since 2026-12-10, below).

| Test | Oracle |
|---|---|
| `hearthward` `hearthward_is_played_to_its_end_by_a_warden_and_two_keepers_over_lossy_links` | each seat's plan finishes; the objective is done, `phase` 3 and one hand-off on the server and on every client; the second keeper holds the ember; the journal has the warden's `entity.add`, then `body.pick_up`, `body.put_down`, `body.pick_up`; every replica a client holds is the server's of its tick; the journal replays to its hash; the second keeper's commands for the first's character were refused |
| `hearthward` `a_keeper_may_not_take_for_the_other_nor_put_down_what_the_other_holds` | the refusals name the command, the seat and why, and the ember stays where it was |
| `hearthward` `a_dropped_keeper_follows_the_absent_rule_the_warden_set_in_the_world` | after the warden's `network.set {absent: remove, absent_keep_s: 2}` the server reports the world's rule, a silent keeper's character is removed and its seat given up after 120 ticks |
| `gamecraft-cli` `net_hearthward` | the same round over sockets: `serve --net`, the warden on standard input, two `join --plan` clients whose reports show the round won; `net.state` has `epochs` |
| `gamecraft-cli` `hearthward` | the world is what `build.json` builds; alone, the stand-in sets the ember down and starts the clock |

## As built: messages and a seat's role (2026-12-10)

- **A message reaches the seats it is for.** `Session::messages_since(after)` gives a host
  every message the session showed since it last looked, numbered from one over the whole
  session (never again over a `sim.start` or a `sim.load`; a message a failed transaction took
  back is not shown and its number is skipped), with its words, `to`, the characters it
  reaches *now*, its role and the time it has left. `NetServer::note_messages`, which
  `gamecraft-cli serve` and the test hosts call after every step and after every command of
  their own (as they call `note_shots`), sends each once to every connected seat it is for:
  for everyone, or the seats one of whose characters `to` selects, and always a game master
  and a spectator, who see every message. A seat that joins while a message still shows (five
  seconds by default) is sent it after its document; the last hundred showing are kept for
  that.
- **On the reliable channel, not as an event.** The plan above had a message as an event
  sent once, or as a document command. It is neither. An event of step 8 is sent in the next
  packet and not again, so a lost one is lost; a document command is in the journal and the
  document, and a message is in neither and in no hash (rule 2). So a message is a
  `Message::Notice` of the reliable channel (*As built: step 2*: numbered, acknowledged, sent
  again after twelve ticks, handed out once by the inbox), as a game master's command and its
  reply are: every message arrives, exactly once, in the order it was shown, whatever the link
  loses. It is capped as every message is (2000 characters of words, 4096 characters it
  reaches, 64 arguments); one that cannot be written, which the engine's never can, is dropped
  and counted (`notices_dropped`), and a seat whose channel cannot hold it is let go, as for
  the document. **No pinned hash moved.**
- **The client shows it as a session does.** `NetClient::take_notices` hands what came since
  the last call, oldest first, each once: what a host shows as it comes.
  `NetClient::messages_json(who)` lists what still shows the way `hud.state` and `sim.state`
  list a session's (`{text, key?, args?, to, recipients, shown_at_s, until_s, role?}`) with
  `until_tick` and `left_s`, the time left at the server's tick the client knows; with `who`,
  what that character sees. The client drops what is over by the server's clock, and all of it
  when the server's clock jumps far back (a restart). The words are the server's, in its
  language; `key` and `args` let a client resolve them anew in its own, which the window and
  the page do before they draw or tell a line (`apps/gamecraft/src/notices.rs`,
  `in_own_language`, 2026-12-11): a server opened without the game's pack (`serve --file` on a
  bare world file) shows a key where a page of the game's bundle shows the sentence.
- **A seat's role reaches it at once.** The host's `net.role` sends `Message::Seat {seat,
  role, entities}` on the same channel. A client follows its own seat's message (its
  `net.state` shows `seat_role` and `entities`, and counts `role_changes`) and refuses another
  seat's, which is counted as a bad message. A seat that is away when its role changes hears
  of it with its welcome when it returns.
- **Corrected, making a player of a connected spectator.** The replication client was removed
  and added again for its new character, so its packets were numbered from the first while the
  client went on acknowledging those it had been sent: each was refused as a bad
  acknowledgement. `Server::set_owned` now gives the client its character with its packet
  numbers and its baselines going on.
- Readings: on the server `net.state` has `notices`, `notices_dropped` and `role_changes`, and
  per seat `notices_sent` and `role_changes`; on a client `notices_received`, `role_changes`
  and `messages`.
- Open: the window's and the page's HUD draw these lines when step 5's rest gives them
  `net.join` (the widget reads what `messages_json` lists); until then a networked client is
  `gamecraft-cli join`.

| Test | Oracle |
|---|---|
| `gamecraft-net` `session` `a_message_reaches_the_seats_it_is_for_and_a_master_and_a_spectator_see_every_one` | a game master's line for `tag:player` reaches the two tagged seats and not the third; the host's line for one character reaches that seat; a game master and a spectator get both; what travelled says `to`, whom it reached and the role; each seat once; a seat joining while both show is sent both after its document; five seconds later they are gone from every list; the counts per seat and in all |
| `gamecraft-net` `session` `over_a_lossy_link_every_message_arrives_exactly_once_in_order_and_after_a_blackout` | forty-eight lines in two hundred ticks to three seats over links that lose a tenth both ways, one of them dark for forty ticks: every seat has every line, once, in the order shown; nothing dropped; the blackout cost resends |
| `gamecraft-net` `session` `a_role_change_reaches_the_seat_within_a_packet_interval_lost_packets_or_not` | the role leaves in the next packet (one more session packet) and is reported three ticks later, before the next packet interval is over; a spectator made a player is told its character too; over a link that loses everything nothing comes through, and within the resend time and the latency after it is whole the client reports the role, from a message sent again |
| `gamecraft-net` `hearthward` `hearthward_is_played_to_its_end_by_a_warden_and_two_keepers_over_lossy_links` | every message of the round (a trigger's, the warden's own over the channel, a script's, the win) reached every seat exactly once, in order, over lossy links; the line of the win still shows with its time left |
| `gamecraft-net` `loopback` | the pinned bytes and hashes are as they were |
| `gamecraft-net` `lib` | a notice and a role change come back as they went, arguments in their order; a malformed one is an error; the caps refuse before anything travels; a client follows its own seat's message and refuses another seat's; a client given a character goes on being acknowledged and looks from it |
| `gamecraft-engine` `it` `scenario_cmds` | the messages are numbered from one over the session and never again over a restart; a host is given only those shown since it looked, with `to`, whom they reach and the role; expired ones are not given |
| `gamecraft-cli` `net_play` | over sockets: the host's `message.show` is on both clients, once, and still shows; of the two seats the host made one a game master, which reports the role and one change while the other reports none |
| `gamecraft-cli` `net_hearthward` | over sockets: the keeper that plays to the end was given every message the server counted, none dropped |

## As built: what a player may read (2026-12-10)

- **A player is answered of what its client holds.** `gamecraft-net`'s `knowledge` module
  stands beside the `rights` of step 6, and `NetServer::run_requests` asks it of every command
  whose right is `anyone` (the readings, `sim.state` included). What a seat holds
  (`Knowledge::of`) is exactly what its client holds: every entity that does not move, the
  moving entities relevant to it (the step 9 set, as of its last packet), the characters it
  plays, and what hangs on those (a part of a body). The world is read once for the readings
  of a batch and again after a command of it that is not a reading, so a character a game
  master adds is not answered of in the very batch it was added in. A game master, a
  spectator, a seat without a connection, the host and a local session are not filtered: they
  read the whole world, and nothing they are answered changed.
- **Before the command runs** (`Knowledge::check_params`): a parameter that names a moving
  entity the seat does not hold refuses the reading. A parameter is looked at when its spec
  types it `entity`, or when its key names an entity where the spec cannot say so (`to`,
  `target`, `threat`, `from`, ...: a parameter typed `any` that is a point in one reading and
  an entity in another). The reply is the sentence, as a refusal of a right is:
  ``entity.get: refused for seat 3: `id` names entity 57, which is not known to this seat: a
  player is answered only of the moving entities its client holds (its own, and those that
  came within 1000 m of them); ask again when it is near, or ask a game master``. What does
  not move, an id that is no entity and a point are the engine's to answer.
- **After it ran, the reply is cut down** (`Knowledge::censor`), by the shape of its JSON:
  - A row or a record **of** an entity names it under `id` with a `name`, or under `entity`,
    `who`, `item`, `source`, `shooter`, `by`, `attacker`, `mover`, `worker`, `patient` or
    `healer`. A row of an entity the seat does not hold leaves its list, and a record leaves
    its field. Is the reply itself about one, the reading is refused with the same sentence
    (`it is about entity 57`).
  - A **reference** to an entity (`parent`, `children`, `sees`, `recipients`, `instances`,
    `held_by`, `downed_by`, `vehicle`, `container`, `treater`, `leader`, ...; `target`,
    `threat` and `protected_by` when they are one whole number, never a list, a point's
    coordinates being whole numbers too) becomes null, or leaves the list of ids it is in; the
    rest of the record stays.
  - A key that **maps ids** to something (`names`) loses the entries of the entities the seat
    does not hold.
  - **How many were left out is never said (decided).** A number that counts entities
    (`total`, `entity_count`, `omitted`, `truncated`, the teams of `gm.overview` with their
    `alive`) is left out whole, and no number is put in its place: how many are hidden is
    itself knowledge of what is hidden, and a count had for the asking turns a reading into a
    radar (count the characters within a disc, move the disc). That a count is missing says
    one thing only: that the seat holds a part of the movers, which the seats' comings and
    goings say anyway. A seat that holds every mover is answered the counts, whole and true.
  - A **sentence** that may name an entity (`problems`, `trigger_errors`) is left out for a
    seat that holds a part of the movers.
  - The **journal** keeps, for a player, the commands it could send itself (`anyone` and
    `own`) and that name nothing it does not hold: a game master's or the host's command is
    history it reads in its document, with the movers left out as everywhere.
  - A **message** stays when it is for everybody or for one of the seat's characters.
- **A ray that met what the seat does not hold is a ray that met nothing (decided).**
  `query.raycast` answers `{"hit": false}`, exactly as for empty air: a hit on something
  unnamed (`entity: null`) would still say at what distance something stands, and so would a
  point. A line of sight (`query.line_of_sight`) that such a blocker made unclear is clear as
  far as the seat knows, as long as the line it asked about; `query.overlap` lists what it
  holds and says of the rest nothing. The world itself is still measured for a player wherever
  nothing moves: the terrain, the water, the solids and the plants of the static document, the
  ground under a point, a path, a height.
- **One place decides, by shape.** No reading is filtered by its id. A reading added later is
  refused and cut the day it exists, as long as its rows follow the conventions above, which
  are the ones the readings already follow; what does not follow them passes uncut, so the
  review of a new reading holds its reply against this list. The parameters are looked at the
  same way: typed `entity`, or under a key of the list.
- **What is not covered, written down.** The acts of a player's own characters (`own`) are not
  cut: what a character's own hand, gun or eyes reach is the engine's business, and their
  parameters for another's character are the rights' to refuse. `sim.state` still gives the
  state hash: it is a fingerprint of the whole simulation, says nothing by itself, and could
  only confirm a guess to a client that knew every input of every seat since the start. In a
  reply, `from` and `to` are never taken for an entity: they are a point, a slot, a gear or a
  height as often as an id, and where they are an id (what an item was moved from or to) the
  seat named it itself in a parameter that was checked. The set is the relevancy as of the
  client's last packet: a mover that just entered is answered of for the few ticks before its
  record arrives, and one that just left is refused for the few ticks before its record is
  gone.
- **Found on the way.** A reply too big for the channel (`query.flight_table` with a
  `step_m` of 1e-300: a hundred thousand rows, more than one message holds) was never
  answered at all: an agent waited forever. `run_requests` now answers it with a sentence that
  says so and what to ask instead, counted per seat (`oversized_replies`).
- Readings: `net.state` counts per seat `refused_unknown` (readings refused for naming, or
  being about, a moving entity the seat does not hold), `censored_replies`, `hidden` (the
  rows, references, counts and sentences left out) and `oversized_replies`.
- **No pinned hash moved.**

| Test | Oracle |
|---|---|
| `gamecraft-net` `knowledge` `a_player_is_answered_only_of_what_its_client_holds_and_a_master_of_everything` | over links that lose a tenth: a player's `entity.get` of a character two kilometres off and of a body beside it is refused with the sentence naming the command, the seat, the parameter, the entity and the way out; what does not move, a body's part and a character forty metres off are answered; its `sim.state`, `entity.find`, `gm.overview` and `world.inspect` list only the two characters near it, without a count, while `world.inspect` still has the far crate; a ray through the far character met nothing, and the wall and the terrain are measured as before; the spectator and the game master see everything; the game master brings the character to forty metres and the same readings answer it, then takes it back and they refuse it again; each client's document holds no moving entity its seat is not answered of; the counts are the player's alone |
| `gamecraft-net` `knowledge` `a_character_the_master_adds_far_off_is_not_answered_of_before_it_comes_near` | in one batch, in seat order: a player lists the characters, a game master adds one two kilometres off, another player lists them: neither list has it, nor does either client's document; the master brings it within reach of both and both are answered of it, by id and by name |
| `gamecraft-net` `knowledge` `hostile_readings_from_a_player_are_answered_and_never_stop_the_server` | a player sends real readings with ids that are no ids, ids of what it does not hold, points and junk, and a command that does not exist: every one gets its reply, none tells of the far character, the other seats notice nothing and the simulation steps on |
| `gamecraft-net` `knowledge` `no_reading_a_player_may_send_panics_on_hostile_parameters` | the engine's own hunt through a player seat: every command whose right is `anyone`, picked from the registry, with its example, each parameter alone with a hostile value and in place in the example, and parameters that are no object (more than nine thousand readings): no panic, every reading answered, no answer telling of the far character, the one reply too big for the channel answered with a sentence and counted |
| `gamecraft-net` `lib` `knowledge` | what a seat holds is the static document, its own, the relevant and what hangs on those; a reading naming what it does not hold is refused with the sentence, by id and by name, for a parameter typed `entity` and for one typed `any`, and not for what does not move, an id that is no entity or a point; lists lose their rows and their counts; a reference becomes null and the record stays; a point is never taken for an id; a ray that met what it does not hold met nothing and a line of sight is clear as long as the line; the reply itself about what it does not hold is refused; the journal and the messages keep what is the seat's; a seat that holds everything changes nothing; random JSON is cut or refused the same way twice and never panics |
| `gamecraft-net` `session`, `hearthward`, `loopback` | as they were: no pinned hash moved |

## As built: step 5, the rest (2026-12-10)

The window and the browser host and join (`apps/gamecraft/src/game/net.rs`, `src/web.rs`), the
MCP server is a seat (`apps/gamecraft-cli/src/net.rs`), and the four commands of a host are
`gamecraft-automation`'s (`NetBackend`, `Remote`).

- **One served server.** `Serving` (`gamecraft-net`, native only) is the server a host pumps
  around each of its ticks; `gamecraft-cli serve --net`, a window's `net.host` and the MCP
  server of `serve` all serve through it. A seat's input is a record the server hands the
  session, whoever wrote it (rule 5). Each link counts its packets and bytes both ways
  (`Counters`), and each side asks the other for an echo every thirty ticks (`echo`): the round
  trip is the answer's tick less the request's, so a browser measures it without a clock.
- **`net.host {port?}`, `net.join {url, seat?}`, `net.leave` and `net.profile`** are host
  commands behind `NetBackend`: a window, the JSON-lines protocol and MCP reach them; a host
  without a socket lists them disabled with the reason, and a page refuses `net.host` in a
  sentence (it has no listening socket). `net.profile` is `{role, url, counted: {packets:
  {sent, received}, bytes: {sent, received}}, ...}`: a server per seat with the round trip, a
  client with its echoes, its lead in ticks and its prediction's counts (predicted, matched,
  corrected, resimulated, dropped, restarts).
- **The window serves** from the window: the server is pumped by the window's own thread between
  its steps, plays whatever menu is open, and the host's commands reach the seats in journal
  order. **The character the window plays itself is kept from the seats**
  (`NetServer::set_host_characters`): a seat is given the first free character that is neither
  another seat's nor the host's own. *Decided*: the person at the hosting window keeps her
  player, and two inputs never drive one character.
- **The window joins, and nothing is copied per tick.** The window's session and the predictor
  exchange the simulation they run (`Session::swap_running`): the predictor steps the very
  simulation the window shows, and its step's answer (`Predictor::stepped`, a `sim.step` with
  `hash: false`) is what the window's frame hears and hits. A predictor that starts, or starts
  again, made itself a new simulation: the window's takes it (`Session::take_running_from`).
  Until the server's first state of the seat's character, the others are shown from a session of
  the world the client holds, placed where their replicas are.
- **The clock of a joined window.** The server's tick is estimated as the clock of its last
  state packet plus the window's ticks since. The prediction runs that estimate plus the
  window's **lead**: two ticks, the measured round trip (at least the window's last frame) and
  that frame, at most a hundred (`LEAD_TICKS`, `MAX_LEAD_TICKS`: a server keeps a seat's
  inputs up to 120 ticks ahead of its clock). It
  steps to it when it is behind, and one tick past it while it is less than eight ahead
  (`SLACK_TICKS`), else the frame waits a tick. It steps one tick at a time, each with the
  window's input, and each input goes out as it is stamped, **for the tick it is applied at
  here**: the tick the server is at when it arrives. The window's clock for its link is the
  server's tick of its last session packet (*As built: the round trip in ticks*), and it keeps
  the inputs of 240 past ticks to step them again when the prediction starts over. A window
  more than six hundred ticks behind starts again from the server's state, as a predictor that
  is does. Three decisions in there, each after something failed:
  - *The lead is a round trip, not half of one* as the design says (*The client leads the
    server*): the estimate is a trip old when the packet it follows came, and the record needs
    the trip back. With half, every input arrived after its tick over a link of more than two
    ticks each way, and the server drops those without a word.
  - *The prediction itself leads*, instead of stamping an input a lead ahead of a prediction
    that trails the server: now each input is applied at the same tick on both sides, and the
    server's states match the prediction (lockstep: 47 matched, none corrected; before, a
    correction at each change of the keys).
  - *Every tick stepped has its input, and the link's clock counts the server's ticks.* After
    a page on a software renderer (a frame a second, four joined ticks each) drove nothing:
    with its joined ticks as its clock the round trip counted a fifth of the server's ticks,
    the lead fell short, and the ticks a long frame caught up went out without an input. The
    clock was the prediction's tick from then on; it is the tick of the server's last session
    packet since (*As built: the round trip in ticks*). A round trip is measured at the tick
    the client is at when it next sends, not at the tick its last frame ended at, or a frame's
    time is left out of it.
  Each of the server's states of the own character is compared when the prediction reaches its
  tick: compared before, it found no copy of a tick not predicted yet (a state that arrives
  with latency, or a frame late under load, was dropped, and nothing corrected the prediction).
- **A world without the seat's character is not started over.** The world a joined window shows
  follows the client's: when its version changes (a document edit, or a moving entity's record
  coming or going with its relevancy), the prediction restarts over the world the client shows,
  or the proxies' session starts again. A joining client first gets an edit that drops every
  moving entity of the document it opened (they come back with their records), so for a tick the
  seat knows its character and the world it is shown lacks it: *decided* that what ran goes on
  until the character's record came (`settled`), and the window plays its seat's character from
  its first tick on.
- **A joined window owns nothing.** `Host::forwards` sends every world command to the server
  as a request, its parameters checked here; a command that is the player's own or the host's
  own (the HUD, the menus, the music: `Right::Local`) stays here. The answer comes back as a
  line of the window's control channel, `{"net_reply": N, "ok": true, "result": ...}` or
  `{"ok": false, "error": "..."}`. Restart, pause, quick save and quick load are refused with a
  sentence (`net.leave` first), the game master's mode is off, and a seat the server sends away,
  or that lost its connection, leaves by itself and plays its own world again.
- **The page's link.** `?net=ws://host:port/` makes the page a client: its WebSocket is a `Link`
  behind the same `Transport` a socket is (`WebLink`). What comes in is queued between two
  frames (at most 512 packets; a page that shows no frame loses the connection instead of
  memory), and so is what goes out while the browser still makes the connection: a socket's
  `connect` returns when the handshake is done, a page's does not wait, and a write to a
  socket in between throws (found by the page's smoke test). The socket's handlers are taken
  off it before the closures they are are dropped, or the browser throws on its next event.
  Nothing waits on the socket, and the page tells `window.gcNet` its role, its seat's
  character, where it stands and its tick (`window.__gcNet`), for a test or a tool; its `link`
  also says how many times in a row the page returned to a seat the server let go
  (`returns`). A page
  served over `https` cannot open a `ws://` socket: the server then needs `wss://`, behind the
  proxy that ends TLS.
- **`gamecraft-cli mcp --net ws://HOST:PORT/ --file WORLD [--name NAME] [--role ROLE]
  [--ticks N]`**: the MCP server as a seat. *Decided*: a window answers a forwarded command at
  once (`{sent: true, request: N}`) and the reply comes as a line, because it must not block its
  frame; a seat, which has no channel of its own and can wait, pumps its link until the server's
  reply came and answers the tool call with it, refusals included (at most ten seconds). The
  error of a forwarded command is the server's own sentence, which names the command: the host
  adds nothing to it. Standard input ending leaves the session (a seat not seated yet hears five
  seconds longer whether it is taken or refused), and a server that refuses the seat or
  disappears ends the process with exit code 1. What the seat may ask for follows its role: a
  player's own commands, everything once the host makes it a game master (`net.role`).
- **Found on the way.** `gamecraft-automation`'s `remote` test file was never run (not
  registered in its `main.rs`); `hearthward` and `net_hearthward` were in neither of `xtask`'s
  lists, and `net_view` missed the nextest filter; the window's `gamecraft-net` dependency was
  not in `Cargo.lock`, so `cargo xtask` (`--locked`) refused to start; the window did not build
  for wasm32 (the server's pump had no page counterpart); in a page the link was written to
  before the browser made the connection (the window left the session at once); a joined
  window stamped its inputs half a round trip ahead where it needs a whole one, applied them
  a lead before the server did, and its clock counted joined ticks, so a slow page drove
  nothing; a client's round trip was measured without the time between its frames; and the
  server's states of a tick the prediction had not reached yet were dropped.
- **Open.** A mover's record applied to the running world in place, instead of a start over
  at each relevancy change; `wss://`. ~~Two windows and a page in one picture (the round of
  Hearthward played by two pages and a window)~~: built 2026-12-11, below (*As built: the
  example in two pages and a window*).

| Test | Oracle |
|---|---|
| `gamecraft-net` `lib` `echo::tests` `a_round_trip_between_frames_is_measured_at_the_next_tick_the_side_is_at` | an answer that came between two of a client's frames is measured at the tick it is at when it next sends |
| `gamecraft` `net` | a window serves its world and a second one joins over a socket: the server gives the seat a character that is not the host's, the guest's keys walk it in the host's world and the guest shows it where the host has it; the server's states match the prediction, none dropped, none corrected; a request is answered on the control channel, a role change reaches the guest and a kicked seat leaves; a page cannot serve and a window in no session refuses what needs one; a joined window neither restarts, pauses, saves nor loads; from its seat on, the window plays its character and its simulation never stops, twenty times; over a link of ten ticks each way (a thread between the two sockets) the server takes the seat's inputs and walks the character, and with frames of ten ticks it still does, an input for most ticks |
| `gamecraft` `net_pictures` (GPU) | the pictures of both windows: the joined one shows its character third person in the middle, where it walks; the serving one shows the seat's character ahead of its own, smaller once it walked away (`out/window-joined.png`, `out/window-serving.png`) |
| `gamecraft` `lib` `net::tests` | a changed world without the seat's character is not started over; one with it is; a seat that plays nothing is shown any world |
| `gamecraft-net` `session` `a_host_that_plays_a_character_itself_keeps_it_from_its_seats` | two seats are given the second and the third character; once the host keeps none, the next seat is given the first |
| `gamecraft-engine` `it` `session` `two_sessions_exchange_what_they_run_and_one_takes_the_others_over` | a host and its prediction step one simulation in turn, each handed it for its tick; a host whose simulation is stale takes the other's new one over and leaves it none |
| `gamecraft-net` `socket` | a packet travels a socket both ways and its end is seen; two clients join a served world over sockets, walk and see each other; a plain HTTP request is answered 400 and a client of another world is refused |
| `gamecraft-automation` `it` `remote` | a host that only asks a server sends the world's commands, with their parameters checked here, and runs its own; an atomic batch with a step for the server is refused before any ran |
| `gamecraft-cli` `net_mcp` | the MCP server as a seat: seated, a player's `entity.add` comes back as the server's refusal in the server's words, the crate is in the server's world once the host made the seat a game master, `net.profile` counts the packets both ways, `net.leave` gives the host its own untouched world; a seat of another world is refused and exits 1; the flags are each refused where they do not belong |
| `apps/gamecraft/browser-smoke/net-smoke.mjs` | a page with `?world=` and `?net=` in headless Chromium joins a served world, is given a seat, walks its character and the server took its inputs; no error in the console |

## As built: the round trip in ticks (2026-12-10)

The final gate failed by turns in two tests of the window over a slow link: `rtt_ms` was 233
where the test asked for 250, on a link of 332 ms. A round trip under the delay of its own
link cannot happen in time. It can in ticks, and an echo counts ticks.

- **What an echo counts.** The ticks of the clock of the side that asked, from its request to
  its first send after the answer came: a server's own tick; a client's the tick its host
  hands `NetClient::send`, for a window the tick of the server's last session packet (below).
  `rtt_ms` is that count at sixty a second. It is wall time only while that clock steps sixty
  ticks a second, as a server's does and a test's does not: on the build host a tick of the
  window's test (a frame's work and a tick's sleep) took 21 to 25 ms, so a link of 332 ms
  crossed thirteen to sixteen ticks where the test looked for twenty. *Decided*: the link of a
  test is timed in the server's ticks (`apps/gamecraft/tests/net.rs`: a clock the host's frames
  advance, and a thread between the two sockets that holds each piece until the server stepped
  ten more), and the oracle is the closed form of what the echo can count: ten ticks there and
  ten back, give or take the three ticks the clock packets are apart.
- **A window measured a round trip a frame short.** `Echo::arrived_between_frames` counted the
  answer at the tick the window's last frame ended at, and `NetClient::send` never counted it
  again at its next send: every round trip left out the frames' time, and the lead with it (a
  link of thirty ticks counted twenty-three with frames of ten). Now an answer that came
  between two frames measures nothing at its arrival and the round trip at the first send after
  it ([`Echo::sending`]); the last round trip measured stands until then, so the lead never
  dips for a frame.
- **The clock of a window's link is the server's tick, not the prediction's.** The prediction's
  tick is the estimate and the lead, and the lead is the round trip and two ticks: counted on
  it, a round trip includes the change of the lead since its request, so one count that
  differs moves the next ones, for good. On a link of thirty ticks, with frames of ten, a window
  counted 24, 27, 30, 36, 36, 30 and 24 by turns, and the lead saw-toothed with it. The clock
  is the tick of the server's last session packet from now on: the same for every tick of a
  frame, in the server's tick numbers, whatever the pace of the frames. The same link counts
  thirty, every time.
- **A request asked before the clock was heard is forgotten.** A window counts its joined
  ticks until the server's first session packet came, and it can be seated and ask before
  that: counted across the two clocks, the answer is no round trip (hundreds of ticks for a
  window that joins a host that just started, none for one that ticked long before it asked).
  At the first clock the client forgets its request ([`Echo::forget_request`]): its answer
  measures nothing, and its next send asks again.
- **A server counts one more.** It stamps its request with the tick it stepped and reads the
  answer at the tick it is about to step: twenty-one on a link of twenty, and with a window of
  ten-tick frames the wait for that window's next frame besides. Left as it is: a tick, and
  nothing is led by it.

| Test | Oracle |
|---|---|
| `gamecraft-net` `lib` `echo::tests` `a_round_trip_between_frames_is_measured_at_the_next_tick_the_side_is_at` | an answer that came between two of a client's frames measures nothing at the tick its frame ended at, and twenty at its next send over a link of ten each way |
| `gamecraft-net` `lib` `echo::tests` `the_last_round_trip_stands_from_an_answer_to_the_next_send` | from an answer's arrival to the next send the last round trip measured stands: a window's lead never dips for a frame |
| `gamecraft-net` `lib` `echo::tests` `a_forgotten_request_is_asked_again_and_its_answer_measures_nothing` | a forgotten request is asked again at the next send, and the answer to the old one measures nothing |
| `gamecraft-net` `session` `a_client_that_steps_between_frames_measures_its_round_trip_at_its_next_send` | a client that sends every twenty ticks over a link of seven each way measures twenty at the send after each answer, and the server the same |
| `gamecraft-net` `session` `a_client_asks_again_once_it_heard_the_servers_clock` | a client seated before the server's first session packet asks in its host's ticks; when the clock comes that request is forgotten, its answer measures nothing, it asks again and measures twenty |
| `gamecraft` `net` `a_joined_window_stamps_its_inputs_to_arrive_in_time_over_a_slow_link` | over a link of ten of the server's ticks each way the window counts at least eighteen and the server at least twenty-one (twenty, give or take the clock packets' three), and the inputs arrive before their ticks |
| `gamecraft` `net` `a_joined_window_whose_frames_are_slow_still_drives_its_character` | with frames of ten ticks the window counts at least twenty-seven (thirty: three frames of the server's time; the old engine counted twenty-three or twenty-nine by turns), and the server takes an input for most ticks |

## As built: a client's resident set (2026-12-11)

The second step of streaming (`design/streaming.md`, *A client's resident set*): a client's
document is a view of the cells round its view points, by the host's own rule, over what the
server sends. What the server holds does not change: everything.

- **The rule is the streamer's** (`gamecraft_project::streaming::Residency`: `radius_m`,
  `band_m`, `cell_m`, several view points). A seat's view points are the replication's: where
  its own characters are and the extra points it was given. The server places them at the
  seat's hello (from the world as it is then) and again at each packet tick, from the replicas
  of that tick, before it decides what the seat is told: so a mover's relevancy and its
  ground's residency follow one view.
- **Relevancy and residency are checked together** (`check_agreement`): `enter_m` within
  `radius_m` and `leave_m` within `radius_m + band_m`. Then an entity relevant to a seat
  stands in a cell that is resident to it: its cell was within `radius_m` of the view when the
  entity came within `enter_m` (a cell's nearest point is as near as anything in it), and it
  stays until beyond `radius_m + band_m`. A server made with `NetServer::new` widens the
  streamer's defaults to its replication (radius 2000, or `enter_m`; band 200, or up to
  `leave_m`); `NetServer::with_residency` refuses settings that disagree, naming both rules
  and what to use.
- **What travels.** `{"resident": {cell_m, cells, drop_rest}}` on the reliable channel,
  whenever a seat's cells change: all of them, in order (x, then z), at most the cells one
  update of the streamer looks at. With `drop_rest` the client first makes its whole document
  a view of them: at its join (it opened the whole project), and when a seat that looked at
  nothing is first given a view. The records of the entities that do not move travel by cell:
  those of a cell that came in with the next `records` message (256 a message), and a cell
  that left takes them, as drops. An edit of what does not move is cut to a seat's cells, and
  what it held and left them goes as a drop; the environment, the scenario, the journal and
  the next id reach every seat.
- **An entity stands in the cell of its root**, or of its container when it sits in a slot
  (`standing_cell`): the rule of the cells' files, so a host's files round a view and a
  server's cells hold the same records.
- **What stops moving is a record of its cell from then on.** An entity that loses its
  `character` or `body` component used to be dropped by every seat that held its mover's
  record and never sent again; it is now indexed again, sent whole where the seat keeps its
  cell, and not dropped over that record, at a late join too.
- **A seat without a view point holds everything**, as every client did before: a game
  master's, a spectator's, until it is given a character or a view.
- **Not done here**: what a player may read is still cut down to the movers its client holds
  (*What a player may read*), not to its cells: a reading of a player names what stands still
  wherever it stands, though its client's document holds only the cells round its view.

| Test | Oracle |
|---|---|
| `gamecraft-net` `resident` `the_records_and_cells_round_a_moving_view_agree_tick_by_tick` | round a character that runs 177 m, at every packet tick the cells the client is told are the rule's own statement (within 48 m in, beyond 64 m out, nothing between flapping) and its document holds exactly the posts of those cells, one a cell; 45 cells and 45 records at the join; every mover it is shown has the server's record and stands in a held cell, and the far one is never held; the server's `residency` in `net.state` says the same cells, records, entered and left |
| `gamecraft-net` `resident` `a_masters_edits_are_cut_to_a_players_cells` | an entity added within the cells reaches the player and one added 300 m off does not; a post moved out of the cells and a post removed in them go; the master gets all five |
| `gamecraft-net` `resident` `a_seat_that_looked_at_nothing_makes_its_document_a_view_when_it_is_given_a_character` | a game master holds every post and was told no cells; made a player, it is told the 41 cells within 48 m of its character with `drop_rest`, makes its document a view of them once, and holds the 41 posts |
| `gamecraft-net` `resident` `a_body_that_stops_moving_is_a_record_of_its_cell_from_then_on` | a barrel the player holds as a mover's record, its pose stripped, that loses its body is held whole, where it stands, by the player and the master, and the server counts it a record of a cell |
| `gamecraft-net` `resident` `a_cell_with_more_entities_than_one_message_holds_arrives_in_several` | 600 entities in a cell that comes in arrive whole, in messages of 256, and are counted as 600 records sent |
| `gamecraft-net` `resident` `relevancy_and_residency_that_disagree_are_refused` | a server of `enter_m` 2500 starts with a radius of 2500; the streamer's defaults (2000) are refused for it, naming `enter_m`, `leave_m`, `radius_m`, `band_m` and `with_residency`; a radius of 0 is no settings |
| `gamecraft-net` `lib` `resident::tests` | the cell of an entity is its root's, an item's its container's, and a missing parent or container ends the chain; the standing entities are listed by cell and follow their changes, a container's items with it; the agreement's two inequalities |
| `gamecraft-net` `lib` `message::tests` | a resident message comes back as it went, its cells sorted and once, over its cap an error, and hostile shapes are errors |
| `gamecraft-cli` `net_view` `a_client_s_picture_is_a_whole_build_of_its_resident_set` | a client holds the cubes of its 45 cells and two of three characters; its picture, streamed round its character, keeps all 182 entities of its document, leaves none out and is bit for bit a whole build of that document |

## As built: the example in two pages and a window (2026-12-11)

Hearthward's round, played by two joined windows and one that serves, through the window's own
code (`apps/gamecraft/src/game/net.rs`): the same `Game` a native window and a page run, so
the test of it stands in for both, and a browser smoke test drives two real pages, each in its
own Chromium (`apps/gamecraft/browser-smoke/hearthward-smoke.mjs`).

- **A host that watches.** `net.host` takes `play` (default true). A hosting window plays a
  character of its own, as before, and keeps it from its seats; with `play: false` it only
  serves and watches: `NetServer::set_host_characters` gets none, the window sends no input,
  and every character is the seats'. *Decided*, because a hosting window took the first
  character (Ana) and left one for two pages: the warden of a game whose players are all at
  the seats is a host that watches. `net.profile` of a server says `play`. The command line's
  server, which has no player, makes nothing of it.
- **A window follows a plan.** `Game::follow_plan` (`?plan=<url>` in a page, `--plan FILE`
  natively, with `?net=`/`--net`): a seat's plan, as `gamecraft-cli join --plan` runs one, but
  carried out by the window between its frames against what its client shows
  (`gamecraft_net::Plan`). Its requests go to the server as the window's own forwarded ones,
  and their replies come back on the control channel as `net_reply` lines, as any request's
  do. Once it is done, or when it fails, the keys are back. A plan is ticked on the server's
  clock only: until the first session packet the link's clock is the window's joined ticks, a
  few hundred, and a step begun on it had *not finished in 3600 ticks* at its second tick
  once the server's came (a page joins a server thousands of ticks on: found in the smoke,
  both plans failing before the warden played). A window in no session keeps the
  plan until it joins one (a page reads its `?plan=` before it joins, once its frames run
  steady; `plan_state` shows it at its first step meanwhile), and a window that returns to its
  seat goes on with the plan where it was. A window that serves refuses a plan. `Plan::tick_with` is `Plan::tick`
  over replies the host took off the client itself: the window shows every reply on its
  channel, the plan's among them. `window.__gcNet.plan` (`{step, steps, done, failed, log}`) is
  where the plan stands.
- **The plan decides each tick of the prediction, from where the prediction has its
  character.** The first design ticked the plan once a frame, from the timeline (the server's
  states, six ticks behind the newest), and gave its input to every tick the frame stepped. A
  page on a software renderer shows a frame a second or slower, and its prediction catches up
  in one burst a frame: one decision a second or three, each carried out for the whole burst,
  is a keeper that walks a frame's worth past its mark and back, and back: with frames of
  three seconds neither keeper ever reached the ember. *Decided*: the plan is ticked in the
  prediction's loop, once per tick it steps (`Joined::tick`), with `now` the prediction's tick,
  and reads its own character where the prediction has it (`NetClient::show_position`: the
  simulation's state of it, which a plan reads before the timeline; the document keeps where it
  was written); what it does not predict, as the ember in another's hands, it still reads from
  the timeline. While the prediction does not run (a seat without a character, or before its
  record came) the plan is ticked once a frame, on the link's clock. So a keeper walks to its
  mark in the prediction's time, whatever the pace of the frames.
- **A keeper is where the server has it.** The prediction leads the server, and the server acts
  on its own present: a `walk_to` step ends when the server's character is within `within_m`
  of the mark as well as the prediction's (`NetClient::server_position`: the exact state of the
  newest session packet), and a `take` walks on while the server's character is further than
  `within_m` from the body, where the prediction's word stood before. Found twice (2026-12-11):
  with a lead of a hundred ticks the first keeper's `put_down` was granted where the server
  had it, a lead short of the handing stone, out of the second keeper's reach; and the second
  keeper stood within reach in its prediction while the server had it 2.89 m from the ember
  (the other keeper crossing its path, shown a lead and a trip late), and asked in place until
  the step ran out. With the rule both plans end at sixty frames a second and at a frame a
  second, and in the browser's pages.
- **What a slow page can steer, and what it cannot.** An input reaches the server for the tick
  it is stamped with only if it arrives before it: a burst at a frame sends the inputs of the
  ticks from where the prediction was to the server's tick and the lead, and the lead is two
  ticks, the round trip and the window's last frame, at most a hundred (`MAX_LEAD_TICKS`; the
  server keeps a seat's inputs 120 ahead). The part before the server's tick is stale, the
  part after is applied. A frame of up to the lead therefore sends no stale input and steers
  every tick; a longer one leaves the ticks beyond the lead to the server's last input.
  **The frame is the margin, and the least round trip** (found in the browser smoke,
  2026-12-11). A page reads the server and answers its echoes once a frame, so its round trip
  is about its frame; with two ticks of room the older half of every burst came after its
  tick at frames of half a second, steady (measured: 1672 inputs applied, 1700 missing), and
  two frames close together once measured no round trip at all, which stood for the next half
  second and dropped the lead to two ticks. With the lead a frame longer, at a frame of half a
  second in the browser (SwiftShader) both plans end and the round is won. Measured in the
  window's test: at a frame a second the round is won (tick 3539, 59 s) with every tick's input
  applied (3323, none late; 57 were before); at a frame of three seconds neither keeper arrives
  (the ember "is not in front of" a keeper that was still walking when the ask came). *Open*
  (`decisions.md`):
  whether the lead's cap and the server's look-ahead grow to steer pages of two or three
  seconds, or a slow page is told so.
- **The browser smoke** (`hearthward-smoke.mjs`) opens the exported bundle's own page in each
  of two Chromium processes (`?net=` and `?plan=`, no `?world=`: the bundled world is the built
  one, byte for byte), at 320x180, on a software adapter. Measured there (2026-12-11, on a
  shared build machine): with the lead covering the frame and the plan acting on the server's
  position, six runs in a row played the round to its end in real pages (the second keeper at
  the hearth 17 to 31 s of server time after the first took the ember), at 1.5 to 2 frames a
  second; at 640x360 (1.3 to 1.9 s a frame) the round was won twice and the keepers' last
  steps overshot. The smoke has three outcomes: a screenshot stops a page's clock for seconds
  on SwiftShader and slows the other page with it, and when a page still drew more than a
  quarter of the round in frames over 0.8 s (beyond what the lead steers) the plans, the round,
  the interest checks and the inputs are **not judged** (exit 2): the machine was too loaded
  for a verdict. Exit 1 is a judged check that failed, exit 0 all judged and passed.
- **The warden is at the host's control channel.** The window that serves has no client to
  run a plan with, so the warden's commands are sent to it as lines (`engine.execute`), as an
  agent at the hosting window would; the first of them is the game's Play (`var.set {name:
  phase, value: 1}`), which closes the start menu on every seat too: a seat's menus follow its
  document, and the document travels.
- **Found on the way.** A hosting window opened the start menu on every seat and left it there:
  a plan's input is sent whatever menu is open, but the picture showed the menu. The warden's
  Play travels with the document and closes it. **A server plays from its boot, and the
  example's warden stand-in counted from the simulation's start**: in a browser the pages were
  seated after 163 s (below), and the warden found `phase` 2: the stand-in had set the ember
  down at 15 s and the round was lost at 135. The example's `played` trigger starts the
  `warden` timer when `phase` becomes 1 (Play, the start menu's button), on a server and in a
  window alike; before Play nothing runs, so a server waits for its players. A page's first
  minute on SwiftShader is
  shader compilation: the first frame comes in two seconds and the second after eighty to a
  hundred and fifty, the GPU process on one core the while (Dawn makes a pipeline
  synchronously, and the renderer's main thread waits for it); the clock is independent of the
  canvas, so a smaller picture gains nothing there. Two pages in one browser compile in turn;
  each in its own, at once. A reliable-channel unit a slow page acknowledged a second later
  was resent four times before the acknowledgement came (`resend_ticks` 12): wasteful, and
  correct.
- **A seat let go is told, and returns.** The server forgot a seat it let go and left its
  socket open, so the page went on sending into a connection nobody read: its `server_tick`
  stood still, its round trip read ten seconds and nothing was told (seen in the browser smoke
  as a page frozen at tick 891 while the server was at 8562). *Built*: `NetServer::take_let_go`
  hands the host the connections of the seats it let go since its last look, each with why (not
  heard from for `timeout_ticks`; could not keep up with the document, the records or the
  messages), and `Serving` closes those sockets with a close frame that carries code 1000 and
  the reason (`ws::close_frame_with`, cut to a control frame's 125 bytes). A socket is closed
  well: the close frame is written, the write side ends, and a thread of its own reads on for
  two seconds, for a socket dropped with data it did not read sends a reset and the other side
  loses the frame and its reason. The native socket reads the code and the reason of a close
  frame too (`SocketLink::ending`: `Closed(Some((code, reason)))`, `Closed(None)` for one
  without, `Lost` for a stream that gave way), so a window says the same as a page:
  `the server closed the connection (code 1000, the server let this seat go: it was not heard
  from for 600 ticks)`. A window that named its session at its start (`?net=` in a page,
  `--net` natively: `Game::join_returning`) then returns to the seat it held, with its token:
  it joins again as a window that joins, and is told `...; the window returns to seat 1 (1 of
  3)`. **Its hello promises the fingerprint of the document it opened with**, which
  `ReturnTo` keeps for it (`Session::document()` when it named the session): the document it
  is left with holds the round's edits and its view, and the server refused the returning page
  of the smoke with `the server's project has the fingerprint 17b2a25fc11c5331 and this
  client's 40e41ce228cd87ae`. The window's own world is not put back: the server's document
  comes afresh when the seat is given again, and the plan the window followed goes on where it
  was. The token is taken after a frame's packets are read, not before: a page blocked from
  its hello until after the server let it go reads its welcome and the close in one frame, and
  a page whose queue filled keeps what it holds (the welcome is the oldest of it) and drops
  what comes. At most `MAX_RETURNS` (3) times in a row, and
  what went before is forgotten after thirty seconds seated. It does not return when the
  server refused it, ended the session on purpose (a close frame without a status, as
  `net.leave` sends) or went away (1001); a connection that gave way or a page that did not
  read its packets in time is returned from, once at most, and a return that cannot be made is
  told and the window left.
- **A page joins once its frames run steady.** A page with `?net=` joined at its start, and
  its second frame (eighty to a hundred and fifty seconds of shader compilation on a software
  adapter) outlasted `timeout_ticks`: it was let go before it drew one. *Built* (`App::frame`,
  `LateJoin`): the page joins after three frames in a row under half a second, or at its
  twelfth frame, whichever comes first, so a machine with a GPU joins within a few frames and
  a software adapter after its compilation.
- **The oracles, counted** (`apps/gamecraft/tests/hearthward_pages.rs`). At sixty frames a
  second: the round is won at tick 1098 (18.3 s); both keepers' plans are done, neither failed,
  the first took the ember once and put it down once, the second took it once; the objective is
  done, `phase` 3 and one pass on the server and in every client's document; the second keeper
  holds the ember; every replica a client holds is the server's of the tick it is labelled with
  (6 checked); the prediction of the first keeper matched the server's exact state of its
  character on 349 ticks and was corrected on 16, the second's on 310 and 55 (the pick-up and
  the putting down are the client's own command's result, which it cannot foresee), none
  dropped; the interest checks of each seat (9) all agreed and nothing was repaired; 1092
  inputs applied for each character and none missing, none refused; the journal holds
  `entity.add`, `body.pick_up`, `body.put_down`, `body.pick_up` and replays to its hash. At a
  frame a second: the same round won at tick 3419; every replica the server's; matched 990 and
  997 against corrected 35 and 28, 95 states of passed ticks dropped under newer ones; 3243
  inputs applied of 3422, 57 missing; **the interest checks of a slow page differ**: 5 of 28
  (a check is answered a second late, after more of the server's records came than the check's
  tick knew), 2 repaired, none missed in a row, and what it holds at the end is the server's.

| Test | Oracle |
|---|---|
| `gamecraft` `hearthward_pages` `hearthward_is_won_by_two_keepers_in_joined_windows_and_a_warden_at_the_serving_window` | as the bullet above at sixty frames a second: the round won at tick 1098, every replica the server's, most predictions matched and the rest corrected, none dropped, every interest check agreed, every input applied, the journal replays |
| `gamecraft` `hearthward_pages` `the_round_is_still_won_by_pages_whose_frames_take_a_second` | the same with two joined windows of a frame a second: won at tick 3539, every replica the server's, most predictions matched, fewer than one state in ten dropped, at most a quarter of the interest checks differed and each was repaired, and every tick has its input (until the lead covered the frame: 57 inputs were late) |
| `gamecraft` `hearthward_pages` `a_window_that_hosts_playing_keeps_its_character_and_one_that_watches_keeps_none` | a hosting window that plays keeps its character and gives the seat another; one that watches keeps none, `net.profile` says `play` false, and the seat is given the first character |
| `gamecraft` `hearthward_pages` `a_plan_is_refused_where_it_cannot_run_and_a_bad_one_names_the_step` | a bad step names the step and its key wherever the window is; a window in no session keeps a good plan at its first step and follows it once joined; one that serves refuses it; an empty one is done at once |
| `gamecraft-net` `socket` `a_seat_not_heard_from_is_let_go_and_its_socket_is_closed` | a seated client that goes silent is let go after `timeout_ticks`, its socket is closed by the server in the same ticks, with code 1000 and the reason, and the server holds the connection no more |
| `gamecraft-net` `ws` `a_close_frame_carries_a_code_and_a_reason_within_a_control_frame` | the close frame's payload is the code and the UTF-8 reason, masked as a client sends it, cut at a character's end within 125 bytes |
| `gamecraft` `net` `a_window_that_named_its_session_returns_to_its_seat_when_the_server_lets_it_go` | three times the window is told why and returns to the same seat and character with its plan where it was, the fourth time it is told and left, and a server that stops is not returned to in a loop |
| `gamecraft` `hearthward_pages` `a_page_let_go_mid_round_returns_to_its_seat_from_the_document_it_opened` | after the warden's `entity.add` travelled into its document, a window let go returns with the opening document's fingerprint, is seated again with the same character and is sent the document afresh with the edit |
| `gamecraft` `net` `a_window_silent_from_its_hello_until_let_go_returns_to_its_seat` | over a link of ten ticks each way, a window that framed once (its hello) and then not until the server let it go is told, returns and is seated again |
| `gamecraft` `net` `a_plan_kept_before_a_window_joined_starts_on_the_server_s_clock` | a plan kept before the window joined a server 7000 ticks into its run runs both its steps; it is not begun on the window's joined ticks |
| `gamecraft` `app` `a_page_joins_once_its_frames_run_steady_and_by_the_twelfth_frame_at_the_latest` | three quick frames join at the third, a slow machine at the twelfth, a long frame starts the count again, a frame without a number is not quick |
| `gamecraft-automation` `it` `protocol` `a_socket_hosts_joins_leaves_and_profiles_and_the_rest_names_why_it_cannot` | `net.host {play: false}` reaches the backend with it, its answer says `play` false, and a `play` that is no boolean names the parameter |

## As built: moved ground and tools (2026-12-21)

Spoilbank's co-op over M9: a dig, a tool's load, a rut and its compaction, in the two
networked modes (`design/soil.md`, `design/rollback.md`). Until this day the server mode
carried nothing of the soil layer: an edit of the document held the journal, the command, the
entities, the environment and the scenario, and the server called the shown world its own
after each edit, so it believed its clients held a layer they were never told of. Found by
reading, then measured.

**What travels.** The edit of the document (`{"doc": ...}`, the reliable channel) has two
fields more, read only when present, so a message of an older client still decodes:

- `soils`: the soils table, whole, when a command changed it (`soil.define`, `soil.forget`).
- `soil`: a *difference of the soil layer*, never the layer: `{"set": [sample, ...], "gone":
  [[col, row], ...]}`. A sample travels as the document writes it (its position, cut, fill,
  the packed and covered depths, its soil), so the client's ground is the server's to the
  bit; a position that left the layer is a pair. The layer's own cap bounds a message
  (`MAX_SOIL_SAMPLES`), and anything malformed is an error, never a panic. The server takes
  the difference of the layer it described and the layer it holds, in one walk of both.

**When.** A command's change of the layer goes out at once, with its edit (a game master's
`soil.take`, an undo). What the ticks change (a bucket's cut, a heap let go, a compaction
write, every thirty ticks) goes out at most every `SessionConfig::soil_every_ticks` (15 by
default, four times a second; the analogue of `environment_every_ticks`). Between two the
server keeps the layer it described as the one it shows, so the next difference is from what
the clients hold.

**Who.** A seat with resident cells gets the samples that stand in them: in its join edit
(what moved since the document was opened, cut to its cells), in every edit after it, and,
as an edit of soil alone, when a cell comes in (the samples of that cell as the layer is
then, before the cell's records). A seat without a view (a game master, a spectator) gets the
whole change. The client puts the samples it is sent into the layer it holds, drops the layer
when it holds nothing, and when it makes its document a view of new cells keeps of the layer
only what stands in them. `world_version` moves with the ground: a client's predictor starts
again from what it holds.

**A tool's load** needs nothing new: the simulation writes what a bucket holds to the
entity's `load` component as it changes, so it travels in the bucket's record, to the seats
that are shown the machine, as any component of a mover does. A body's `received_m3` will
travel the same way. The cost is the record again each time the load changes (measured
below).

**Counted**, in `net.state`: per seat `document.soil_edits`, `soil_samples_sent` and
`soil_bytes`; per session `soil_edits` and `soil_samples_sent`; per client
`document.soil_edits`, `soil_samples` and `soil_samples_held`.

**Measured** (the tests below; cells of 25 cm for the dig and of 2 m for the heap; links of
three ticks and up to two more, two frames in a hundred lost):

| | bytes to one client | samples | edits | largest edit |
|---|---|---|---|---|
| one bucket of sand dug, lifted and let go (18 s) | 22 196 of soil, 14 456 of the bucket's record (26 times, 556 bytes) | 377 | 10 | 4 296 |
| one pass of the car over a metre of loose earth (14 s) | 6 972 of soil | 77 | 5 | 1 808 |

A sample costs 59 bytes as it travels. The bounds the tests hold are a tenth of *The budget*
(24 kB/s) for the time the work takes: 43 200 bytes for the dig with its records, and 72 000
for the pass; and a quarter of a second's budget (6 000 bytes) for the soil of one edit. A
client whose cells hold none of the ground is sent none of it.

| Test | Oracle |
|---|---|
| `gamecraft-net` `soil` `a_client_s_ground_is_the_server_s_and_the_dig_reaches_the_cells_that_hold_it` | the driver, a watcher five metres off, a game master and a client 34 m off are connected over links that lose and repeat frames, and one more joins after the dig; the server cut and set down a bucket of sand; at every tick every sample a client holds was the server's within sixty ticks and stands in one of its cells, and the bucket's `load` was the server's too; at rest each client's layer is the server's as far as its cells go, to the bit, and `query.soil` and `query.ground_height` answer the same at five points of the trench and on the heap; the far client was sent no soil until it walked near, and the joiner holds the dig from its join edit alone; the bytes are under the bounds above |
| `gamecraft-net` `soil` `the_digger_digs_a_bucket_of_sand_through_its_driver_s_actions` | the same script on one session: the bucket is full (0.6 m³) when the curl ends, the layer lost and gained as much, a trench lies under the bucket's way and a heap where it let go |
| `gamecraft-net` `soil` `a_wheel_s_compaction_of_the_heap_is_written_and_reaches_the_cells_that_hold_it` | the car of the compaction scene crosses a metre of loose earth in 820 ticks; the server packed 105 samples and the track at the heap's centre 37 mm deep; the watcher six metres off the track holds the server's layer as far as its cells go and reads the same soil and ground height at the track and four points of the rut; the client sixty metres off is sent no soil and holds none |
| `gamecraft-net` `rollback_dig` `two_peers_dig_the_same_ground_and_end_on_one_hash` | one peer drives the excavator from its seat through the `actions` of its record and digs while the other watches, over a loopback of 0 ms and of 120 ms with a tick of jitter and 5 % loss, three seeds each: both end on one hash, the hash of a session alone replaying the log of what they stepped, `desync` null, every hash check matched; without loss they stepped the script at the ticks it is for and never rolled back; with it the watcher's peer resimulated some 900 ticks with the ground they moved, and the dig is another than the script's, the same on both |
| `gamecraft-net` `relay_dig` `three_peers_dig_at_a_relay_over_sockets_and_end_on_one_hash_with_a_late_joiner` | three peers over sockets and a relay with delay, jitter, loss and duplicates: the driver digs, the second watches, the third joins at tick 900 while the bucket lifts its load, replays 839 ticks from the start through the cut, and the three end on one hash, the loopback's own without loss, with the same ground cut and set down |

## As built: sculpted ground (2026-12-21)

The review of soilnet left one hole: an edit made with `terrain.sculpt` in a running server
world reached the server only. Joined clients and late joiners kept the old ground, and their
state hashes drifted from the server's. The terrain commands all change the *recipe*
(`architecture.md`, the world document; `gamecraft_world::Terrain`): the document holds where
the heights come from, the layers and the paint rules, and the strokes of `terrain.sculpt` and
`terrain.paint` in order, at most 1024 (`MAX_TERRAIN_EDITS`); the height field is derived and
rebuilt. So the strokes travel, never samples (AGENTS.md rule 2).

**What travels.** The edit of the document has one field more, read only when present, so a
message of an older client still decodes: `terrain`, one of

- `{"cleared": true}`: the terrain is gone (`terrain.clear`);
- `{"keep": k, "edits": [stroke, ...], "rest": recipe | null}`: the client keeps the first
  `k` of its strokes, which are the server's, and its strokes from `k` on are `edits`: a
  stroke appended (`k` is the length of its list), one taken out or undone (`k` is where the
  two lists differ), or several at once. `rest` is the recipe under the strokes, whole, when
  any of it moved (`terrain.set`, `terrain.layers`, `terrain.paint_rule`,
  `terrain.remove_paint_rule`, a material); `null` when only the strokes did. A stroke
  travels as the document writes it. The document's own cap bounds a message
  (`MAX_TERRAIN_STROKES`), and the terrain that comes out of an edit is checked as a
  document's is before a client holds it: an edit that keeps strokes the client was never
  given, or names a terrain that is not valid, is an error, never a panic.

The server takes the difference of the terrain it described and the one it holds, by their
common prefix. It is looked at **at every sync**, with a command and with the ticks: a stroke
is rare and small, and a rule of the world may sculpt inside a tick (a trigger's
`terrain.sculpt`), where no command tells of it. No `terrain_every_ticks`: a stroke is a line, and the
recipe travels only when a command changed it (a grid's nodes with it, which are the
document's own).

**Who.** Whole, to every seat, whatever its cells: a stroke is a recipe, the ground is rebuilt
wherever a seat looks, and a seat whose cells hold nothing of the bump must find the ground
right when it walks there. A join edit carries the server's strokes and recipe whole when
they differ from the opened document's, so a late joiner (and a client that returns with its
token, which may hold more strokes than the document it opened had) comes to the server's from
that edit alone.

**A heightmap the clients cannot hold.** The samples of a heightmap are the host's: they are
never in a document and never in a message. When a served world's terrain becomes a heightmap
the clients were not given (`terrain.bake`), the change is not sent, `terrain_edits_unsent`
counts it once and `terrain_clients_hold` is false: the clients keep the ground they were last
given. When the server's terrain moves on to one they can hold (the bake undone), the
difference from what they hold goes out.

**The peer mode** needs nothing of this: a game master's world command is refused by the gate
of a session of peers at the host's level, and a stroke made by a rule inside a tick runs on
every peer alike and is replayed to the bit across rollbacks (`design/rollback.md`).

**Counted**, in `net.state`: per seat `document.terrain_edits`, `terrain_strokes_sent` and
`terrain_bytes`; per session `terrain_edits`, `terrain_strokes_sent`, `terrain_edits_unsent`
and `terrain_clients_hold`; per client `document.terrain_edits`, `terrain_strokes` and
`terrain_strokes_held`.

| Test | Oracle |
|---|---|
| `gamecraft-net` `sculpt` `a_sculpt_on_the_server_reaches_the_clients_and_their_predictions_are_the_server_s_again` | a flat field with a predicting player on the place of the bump, a player sixty metres off whose cells hold none of it, and one that joins after: the server raised a metre's bump under the first at tick 240, two strokes far off in one tick, and took the first of the two out; every client's terrain is the server's and `query.ground_height` answers the same at eight points; the joiner holds the strokes from its join edit alone; the first two seats were told four edits of 454 bytes, the joiner one of 259; the predicting player was corrected once, while the stroke was under way, and from two round trips after it every tick it predicts is the server's state to the bit |
| `gamecraft-net` `sculpt` `strokes_added_removed_and_undone_in_the_editor_reach_the_clients` | not playing: three strokes between two ticks are one edit; the editor's undo and redo reach the clients; a game master over the network adds a layer, paints with it and takes the first stroke out: the recipe travels with the strokes and the ground answers as the server's; `terrain.clear` clears it on the clients; no bad message |
| `gamecraft-net` `sculpt` `a_sculpt_undone_with_sim_undo_leaves_the_clients_too` | a world that steps on its input: one move, a bump in play, then `sim.undo`: the server's ground is flat again and the client's with it |
| `gamecraft-net` `sculpt` `a_baked_heightmap_the_clients_cannot_hold_is_counted_and_the_clients_keep_their_ground` | a bump reaches a client, then `terrain.bake` in play makes a heightmap whose samples are the server's: nothing of it is sent, `terrain_edits_unsent` is 1 over the ticks that follow and `terrain_clients_hold` false, and the client keeps the stroke and its ground; `terrain.set` to a flat terrain goes out as the difference from what the client holds, and `terrain_clients_hold` is true again |
| `gamecraft-net` `message` unit | the change is a difference of the strokes and the recipe when it moved; a heightmap keeps the samples a client holds and takes none from a message; a malformed change, one over the cap, or a stroke that is not valid is an error, never a panic |
| `gamecraft-net` `rollback_sculpt` `two_peers_sculpt_the_same_ground_across_rollbacks_and_end_on_one_hash` | a rule raises the ground under both characters by a metre at 2.5 s, inside its tick; over 0 ms, 60 ms with jitter and 5 % loss, and 120 ms with jitter, three seeds each, 330 ticks: both end on one hash, that of a session alone replaying the log of what they stepped, `desync` null, every hash check matched, the ground up a metre and the scout standing on it; with latency the scout's peer rolled back some 240 times and stepped 400 to 1400 ticks again across the sculpted ground |

**A limit found, not of the sculpt:** at 120 ms with jitter and 5 % loss over 330 ticks, seed
1, the peers part at tick 302 with and without the sculpt: a record of the walker lost and
sent again the frame after stands at the edge of the window of eight ticks, and one that comes
back beyond it is not stepped again (a desync is final, by design). `rollback_sculpt` runs that
profile without loss, and the loss at 60 ms; `tests/rollback.rs` runs it for 120 ticks.

## As built: a client stops waiting (2026-12-27)

A client's hello was said again every 30 ticks until the server answered, and a client the
server seated waited for the first state of the world as long as its host stepped it. Nobody
ended either wait: a server that was not there, or one that stalled after its welcome, held a
window on its join's loading screen for ever, with every key nobody's behind it but Escape
(`decisions.md`, 2026-12-26). Now both waits have a limit, in `gamecraft-net`'s `patience`
module and `NetClient::wait`.

- **[`Patience`]** is two limits in ticks, `hello_ticks` (default 600: ten seconds, twenty
  repeats of the hello) and `first_state_ticks` (default 1800: thirty seconds, the time a host
  takes to build a large world on a slow machine), each 1 to 2 160 000 (`MAX_PATIENCE_TICKS`,
  a server's `timeout_ticks` range). The crate has no clock: a limit is counted in the ticks
  the client's host steps it (`NetClient::send`), as the server's own `timeout_ticks` is.
  `NetClient::set_patience` refuses a limit outside its range with an error that names the
  field. A window does not set one: it takes the defaults.
- **Only the document is progress.** The wait for the hello begins at the client's first
  step. The wait for the first state begins at the step after the welcome, and anew at the
  first step after a part of the document was taken (a session packet with units): a state
  packet with the server's clock ends it (the client shows the world from then on), and a
  document that comes in parts slower than the limit altogether is waited for as long as a
  part comes within it. An echo is not progress, nor a session packet that carries nothing:
  a seated client asks for echoes every `ECHO_EVERY_TICKS` and a living server answers them,
  and a server that seats, answers and never sends a state held a client for ever until
  2026-12-27, when every packet read counted (`join_wait`,
  `a_host_that_answers_echoes_only_ends_at_the_limit`).
- **At the limit the client ends**, `ClientState::TimedOut`, and nothing goes out from it any
  more; whatever comes after is not its (a welcome that comes late changes nothing). Its
  sentence (`NetClient::timeout`) names what was waited for, the address it joined
  (`NetClient::at`, set by whoever made the client; `the server` when none was given), how
  long it waited in ticks and in seconds, and what to try:
  - the hello: *nobody answered the hello to ws://HOST:PORT/ within 600 ticks (10 s): no server
    of this engine and this game listens there, or its answer is lost on the way; check the
    address and that a server serves there (net.host on a window that opened the game, or
    `gamecraft-cli serve --net`), then join again (net.leave, then net.join)*;
  - the first state: *the server at ws://HOST:PORT/ gave this client seat 2 but no state of the
    world came within 1800 ticks (30 s) after its last answer: the server stalls, or its packets
    are lost on the way; leave and join again (net.leave, then net.join); if it stays so, the
    server's own net.state says what became of the seat*. The welcome is kept: a window that
    returns to the seat still has its token.
- **`net.state`** on a client says `state: "timed_out"`, `timeout` (the sentence), `waited_ticks`
  (how long it waited at its last step while a wait was on; `null` once the server's clock came)
  and `patience: {hello_ticks, first_state_ticks}`; `refusal` stays `null`, for the server said
  nothing (`control-protocol.md`).
- **A window** maps the state to its join screen's failure (`Net::joining`), as a refusal: the
  screen says the sentence with its Back button, and the window stays in the session until the
  player leaves it (`net.leave`, or Back), for the sentence may still be read. It is told once.
- **A peer at a relay** had its limits before (`rollback.rs`): `HELLO_WAIT_TICKS` (300) ends
  `connecting` and `helloed` with a sentence naming the relay, and `LOG_WAIT_TICKS` (3600) a
  late join's wait for the records. Its wait for the start is the relay's own and bounded
  (`START_WAIT_TICKS`, 600 after the first hello): the relay starts the session whether every
  seat is there or not, so a peer is never left waiting for it. Nothing changed there.

| Test | Oracle |
|---|---|
| `gamecraft-net` `join_wait` `a_hello_nobody_answers_ends_at_its_limit_with_a_sentence` | a client of 120 and 50 ticks: a hello at ticks 0, 30, 60 and 90, `timed_out` at 120, nothing sent after; `net.state` says `timed_out`, the sentence, `waited_ticks` 120 and both limits; a welcome that comes late is ignored; at 119 it was still connecting, with 119 waited |
| `a_client_seated_by_a_host_that_then_falls_silent_ends_at_its_limit_with_a_sentence` | welcomed, and of the answer only the welcome arrives: a hundred ticks after the welcome, not one sooner, `timed_out` with `seat 1`, `no state` and `net.leave` in the sentence and no `hello`; it acknowledged meanwhile; its welcome is kept for the token |
| `a_part_of_the_document_that_comes_starts_the_wait_for_the_first_state_afresh` | five session packets without a clock, one every sixty ticks, each a part of the document: seated through three limits (300 ticks), then a hundred ticks after the last part `timed_out` with `no state` |
| `a_server_that_sends_its_document_slowly_for_longer_than_the_limit_is_joined` | a server that writes one tick in ten and sends three hundred records a unit at a time: the first state comes early, the document whole after far longer than the limit of a hundred ticks, and the client never timed out |
| `over_a_link_that_loses_three_frames_in_ten_clients_are_seated_within_their_patience` | 30 % loss each way: two clients (one from tick 200) seated within their patience, never `timed_out` |
| `a_patience_outside_its_range_is_an_error_naming_its_field` | 0 and 2 160 001 are refused naming `hello_ticks` and `first_state_ticks`, and the patience it had stands |

[`Patience`]: ../../crates/gamecraft-net/src/patience.rs

## As built: a body that falls (2026-12-27)

The server decides how a body falls (`design/death.md`, *In a shared game*); a client never
runs the corpses' world and never chooses a fall. Its simulation makes no fall of its own
(`Sim::set_falls_given`): a character that goes down is not made to fall, a record is never
stepped, and what it holds was written by its host from what the server said (`give_fall`,
`take_fall`). The engine's `Session` hands these to its simulation, the predictor's simulation
is always given, and a joined window gives the records of the tick before every step it shows,
the prediction's and the proxies' alike.

**What travels.** Two things, by two ways.

*While the body moves*, the frame of its box in every replica: the position is the box's
centre, the three angles its turn (a step of a 65536th of a turn), the velocity its drift, and
three new flag bits beside grounded, swimming and sleeping: `lying` (8), `settling` (16) and
`floating` (32); neither of the last two is the swing. So a body in its swing or settling
costs what a walking character costs, and a standing character carries not a bit more than
before. *At rest* the replica is a character's again (its feet and its yaw): nothing more, and
nothing once the client acknowledged.

*What a client cannot derive from the document*, reliably, once at the fall and once at rest:
`Message::Falls`, a list of `[id, word | null]` per seat, at the replication's cadence, in
chunks of 64. A word says since which tick, which fall (the clip's name, or the engine's own by
name), the heading the head goes, the yaw the body keeps, what it lies on, the box it ends in
and the one it began in, the swing in ticks, whether it began prone, and once it rests the pose
it rests in. Positions are millimetres, angles 65536ths of a turn, a side a millimetre, a swing
a tick; a clip's name travels as text, twice a fall, never a tick (an index would tie the wire
to a pack's order of clips). `null` says a body is up again, gone, or out of the seat's sight.
A word said to begin more than 600 ticks in the server's future is malformed. Any JSON is a
word or an error that names the field; a number out of its range is held into it.

The protocol version is 2: a packet of version 1 is refused with the sentence of
`NetError::Version`, on both sides. (It is 6 since 2026-12-31, as `PROTOCOL_VERSION` says.
The version moves when a packet's bytes change, and when two builds would simulate one world
differently: peers each simulate for themselves, so a build that reads every message and does
not know what a world holds parts from the others. 6 is of the second kind, for bursts,
`design/burst.md`. It never moves for a sentence or a field of the relay's JSON messages,
which say it instead: *As built: the protocol version at a relay*.)

**Who.** Each seat is told of the bodies it holds: the bodies of its own characters and those
that came within `enter_m` of them. A seat that comes near later, or joins late, is told a
body at rest in one word with the pose it rests in, and its client shows it lying at once:
nothing is played. A seat that holds nothing of a body out of its sight is told nothing of its
fall: `entity.get` is refused with the sentence of the knowledge filter, a ray at it meets
nothing, and `sim.state` leaves its row out.

**The client's record of any tick it shows** (`NetClient::fallen_at`): the replicas' frame
while the body moves, on the line between the two states around the tick as every pose is;
before the tick it went down in, the body standing where its replica has it; the pose the
server said it rests in, once it rests and the render tick is a window past the last state that
moved it (a body at rest is sent no more, so its last state is the last that moved it: the
window is `interp_ticks` and two packets). `world_at` places the entity at the feet of the
box, with its yaw.

**On the window's own clock** (`NetClient::settle_falls`, `falls_shown_from`;
`gamecraft_render::collapse_pose::Fall::begun_at`). A window that predicts steps its own
simulation every frame, while the tick it shows may stand still (nothing it holds changes):
the gap between the two clocks grows without end. So the tick a fall began at on the window's
clock is settled once, when the word comes, by the lead the window has then, and kept. Worked
out again each tick it moved the fall further and further back, and the body rose to fall
again. Once the server said it rests and the swing is done on that clock, the body rests
there, though the tick it shows still says settling.

**Bytes, measured** over the loopback, eight bodies falling together, nothing lost: 6165 bytes
over 145 ticks beyond what eight lying still without a fall cost, **319 bytes a second a
body** (a replica's difference every third tick), at most 1242 bytes in one tick for eight;
two words of 351 bytes a fall a seat. **At rest and acknowledged: 0 bytes** beyond what eight
standing characters cost.

**The peer mode** needs nothing of this: every peer simulates the fall in the tick the hit that
caused it was stepped, and a record stepped on a prediction is taken back with the fall.

| Test | Oracle |
|---|---|
| `gamecraft-net` `fall` `a_body_that_falls_reaches_the_clients_and_lies_at_rest_where_the_server_has_it` | nothing lost, a tenth lost at 60 ms, and 150 ms each way: the client's record at its render tick is the server's (the fall, what it lies on, since when, the box within a millimetre and its axes within a step of a turn at rest, within the interpolation while it moves), and the entity at the feet; each near seat was told at the fall and at rest and saw it fall, not only lie; 2 words of 351 bytes |
| `fall` `a_joiner_and_whoever_comes_near_see_the_body_lie_at_once_and_nothing_played` | a spectator joining after the rest sees the body at rest from its first state, one word, the same rest as who watched it fall |
| `fall` `a_body_out_of_sight_is_nothing_to_a_client_until_it_comes_near_again` | out of sight (60 m, kept to 60), in (walking to 48), out and in again: the word comes and goes with the body, always with where it rests; 2 words sent, 1 dropped with the body |
| `fall` `the_bytes_a_falling_body_costs_and_none_at_rest` | the numbers above |
| `fall` `a_client_s_own_character_that_goes_down_is_shown_by_the_server_s_word` | a predicting player's own body goes down: its prediction holds the server's record within a millimetre, and it is not compared with the server's state once the word came (every tick at rest would be a correction: the word's millimetres are not the server's bits) |
| `fall` `what_a_client_asks_says_the_body_lies_where_the_server_says_and_a_far_one_nothing` | over a session whose falls are given: `entity.get` says the fall, the pose within a millimetre, the turn within a step; a ray down on the body meets it at the same height within a centimetre; `sim.state` lists it resting; a player far away is refused with the knowledge filter's sentence, and its ray meets nothing |
| `fall` `a_fall_s_tick_on_the_window_s_own_clock_is_settled_once_and_kept` | the shift is the window's lead when the word came, and stays while its clock runs on for 4000 ticks |
| `fall` `a_packet_of_the_protocol_before_this_one_is_refused_with_a_sentence` | version 1 refused by the packet reader and by a client |
| `gamecraft-net` unit `replica` | a standing character's bytes are as before; a moving fallen body's replica carries the box and reads it back within the quantisation; at rest a character's replica again |
| `gamecraft-net` unit `fall` | a word says the record again within the quantisation; every field missing, wrong or out of range is an error naming it; 20 000 random and near-word JSONs are words or errors, never a panic |
| `gamecraft-net` unit `knowledge` `a_body_that_fell_out_of_the_seat_s_sight_tells_it_nothing` | over a running world: the row and the reading of a fallen body the seat does not hold are gone or refused |
| `gamecraft-net` `rollback_fall` `a_hit_stepped_on_a_prediction_and_taken_back_takes_the_fall_with_it` | the peer mode: a shot's record stepped on a prediction (the walker standing) is taken back and stepped again; the fall begins in the record's tick (42 with a delay of two; alone 40); one hash, a late joiner's the same |
| `gamecraft` `net_pictures` `a_body_that_falls_is_drawn_by_the_server_and_the_client_alike_at_three_moments` | a serving window and two joined ones over a socket, two down in one tick, one a guest's own; the second client plays the character beside the host, facing its way, so its third-person camera stands half a metre from the server's on the same two bodies: four stills in a row (`out/fall-midway.png`, `fall-settling.png`, `fall-rested.png`, `fall-after.png`: late in the swing, between two states while settling, at rest, long after), the server's picture, the second client's and the guest's own eyes; at every moment the orange of the two bodies lies at the same place in the server's and the client's (within the half metre's parallax, 31 px) in the same amount (390 pixels at rest on both); the client's box at rest is the server's, its record carries the shift of its clock and keeps it, the guest's eye goes down with its head in the swing (1.18 m from 1.65) and lies at 0.125 m at rest, and nothing moves again |
| `gamecraft-render` unit `collapse_pose` `a_fall_begun_at_another_tick_plays_there_as_it_did_on_its_own_clock` | the own fall and a clip retimed by 37 ticks pose at `t + 37` as the original at `t`, and stand before the shift |

**Repaired after the review of 2026-12-27** (each red first):

- A lying box is at the gimbal's lock: on its back or its face the pitch is 90 and the same turn
  is written with any yaw and roll. The client's pose between two states mixes the **turns**
  (`Pose::lerp_turn`: the shorter arc, normalised), never the angles, for every pose a host
  builds beside the states; mixed angle by angle a body still standing was drawn on its head
  before its fall, and a box on its face moved its axes by a third of a turn between two states
  where the server's moved a tenth. Over the loopback no axis of the client's box moves more in a
  tick than the server's did (`AXIS_SLACK` 1.25 for the rounding: 0.0544 against 0.0555).
- A client that returns to its seat is told again of the bodies that lie: a seat's words go with
  its records when it goes absent and when it is taken again.
- The word of the rest keeps the clock: a word of the same fall (`since_tick` the same) keeps
  the shift settled when the word of the fall came. With the rest's word 40 ticks late the fall
  began again at 126 on the window's clock where it began at 94.
- A clip's name too long for the wire (31 bytes; nothing bounds one in a pack) travels as the
  engine's own fall, named by where the head goes (`FallWord::of`, `engine_own_name`): the
  server never sends what a client refuses. One bad word in a message is left out and named
  (`Message::Falls` carries it; `net.state`'s `falls_unread`), and never loses the others.
- `Sim::give_falls` writes the bodies once (`Sim::fallen_writes` counts): 64 bodies given their
  records were written 2080 times, now 64.

goes on falling in its settling. Not of the network (a session alone does the same): the
settling has no floor under the world.

## As built: the protocol version at a relay (2026-12-30)

A server's packet says its protocol version in its first byte, and one of another version is
refused on both sides (*As built: a body that falls*). The relay of a session of peers speaks
JSON messages, and until this day none of them said the version: windows of protocol 5 at a
relay of protocol 4 were both seated, sent 2400 packets each, received none (counted as bad at
the relay only) and stood for ever. Now **the card, the hello and the welcome say it**
(`relay::Message`'s `protocol`; without the field, a build of `.52` and before, it reads as
none), and this is what is refused, and by whom:

- **By the relay**, at the hello (`Relay::check_hello`, before anything else is looked at):
  another version, or none. The sentence names both versions and says *run the same version
  on every window and the relay*; the connection is closed with it.
- **By the peer**, at the card (before it says hello) and at the welcome (before it takes
  anything of it): the same sentence (`relay::version_differs`), for an old relay cannot
  refuse a peer of a newer version. The window shows it where it shows a refusal, the command
  line ends with it, and the peer's `net.state` carries it in `reason`.
- **By the relay, after the handshake**, when nothing else tells two builds apart: a seated
  peer whose last `BAD_FRAMES_IN_A_ROW` (60) messages in a row the relay cannot read is ended
  with a sentence naming the relay's version and what to do (*the relay cannot read the last
  60 messages of this player ...*), and told left to the others; a message it reads starts
  the count over.

A build before the field reads none of this build's card, welcome or hello (a relay message
never carried a field it does not know): it counts the frame as no message and never panics.
An old page says its hello without reading the card and is refused by the relay with the
sentence; an old native window waits for the card and ends at `HELLO_WAIT_TICKS` with the
sentence that asks whether the address is a relay's. **For the release notes, in one line:**
a window of .52 at a relay of .53 cannot read the relay's card, says no hello and is told
after five seconds that the relay said nothing (a page of .52 is refused with the version's
sentence, for it says its hello unread); a window of .53 at a relay of .52 ends at once with
*the protocol version differs: this build speaks protocol 5 and the relay an older one that
does not say its version; run the same version on every window and the relay*. The window's tests refuse a
`gamecraft-cli` of another protocol or older than a source it is built from before they
begin (`gamecraft-cli --version` names the protocol). The protocol version itself did not
move: no packet's bytes changed. `design/rollback.md`, *As built over sockets*.

| Test | Oracle |
|---|---|
| `gamecraft-net` `relay` `a_hello_of_another_protocol_version_or_of_an_older_build_is_refused_with_a_sentence` | over sockets: the card names the relay's version; a hello saying the next version, and one without the field, are refused before either is seated, the sentence reaches the rogue and the relay's lines, both versions and what to do named; 2 refused, 0 bad packets, the seat absent |
| `a_seated_peer_whose_every_frame_is_bad_is_ended_with_a_reason_after_sixty_frames` | a rogue seated before the start sends 180 rounds of a good and a bad frame: nobody ended, `bad_in_a_row` 0 throughout; then bad frames only: ended after exactly 60, the sentence naming the version and what to do, the other peer told it left and stepping on |
| `gamecraft-net` `rollback` unit `a_card_or_a_welcome_of_another_protocol_version_or_of_an_older_build_ends_the_peer_with_a_sentence` | a card of another version, or without the field: refused before any hello went out, the connection closed, `phase` `refused`, `reason` the sentence, 0 bad frames; a welcome likewise before the token is taken; a welcome of this build's version welcomes, and this build's hello says the version |
| `gamecraft-net` `relay` unit `another_protocol_version_is_refused_first_of_all_and_the_card_and_welcome_say_ours` | a hello with everything else amiss too says the version first; the card, the welcome and `net.state` say `PROTOCOL_VERSION` |
| `the_messages_of_an_older_build_are_read_with_no_version_and_it_refuses_ours_as_no_message` | stored texts: this build's card, hello and welcome carry the version and are written back word for word; an older build's texts, without it, read as version none and are the older build's own; the older build's definitions refuse this build's texts as `unknown field protocol`, never a panic |
| `gamecraft` `relay_page` `a_page_at_a_relay_of_another_protocol_version_is_told_why_and_ends` | a listener saying a card or a welcome as another build writes them: the page's line starts *The relay refused this window: the protocol version differs*, names both and what to do, is told on the console too, the page is in no session and its world goes on; no hello went out for a card, one saying this build's version for a welcome |
| `apps/gamecraft-cli` `cli` `version_and_help` | `--version` says `(protocol N)` |

## The step plan

Each step is for one worker, test first, the tree releasable after it. A world that uses
nothing of a step keeps its file text and its hash.

1. **The replication core, without a socket.** Built 2026-12-09, above. **Done when** the
   oracles of the table hold in CI and the bytes a tick are in the report.
2. **The session over the core.** Built 2026-12-09, above. Seats and the handshake with `project.fingerprint`; the
   reliable channel (numbered, acknowledged, resent) over the same datagrams; the document
   stream and the entity record that travels with a first replica; the binary input record,
   repeated until acknowledged, the server's input buffer by tick and its throttle; the
   server's clock as data; the `NetBackend` trait in `gamecraft-automation` with `net.state`.
   **Done when**, over the loopback with loss, a game master's `entity.add` and
   `environment.set` reach both clients in journal order, each client's document of its
   relevant entities equals the server's, an input lost once still acts in its tick, and
   `net.state` reports it all.
3. **A client's world.** Built 2026-12-09, above. The client session: the static document and the proxies in a `Sim`
   of its own; replicas written into it at the render tick, interpolated; proxies that no
   behaviour or input steps; `world.inspect`, `entity.get` and `view.render` on a client.
   **Done when** a client's `entity.get` of a remote character is the server's of
   `interp_ticks` ago within the quantisation, across a lost packet, and a picture of a
   client's world shows the other player (looked at).
4. **Prediction and reconciliation.** Built 2026-12-09, above. The exact owner state with the last input applied; the
   client's lead and its steering; the ring of copies and the resimulation; the smoothing of
   display poses; follow mode; the cost of a copy measured natively and in Node. **Done when**
   at 100 ms each way the own character moves in the tick after the press, its predicted state
   equals the server's bit for bit at every acknowledged input on open ground, a shove by
   another character is corrected within a round trip, and the sweep of 50, 100 and 200 ms
   reports the resimulated ticks a second.
5. **Sockets.** The native half built 2026-12-09, above. The native WebSocket listener and its threads; the browser's link; `net.host`,
   `net.join`, `net.leave`, `net.profile`; `gamecraft-cli serve --net` and `mcp --net`; the
   page's `?net=`. **Done when** a native window and a Chromium page join a headless server on
   the example world, walk and see each other (a picture looked at).
6. **Rights and game masters.** Built 2026-12-09, above. The right of every command, derived and published; the
   server's check per seat; the order by seat; view points of a free camera; `net.role`,
   `net.kick`; an agent as game master over MCP. **Done when** two masters and a player direct
   and play one scenario with commands in the same tick, a player's world command is refused
   by its sentence, `engine.commands` shows the `right` and `panic_hunt` is green. A player's
   readings are answered only of what its client holds (2026-12-10, *As built: what a player
   may read*).
7. **Late join, return and the long run.** Built 2026-12-09, above. The compacted document at join; tokens; the absent
   rule; `journal.epoch`, epochs and `net.save`; the interest hash. **Done when** a client
   joins at tick 100,000 in a time that does not depend on the tick (both numbers in the
   report), a dropped client returns to its character, an injected difference is found by the
   interest hash and repaired, and a server run past the journal's old cap saves and replays.
8. **Events and lag compensation.** Built 2026-12-09, above. Events by place and reach; the shooter's own shot drawn at
   once; the pose history and the rewind with its cap. **Done when** a shot aimed at a walking
   character as a client at 100 ms sees it hits on the server, the same shot without the
   rewind misses, a shot beyond the cap is not rewound, and a sound reaches only the clients
   within its radius.
9. **Scale.** Built 2026-12-09, above (the grid and the work counted; radii, the far ring,
   dormancy and WebTransport not yet). 128 scripted clients and 5000 moving entities in one process; the spatial grid;
   per-entity radii and the far ring; dormancy; the server's work per tick counted; the
   WebTransport link. **Done when** the server's relevancy tests per tick are a tenth of the
   all-pairs count, the bytes a client stay within the budget, and the tick's work is in the
   report.
10. **The networked example.** Built headless 2026-12-09, above: Hearthward (planned as
    Relay, the roadmap's fifth example), played to the end by a warden and two keepers, in one
    process over lossy links and over sockets. **Done when** M9's *Done when* holds: the same
    round by two pages and a game master over a local server, which needs step 5's rest.

## Risks

- **A second description of state.** Whatever a client must see needs a field in a replica or
  an event; a feature no longer replicates by being a command. The replica is kept small on
  purpose, and step 3 decides what joins it (stance, the held weapon) by what a picture needs.
- **The cost of a copy** for prediction, on a client whose world holds a large static
  document: measured in step 4 before it is relied on.
- **The server's relevancy work** grew as clients times entities until step 9's grid; now
  as clients times the entities near them.
- **Stalls on TCP** until WebTransport: a stall longer than the interpolation delay freezes
  the others for its length.
- **The server is one process**: a host that leaves stops the game; its last save is the
  handover. No migration, no second server.
- **A modified client** can still aim perfectly and see through walls among what is relevant
  to it. The server decides every outcome; it does not detect a cheat.
- **Never crash.** Every packet is hostile input: step 1's reader takes counts by the bytes
  that are left, never by the sender's word.

## Sources

Public talks, papers, specifications, documentation and articles, read for the models and the
numbers; no code or data of any game was consulted (AGENTS.md rule 14). Where a source could
not be opened directly, the route is named.

- Glenn Fiedler, *Snapshot Interpolation* (2014), *Snapshot Compression* (2015), *State
  Synchronization* (2015), *Deterministic Lockstep* (2014), *Networked Physics in Virtual
  Reality* (2018), *Why can't I send UDP packets from a browser?* (2017).
  <https://gafferongames.com/post/snapshot_interpolation/>,
  <https://gafferongames.com/post/snapshot_compression/>,
  <https://gafferongames.com/post/state_synchronization/>,
  <https://gafferongames.com/post/deterministic_lockstep/>,
  <https://gafferongames.com/post/networked_physics_in_virtual_reality/>,
  <https://gafferongames.com/post/why_cant_i_send_udp_packets_from_a_browser/>
- Fabien Sanglard, *Quake 3 Source Code Review: Network Model* (2012), a description of
  released source. <https://fabiensanglard.net/quake3/network.php>
- Valve Developer Community, *Source Multiplayer Networking*.
  <https://developer.valvesoftware.com/wiki/Source_Multiplayer_Networking> (the wiki refused
  the fetch; its text was read from a mirror, <https://www.cnblogs.com/sun-shadow/p/18813656>)
- Yahn Bernier, *Latency Compensating Methods in Client/Server In-game Protocol Design and
  Optimization*, Valve, 2001.
  <https://web.cs.wpi.edu/~claypool/courses/4513-B03/papers/games/bernier.pdf>
- Gabriel Gambetta, *Fast-Paced Multiplayer*: *Client-Side Prediction and Server
  Reconciliation* and *Lag Compensation*.
  <https://www.gabrielgambetta.com/client-side-prediction-server-reconciliation.html>,
  <https://www.gabrielgambetta.com/lag-compensation.html>
- Epic Games, Unreal Engine documentation: *Replication Graph*, *Actor Relevancy*,
  *Introduction to Iris*, *Networked Physics Overview*.
  <https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine>,
  <https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-relevancy-in-unreal-engine>,
  <https://dev.epicgames.com/documentation/en-us/unreal-engine/introduction-to-iris-in-unreal-engine>,
  <https://dev.epicgames.com/documentation/en-us/unreal-engine/networked-physics-overview>
- David Aldridge, *I Shot You First: Networking the Gameplay of Halo: Reach*, GDC 2011.
  <https://www.gdcvault.com/play/1014345/I-Shot-You-First-Networking> (read from a transcript
  of its slides, <https://slidetodoc.com/i-shot-you-first-gameplay-networking-in-halo/>)
- Timothy Ford, *Overwatch Gameplay Architecture and Netcode*, GDC 2017.
  <https://www.gdcvault.com/play/1024001/-Overwatch-Gameplay-Architecture-and> (the talk was
  not watched; its numbers are from a write-up of it,
  <https://edgegap.com/blog/game-backend-deep-dive-overwatch-2016-netcode-architecture-rollback>)
- Jared Cone, *It IS Rocket Science! The Physics of Rocket League Detailed*, GDC 2018, slides.
  <https://media.gdcvault.com/gdc2018/presentations/Cone_Jared_It_Is_Rocket.pdf>
- Riot Games, *Peeking into Valorant's Netcode* (2020).
  <https://www.riotgames.com/en/news/peeking-valorants-netcode>
- Paul Bettner and Mark Terrano, *1500 Archers on a 28.8: Network Programming in Age of
  Empires and Beyond*, GDC 2001.
  <https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond>
- Tony Cannon, GGPO, the rollback networking middleware. <https://www.ggpo.net/>
- Cfx.re, *OneSync*, the public scripting reference.
  <https://docs.fivem.net/docs/scripting-reference/onesync/>
- MDN, *WebTransport API* and *RTCDataChannel*; caniuse, *WebTransport*; W3C, *WebTransport*,
  Candidate Recommendation Snapshot of 2026-07-30.
  <https://developer.mozilla.org/en-US/docs/Web/API/WebTransport_API>,
  <https://developer.mozilla.org/en-US/docs/Web/API/RTCDataChannel>,
  <https://caniuse.com/webtransport>, <https://www.w3.org/TR/webtransport/>
- IETF: RFC 6455, *The WebSocket Protocol* (2011). <https://www.rfc-editor.org/info/rfc6455>
- Variable-length integers and the zigzag folding of signed ones, as the Protocol Buffers
  encoding guide describes them. <https://protobuf.dev/programming-guides/encoding/>

Not read, and so not relied on: the public wiki of a large military sandbox engine on its
replication (the site refused the fetch; only search snippets were seen, which describe one
server with authority, proxy and owner roles and entities that stream in), and Epic's article
on its engine's changes for a hundred players (refused likewise).

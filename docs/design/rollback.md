# Rollback: a small session of peers over the engine's determinism

Decided 2026-12-19 (`decisions.md`, *Small sessions play peer to peer with rollback*). It is the
second network mode of the engine, beside the authoritative server of `design/networking.md`,
for a world small enough that every peer simulates all of it. It was first planned as what the
ninth example, **Tidecourt** (`roadmap.md`), tests; that example was put on the server model
on 2026-12-16 (`decisions.md`), and this mode stands on its own. The design is built headless;
what does not exist yet is *(planned)*.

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
{ticks: 1}` is one frame. One frame, in this order (*As built* says what each step checks):

1. **The inbox is read.** The host delivered the packets that came since the last frame
   ([`Session::rollback_deliver`]); each is checked whole before anything of it is taken (a
   packet that is not one, or is stale, is counted and dropped, never a panic), its records are
   kept, and the first tick is found whose real record differs from what was stepped.
2. **The barrier** refuses the step, naming the peer and both ticks, while a peer is not joined or
   its inputs are final only more than the window back.
3. **A late record rolls back.** For that tick *u*: the snapshot of *u − 1* is put back
   ([`Session::restore_simulation`]), the real record is written, and ticks *u* to the present
   are stepped again, each with the changes known for it: this peer's own, and each other peer's
   (a change that came, or nothing, which is the prediction). One frame rolls back at most once,
   however many peers were late, and at most [`RESIM_BUDGET_TICKS`] ticks; the window bounds the
   depth.
4. **The packets go out** ([`Session::take_rollback_outbox`]): the records of the ticks each peer
   has not acknowledged, the acknowledgement of what came from it, and the hash of the newest
   confirmed tick. They go before the tick steps, as GGPO sends before it advances: each says the
   tick completed and carries the records kept for the ticks to come, so a peer on a short link
   knows a record before it steps its tick.
5. **The tick steps.** The own records sampled *d + 1* frames ago are written for the tick, the
   peers' changes that came for it are written, and the tick runs as any tick does: the
   simulation, the triggers, the scripts, the orders. After it a snapshot is taken.
6. **The confirmed tick is hashed and compared**: every tick it moved over since the frame before,
   so a lost packet leaves none uncompared.

`ticks: 0` reads the inbox, compares and sends, and steps nothing: a host that waits for the
others pumps with it.

**Input delay.** `sim.input` is unchanged as a command. In a session of peers its record is
not written into the running simulation at once but kept for tick *t + 1 + d*, and a second
`sim.input` for the same character patches that kept record, as it would patch the stored one.
A tick's own record is therefore what the player held *d + 1* ticks ago; the player who
changes nothing holds the same record (the simulation's own rule), and the presses a tick
consumes (a vault, a fire mode) are consumed on every peer alike, since every peer steps the
same record. The record kept is the one the simulation will store, and a look the host does
not give, for a character that keeps no record, is the character's facing when the tick steps,
on every peer alike (*As built: a record is what the host gave*). The delay is a setting of
the session ([`RollbackSettings::input_delay_ticks`], 0 to [`MAX_INPUT_DELAY_TICKS`]) and must
be the same on every peer: the handshake carries it *(planned)*.

**The prediction barrier.** Before a tick steps, every peer must be joined and its inputs
must be known to within [`ROLLBACK_WINDOW_TICKS`] (8: 133 ms at sixty ticks a second, GGPO's
`MAX_PREDICTION_FRAMES`) of the tick, or `sim.step` is refused with a sentence that names the
peer and both ticks. The sentence is the way a host knows to wait: the next frames bring the
peer's packets, or `net.leave` ends the session. So a late input is never more than the window
deep, the ring never needs more than the window and two snapshots (GGPO keeps
`MAX_PREDICTION_FRAMES + 2`), and a rollback never costs more than the window's ticks.

**Who plays what.** A peer plays characters: the entities it names when it opens or joins, or
the seat's character: the seat-th one in id order that stands on its own (a `character` whose
entity has no parent), the rule the server's `NetServer::claim` starts from. Every peer finds
it by itself from the same document, so the default needs no handshake. A character no peer
plays is the world's own:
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
- `holders`: the holders of seats the sender counted when it **confirmed** the hash it tells:
  the epochs of every seat summed, its own included, as it knew them then. A told hash is a
  word about a tick *under a set of holders*. A seat that is left is skipped when ticks are
  called final, so a hash told while a seat was left for the teller is no word about the ticks
  above the head that seat was given again on. A newcomer on a head below ticks the survivors
  confirmed gives input for ticks they confirmed without it, and they step and confirm those
  again: a word of such a tick, confirmed before the newcomer came, is about a world without
  its input, told by a sender that counts the newcomer already. So the count is that of the
  confirmation, not of the telling. The receiver keeps a word told under more than it counts
  until it counts the same (then its own hashes of the ticks above that head were withdrawn
  by `net.peer.joined`'s `known_through`), and counts one told under fewer as stale
  (`stale_told`). Every peer hears the same `Joined`s, so two peers that counted the same
  holders hold the same word. 0 in a packet of an older build, which the protocol's version
  refuses (2026-12-29; the protocol's version is 3 since: a build of version 2 would compare
  such a word; 4 since the same day, when the count became that of the confirmation).
- The welcome of a newcomer lists the seats that were taken and are empty now (`empty`): the
  epoch last said of each in a `Joined`, the characters its holder played as its hello said
  them, and its last word as its leaving told the others. The newcomer counts the seat's
  holder, joins the seat for its last word and leaves it again, and steps the seat's last ticks
  on the same records as the survivors did. A seat the welcome names in neither list (never
  taken, or its only taker broke off before its `Ready`) is left for the newcomer without a
  word, as the survivors were told it left at the start: it waits for no packet of it.
- A seat's last word carries, besides what no receiver acknowledged, the records of its
  ticks from the lowest head a late joiner still needs on: the relay keeps them as the
  seat's packets pass, from the head of the lowest log still being served (nobody joining:
  the window and the delay back from the present), at most a packet's worth of ticks
  (`MAX_INPUT_TICKS_PER_PACKET`); at the bound the oldest are dropped, and a joiner whose head
  lies further back is served a word without them, as before. So a newcomer beside the empty
  seat lets the seat's characters go on the newest record, and one that joined while the seat
  was there, on a head below the ticks every survivor confirmed, steps the ticks above its head
  on them, as the survivors did: neither the served log (it ends at the head) nor the
  acknowledged records (no packet carries them again) could give them. A record above the
  let-go tick is left out of the word. The order of the relay's messages closes the rest: a
  seat's `Left` reaches every peer, a joining one among them, and the word is made when the
  seat leaves, so the joiner has it whatever chunk it was on (2026-12-29; the protocol's
  version is 4 since).

A lost packet costs nothing: the next carries the same ticks again, from the acknowledgement.
A packet carries the records of the ticks not acknowledged, **oldest first**, as many as fit
in a byte budget (`PACKET_RECORDS_BYTES`, with room for the relay's message around it; the
engine measures each tick's bytes, it guesses none) and in
[`MAX_INPUT_TICKS_PER_PACKET`] (128, GGPO's input queue): a record left out is read as "no
change" by the receiver, so it must be the newest that wait for the next packet, never the
oldest. A packet that left records out says so by its `final_tick`, which is the tick before
the first one left out: it vouches for what it carries and nothing above it. Until
2026-12-29 the newest 128 went in whatever their size; a record is some 450 bytes of JSON, so
a peer with more than about 35 unacknowledged changed ticks built a frame over the relay's
cap, the relay refused it every frame, and that seat heard nothing for ever while the others
waited for it. What a peer acknowledges is the highest `final_tick` it took from the seat
(never the sender's tick: a cut packet carries fewer records than the ticks it stepped
through), and it only goes up. **A host that waits must go on sending** (a step of no tick
reads the link and sends, as the window and the CLI do): a cut packet leans on the
acknowledgements, and two hosts that wait without sending hold each other for good. A peer
whose own records forgot what a seat's acknowledgement still asks for says so
(`net.state`: `unserved_records`, `forgotten_through`) and sends that seat a packet vouching
for nothing above the gap; its own game steps on. The packets are repeated until
acknowledged and never resent, as the server model's state is (newer, not again). The bytes
are measured (*As built*): a frame of unchanged input is a packet of a few dozen bytes.

## What a command is

The mode is reached through commands only (AGENTS.md rule 1). The host commands are
`gamecraft-automation`'s, so a window, the control channel and MCP reach them; the engine's
commands change meaning in the session, not shape. The peer commands act on the host's own
session (they need no socket: the transport is the host's, `net.send` and `net.receive` until
a socket backend exists for the mode); `net.state`, `net.profile` and `net.leave` answer for a
server's session, a client's and a peer's.

| Command | In a session of peers |
|---|---|
| `net.open {peers? = 2, input_delay_ticks? = 2, entities?, pace? = 2, token?}` | Opens the session: this host is peer 0 and plays `entities` (default: the seat's character); `token` is the token of seat 0's welcome when this host comes back on it. The world plays already (`sim.start`), at tick 0, by the clock; a host in a session already refuses it (`net.leave` first). A step waits, refused and naming the peer, until every peer is told joined (`net.peer.joined`). `pace` is the session's pace (*As built: the session's pace and the empty record*). The answer is the peer's first `net.state`. |
| `net.join {url?, seat?, peers?, input_delay_ticks?, entities?, pace? = 2, token?}` | With `url`, the server's session as ever. Without, with `seat` 1 or more: joins the session of peers at that seat, playing `entities` (default: the seat's character), with the same `peers` and delay as the one who opened it, and the pace (`pace`). `token` is the token of the seat's welcome: on the seat this peer left it comes back (*As built: a seat that is given again*). With neither `url` nor `seat`, back on the seat the host held last (the window's). The handshake that tells a peer session from a server's *(planned)* with the sockets. |
| `net.peer.joined {seat, entities?}` | The host's transport heard the peer at `seat` join: it plays `entities` or the seat's character. Refused for a seat that would play a character another seat plays. A seat that is joined and left is given again: the link begins anew, one epoch more. |
| `net.peer.left {seat}` | The host's transport heard the peer leave: nothing waits for it, and its characters stand still from the tick after its last word when the transport says one (a relay does: *As built: a seat that is given again*); without a word they keep their records. Its seat stays its holder's. |
| `net.send {}` | Takes the packets made since the last call, one per peer per frame, each `{seat, packet}`. |
| `net.receive {seat, packet}` | Hands in a packet that came from `seat`; read before the next step. |
| `net.leave` | Ends the session here: the links go, and the world goes on playing here alone from where it stands. A peer that is not told of the leave (`net.peer.left`) waits for this one's inputs within the window, then refuses to step, naming it. |
| `net.state`, `net.profile` | What the peer knows: its seat, the tick, the confirmed tick, each peer's known tick, the ticks stepped on prediction, the rollbacks and the ticks stepped again, the hash checks, the last desync, the rollback a late record waits for (`asked`), the first record beyond the window and how many came, and the packets sent, received, stale and bad. |
| `sim.input` | Unchanged in shape. The record is kept for tick *t + 1 + d*, answered as kept, and sent as a change only when it differs from what the tick would have anyway; both as the simulation stores them, so a record given again while it is held is no change (*As built: a record is what the host gave*). Refused for a character another peer plays or nobody does (it would desync); `treat` is refused in the session (a key treats through an action of the record and a trigger that runs `body.treat` inside the tick, since 2026-12-30), and the input of a vehicle on its own. |
| `sim.step` | One tick a frame (`ticks: 1`; `ticks: 0` pumps without stepping; `seconds` and more ticks are refused). Refused, naming the peer and the ticks, while a peer is not joined or is beyond the window; the packets of that frame are read all the same, and the rollback a late record of them asked for runs before the next tick that steps (`ticks: 0` runs it too). |
| `sim.state` | Gains `rollback` in the session: the same readings as `net.state`'s, from the simulation itself. |
| `sim.stop`, `sim.save` | As ever: stopping ends the session; a save is of this peer's world and resumes alone. |
| `sim.load`, `sim.start` | Refused in a session: `net.leave` first. `sim.stop` ends the session. |
| a world command, `sim.fire`, `sim.release`, `vehicle.enter`, `body.pick_up`, `body.treat`, ... | Refused at the host's level while the session runs: the peers would not hear of it, and each peer simulates the whole world. A trigger's or a script's commands run inside the tick on every peer alike and are not refused. A game master's command that travels with a tick *(planned)*. |
| a query, the HUD, the menus, the music | As ever: they read, or are the player's own. |

## What an agent can ask (rule 4)

Everything above is JSON, in `sim.state` under `rollback` and in `net.state` of a peer:

```
{seat, peers, input_delay_ticks, window_ticks, tick, confirmed_tick, own: [ids],
 links: [{seat, joined, entities, known_tick, acked_tick, confirmed_tick}],
 waiting_for: [seats],                          // empty while the session steps
 predicted_ticks, rollbacks, resimulated_ticks, late_inputs,
 last_rollback: null | {to_tick, ticks},
 asked: null | {tick, peer},                   // a late record's rollback, waiting for the step that runs
 beyond_window: null | {tick, peer, at_tick},  // the first record the window was passed for
 records_beyond_window,
 hash_checks, hash_matched, hash_unverified,
 desync: null | {tick, peer, mine, theirs},
 packets_sent, packets_received, bytes_sent, bytes_received, bad_packets, stale_packets}
```

`predicted_ticks` counts the ticks stepped while some peer's input for them was not known;
`rollbacks` the frames that rolled back, and `resimulated_ticks` the ticks stepped again after
one (the work, counted: rule 18); `late_inputs` the changes that came for a tick already
stepped; `waiting_for` the peers a step waits for; `desync` the first difference found, with
both hashes as 16 hex digits; `asked` the rollback a late record asked for that waits for the
step that runs it; `beyond_window` the first record that came the window or more past its tick
and was not what the tick stepped with, and `records_beyond_window` how many came (2026-12-22).
What the tick stepped with is what a peer keeps of every tick it confirmed, and of every tick
a late join replayed from the log it was given: a record a peer sends again for one of those
(it does not know they were replayed) is nothing when it is the same, and is said when it is
not (2026-12-27: until then a late join kept no log of its replay, and said `beyond_window` in
every session). `warning` says a desync first, then a record beyond the window, then what it
said before.

## Oracles

All headless, all a pure function of the seeds (so they are pinned), native and in wasm:

| Oracle | Where |
|---|---|
| two peers over a loopback of 0 ms, and over one of 120 ms (7 ticks) with a tick of jitter and 5 % loss, run one input script and end on the state hash one session reaches running every input locally, three seeds each | `gamecraft-net` `tests/rollback.rs` |
| a peer's packets held back for five frames: its records come late, the other rolls back (counted) and ends on the same hash | `gamecraft-automation` `tests/it/peers.rs` (two hosts, the packets relayed by the host commands), `gamecraft-wasmcheck` `rollback-seesaw` |
| a rule of the world that sculpts the ground inside a tick: both peers raise it alike at that tick, step the ticks after it again when an input comes late, and end on the hash of one session alone replaying the log, over 0 ms, 60 ms with loss and 120 ms, three seeds each, 330 ticks; a game master's `terrain.sculpt` is refused by the gate | `gamecraft-net` `tests/rollback_sculpt.rs` |
| a packet that lies about the hash of a confirmed tick: a desync at that tick, naming the peer and both hashes, kept over the frames that follow | `gamecraft-net` `tests/rollback.rs` |
| a peer beyond the window: the step is refused, naming the peer and both ticks; `waiting_for` says it; a peer that left is not waited for | `gamecraft-net` `tests/rollback.rs` |
| a record sampled again comes in the frame the barrier holds: the step is refused and the rollback is kept for the next step, which rolls back to the record's tick before it steps; the world is the one of the second sample, not of the first | `gamecraft-engine` `rollback` unit (2026-12-22) |
| a peer that samples nothing and falls behind gives no empty record for a tick it called final: neither peer calls the session parted, and both end on one hash | `gamecraft-engine` `rollback` unit (2026-12-22) |
| a record that comes the window or more past its tick, another one than the tick stepped with: `beyond_window` keeps the first, `records_beyond_window` counts, `warning` says it at once and the tick is never stepped again; the same record is nothing; a host is told once | `gamecraft-engine` `rollback` unit, `gamecraft-net` `rollback` unit (2026-12-22) |
| two peers over a loopback of 120 ms (7 ticks) with a tick of jitter and 5 % loss, and over 200 ms (12 ticks) with 10 % loss, 330 ticks, seeds 1 to 8: both end on the hash of a session alone replaying one peer's log, and neither desyncs (seed 1 of the first parted at tick 300 until 2026-12-22) | `gamecraft-net` `tests/rollback.rs` |
| bytes that are not a packet (empty, not JSON, a field too many, an acknowledgement of nothing, a record of a character the sender does not play, a tick far ahead, too long): counted `bad_packets`, never a panic, and the run goes on to the same hash | `gamecraft-net` `tests/rollback.rs`, unit |
| frames that arrive twice or out of order: stale, not bad, and the same hash | `gamecraft-net` `tests/rollback.rs` |
| a frame of unchanged input is a packet of 80 bytes as JSON (479 with a record) | `gamecraft-net` `tests/rollback.rs` |
| a see-saw on a hinge, a ball dropped on it, two peers over a link of three frames with five frames of packets dropped: both peers and one session end on one hash, and the checkpoints are compared natively and as wasm | `gamecraft-wasmcheck` `rollback-seesaw` |
| a page (the window's own frame loop, and the page itself in headless Chromium) and a native peer over a real relay with delay, jitter, loss and duplicates play the seesaw to its pinned hash, each confirmed through 180; a page that joins late replays to the head's hash and ends on the native peer's; a page of another world or of a taken seat is refused and shows why | `gamecraft` `tests/relay_page.rs`, `apps/gamecraft/browser-smoke/relay-smoke.mjs` (2026-12-19) |
| a hello of another protocol version, or one of a build before the field said none, is refused by the relay before it is seated with a sentence naming both versions and *run the same version on every window and the relay*, whatever else the hello has amiss; a card or a welcome of another version, or without the field, ends the peer with the same sentence before it says hello or takes anything of the welcome, told once, `reason` in `net.state`; this build reads an older build's card, hello and welcome (version none) and an older build refuses this one's as no message, never a panic | `gamecraft-net` `tests/relay.rs`, `relay` unit, `rollback` unit (2026-12-30) |
| a seated peer whose every frame is bad is ended after `BAD_FRAMES_IN_A_ROW` (60) in a row with a sentence, the others told it left and playing on, exactly 60 counted; a bad frame between good ones starts the count over, so 180 of them end nobody | `gamecraft-net` `tests/relay.rs` (2026-12-30) |
| a page at a relay of another protocol version (a listener saying a card or a welcome as another build writes them) is told why in a line the page shows, is in no session again and plays on; the window's tests refuse a `gamecraft-cli` that speaks another protocol or is older than a source it is built from, with a sentence, before they begin | `gamecraft` `tests/relay_page.rs`, `tests/common/cli.rs`, `apps/gamecraft-cli` `tests/cli.rs` (2026-12-30) |
| one peer drives the excavator of `tool-dig` from its seat, through the `actions` of its record, and digs while another watches: over a loopback of 0 ms and of 120 ms with a tick of jitter and 5 % loss, three seeds each, and three peers over sockets and a relay with a late joiner that replays 839 ticks through the cut, all end on one hash, the hash of a session alone replaying the log of what they stepped; the state hash covers the tool's load and every sample of the soil layer (`hash_tools`) | `gamecraft-net` `tests/rollback_dig.rs`, `tests/relay_dig.rs` (2026-12-21; `design/networking.md`, *As built: moved ground and tools*) |
| the dig over a link of no latency is the script on one session: the driver's peer keeps the script's twelve records, each at its tick, the watcher's peer none, and both end on the hash of a session alone given the script at the ticks it is for | `gamecraft-net` `tests/rollback_dig.rs` (2026-12-21; *As built: a record is what the host gave*) |
| a record given again each frame is one record on the wire, as the simulation stores it; a look the host did not give is the facing of the tick the record steps, on both peers | `gamecraft-engine` `rollback` unit (2026-12-21) |
| the frame loop's rules: the delay (a record steps its tick as one session steps it), the prediction, the late input, the window, the ring, the refusals, the seats and the settings, the corrupted peer | `gamecraft-engine` `rollback` unit (12) |
| a packet round-trips as JSON; bytes that are not one are refused, never a panic | `gamecraft-net` `rollback` unit |

## Limits and open

- **A peer that is behind gives no input** (`CATCH_UP_BEHIND_TICKS`, two): beside a peer
  that steps on regardless, a slow peer, a page on a software adapter, never plays (2026-12-19,
  *As built: the page as a peer*). Since 2026-12-20 the session's pace has every host wait
  for it, and a peer that is behind anyway gives the empty record for the ticks it catches up
  through, and says so (*As built: the session's pace and the empty record*). Open still: a
  peer that catches up does not play those ticks (its player's input is refused until it is
  within two of the present).
- **A page in a background tab pumps nothing**: its frames stop, and the others wait for its
  inputs at the rollback window, naming it. The session has no idle timeout yet.

- **Sockets and the handshake** *(planned)*: `net.open` listening, `net.join` connecting, the
  hello that states the engine, the build, the project's fingerprint and the delay, the
  welcome that seats, and the start once all are there (GGPO exchanges a random number five
  times before it starts). The link is the same `Link`, and the packets above it do not change.
- **A late peer cannot join.** It would need the state at the current tick, which is a
  snapshot transfer (the server model's join); not built.
- **A peer that leaves** is told by the host's transport (`net.peer.left`); one that is not
  told is missed after the window and stops the others. Over a relay the telling carries the
  seat's last word and lets its characters go (*As built: a seat that is given again*), and
  the seat is given again to its holder by the token of its welcome. The absent rule of the
  world's `network` block, applied alike on every peer at a tick, *(planned)*.
- **A game master's command** does not travel: a command that changes the world at a tick,
  ordered with the inputs, is the way (the server model has it by being the one simulation).
- **The packet** is JSON of the typed records today: 479 bytes when a record changes, 80
  when none does (one character). The compact record of `networking.md` (`gamecraft-net`'s
  `input`) is the next form.
- **The picture** over a rollback: the second pass's notes are dropped; a window has no
  interpolation of a corrected pose yet (`networking.md`'s smoothing of a correction).
- **A world that steps on its input** (`view.turn_based`) does not open a session: its ticks
  are moves, not frames.
- **A treatment** (`sim.input {treat}`) is refused in a session until it travels with the
  record. Since 2026-12-30 a key treats in a session all the same: the pack binds a key to an
  action (`controls.md`, *A pack's own actions*), the action travels with the record, and a
  trigger on it runs `body.treat {by: "$who"}` inside the tick, which every peer runs alike;
  the simulation chooses the zone and the item on each from the same state, so the defaults
  are in nothing but the command they came from. The host's own `body.treat` is refused by the
  gate like every play command of a player (`gamecraft-net` `tests/rollback_treat.rs`: one
  peer presses, both treat, one hash, over a rollback that steps the start again).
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

Built headless, in this order; the numbers are the ones the tests assert.

**Where.** The core is the engine's, pure and without a socket:
`crates/gamecraft-engine/src/rollback.rs` ([`Rollback`], [`PeerPacket`], the settings and the
constants), `session.rs` (the session's `rollback` and its methods: open, join, a peer joined
or left, deliver, the outbox, the JSON of the state) and `play_cmds.rs` (`sim.input`, `sim.step`
and `sim.state` in a session; the step loop is `step_one_tick`, which a resimulation calls with
the notes off). `crates/gamecraft-net/src/rollback.rs` has the [`Peer`] over one `Link` per
peer (`link.rs`'s `Duplex` pairs two one-way links, as the loopbacks are, into one) and
`encode`/`decode`: JSON of the typed records, at most 16 KiB a packet. **A message of the
relay is never sent empty**: one `say` writes each, and one that cannot be written (too large
for a frame, or not JSON) ends that peer's connection with the reason, counted in the relay's
`net.state` as `unsaid`. Until 2026-12-29 a last word was written with `unwrap_or_default`:
a word holds up to 128 ticks of about 450 bytes, some 57 KB against a frame's 16, so it went
out as an empty frame, every receiver counted a bad frame, and waited for the seat for ever
(the welcome carried the words of the empty seats the same way). **The records of a last word
travel in parts**: a `Records {seat, inputs}` message before the `Left` it belongs to, each at
most `PACKET_RECORDS_BYTES`; the word's own `inputs` are empty, and the receiver puts the
parts it holds of that seat into the word it receives after them (at most 128 ticks in ticks,
ascending; more is refused). The welcome carries the words of the empty seats without their
records too, and their parts go before it on the same connection. The relay keeps a seat's
records from the head a joiner is served at for at most `RECENT_TICKS_MOST` (128) ticks: a
replay that takes longer than that leaves a gap above the joiner's head when the seat leaves
meanwhile, counted as `words_with_a_gap` and said, never silent. The host commands are
`crates/gamecraft-automation/src/commands.rs` (`net_open`, the `net.peer.*`, `net.send`,
`net.receive` arms, and `net.state`, `net.profile`, `net.leave` answering for a peer's session
first). The wasm scenario is `crates/gamecraft-wasmcheck/src/rollback_scene.rs`.

**The constants** are the design's: `MIN_PEERS` 2, `MAX_PEERS` 4, `INPUT_DELAY_TICKS` 2,
`MAX_INPUT_DELAY_TICKS` 8, `ROLLBACK_WINDOW_TICKS` 8, `RESIM_BUDGET_TICKS` the window,
`RING_TICKS` 10 (the window and two), `HASH_KEEP_TICKS` 60, `MAX_INPUT_TICKS_PER_PACKET` 128.
Of the late join: `MAX_LATE_JOIN_TICKS` 36 000 (ten minutes of records of the confirmed
ticks), `KEEP_UNACKED_TICKS` 1200 and `KEEP_OWN_TICKS`, one bound since 2026-12-29 (a peer
keeps its own records twenty seconds whatever its peers acknowledged: what is sent still
begins at the acknowledgement, but the replay of a long log takes time while the others step
on, and until then a joiner after 1500 ticks found the records above its head gone);
`CATCH_UP_BEHIND_TICKS` 2 and `CATCH_UP_TICKS_PER_FRAME` 2 (below).

**The frame as it runs** (`rollback::prepare`, then the step, then `rollback::frame`):

1. The inbox is read (`before_step`): every packet is checked whole before anything of it is
   taken; a bad one (not a packet, a seat that did not join, a record of a character the
   sender does not play, an acknowledgement or a record beyond the sender's delay, a sender
   more than the window ahead of this peer, a confirmed tick beyond its own) is counted and
   dropped. A stale one (of a tick a newer packet covered, as a jittered link orders them) is
   counted and its records are still taken: a packet of a later tick does not repeat the ones
   the older carried, and without them a tick would step on a prediction for good. Its tick,
   acknowledgement and confirmation are not: the newer packet's stand.
2. The barrier: a peer that did not join, or whose inputs are final only more than the window
   back, refuses the step with the sentence that names it. A host steps nothing that frame
   (`sim.step {ticks: 0}` reads what came and sends all the same).
3. A late record (new, for a tick already stepped, and different from what the tick stepped
   with, read from the snapshot before it) rolls back to it: the snapshot of the tick before is
   put back (`Sim::clone`, the physics solver and the pending variable changes with it, so the
   `var` triggers rerun identically), the real record written, and the ticks to the present
   stepped again with the notes off. One frame rolls back at most once. A late record more
   than the window behind is not refused: it is *beyond the window* (below).
4. The tick steps with the records of the three sources: the own ones sampled *d + 1* frames
   ago, the peers' that came, and nothing for the rest (the prediction).
5. The confirmed tick is settled, and the packets go out **before** the tick of the next frame
   steps: each says the tick completed, the records kept for the ticks to come (up to the
   sender's delay) and the ones not acknowledged, the acknowledgement of what came, and the
   hash of the newest confirmed tick (GGPO sends before it advances too).

**Final means known, changed or not, and the packet says through which tick.** A peer's inputs
are final through `final_tick`, a field of its packet: the tick it stepped to plus its input
delay (the records its steps sampled), or one more when its host sampled the next frame's
input (`sim.input`) already. A peer that waits samples nothing until it steps again, and what
it samples then is a record the others did not have: its packet vouches for no tick to come.
The barrier, the confirmed tick and the prediction count all use it. An acknowledgement is the
newest tick the other holds a record of, future ones included.

**A peer that is behind catches up before it plays.** The newest tick a peer's packet said it
stepped to is the present, the least over the peers that joined. A peer more than
`CATCH_UP_BEHIND_TICKS` behind it (one that joined late, or whose window was closed a moment)
gives no input (`sim.input` is refused, naming the tick it plays from again) and its host
steps up to `1 + CATCH_UP_TICKS_PER_FRAME` ticks a frame (`sim.step {ticks: n}` is allowed
that many only then), on the records the others sent of those ticks. Its records are for the
ticks to come past its input delay: from two ticks behind they reach the others in time over a
link of four ticks, and over one of eight while the others wait for it within the window. A
late joiner is behind until a packet of every peer said where it stands; until then the
barrier holds it.

**The desync check compares after the step.** What a peer told of a tick is compared with
this peer's hash of it as it stands after the frame (a late input of the frame rolled the tick
back first), for every tick every peer's inputs are final for, and the newest packet's hash of
a tick is the one that stands (a peer tells a tick again after a rollback changed it; a stale
packet's fills a gap only). When a peer joins late the others' confirmed tick is found again
from the joiner's head, and no hash they were told of a tick above it stands: it was confirmed
without the joiner's records.

**A rollback that is asked for runs before the next tick** (2026-12-22, *fix/rollback-window*).
A late record that differs from what its tick stepped with does not roll back at once: it
*asks* for a rollback (`asked: {tick, peer}`, the earliest tick asked for), and the ask stands
until the rollback runs. The inbox is read before the barrier (`before_step`), so a record that
comes in a frame the barrier refuses (a peer waits at the window or by the pace: rule 2) is
read all the same, and its ask is kept for the step that runs next. A frame of no tick
(`sim.step {ticks: 0}`) runs a waiting ask too. Until 2026-12-22 the refusal dropped the ask
with its error, and nothing asked again: the packets that follow repeat the record, which is
then no longer new. So a lost record that came back while this peer waited at the window was
never stepped with, and the peers parted at that tick, silently (two peers over 120 ms with
5 % loss, 330 ticks, seed 1: tick 300). While an ask waits, no tick from its own on is
confirmed, hashed, told or compared (the rollback is about to change them: `settle`).

**A record beyond the window is said at once.** A record that comes for a tick the window or
more past (`at_tick - tick >= ROLLBACK_WINDOW_TICKS`) and is not what the tick stepped with
cannot be stepped again: the ring no longer resimulates from that tick. The tick stays as this
peer stepped it and the other stepped another record, so the peers part at it. It is kept
(the sender is acknowledged for it), counted (`records_beyond_window`), the first one is kept
(`beyond_window: {tick, peer, at_tick}`), it is the first thing `warning` says, and a host is
told of it once (`PeerEvent::BeyondWindow`). The hash of the tick says so again once it is
confirmed (`desync`). The barrier keeps every *new* record within the window on a link a
session steps on (a record is new only for a tick beyond the tick the sender stepped to, and
the sender's `final_tick` holds this peer the window past that tick), so a record beyond it
means a peer that is not the same build, or a bug. A record beyond the window that is what the
tick stepped with (a repeat, or the record of the tick before: `stepped_with`) is nothing.

**A desync is said at once too.** `desync` is the first thing `warning` says (it was a field
only), and a host is told of it once (`PeerEvent::Desync`).

**A record that is what the tick would have anyway is no change** (`queue_input` compares it
with the base the handler patched): a player who holds a control sends nothing new, and a
packet of a frame without a change is 80 bytes as JSON, one with a record 479 (one character).

**The gate** runs in `Session::run` at the host's level only (`rollback::gate`): a command
with the game master's right is refused, naming `net.leave`; one with the `own` right is
refused but `sim.input`; `sim.load` is refused. The commands a trigger or a script runs inside
a tick are not gated: they run on every peer alike.

**The numbers.** Two peers over a link of 0 ms with the delay 2 (`gamecraft-engine` unit, 30
frames; `gamecraft-net`, 120): no rollback, 1 tick predicted on the first peer and 0 on the
second, confirmed to 29 and 30 at frame 30. Over the loopback of 120 ms (7 ticks), a tick of
jitter and 5 % loss, 120 frames (seed 1): the first
peer 87 rollbacks and 479 ticks stepped again, 114 late records (every one of the walker's),
116 hashes checked and all matched; the second 30, 165, 33 and 112. Two hosts relaying their
packets over three frames with five frames of one's packets dropped (`gamecraft-automation`):
more than 80 rollbacks and 100 late records on the first, rollbacks on the second too, and the
hash of one session. The same loopback of 120 ms, 330 ticks, seed 1 (`long_runs`, 2026-12-22):
228 rollbacks on the first peer and 82 on the second, one hash; 200 ms with 10 % loss, seed 1:
139 and 48 in 531 frames, one hash. The wasm scenario `rollback-seesaw`: 153 rollbacks and 310 ticks stepped
again on peer `a`, 28 on peer `b`, the plank 8 degrees off level at the end, and one hash for
both peers and the one session at tick 180 (`138825fe3854d3c8`), its checkpoints pinned
natively and compared as wasm by `cargo xtask wasm-hash`.

**What is not built** is under *Limits and open*: a game master's command that travels, the
compact packet, the picture over a rollback, and a game on the mode (no pack uses it yet).

## As built over sockets (2026-12-19)

**A relay seats peers.** `crates/gamecraft-net/src/relay.rs`: the server process in the role
of a relay (`gamecraft-cli serve --relay --world WORLD`), which simulates nothing and is told
the world the session plays (the file every peer opens; it reads the fingerprint only). A
browser's page cannot accept a connection, so peers do not meet each other: each connects to
the relay, whose card (the HTTP upgrade's answer) says the world's fingerprint from the first
connection on, the input delay and number of peers, and the protocol version the relay's
build speaks (since 2026-12-30), so that a peer of another world ends before it
says hello. The first frame of a connection is its hello (the engine, the fingerprint, the
seat asked for, the peers, the delay, the characters it plays, its name and its protocol
version); the relay seats
it, tells the others (`Joined`), and starts the session when every seat is taken or
`START_WAIT_TICKS` (600) passed since the first hello, holding the start while a connection
that said no hello yet may still say it (`HELLO_WAIT_TICKS`). **The world is checked twice,
in no order:** the fingerprint of every hello is compared with the relay's *before it is
seated, the first hello too*, and a peer checks the card before it says hello. Until
2026-12-19 the first hello taken was the session's, and on a slow, loaded machine another
peer's hello can be the first the relay takes (GitHub's quick-tests, run 50486896804: a
stranger of another world opened the session, the right peers were refused and it ran to
tick 300; 14 of 50 runs with the test pinned to two cores under load). The first hello is the
session's for the input delay and the engine build only. A hello of another world, build,
delay or number of peers, a taken seat
or a blank name is refused with a sentence, and a connection that is no peer's (a server
client's, garbage) is refused and counted. A seated peer that says hello again, or sends a
frame that is no message, is refused with a sentence and told left to the others, as a peer
that closed its connection is; a packet of a tick far ahead, a record of a character the
sender does not play or a record beyond its delay is counted and dropped by the receiver. The
relay forwards packets as they are and nothing else; `faults` gives its links a latency, a
jitter, a loss and a duplication in the tests.

**The protocol version, refused by both sides** (2026-12-30). The card, the hello and the
welcome say the version the build speaks (`relay::Message`'s `protocol`, this build's
[`PROTOCOL_VERSION`]; a message without the field is one of a build before that day, `.52`
and before, and reads as none). The relay refuses a hello of another version in
`Relay::check_hello` before it looks at anything else, with a sentence that names both
versions and says *run the same version on every window and the relay*; a peer that reads a
card of another version ends on it before it says hello, and one that reads a welcome of
another version ends before it takes anything of it (the token, the peers), with the same
sentence (`relay::version_differs`): an old relay cannot refuse a peer of a newer version, so
the peer ends itself. The window shows that sentence where it shows a refusal (a notice, and
a line for the page), the command line says it and ends, and a peer's `net.state` carries it
in `reason`. Until that day none of the three said it: windows of protocol 5 at a relay of
protocol 4 were both seated (*The session starts*), sent 2400 packets each, received none
(the packets were `Taken::Bad`, counted at the relay only: a peer's `net.state` said
`bad_packets: 0`) and stood for ever at tick 8, `waiting_for: [1]`. A build before the field
cannot read a card, a welcome or a hello of this one (a relay message never carried a field
it does not know, `deny_unknown_fields`): it counts the frame as no message and never
panics; an old page says its hello without reading the card, and the relay refuses it with
the sentence; an old native window waits for the card to say its hello, and ends at
`HELLO_WAIT_TICKS` with the sentence that names the relay and asks whether it is one.

**A seated peer whose every frame is bad is ended.** Whatever the handshake, two builds that
read each other's hello may not read each other's packets; so a peer whose last
`BAD_FRAMES_IN_A_ROW` (60: a second of one receiver's messages) messages in a row the relay
cannot read is ended with a sentence that says so (*the relay cannot read the last 60
messages of this player ...*), names the relay's version and what to do (`relay::bad_frames`):
refused, told left to the others, and they play on. A message the relay reads starts the
count over, so one bad packet among good ones ends nobody. The relay's `net.state` says its
`protocol` and, per peer, `bad_in_a_row`.

**For the release notes, in one line:** a window of .52 at a relay of .53 cannot read the
relay's card, says no hello and is told after five seconds that the relay said nothing (a
page of .52 is refused with the version's sentence, for it says its hello unread); a window
of .53 at a relay of .52 ends at once with *the protocol version differs: this build speaks
protocol 5 and the relay an older one that does not say its version; run the same version on
every window and the relay*.

**A peer's end** is `PeerSession` (`crates/gamecraft-net/src/rollback.rs`, module `session`)
over one `SocketLink`: the hello, the welcome, the start, the `Joined` and `Left` of the
relay, the packets in and out, and the state as JSON for `net.state`. The hosts (the window's
`game/net.rs`, the CLI's `net.rs`) step it as the frame loop above says: read, give input when
it plays, step, send.

**A late join** is a snapshot of a confirmed tick and the records of every confirmed tick to
it (`Log` chunks, from a peer the relay asks), replayed from tick 0 to the head's hash; a
replay that ends on another hash is refused whole and nothing of it stands. The relay asks the
lowest peer that was there from the start and caught up, then a peer that joined late and
caught up: since 2026-12-27 a peer that joined late holds the log of every tick it replayed
and of its own since, so a session can be joined as long as anyone in it holds the whole log.
**The head the joiner replays to moves on while the log is served**: the serving peer names
the confirmed tick of *now* in every chunk it sends, never lower than the chunk before named
(the serving of 3600 ticks takes some six hundred frames while the others play on), and the
joiner takes the head from the last chunk, so no message changes. Until 2026-12-29 the head
was fixed when the relay asked, and every join after 1500 ticks landed hundreds of ticks
behind the others, past what they still kept, and stood still in a circle (the survivor's
packets vouched for nothing above the joiner's head, so the joiner's barrier held it for
good). A joiner whose records are not kept any more is told why, in a sentence, and fails
(`net.state` of the survivor counts `unserved_records` and names `forgotten_through`);
**the peer that serves the log may leave meanwhile**: the relay remembers which peer it asked
(`served_by`), asks another only when that one leaves before the joiner's last chunk went by,
and the joiner knows the new serving by its first chunk coming from tick 1: it drops what it
held and takes the serving anew. Nobody left to ask: the joiner is refused with the hello's
sentence, never left in silence.
a peer still catching up is never asked, and without any a late join is refused ("no peer that
holds the session's log is left"). The newcomer is told the seats nobody holds after its
welcome, as the start tells them to the peers present then: a seat that was open from the
start, or that left since, is not one to wait for (2026-12-28: until then a late joiner in a
session with an open seat waited for that seat for ever, and the others for it). A tick's entry
in the log says what it stepped with the last time it stepped: a tick can be confirmed and
then stepped again on a record that came after all the same, a peer's last packets arriving
once it left (the relay's telling of a leaving goes one leg, a peer's packet two), and until
2026-12-28 the first entry stayed, so the next late joiner's replay of that log ended on
another hash than the peer that served it (`gamecraft-net` `tests/relay.rs`,
`a_fourth_joins_on_the_log_of_a_peer_that_joined_late_once_the_originals_left`;
`gamecraft-engine` `rollback` unit,
`a_tick_stepped_again_after_it_was_confirmed_is_kept_in_the_log_as_it_stepped_the_last_time`).
Then the joiner
is behind the present, and catches up as above: over the relay of the tests (three ticks of
latency, a tick of jitter, 5 % loss, 5 % duplication) three peers end on one hash at tick 300
with the joiner sixty ticks late, and two peers play the rollback-seesaw scene to its pinned
hash `138825fe3854d3c8` (`crates/gamecraft-net/tests/relay.rs`,
`apps/gamecraft-cli/tests/net_relay.rs`). The replay steps its ticks as a step's handler
does, nested in a command (`Session::nested`): what the triggers and scripts of a tick emit
is not refused by the gate of a session of peers, which refuses a command sent from outside,
and is not journaled (2026-12-21). Before, the replay ran from outside any command, so the
gate refused every world command a script emitted, and a late joiner of Kindle Isle stood on
another hash from the first tick its judge was due (tick 6) while the ticks before it matched;
the walkers' late joins never showed it, as nothing changes their world (`apps/gamecraft/tests/
kindle_late.rs` through two windows, `apps/gamecraft-cli/tests/kindle_isle_late.rs` through the
command line).

**Every tick steps inside a command** (2026-12-21, the audit of every path that steps a tick
or fires a trigger). In the engine a tick steps through one function,
`play_cmds::step_one_tick`, and every trigger and script fires through `triggers::happen`,
which the `var` events of a tick (`run_pending`) and its due scripts (`ticking`) call. Their
callers are the handlers of `sim.start` and `sim.step` (the frame, and the rollback:
`rollback::prepare` runs in the handler of `sim.step`, so the ticks it steps again are nested
by construction) and the late join's replay, nested as above; every host, the window, the
page, the CLI, the server model and the scenario runner, steps through `sim.step`. From
outside any command, at the host's level, both refuse before anything runs, with a sentence
that names the path and the depth: `a tick stepped from outside any command (depth 0): nest
the call in a command (`Session::nested`), as a step's handler and a late join's replay are`.
An error, in every build, not an assertion: nothing in the engine panics, and a host that
steps between its own commands gets a sentence it can act on; a peer whose rollback would
step from there loses its session as any failed rollback does. The audit found no path wrong
but the late join's replay: two peers with the input delay 0, one of them rolling back five
times in a world whose judge sets its clock every sixth tick, end on the hash and the clock of
one session that stepped the same records (`crates/gamecraft-engine/src/rollback.rs`, tests;
the guard's tests are in `play_cmds.rs` and `triggers.rs`).

**The commands.** `net.open {relay, name}` and `net.join {url, seat, peers, name}` make a
relay the transport (`NetBackend::peers`); from then `net.send`, `net.receive` and
`net.peer.*` are refused, since the relay carries the packets and says who joined.
`net.state` and `net.profile` answer with the peer's session. The CLI has `serve --relay
--world WORLD`, and a headless peer in `join` (`--peers`, `--seat`, `--settle`, `--wait`,
`--pace`, `--script` or `--walk`); `gamecraft-cli --version` names the protocol the build
speaks (`(protocol N)`, 2026-12-30), which the window's tests read beside their own binary
to refuse a stale command line before it looks like a hang. The window opens and joins a relay
with the same commands (`docs/control-protocol.md`).

## As built: the page as a peer (2026-12-19)

**The page's WebSocket is a transport.** `crates/gamecraft-net/src/transport.rs` defines
`Transport`, a [`Link`] that can say how it `ended()`, `close()` itself and what it `counters()`.
The command line's `SocketLink` is one natively; the page's `WebLink` (`apps/gamecraft/src/
web.rs`) is one over the browser's WebSocket, counting the bytes it gets and sends. A peer's
end is made over any of them: `PeerSession::over(link, url, settings, seat, own, name,
document)`, the one constructor, so the handshake, the replay of a late join, the packets and
the hash checks are the same code natively and in wasm. What a relay needs to listen is
native only (`relay.rs`'s listening half is gated); `Message`, `Script`, `Transport`,
`PeerEvent`, `PeerSession` and `Phase` are on every target, and `cargo xtask wasm` checks the
page's code as wasm32: L0 to L4 stay headless, the page's socket is the browser's and is
opened only by the window.

**The join.** A page opened with `?world=W&relay=ws://host:port/&seat=K&peers=N&name=X` loads
the world and plays it on its own, and joins once its frames run steady, as a page that joins
a server does: three frames in a row under half a second, or the twelfth frame. On a software
adapter the first frame compiles the pipelines (55 to 150 seconds), and a page cannot pump a
handshake before its clock runs. `?join-at=K` makes it join at its K-th frame instead,
whatever the pace of its frames: for a test that must have the other peers in place first.
Seat 0 runs `net.open {relay, peers, name}`, any other
`net.join {url, seat, peers, name}` on the window's own session: the same commands as the
command line's peer, so the same refusals with the same sentences. The page's link says the
hello itself as the relay's card comes (`Transport::greet`, `apps/gamecraft/src/web.rs`): a
relay refuses a connection that says none within `HELLO_WAIT_TICKS` (five seconds), less
than a software adapter's frame, and a page pumps its link once a frame. The card is checked
all the same when the page reads it, and the relay checks the hello. A page that played
ticks before it joined starts over from tick 0, and says so. What the session says is shown
on the page (the note under the canvas, `#gc-note`, kept as `window.__gcNote`) and laid open
as JSON (`window.__gcNet`: the peer's `net.state` under `peer`, with `holding` and `hash`
while the page holds at its tick, and `script`). A refusal at the handshake ends the session
with its sentence on the page: the page is in no session again (`peer` is `null`) and goes
on playing its own world. A wrong `?seat=`, `?peers=` or `?name=` is said before anything is
opened, naming the parameter.

**A script and a hold.** `?script=URL` gives the page a script, a JSON list of
`{"tick": T, "input": {..}}`: the parameters of `sim.input` as they are, given before tick
`T` steps (`crates/gamecraft-net/src/script.rs`, which the command line's `--script` reads
too). The page's script names no `entity`: the window plays its seat's character, as a window
that joined a server plays the seat's. Records of ticks that went by are dropped, never given:
a late joiner stands ahead of the script's start. While the page follows a script, a frame
plays its records instead of the keys; the keys are taken again when the script is done.
`?ticks=N` holds the page at tick `N`: the step clock is not spent, nothing steps, but each
frame still reads what came and sends the page's packets, so the others confirm the tick it
stands on and its hash of that tick is checked against theirs. A window that serves or joined
a server refuses a script (the world is the server's): `net.leave` first.

**The oracles.** `apps/gamecraft/tests/relay_page.rs` plays the window's own code path
(`Game`, `game/net.rs`, `game.rs`) as the page, with a native peer of the command line over a
real relay:

- the seesaw, over a relay of three ticks of delay, two of jitter, 10 % loss and 20 %
  duplication: the page follows Bob's half of the scene (`?script=`, seat 1) and holds at
  tick 180; the command line's peer follows Ann's (seat 0). Both end on the pinned hash
  `138825fe3854d3c8`, each confirmed through 180 by the other (153 hash checks on the page,
  21 rollbacks and 64 late inputs on the way);
- a page that joins late: the native peer's session starts alone, the page played ten ticks
  on its own, replays the confirmed ticks to the head's hash, catches up without input and
  ends on the native peer's hash at tick 300, confirmed;
- a script is kept while the page is idle or a peer, and refused while it serves;
- a page of another world ends on the relay's card and a page asking a taken seat at its
  hello, both told why in a line the page shows, in no session, playing on;
- a slow page (frames of half a second) beside a native peer that steps on regardless gives
  its script's records for a few ticks only: the engine keeps the last record for the ticks
  it gave none, and its character walks on with it, never turning. The same peer with
  `--pace 2` keeps the page never behind it, every record is given for its tick, and the
  character ends where it does in a session of frames at sixty a second;
- a page that reaches the tick it holds at stands on it, whatever the length of its frame
  (`Game::hold_at`): after a quarter of a second in which it framed not at all, while the
  native peer stepped on within the pace's reach of a page that sends nothing, one frame of
  that time has four ticks due and ends on the hold, never over it; the page stands there
  through one more such frame, and the native peer confirms the tick. The long frame's time
  really passes and the other frames are given in real time, as a browser's are, since the
  native peer runs in real time beside the page: a wait bounded by a count of frames is a
  wall-clock bound in disguise (until 2026-12-21 the 120 frames after the long one were given
  in 26 ms on a fast desktop, before the peer's next packets came, and the page stood on the
  tick before the hold).

`browser-smoke/relay-smoke.mjs` plays the same two scenes with the page itself in headless
Chromium on WebGPU (`--software-gpu`: SwiftShader) over the scene files that test keeps in
`out/relay-page/`: the seesaw with the page as a peer and a native peer, to the hash of one
session of the records they gave (the pinned one when neither missed a tick),
and a late-joining page that ends on the native peer's hash at tick 60, both with the native
peer paced (`--pace 2`). For the late join the page joins at its thirtieth frame
(`?join-at=30`) and the native peer starts at the page's twenty-sixth, so the native peer's
hello is first and the relay starts without the page; when the page's frames are quick by
then the smoke slows the page's code fifty times (the debugger's CPU throttle) until it
joined.

Since 2026-12-28 the native peer starts first and the page opens once the relay says it seated
it (as `tests/relay_page.rs` plays it): its hello is first whatever the pace of the page's
frames, the relay starts without the page, and the page joins at its fifteenth frame
(`?join-at=15`), within the minute the peer settles. The count of the page's frames from its
start was the fault: a quick page outran it, and its hello came first. It writes
`out/window-browser-relay-seesaw.png` and `out/window-browser-relay-late.png`.

**A slow peer needs a paced one.** A peer gives no input while it is behind the present of
the others by more than `CATCH_UP_BEHIND_TICKS` (two): it catches up first, two ticks a
frame without input, and the engine keeps the last record it gave for a tick it gave none.
A peer at sixty ticks a second keeps a slow one there for good: the first browser run of the
seesaw (a frame every 1.7 seconds beside the command line's peer) ended on another hash on
both peers, 193 checks matched and no rollback, because the page's script was given for a
few ticks only and its character went on with the last record. The window steps at most
four ticks a frame, whatever its frame's length, so a page below fifteen frames a second
cannot keep up with sixty ticks a second by itself. `gamecraft-cli join --pace N` steps only
while no peer stands more than `N` ticks behind it (`Rollback::furthest_behind`: a peer that
sent nothing yet stands at the tick the session started from), so the session plays at the
slow peer's pace. `N` is two in practice, the threshold itself: with `0` the paced peer is
never ahead of the slowest, but then it trails a page that bursts four ticks a frame, is
behind the present itself, and drops its own script's records while it catches up (the
seesaw's second browser run ended on another hash for that). The browser smoke and the
pacing test use two. Since 2026-12-20 the pace is the session's, in the engine (*As built:
the session's pace and the empty record*): the window and the page have it too, the flag
routes through it, and a peer that is behind anyway gives the empty record instead of going
on with its last one. A command line peer whose record is refused that way goes on: the tick
gets the empty record, and the script continues from the tick it plays from. (Before, the run
ended with the refusal; under load the seesaw's native peer did. The peer also asks again,
after each tick it steps, whether it plays: that step read what the others said, and it may
have fallen behind the present meanwhile.)

## A game on the peer mode (2026-12-19)

**Kindle Isle** (`examples/kindle-isle`, its README; `decisions.md`, 2026-12-19) is the first game
played in the peer mode: two players on an island at dusk, each carrying lanterns to the three
braziers of their side; a fumble (a jump, a bump at a run) is a capability of the `throw` block
(`design/physics.md`, *A fumble*). What it proves of the mode:

- **A round begins by itself.** A session of peers steps from tick 0 with nobody pressing Play,
  so the game's clock (`phase` 0 for two seconds, then the round) is a script of the world, and
  the window draws no menu while it waits for the relay's start: a start menu whose condition
  holds would open again over the wait.
- **The same inputs, three ways.** `tools/make_playthrough.py` writes one list of inputs as a
  one-session playthrough (`playthrough.json`, each input given the tick before the tick it
  steps) and as the records of the two seats (`plans/seat0.json` Liese's, `plans/seat1.json`
  Senne's, each two ticks before that: a record sent at frame *f* is for tick *f + 2*, the
  input delay). One session ends on the hash `ffc5f1ef97436f5b` at tick 1440, 3 to 1 (it was
  `89dc7a18364c3f6f` until 2026-12-19, when the game's world got its models, its lantern prefab,
  its bowls and flames and its rematch action, and `b669103ba0c9cfae` until 2026-12-20, when the
  lantern said it is carried in one hand; stepped tick by tick with the same records, the old
  world and the new one light the same brazier at the same tick); two
  headless peers over a relay with three to five ticks of delay, a tenth of loss and a
  fiftieth of duplication end on it too, the one with 7 rollbacks, the other with 20
  (`apps/gamecraft-cli/tests/kindle_isle.rs`); the wasm scenario `kindle-isle-round` pins it natively
  and as wasm.
- **Two windows by the game's own buttons.** The start menu's *Host the game* (`net.open
  {relay, peers: 2, name, entities: ["Liese"]}`, on its Host screen) and *Join the game*
  (`net.join {url, seat: 1, ..., entities: ["Senne"]}`, on its Join screen) start the simulation
  and open the session; each window
  follows the character its seat plays, steps the same ticks and reads the round's `phase` 1 by
  the world's rules (`apps/gamecraft/tests/kindle_isle_peers.rs`, without a GPU). The same
  file joins a window the way a page does (`?relay=`): the join closes the start menu and the
  wait shows the world, on every target since the page is a peer's end. The name of each peer
  is the one typed on its screen (2026-12-20: a `field` of the screen, bound into the command;
  the relay logs `Peer 0 (`Liese`) is seated`), and so is the relay's address, typed on both
  screens (the Host screen's field for it the same day, `feat/host-addr`: before it the host's
  `relay` was the file's), and a button refused (a name left empty, a
  relay nobody runs) leaves the screen up over a world that waits.
- **The relay's address is the game's, and it is told the game.** The start menu ships
  `ws://127.0.0.1:7100/` (the default of the relay's address field on the Host and the Join
  screen, bound into the host button's `relay` and the joiner's `url`),
  the address `gamecraft-cli serve --relay --world examples/kindle-isle
  --net 127.0.0.1:7100` listens on (until this day the relay ignored `--net`). Told with
  `--world` the folder both windows open, the relay seats them and would refuse a peer of
  another world before its hello (`a_relay_of_the_command_line_told_the_game_s_folder_seats_two_windows`,
  in the same file).

[`Peer`]: ../../crates/gamecraft-net/src/rollback.rs
[`Link`]: ../../crates/gamecraft-net/src/link.rs

## As built: the session's pace and the empty record (2026-12-20)

Until this day the pace was the command line's (`join --pace N`), and a native window or a
page beside a slow peer stepped on regardless: the slow one fell behind the present, its
input was refused while it caught up, and the engine kept its last record for the ticks it
gave none, so its character went on walking with an input nobody gave, on every peer, and
nothing said so. Two changes, in the engine, so that every host has them.

**The pace is the session's.** `net.open` and `net.join` take `pace` (0 to 8, 2 by default,
the threshold at which a peer that is behind gives no input; `RollbackSettings::pace_ticks`).
A frame steps nothing while this peer stands more than the pace ahead of a peer that keeps up
(`Rollback::pacing_for`), reads what came and sends its packets as a frame of `ticks: 0` does,
and counts the frame in `pace_waits`. So beside a peer that steps less often, a page on a
software adapter, a background tab, the session plays at that peer's pace, and its input is
never let go: it never stands more than the pace behind the present. `gamecraft-cli join
--pace N` routes through it (the flag sets the parameter; without it the default stands), and
the window and the page pace themselves as the engine says. `pace: 0` steps on regardless, as
before this day.

*What was really played.* `gamecraft-cli join --log FILE` writes the records of the confirmed
ticks, every peer's (`Rollback::log_since`), the empty ones of a peer that fell behind included.
A session alone that steps them ends on the peers' hash, whatever the machines did; the hash of
the peers' scripts is only owed when no peer has `ungiven_ticks`. The relay tests ask both
(`apps/gamecraft-cli/tests/common/peers.rs`).

*Where a peer stands* is not what its last packet says, literally: a packet takes the link's
delay to come, and over a link of 120 ms two peers that keep up each stood seven ticks behind
the other by their packets, and paced at two they would have waited for each other for good.
So a peer's place is its packet's tick and what it stepped since its packet travelled
(`Rollback::stood`). The time that took is measured in the *clock* of a host: the ticks of time its frames
took since the session's first tick, as its host says them with `sim.step {frame_ticks}`
(`Rollback::clock`): one a frame for a host that frames at the tick rate, thirty for a page
that frames twice a second. The clocks must be the same time on every host and start
together, or each takes the other for hundreds of ticks ahead (a page that waited for its
peer to join, and then said one a frame, did). Each packet says the
sender's clock (`clock`) and the clock of the receiver it last saw (`seen`); the round trip is
the difference, averaged over the peer's last sixteen packets (a host whose clock runs slow,
one that steps a tick every few frames, reads a short round trip as nought or one), half of it
is the link's delay, and the peer is credited with its rate's share of that (`Link::rate`:
the ticks it stepped per tick of the receiver's clock over its last packets; a peer that fell
silent keeps it). Not of the clock since the round trip was last measured: a peer the pace
holds steps nothing meanwhile, and credited with a round trip more it is taken further ahead
than it stands, so the other runs that far ahead of it and it falls behind the present (a
page over a lossy relay did). Nor beyond five ticks ahead of this one while its packets say
it stands no further ahead than that (`CREDIT_AHEAD_TICKS`): a peer that catches up steps
three ticks a frame, is measured at a tick a tick, and credited with half a round trip more
it is taken for further ahead than it will ever stand, for it stops at the present, which is
this one. Under load (a round trip of twelve ticks and more) this one was then behind that
present, refused its own input and caught up in turn, and two command line peers that stood
level each gave the empty record (the load recipe, 2026-12-20). A peer that is ahead says so
in its packets, and is credited whole. A peer that keeps
up stepped a tick a tick and is taken to stand the delay on; one that steps less often, a page
on a software adapter that bursts and then stands still, is credited with what it bursts and
its packet says the rest; one that waits the frame out says so (`held`: by the pace, `paced`,
or at the window) and stands where its packet says, while that packet is younger than a round
trip (its clock is at least the one of the receiver it last saw): an older one said it of a
frame gone by, and the peer is taken to step on as its rate says. So two peers that keep up
never stand behind each other, whatever the link's delay (counted from the packets alone,
each stood the delay behind the other, and two peers pacing themselves at two ticks stepped
one frame in two over a relay of three), and a peer
that waited is not taken further ahead than it is while the other waits for it. Not frames:
two hosts count frames each at their own rate (a page draws frames without stepping, and took
the other for three hundred ticks ahead over a relay), and not ticks alone: a peer that waits
steps none, and would never see a silent one come further. A packet that shows the peer
stepped less than half a tick per tick of this one's clock over three or more brings its
rate to nought at once, so a peer that stopped (it steps none while it goes on sending) is
not taken for one that keeps up while it stands. A host that says its frames passed faster
than they did brings it about too: the page of the hold test, given 120 frames of a sixtieth
in 26 ms, took its peer for stopped and stood at the pace's edge until the peer's packets said
it stepped on (2026-12-21). Until the peer saw a tick of this peer there
is no round trip, its packet's tick stands, and the pace does not hold for it: the window
decides there, as it always did.

*Who is waited for*: a peer that waits itself is not (its packets say `held`): it is not
coming, and is not slow. Two peers that each took the other for behind over a delay would
else each wait for the other's next packet, which says they stepped nothing, forever.

*Who is behind the present*: a peer more than two behind the furthest present catches up
without input. A peer the *pace* holds (`paced`) is not that present: it waits for the slow
one as often as not, and the slow one three behind it, within the link's delay and the
rounding of the credit, gives its records while the other stands. A peer held at the *window*
is one the other is beyond, and the other catches up. Before a packet of a peer said what it
saw of this one (`seen`) there is no round trip, and this peer is not taken for behind it.

**A peer that is behind gives an empty record.** A peer more than two behind the present still
catches up without input (`sim.input` is refused, naming the tick it plays from again; six in
a session with a pace, `PACED_BEHIND_TICKS`: the others hold themselves no more than the pace
ahead of where its packets say it stands, credited with what it stepped since they were sent,
and for a peer that bursts, a page that steps four ticks twice a second, that credit
overshoots its place by a burst; within the rollback window its records are never late), and
now gives, for every tick it steps without input through its input delay (the horizon a
playing host samples for), the record with every control let go (`Input::released`: the look
and the pace kept, the controls off), a real record, sent as any record is
(`Rollback::give_empty`). The prediction of a missing record stays the last one given, as in
every rollback engine, but it no longer stays for good: the empty record comes, and a peer
that stepped those ticks on the repeat rolls them back. So the character stands still on every
peer for the ticks its player gave nothing, which is what happened. The ticks are counted per
peer (`ungiven_ticks`).

**It is said.** `net.state` of a peer has `pace_ticks`, `pacing_for` (the peers it stands more
than the pace ahead of), `pace_waits`, `ungiven_ticks` and `warning`, null or a sentence that
says what is wrong and what to do: this peer is behind and catches up without input (it has
given the empty record for so many ticks, and its input is refused until it is within two:
the others step on regardless, `pace_ticks` says the pace here, `net.open {pace: N}` sets it);
this peer was behind and gave the empty record for so many ticks, and caught up; peer N gave
no input for so many ticks this peer stepped on a repeat of its last record, which came and
rolled them back (`repeats`, per link: the ticks stepped again for it); this peer waits, it
stands more than the pace ahead of peer N (so many frames waited so far). Per link `net.state`
says whether a packet came (`heard`), whether its newest packet said it waits (`held`), its
frame in it (`frame`), the clock of this peer it saw then (`seen`), where it is taken to stand
now (`stood`), how far behind this peer that is (`behind`), its rate and its repeats; and the
peer's own `clock` (its tick and the frames it waited in) since 2026-12-20. The window tells the sentence once each time a warning
starts, as a notice (`Game::tell_peer_warning`), and the page shows it beside the canvas; an
agent reads `net.state`. The telling is the session's own (2026-12-21): a window that leaves
a session with its warning on (`net.leave`, a failure) tells the first warning of its next
session, which a late joiner behind the present has from its first frame of the running
session.

**A record sampled again while a peer waits is replaced, in order.** A peer that waits a
frame (by the pace or at the window) samples the tick its host aims at again, and what it says
last is what it steps with. The first went out with the held frame's packet; the other peer
held it for that tick and, until this day, took the changed record for one it held already,
and stepped the tick on a record nobody stepped with (a desync; found over the loopback with
duplicates and jitter, where a pace that misfired held a peer). A record that differs from the
one held for a tick replaces it when it comes in a later packet of the peer than the one that
set it (`Link::sampled_at`): an older packet that arrives after it, over a link that jitters,
says the first sample again and does not put it back. One that comes for a tick already stepped
is late as any record is, and asks for a rollback when it differs from what the tick stepped
with, the sample or the repeat before it. So a tick's hash may change after the tick stepped,
and a peer that waits says one tick less in `final_tick`: the record of the tick its host
aims at is final only once it steps, and the others confirm and compare the tick after that.
An empty record is given for what the tick would step on otherwise, the newest record kept for
a tick up to it, not for what the simulation stores before the catch-up: a peer that was
refused two ticks in a row still walked on the second.

**No empty record goes for a tick already called final (2026-12-22).** A host whose player
changes nothing samples nothing (a script gives a record only where it changes), and its packets
vouch for its tick and the input delay all the same. When such a peer fell behind, its first
empty records went for ticks it had vouched for: the other had confirmed, hashed and told them,
rolled them back, and the peer that was behind read the first hash as a desync of a session that
was whole and ended on one hash. A peer now keeps the newest tick its packets called final and
gives its empty records from the tick after it.

**Proof.** In `gamecraft-engine`'s `rollback` tests: a slow peer beside a fast one gives every
record and both end on the hash of one session given them (`ungiven_ticks` 0); a late joiner
and a peer whose script idles fall behind, give the empty record and are counted, and the
sentence says so; two peers that keep up never wait for each other over links of one to seven
frames; a peer that waits is not waited for, and two peers that each said they wait step
again within a round trip; two peers starved as two command line peers on two loaded cores
are (uneven frames, four ticks a frame at most, with hosts that drop what they waited and
such that make it up), and a page beside a starved one, never fall behind the present over a
link of two ticks, and end on the hash of one session walking both; a record sampled again
while a peer waits is the one the other steps with. In `gamecraft-net`, two peers over the loopback with 120 ms, a tick
of jitter and five frames in a hundred lost end on the hash of one session, with no wait; with three frames
of jitter and four packets in ten doubled each waits five frames, and both still end on the
hash of one session given the records they stepped. In
`apps/gamecraft`, a slow page beside the native peer at the session's pace (the default, and
`--pace 2`) plays its script whole; beside `--pace 0` it falls behind, gives the empty record
and says so in `net.state` and in the line the window tells, the native peer rolls the repeats
back, and the page's character ends elsewhere than the reference; the seesaw still ends on
`138825fe3854d3c8` at tick 180.

## As built: a record is what the host gave (2026-12-21)

The dig over the peer mode, built the day before, put 169 records on the wire for a script of
twelve, and its two peers ended on another hash than the one session that plays the script
(`a890144efa8ce730` against `ca412cfb468086d3`). The dig was the same to the bit (1.294 m³ cut
on both); what differed was the record the simulation stored, and it was not what the host
gave. A host samples each own character's record with every `sim.input` it sends (a window
sends the whole record every frame; the dig's host sends the held actions every frame), and
the engine made two things of it that the host never gave.

**Kept as given, stored as tidied.** `sim.input` kept the record as the host gave it, and
decided that it was a change by comparing it with the record kept for a tick to come or
stored in the simulation. The simulation stores a record within its ranges
(`Sim::tidied_input`): an action whose value is 0 is off, a yaw beyond 360 is wrapped, a pair
beyond the unit disc is scaled, a pitch or a head's yaw is clamped. So a record with
`{stick: 0}` given again after the tick that stored it differed from the stored one every
time: a new record every `1 + d` ticks for as long as the host held it, each sent and stepped
on every peer (to the same end: no determinism bug). The same difference made a record that
came for a tick already stepped with it look like a late one that differed, and ask for a
rollback that changed nothing. A peer now keeps the record as the simulation will store it:
given again, it is what the tick would have anyway, and nothing goes out; a late record is
compared with what its tick stepped with in the same form.

**The look was sampled from the simulation.** A host that gives no look (`forward`,
`actions`) patches the character's stored record, and a character that has none starts from
where it stands turned: `sim.input` seeds the record with the entity's facing. On one session
that is the facing of the frame the record is given in, the tick before its own. A peer
samples `1 + d` ticks early, and a seat turns its occupant as the machine turns: the seated
driver's first record carried the machine's facing of three ticks before its tick, with the
settling of the physics in it (4.3e-7 degrees where the session alone took 6.0e-7). The state
hash writes the stored record's `yaw_deg`, so the peers ended on another hash. A record now
carries a flag, `look_follows`, for a look the host did not give: each peer takes the look
from the facing in its own world when the tick steps (`stepped_in`, by `write_inputs`, in the
first pass, in a rollback's resimulation and in a late join's replay alike), which is the same
on every peer, since every peer steps a tick from the same world, and is the one the session
alone stores. A record that patches a kept record inherits the flag; `yaw_deg`, `face` or
`face_entity` given clears it; the empty record keeps it. The answer of `sim.input` shows such
a look as the facing of now. The packet says the flag only when it is on, and a record of an
older build reads with it off.

**What does not change.** What the simulation does with a record (`set_input` stores what it
stored and refuses what it refused, through the same tidying); the prediction, the rollback,
the late join (the log holds the records as their ticks stepped them); the hashes of every
scenario without a seated character: a character nobody moved faces where the document put
it, so the look of its first record is the same at any tick.

**Proof.** In `gamecraft-engine`'s `rollback` tests: a record given again each frame, with a
yaw of 370 and an action of 0, is one record on the wire, with the yaw wrapped and the action
off; a look the host did not give is the facing of the tick the record steps, on both peers,
when a command nested in a tick turns the character between the sampling and the tick, and
both end on the hash of one session that gives the record at its tick. In `gamecraft-net`,
over a link of no latency, the dig keeps the script's twelve records on both peers' logs, each
at its tick, the watcher's peer none, and both end on the hash of `digger::alone`.

## As built: a seat that is given again (2026-12-28)

A player who drops out of a session of peers comes back on the seat they left. Until this day
a seat that left was nobody's again, and the late join of a seat that was used before desynced
the session: the records of its former holder were still in the others' rings, and the
newcomer's first packets were taken as its former holder's.

**The card.** A seat is its holder's. The relay draws a token for a seat at its first taking
(a `u64` that is never 0, one draw a token, from the system's randomness: `token.rs`,
`RandomState`'s hasher over a counter, keyed with the system's own randomness and not to be
run backwards; `Relay::seed` and `SessionConfig::seed` name the engine's seeded generator for
tests only, and a host that gives none gets the real one), keeps it for the seat for as long
as it runs, and says it in the `Welcome` and nowhere else. Until 2026-12-28 both the relay and
the server's sessions drew from the engine's `Rng` with seed 1: the same first token on every
relay in the world, and as the generator runs backwards, who held one token could compute
everybody else's. Neither a state hash nor a replay depends on a token
(`rollback.rs` unit: two peers' ends with other tokens say hellos that differ in the token
alone, and step the same frames to one hash with one `net.state`). A hello whose token is no seat's is
refused; the relay closes the connection with its refusal, the server's session counts five
and lets the connection go (`MAX_REFUSED_HELLOS`). The token: in no event, no state (`net.state` of the relay says only how
many times the seat was taken, `held.takings`), no line and no error. A `Hello` carries the
token (0: holds none). A hello on a seat that was taken before, with no token or another, is
refused: *seat N is another player's: it was taken before, and only its holder comes back on
it, with the token of their welcome (net.join {url, seat, peers, token}); take a seat nobody
had.* While the relay still holds the seat (its connection is open), another is refused as for
a taken seat. `net.open {token}` and `net.join {token}` take the token (`gamecraft-cli join
--token N`); the window keeps the token of each seat it held, shown nowhere, and a `net.join`
with no `url` and no `seat` comes back on the seat it held last (an error naming both
parameters when it holds none); the example's join screen has a *Join again* button that runs
it.

**Each taking of a seat counts one epoch**, from 1. Every packet says its sender's epoch
(`PeerPacket::epoch`, serde default 1, so a packet of an older build reads as the seat's first
holder); a link keeps the epoch of the holder it knows, and `take_packet` refuses a packet of
another epoch before anything of it is read (`former_packets`). So the frames of the former
holder that are still under way when the seat is given again cannot give the new holder's
character the old record.

```text
seat 2            epoch 1 (Ben)                 epoch 2 (Ben again, or Cy)
                 ───────────────────────────────┬─────────────────────────────
Joined       ·──┐                               │ link begins anew: ack, hashes,
record 144    │ ├── tick 144..160 stepped       │ known tick, clock, repeats
Left ─────────┘ │  word: tick 160, final 162   │ (records to the head stay)
                │  let go at 163: released      │
                │                               │ Joined (epoch 2, head 160)
frames under way ─ ─ ─ ▓▓▓ epoch 1 ─ ─ ─ ─ ─ ─ ─┤  ▓ refused: Stale::Former
                                                └── first packet, epoch 2
```

`known_through(seat, head)` on a link that knew the seat says the new holder's inputs are
known through the head: the records the former holder sent above the head count no more, a
tick this peer stepped with one asks for a rollback to head + 1, and the hash caches forget the
ticks above the head. A rollback into the ring's ticks steps them as they stepped, so the
records to the head stay.

**A leaving seat has one last word, the same for everybody.** The survivors of a peer whose
last frames reach them unevenly (a packet lost on one leg, not on the other) used to step the
same tick on different last records of the seat: a left seat's tick is confirmed without asking
it, and a packet tells one hash, so the tick was never compared again. The relay keeps, per
seated peer, its newest packet to each receiver (bounded by what a packet may carry, forgotten
with the seat), and `Left {seat, last}` carries their union as one packet of the holder: what it
said last (the tick it stepped to, its frame), with the records of them all, where two say
another record for one tick the later sampled one counts; the tick its input is final through is
**the highest the seat's packets said, never the newest packet's** (2026-12-29): a packet is cut
by bytes for the receiver that acknowledged least, and vouches for less than the seat said to
another in the same frame, or than an older packet said to the same one. The relay keeps that
highest as a number of the seat's own (`Held::final_tick`), raised at every packet of the seat's
holder of now and cleared when the seat is given again: it keeps only the newest packet to each
receiver, so a newer cut packet would hide an older one's higher vouch. Until that day the word
took the newest packet's, and of two of one frame whichever the map gave last: a word that said
60 let a survivor that held the records of 61..=63 go at 61 while another, which lacked them,
went on on its prediction, and the two parted.
`None` for a seat that said nothing yet. `Rollback::peer_left(seat, last)` takes the word
through the very checks and the very path of a packet of the holder, the epoch included, so a
tick stepped on another prediction of a record steps again; from then on a frame of the seat
still under way is refused as a former holder's. Without a relay a host says `None`, and the
last packets under way are taken as they were before.

**The word ends with letting go.** For every character of the seat, the record of the tick
after the word's `final_tick` is the released record of its newest one: the very record a peer
that catches up gives (`give_empty`). It comes from the same word on every survivor, so it is
the same tick and the same record everywhere, and it is in the log as a peer's record is. It is
what the server's default does with an absent seat (`AbsentRule::Neutral`), so the two kinds of
session agree, and it is the better game: who drops out stands still. Until this day the
characters kept their last record: who dropped out while running ran on for ever, and the one
who came back said *every control let go* for the ticks it caught up in; those two differed, so
its records were news, and old news beyond the window. The newest record is the one the word
says, else the newest the link kept at or before the word's `final_tick` (acknowledged by every
peer, or the holder would have sent it again, to all), else what the simulation stored at the
tick the peer stands; a record of the word above the let-go tick is dropped. Without a word (no
relay) the characters keep their records: a host alone cannot know the tick after which every
peer would let go, since the seat's `final_tick` is what its last packet said, and that packet
need not have reached everybody. This moves the hashes of sessions somebody leaves; a session
nobody leaves keeps its hashes.

**The let-go stands whatever the link holds at or above it (2026-12-29).** A holder that waits
a frame samples the tick after its final one again, and its last packet carries that record
above what it vouches for (tick 61, final 63, a record of 64); the relay keeps that packet as
the seat's newest, so the word has its frame. Until this day a survivor that held that record
read the word's let-go as the sample it had already (`packet.frame > sampled_at` was false) and
dropped it, and one that had not taken the packet took it as news: the two stepped 64 on other
records and never agreed again (the relay's whole test file under load, 1 of 60). What the link
kept from the let-go tick on (`changes`, `sampled_at`) goes before the word is taken, and a tick
stepped on it is late as any record is, and steps again. The let-go tick comes from the word
alone, never from what the link holds: two survivors that held different packets must let go on
the same tick.

**The new holder plays only once every joined peer heard it.** Until then it lets go, as a
peer that is behind does: a link is `answered` once a packet of the peer said it saw this
peer's clock at or past the one it had when it became the seat's holder (`Link::answered`,
`net.state`'s `heard_this`; a first holder is heard from the start). `plays_now` says so,
`sim.input` is refused with a sentence naming the peers, and a host that reads `plays_now`
gives none meanwhile. The others step its characters on the released record, so its first real
record is no older than the rollback window when it comes; from `Joined` on the others are held
by `waiting_for` at the window as for any late joiner. Measured over the harness of the relay
tests (latency 2, loss 50 %): the relay says `Joined` only at the returning holder's `Ready`,
after its replay, 19 ticks of the others past the head; before this rule the new holder's
first records were 18 and 19 ticks old, `beyond_window`, then `desync`.

**Proof.** In `gamecraft-engine`'s `rollback` tests: a seat that left is given again to its
holder as a late joiner, and all end on one hash; twice; a packet of a former holder under way
is refused and counted; the former holder's records above the head count no more and the ticks
step again as the returning peer did; the survivors of a peer whose last frames reach them
unevenly end on one hash with its last word and keep one log; the word at the longest lag the
window allows (`RESIM_BUDGET_TICKS - 1`) still lets the released tick step again, and one tick
later it is `beyond_window`; a holder that runs when it drops out, over a link with loss, comes
back while the others roll back and all end on one hash; a player who looks at 137 degrees,
changes nothing for a hundred ticks and drops out still looks there, standing still; a record
of the word above the let-go tick is dropped; the let-go of a word stands whatever the survivor
holds of that tick, in the four orders the leaver's last packet and the word come in (taken or
not, 64 stepped or not), with a newcomer beside the empty seat, on one record and one hash; a
word whose final tick is below what a survivor holds lets go on every survivor on one tick (the
word's lie counted a broken word), and the highest final tick lets both go where the seat
stopped. In `gamecraft-net`'s `relay` unit tests the word says the highest final tick the seat's
packets said, of one frame and of two, and the one an older packet to a receiver vouched; the
seat's number is raised by every packet of its holder, by no former holder's, and never lowered.
In `tests/relay.rs`, over
sockets with latency 2 and loss 50 %: a player who left comes back on its seat with its token;
one whose line was cut without a word; twice; while the others roll back, the survivors on one
hash and one log before the return; a holder that runs when it drops out comes back after two
hundred ticks and its character stands still from its word on both, no `beyond_window`, equal
logs; a hello without the token or with another is refused; a seat the relay still holds is
taken again by its holder. In `apps/gamecraft`: a window that dropped out comes back with
`net.join` and neither `url` nor `seat`, and through Kindle Isle's own menu (*Join again*,
after `net.leave`, in the menu over the game) the guest plays its seat again with no desync on
either side.

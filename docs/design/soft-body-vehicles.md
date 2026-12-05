# Bodies that deform: nodes and beams

Status: research (2026-12-05). Nothing here is built and nothing is scheduled. This is the
question `vehicle-dynamics.md` leaves under *Later*: a vehicle body as a mesh of masses and beams
that bend and break. Today a vehicle is a rigid body on the library's ray-cast controller
(`physics.md`, *Vehicles*), and steps 1 to 4 of `vehicle-dynamics.md` keep the body rigid. This
document says what the method is, where its step limit lies, what it costs to an order of
magnitude, what the cheaper alternatives keep and lose, and which measurement decides whether to
build it.

It names capabilities (a node, a beam, a pressure volume, a contact), not vehicles; those are a
pack's data (AGENTS.md rule 16). The method is the textbook mass-spring system and the published
position-based alternatives (*Sources*); no other engine's code, format, names or constants are
used (rule 14). Numbers marked **[D]** are derived here, **[E]** are own estimates.

## 1. The model

### 1.1 Nodes and beams

A **node** is a point mass: a position, a velocity, a mass. It has no size and no orientation. A
node may be held (infinite mass), which is how a body is pinned.

A **beam** is a spring and a damper between two nodes. With `d = x_b - x_a`, `L = |d|`,
`n = d / L`, rest length `L0`:

```
F = k (L - L0) + c ((v_b - v_a) · n)
force on a: +F n        force on b: -F n
```

A beam shorter than a named minimum length is an error at load; `L` is floored before the
division.

Beam kinds a vehicle needs, each a small variation of the same force:

| Kind | Behaviour | Use |
|---|---|---|
| plain | spring and damper both ways | frame, panels |
| one-sided | carries compression only, or tension only | limiters, stops, cables |
| two-rate | different `k` and `c` in tension and compression | sidewalls, soft covers |
| angle | resists the angle at a node between two beams | hinges, leaf springs |
| commanded | its rest length follows an input | steering, hydraulics |

### 1.2 Authoring by frequency

Stiffness means nothing without the mass it moves. Two nodes of mass `m` joined by `k`
oscillate at `ω = sqrt(2 k / m)`, with a damping ratio `ζ = c / (2 sqrt(k m / 2))`. So a beam
class is authored as a frequency and a damping ratio, and `k` and `c` follow from the two nodes'
masses. A light and a heavy vehicle then land in the same band and share one step, and the
stability check of §2 is a comparison of numbers the author already sees.

A lumped mesh is softer than the steel it stands for: a steel tube of 1 cm² over 0.3 m has
`E A / L` of about 7e7 N/m [D], twenty times what the step of §2 allows a 10 kg node. That is
acceptable. What the mesh has to reproduce is the body's low modes (a car body's first bending
and twisting modes lie at tens of hertz [E]), and those depend on the mesh as a whole.

### 1.3 Yield and breaking

Per beam a yield force `F_y` and a breaking force `F_b`:

```
F_trial = k (L - L0) (+ damping)
if |F_trial| > F_y:                               the beam yields
    L0'  = L - sign(F_trial) F_y / k             the rest length moves until the force is F_y
    F_y += H |L0' - L0|                          hardening, H >= 0
    plastic += |L0' - L0|
if |F| > F_b or plastic > limit:                  the beam breaks: no force from now on
```

This is the one-dimensional return mapping of plasticity (Simo & Hughes 1998): the force stays
on the yield limit while the beam flows. Moving the rest length all the way to the current
length instead would drop the force to zero and leave the beam slack and rattling. A brittle
part has `F_b` below `F_y`.

Beams that fail together (a hinge, a wheel's mount) share a group: when one breaks, the group
breaks. A group may also switch what is drawn (a pane becomes a hole) and which triangles
collide.

### 1.4 A pressure volume

Air in a closed surface of triangles, for a tyre or an air spring:

```
V = (1/6) Σ (a × b) · c                 over the triangles, corners a, b, c wound outwards
p = p0 (V0 / V)^γ                       γ = 1 slow, 1.4 fast compression
force on a triangle = (p - p_atm) × its area × its normal, a third to each corner
```

`V` is floored at a named fraction of `V0` and `p` capped at a named maximum, both validated:
without them a volume crushed towards zero gives an unbounded force. `γ = 1` needs no power;
otherwise `ppowf`.

### 1.5 Contact

Nodes collide; beams do not. A node is tested against the ground (the terrain's height query),
against the world's colliders, and against the triangles of other bodies and of its own.

The force is a penalty: a spring and a damper along the surface normal in proportion to depth
and approach speed, limited, plus friction along the surface up to `μ` times the normal force.
Two constants follow from the step rather than from taste:

- **Thickness.** A surface catches a node only if the node cannot cross its contact band in one
  substep: the band is at least `v_max h`. At 1920 Hz and a closing speed of 60 m/s that is
  3.1 cm [D]. Faster than `v_max` needs a swept test (the segment from the old to the new
  position against the triangle).
- **Stiffness.** A contact is one more spring on the node and counts in the node's sum of §2.
  It is given by the same frequency rule as a beam, not as a free number.

A broad phase (a uniform grid over the nodes and triangles of the bodies near each other, cells
visited in a fixed order) keeps the test count near linear. It is the part whose cost is not
known in advance (§3).

## 2. The step and its limit

### 2.1 The rate

The engine's tick is 1/60 s; a soft body runs a whole number of substeps inside it: 32 for
**1920 Hz** (`h = 1/1920 s`), 16 for 960 Hz. Fixed, `f64`, bodies in id order, nodes and beams
by index, on no thread.

### 2.2 The integrator

Symplectic Euler: forces from the positions and velocities at the start of the substep, then
velocities, then positions from the new velocities. It is the cheapest scheme, it gives each
beam's force directly (the damage model reads it), and it has no long-term energy drift
(Hairer, Lubich & Wanner 2006).

For one mass on one spring it is stable while `(ω h)^2 + 2 c h / m < 4`
(`vehicle-dynamics-research.md`, §0).

### 2.3 The limit is per node, not per beam

A single beam between two nodes gives `h < 2 / ω` with `ω = sqrt(2 k / m)`, and that figure
misleads. In a mesh every node carries many beams, and the highest frequency of the whole is
bounded by the stiffest node:

```
ω_max^2 <= 2 max over nodes of (Σ k / m)          Σ over the node's beams and contacts
```

(a row-sum bound on the mass-scaled stiffness matrix). With about 12 beams at a node, as a
braced body has, the limit on `h` is `sqrt(12)`, about 3.5, times tighter than the single-beam
figure. The rule at load, per node:

```
S_k = Σ k / m,   S_c = Σ c / m
h^2 S_k + 2 h S_c <= 1                            the hard bound is 2
```

A body that breaks the rule is refused, naming the node and the stiffest beam at it and giving
the nearest valid frequency. The damping part of the bound is exact for one spring and taken
with the same margin for a mesh (Bhasin & Liu 2006 treat the general case); the energy oracle
of §7 is the check.

What the rule allows [D]: a 1500 kg body of 150 nodes has 10 kg per node; with 12 beams each
and no damping, at 1920 Hz the sum may be 3.7e7 N/m, so 3.1e6 N/m per beam, a pair frequency of
125 Hz. At 960 Hz it is four times less: 0.77e6 N/m and 63 Hz. Light nodes (a mirror, a wheel's
carrier) are the ones that break the rule first; they get more mass or fewer, softer beams.

So the high rate is a stability margin for a stiff, well-braced mesh, not a refinement. Halving
the rate costs a factor four in stiffness, and whether the body still stands convincingly is
something to look at, not to assume.

### 2.4 The position-based alternative

Position-based dynamics (Müller et al. 2007) moves the nodes onto each constraint and derives
the velocities from the move. It cannot blow up, but its stiffness depends on the iteration
count and the step. The extended form (Macklin, Müller & Chentanez 2016) gives each constraint
a compliance `a = 1 / k` and keeps a multiplier `λ` per constraint, zero at the start of the
substep. For a beam, `C = L - L0`, inverse masses `w_a`, `w_b`:

```
a~ = a / h^2
Δλ = (-C - a~ λ) / (w_a + w_b + a~)
λ += Δλ;    x_a -= w_a Δλ n;    x_b += w_b Δλ n
```

The beam's force is `λ / h^2`, so yield and breaking work as in §1.3. Many small substeps with
one pass each do better than one step with many passes (Macklin et al. 2019), which is the loop
this document already has.

| | Symplectic springs | Extended position-based |
|---|---|---|
| stability | the rule of §2.3 | unconditional |
| stiffness | exact, in N/m | exact as compliance, once converged |
| stiff, well-braced frame | fine inside the rule | one pass a substep under-resolves it: the frame is softer than authored |
| damping | a term of the force | a separate term, more care |
| result depends on the order of beams | no (forces are summed) | yes, so the order is fixed by index |

Both are deterministic. The proposal is symplectic springs, because the force is the damage
signal and the rule of §2.3 makes its one weakness a load-time error. A beam that must not
stretch at all (a cable, a strap) can use the position-based update inside the same loop.

### 2.5 With the wheels

`vehicle-dynamics.md` runs the wheels at 480 Hz. A soft body at 1920 Hz has four of its
substeps to one of theirs. The slow forces of a wheel (grip from slip) may be held over the
four; the tyre's vertical spring may not be, since a force held from a stale position acts as
negative damping. It is evaluated in every soft-body substep, where it counts in the hub node's
sum like any spring.

## 3. What it costs

Orders of magnitude, to be replaced by the measurement of §7.

- **Size.** A car needs of the order of 100 to 200 nodes and 500 to 1000 beams, 5 to 12 beams a
  node, and a few hundred collision triangles [E]: enough nodes for the crumple zones, the
  pillars and the mounts, and enough bracing that no panel is a mechanism. A wheel modelled as
  two rings of nodes adds some 30 nodes and 100 beams each [E].
- **Beam work.** 900 beams at 32 substeps is 28 800 beam evaluations a tick, 1.7 million a
  second [D]. A beam evaluation is one square root and a few dozen floating-point operations.
  At 20 to 50 ns each in scalar `f64` [E], that is 0.6 to 1.4 ms of a 16.7 ms tick for one
  body.
- **Contact.** Unknown, and likely the larger part once bodies touch: every node near a surface
  is tested against several triangles every substep. This is what the spike measures first.
- **One thread.** Neither build has threads, and bodies that touch cannot be stepped apart
  without an ordered merge. The budget is one thread for the whole simulation. On these
  estimates a handful of full bodies fit in a tick natively, and fewer in the browser.
- **Drawing** is not in the step (§4).

## 4. How the picture follows

The visible mesh is not simulated. Each vertex is bound once, in the undeformed body, to a
frame of up to four nearby nodes, and follows it:

```
p = x0 + u (x1 - x0) + v (x2 - x0) + w (x3 - x0)
```

with `(u, v, w)` the vertex's coordinates in the undeformed frame (an embedded deformation;
Sumner, Schmid & Pauly 2007 give the general form). One node binds a rigid part, two a line,
three a plane.

- It is done per drawn frame in `gamecraft-render`, at the GPU boundary, never per substep.
- A vertex shows only what its nodes do: the node density sets the smallest dent.
- The deformed mesh is derived (rule 2): it enters neither the document nor the hash.

## 5. Cheaper alternatives

| Approach | Crumples | Changes how it drives | Yields at a place | Parts come off | Cost against a full body |
|---|---|---|---|---|---|
| full nodes and beams | yes | yes | yes | yes | 1 |
| node cage on a rigid chassis | at the ends | partly | there | there | 0.2 to 0.3 [E] |
| rigid body, dents drawn on impact | yes | no | no | by rule | near 0 |
| shape matching of the shell | softly | no | no | by rule | near 0 |

- **Dents drawn on impact.** The body stays rigid; a contact's point and impulse push the
  nearby vertices inwards with a falloff, scaled by the impulse over a yield value, capped and
  summed. The dent field is state of the running world, small, and the collider does not
  change. It keeps the look of a hit and loses every consequence: the car drives the same
  after. This is the "cheaper middle road" `vehicle-dynamics.md` names.
- **A node cage on a rigid chassis.** Nodes and beams only where a body crumples, front and
  rear, joined to the rigid chassis at held nodes that pass their forces to it. A cage of 40
  nodes and 200 beams keeps a real force path and real yield at the ends, and cannot fold the
  cabin. It is the same data and the same solver as the full model, so it is a first product of
  the full model rather than a different one.
- **Shape matching** (Müller et al. 2005): the nodes are pulled towards the best rigid fit of
  their rest shape. No beams, always stable, springy; no local forces and no hinge at a place.
- **A coarser body for the far ones.** The body is generated from a recipe (§6), so a second,
  coarser mesh with the same mass and mounts comes from the same recipe.

## 6. Fit with the engine

- **The recipe is the document.** A body's outline, its node spacing, its beam classes
  (frequency and damping ratio), its mounts and its mass are data; nodes, beams, triangles and
  masses are derived from them deterministically (rule 2).
- **Deformation is state of the running world** (rule 6): node positions and velocities, rest
  lengths that have yielded, hardened limits, the broken set. It is hashed in index order and
  saved by `sim.save`. It reaches the document, as a delta against the recipe, only when the
  session keeps the result. A repair drops the delta.
- **Stable ids** (rule 7): a node or beam is named from the recipe, never by its index; names
  are resolved to indices once at load.
- **Determinism** (rule 3): `f64`; the only functions used are `sqrt` (exact) and, for
  `γ` other than 1, `ppowf` of `gamecraft_math::Portable`; fixed order everywhere; no thread.
- **Never crash.** Caps on nodes, beams and triangles per body, named and validated; masses,
  lengths, frequencies and pressures finite and inside ranges; the rule of §2.3; a beam to a
  node that is not there, a zero-length beam and an empty volume are errors that name the
  field. A substep that produces a number that is not finite puts the body back to its last
  finite state and reports it.
- **Commands.** A soft body is a component of its own, `soft_body`, beside `body`, with its own
  commands *(planned, none exists)*: `soft_body.add`, `soft_body.set`, `soft_body.remove`,
  `soft_body.inspect` (nodes, beams, forces, what has yielded and broken) and
  `soft_body.repair`. `vehicle.add` and `vehicle.inspect` stay what they are; a vehicle's wheels
  mount on a soft body's nodes as they mount on a rigid body today.
- **Layers.** Types in `gamecraft-world`, the solver in `gamecraft-sim`, the vertex binding in
  `gamecraft-render`, commands in `gamecraft-engine`, the scenario in `gamecraft-wasmcheck`.

## 7. Many players

What can cross the wire for a deforming body:

| Model | Sent | Size for a 150-node body |
|---|---|---|
| inputs | the input records | bytes per tick |
| pose | position, velocity, orientation, spin | about 50 bytes; 12 kbit/s at 30 Hz [D] |
| nodes | every node's position, quantised to 16 bits | 900 bytes; 72 kbit/s at 10 Hz [D] |

Sending nodes at the rate of the physics is out of the question, and at a tenth of a second it
is still six times the pose. Because the simulation is deterministic and input is data (rules 3
and 5), the fitting model is the first: every side steps the same body from the same inputs,
the state hash is compared every so many ticks, and a mismatch is answered with a snapshot.
The price is that every side simulates every body, which the budget of §3 limits to a few. Far
bodies fall back to a pose and the coarser mesh. Snapshot and restore come first in any case;
replays and tests need them too.

## 8. A first spike: measure before deciding

The point is a number: what one body costs per tick, natively and in wasm.

**Scenario.** One body generated from a recipe into about 150 nodes, 900 beams and 220
triangles, on rigid wheels, on a terrain with a slope and a step; 32 substeps a tick. It
settles for 30 ticks, drives at 15 m/s for 60, meets a ramp at 20 m/s for 60, and rests for 30.
The same seed and the same input records every run.

**Counted per tick** (rule 18): nodes stepped, beams evaluated, contact pairs tested, contact
pairs that gave a force, beams that yielded, beams that broke. These are asserted in tests.
Wall time is reported by a bench of `gamecraft-cli` *(planned)*, natively and for the wasm
build in Node, with contact on and off, as time per tick and per beam evaluation; it is a
report, not a test.

**Oracles.**

1. *Closed form.* One node on one beam to a held node: period and decay match `sqrt(k / m)`
   and `c / (2 sqrt(k m))` within 2 % over 100 periods.
2. *Energy.* Without damping the energy does not drift: its mean over each period stays within
   2 % of the first over 10 000 substeps. Within a period it swings by about `ω h / 2`, which
   is the scheme, not a fault; with damping the mean only falls.
3. *The bound.* A mesh at `h^2 S_k = 1` stays bounded for 10 000 substeps; the same mesh
   scaled past the hard bound is refused at load, naming the node.
4. *Ground.* A dropped body comes to rest with no node more than a named depth below the
   surface, and does not sink further in the next 600 ticks.
5. *Yield and breaking.* A beam loaded past its yield keeps its new rest length when unloaded,
   and held at the yield limit carries exactly that force; past its breaking force it carries
   none.
6. *Determinism.* Two native runs, two wasm runs, and native against wasm end on the same hash.
7. *Hostility.* `panic_hunt` runs the new commands: positions that are not finite, zero-length
   beams, unknown ids, an empty volume. Each is an error that names its parameter.

**What the number decides.** If the beam work of one body is a small part of a tick in wasm
and contact does not multiply it, a node cage (§5) is affordable and is the first thing to
build. If contact dominates, the broad phase is the work. If one body takes most of a tick in
wasm, the answer for now is dents drawn on impact.

## Open

1. 1920 Hz or 960 Hz: the rule of §2.3 makes it a question of how stiff a body has to look.
2. Symplectic springs or the position-based form for the frame (§2.4): it changes what a
   stiffness in the document means, so it is the developer's to settle.
3. Whether a tyre is ever a pressure volume of nodes, or stays the spring of air of
   `vehicle-dynamics.md` on a soft body too.
4. How much of the damage model comes first: yield and breaking are cheap and are the point;
   groups and what they switch are a second layer.

## Sources

- R. Bhasin, A. Liu, "Bounds for Damping that Guarantee Stability in Mass-Spring Systems",
  *Medicine Meets Virtual Reality 14*, IOS Press, 2006.
- E. Hairer, C. Lubich, G. Wanner, *Geometric Numerical Integration*, 2nd ed., Springer, 2006.
- M. Macklin, M. Müller, N. Chentanez, "XPBD: Position-Based Simulation of Compliant Constrained
  Dynamics", *Motion in Games*, 2016, doi:10.1145/2994258.2994272.
- M. Macklin, K. Storey, M. Lu, P. Terdiman, N. Chentanez, S. Jeschke, M. Müller, "Small Steps
  in Physics Simulation", *Symposium on Computer Animation*, 2019, doi:10.1145/3309486.3340247.
- M. Müller, B. Heidelberger, M. Hennix, J. Ratcliff, "Position Based Dynamics", *Journal of
  Visual Communication and Image Representation* 18(2), 2007.
- M. Müller, B. Heidelberger, M. Teschner, M. Gross, "Meshless Deformations Based on Shape
  Matching", *ACM Transactions on Graphics* 24(3), 2005.
- X. Provot, "Deformation Constraints in a Mass-Spring Model to Describe Rigid Cloth Behavior",
  *Graphics Interface*, 1995.
- J. C. Simo, T. J. R. Hughes, *Computational Inelasticity*, Springer, 1998.
- R. W. Sumner, J. Schmid, M. Pauly, "Embedded Deformation for Shape Manipulation", *ACM
  Transactions on Graphics* 26(3), 2007.
